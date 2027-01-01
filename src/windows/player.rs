//! The native half: Windows' own player, drawn into a layer under Rune's canvas.
//!
//! The player hands over its pictures one by one (`IsVideoFrameServerEnabled`), on a thread of its
//! own. Each goes straight to a swap chain that the system puts on screen, so the picture keeps moving
//! whatever the window is doing.

use std::cell::Cell;
use std::time::{Duration, Instant};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use rune::NativeView;
use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
use windows::Graphics::DirectX::Direct3D11::IDirect3DSurface;
use windows::Media::Core::{MediaSource, TimedMetadataKind};
use windows::Media::Playback::{
    MediaPlaybackItem, MediaPlaybackSession, MediaPlaybackState, MediaPlayer, TimedMetadataTrackPresentationMode,
};
use windows::Media::Streaming::Adaptive::{AdaptiveMediaSource, AdaptiveMediaSourceCreationStatus};
use windows::Win32::Foundation::{HMODULE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11Multithread, ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_FEATURE_D3D12_OPTIONS, D3D12_FEATURE_DATA_D3D12_OPTIONS, D3D12_RESOURCE_BINDING_TIER_2, D3D12CreateDevice,
    ID3D12Device,
};
use windows::Win32::Graphics::DirectComposition::{
    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR, IDCompositionDevice, IDCompositionVisual,
};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmFlush, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE, DXGI_ALPHA_MODE_IGNORE, DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter1, IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11SurfaceFromDXGISurface;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, GetClientRect, GetWindowRect, GetWindowTextW, HWND_NOTOPMOST, HWND_TOPMOST, ICON_BIG, ICON_SMALL, IMAGE_ICON,
    IsWindow,
    IsWindowVisible, IsZoomed, LR_SHARED, LoadImageW, SM_CXICON, SM_CXSMICON, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SendMessageW, SetCursor, SetWindowPos, WM_SETICON,
};
use windows::core::{BOOL, HSTRING, IInspectable, Interface, PCWSTR, Result};
use windows_numerics::Matrix3x2;

use crate::curtain::{Curtain, Places};
use crate::handover::{AT_HAND, Handover, Now, Output, Place, Playback, Step, Timeline, USUAL};
use crate::matching::{HIGH, Tiny, WIDE};

/// Every picture is drawn at this size, and the system makes it fit the window.
const FULL: (u32, u32) = (1920, 1080);
/// Seconds between 1601, which Windows counts from, and 1970.
const SINCE_1601: f64 = 11_644_473_600.0;

fn seconds(t: TimeSpan) -> f64 {
    t.Duration as f64 / 1e7
}

fn span(seconds: f64) -> TimeSpan {
    TimeSpan { Duration: (seconds * 1e7) as i64 }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone)]
struct Graphics {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
}

impl Graphics {
    fn new() -> Result<Self> {
        // Without a graphics card that will do, the processor draws.
        let mut made = Err(windows::core::Error::empty());
        for kind in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
            for video in [D3D11_CREATE_DEVICE_VIDEO_SUPPORT, Default::default()] {
                let (mut device, mut context) = (None, None);
                // SAFETY: both places outlive the call.
                made = unsafe {
                    D3D11CreateDevice(
                        None,
                        kind,
                        HMODULE::default(),
                        D3D11_CREATE_DEVICE_BGRA_SUPPORT | video,
                        None,
                        D3D11_SDK_VERSION,
                        Some(&mut device),
                        None,
                        Some(&mut context),
                    )
                };
                if let (Ok(()), Some(device), Some(context)) = (&made, device, context) {
                    // Each stream draws on a thread of its own.
                    // SAFETY: a live context.
                    unsafe {
                        let _ = context.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
                    }
                    return Ok(Self { device, context });
                }
            }
        }
        Err(made.err().unwrap_or_else(windows::core::Error::empty))
    }

    fn is_lost(&self) -> bool {
        // SAFETY: a live device.
        unsafe { self.device.GetDeviceRemovedReason() }.is_err()
    }

    fn texture(&self, (w, h): (u32, u32), read: bool) -> Result<ID3D11Texture2D> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: if read { D3D11_USAGE_STAGING } else { D3D11_USAGE_DEFAULT },
            BindFlags: if read { 0 } else { D3D11_BIND_RENDER_TARGET.0 as u32 },
            CPUAccessFlags: if read { D3D11_CPU_ACCESS_READ.0 as u32 } else { 0 },
            MiscFlags: 0,
        };
        let mut texture = None;
        // SAFETY: the description and the place outlive the call.
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut texture))? };
        texture.ok_or_else(windows::core::Error::empty)
    }
}

/// The same texture, as Windows' player wants it.
fn surface(texture: &ID3D11Texture2D) -> Result<IDirect3DSurface> {
    // SAFETY: a live texture.
    unsafe { CreateDirect3D11SurfaceFromDXGISurface(&texture.cast::<IDXGISurface>()?)?.cast() }
}

/// Something to draw on that the system shows.
struct Sheet {
    chain: IDXGISwapChain1,
    target: ID3D11RenderTargetView,
    surface: IDirect3DSurface,
}

// SAFETY: the device is protected for use from several threads, and these are never used from two at
// once: the player draws on them from one thread at a time, and the window only once that has stopped
// or through calls that the protection covers.
unsafe impl Send for Sheet {}
unsafe impl Sync for Sheet {}
// SAFETY: as above.
unsafe impl Send for Lens {}
unsafe impl Sync for Lens {}

impl Sheet {
    fn new(graphics: &Graphics, (w, h): (u32, u32), alpha: DXGI_ALPHA_MODE) -> Result<Self> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w,
            Height: h,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: alpha,
            ..Default::default()
        };
        // SAFETY: live objects of one device, and places that outlive the calls.
        unsafe {
            let factory: IDXGIFactory2 = graphics.device.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
            let chain = factory.CreateSwapChainForComposition(&graphics.device, &desc, None)?;
            // Direct3D 11 keeps the first buffer the one to draw on.
            let buffer: ID3D11Texture2D = chain.GetBuffer(0)?;
            let mut target = None;
            graphics.device.CreateRenderTargetView(&buffer, None, Some(&mut target))?;
            let target = target.ok_or_else(windows::core::Error::empty)?;
            Ok(Self { chain, target, surface: surface(&buffer)? })
        }
    }

    fn clear(&self, graphics: &Graphics, color: [f32; 4]) {
        // SAFETY: the target belongs to this device.
        unsafe { graphics.context.ClearRenderTargetView(&self.target, &color) };
    }

    fn show(&self) -> Result<()> {
        // SAFETY: a live swap chain. Never waits, so a slow screen can't hold the player up.
        unsafe { self.chain.Present(0, DXGI_PRESENT(0)) }.ok()
    }
}

/// Makes tiny copies of pictures and reads them back.
struct Lens {
    small: ID3D11Texture2D,
    surface: IDirect3DSurface,
    readable: ID3D11Texture2D,
}

impl Lens {
    fn new(graphics: &Graphics) -> Result<Self> {
        let size = (WIDE as u32, HIGH as u32);
        let small = graphics.texture(size, false)?;
        Ok(Self { surface: surface(&small)?, small, readable: graphics.texture(size, true)? })
    }

    fn look(&self, graphics: &Graphics, player: &MediaPlayer) -> Result<Tiny> {
        player.CopyFrameToVideoSurface(&self.surface)?;
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: both textures have the same shape, and the copy is read within its bounds while mapped.
        unsafe {
            graphics.context.CopyResource(&self.readable, &self.small);
            graphics.context.Map(&self.readable, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let (start, row) = (map.pData.cast::<u8>(), map.RowPitch as usize);
            // Green is close enough to how light it is.
            let picture = std::array::from_fn(|i| *start.add(i / WIDE * row + i % WIDE * 4 + 1));
            graphics.context.Unmap(&self.readable, 0);
            Ok(picture)
        }
    }
}

#[derive(Clone)]
struct Loaded {
    item: MediaPlaybackItem,
    adaptive: Option<AdaptiveMediaSource>,
}

/// What the player's own threads and the window's both use.
#[derive(Default)]
struct Shared {
    /// Counts what has been loaded, so that an answer for an older address is dropped.
    number: AtomicU64,
    loaded: Mutex<Option<Loaded>>,
    failed: Mutex<Option<String>>,
    /// Whether it should play, whatever it is doing right now.
    wanted: AtomicBool,
    /// A picture of what is loaded has been drawn, from where it was last asked to go.
    drawn: AtomicBool,
    /// On its way there, which can take seconds. Its clock says nothing useful until it arrives.
    moving: AtomicBool,
    /// Tiny copies are wanted.
    watched: AtomicBool,
    seen: Mutex<Vec<(f64, Tiny)>>,
}

/// One stream and what it draws on.
struct Stream {
    player: MediaPlayer,
    session: MediaPlaybackSession,
    shared: Arc<Shared>,
    graphics: Graphics,
    picture: Arc<Sheet>,
    words: Arc<Sheet>,
}

impl Stream {
    fn new(graphics: &Graphics) -> Result<Self> {
        let player = MediaPlayer::new()?;
        player.SetAutoPlay(false)?;
        // The keyboard's media keys would pause it behind the app's back.
        player.CommandManager()?.SetIsEnabled(false)?;
        player.SetIsVideoFrameServerEnabled(true)?;
        let shared = Arc::new(Shared { wanted: true.into(), ..Shared::default() });
        let picture = Arc::new(Sheet::new(graphics, FULL, DXGI_ALPHA_MODE_IGNORE)?);
        let words = Arc::new(Sheet::new(graphics, FULL, DXGI_ALPHA_MODE_PREMULTIPLIED)?);
        picture.clear(graphics, [0.0, 0.0, 0.0, 1.0]);
        picture.show()?;

        let (g, sheet, state, lens) = (graphics.clone(), picture.clone(), shared.clone(), Lens::new(graphics)?);
        player.VideoFrameAvailable(&TypedEventHandler::<MediaPlayer, IInspectable>::new(move |player, _| {
            let Some(player) = player.as_ref() else { return Ok(()) };
            let at = player.PlaybackSession().and_then(|s| s.Position()).map(seconds);
            player.CopyFrameToVideoSurface(&sheet.surface)?;
            sheet.show()?;
            state.drawn.store(!state.moving.load(Ordering::Acquire), Ordering::Release);
            if state.watched.load(Ordering::Relaxed) && let (Ok(at), Ok(tiny)) = (at, lens.look(&g, player)) {
                lock(&state.seen).push((at, tiny));
            }
            Ok(())
        }))?;
        let (g, sheet) = (graphics.clone(), words.clone());
        player.SubtitleFrameChanged(&TypedEventHandler::<MediaPlayer, IInspectable>::new(move |player, _| {
            let Some(player) = player.as_ref() else { return Ok(()) };
            sheet.clear(&g, [0.0; 4]);
            player.RenderSubtitlesToSurface(&sheet.surface)?;
            sheet.show()
        }))?;
        let state = shared.clone();
        player.MediaFailed(&TypedEventHandler::new(
            move |_, failed: windows::core::Ref<windows::Media::Playback::MediaPlayerFailedEventArgs>| {
                let Some(failed) = failed.as_ref() else { return Ok(()) };
                let why = failed.ErrorMessage().unwrap_or_default().to_string();
                let code = failed.ExtendedErrorCode().unwrap_or_default();
                *lock(&state.failed) = Some(if why.is_empty() { code.message() } else { why });
                Ok(())
            },
        ))?;
        let state = shared.clone();
        player.MediaEnded(&TypedEventHandler::<MediaPlayer, IInspectable>::new(move |_, _| {
            state.wanted.store(false, Ordering::Relaxed);
            Ok(())
        }))?;
        let state = shared.clone();
        let session = player.PlaybackSession()?;
        session.SeekCompleted(&TypedEventHandler::<MediaPlaybackSession, IInspectable>::new(move |_, _| {
            state.moving.store(false, Ordering::Release);
            Ok(())
        }))?;
        Ok(Self { session, player, shared, graphics: graphics.clone(), picture, words })
    }

    fn clear(&self) {
        self.shared.number.fetch_add(1, Ordering::AcqRel);
        *lock(&self.shared.loaded) = None;
        *lock(&self.shared.failed) = None;
        self.shared.wanted.store(true, Ordering::Relaxed);
        let _ = self.player.SetSource(None);
        self.shared.moving.store(false, Ordering::Release);
        self.shared.drawn.store(false, Ordering::Release);
        self.picture.clear(&self.graphics, [0.0, 0.0, 0.0, 1.0]);
        let _ = self.picture.show();
        self.clear_words();
    }

    fn clear_words(&self) {
        self.words.clear(&self.graphics, [0.0; 4]);
        let _ = self.words.show();
    }

    /// Plays `url`, a live one `back` seconds further from the newest moment than usual.
    fn load(&self, url: &str, back: f64) {
        self.clear();
        let number = self.shared.number.load(Ordering::Acquire);
        let (player, shared) = (self.player.clone(), self.shared.clone());
        let asked = (|| {
            let address = Uri::CreateUri(&HSTRING::from(url))?;
            let plain = address.clone();
            AdaptiveMediaSource::CreateFromUriAsync(&address)?.when(move |answer| {
                let play = || -> Result<()> {
                    let answer = answer?;
                    let loaded = match answer.Status()? {
                        AdaptiveMediaSourceCreationStatus::Success => {
                            let adaptive = answer.MediaSource()?;
                            if adaptive.IsLive()? {
                                adaptive.SetDesiredLiveOffset(span(USUAL + back))?;
                                if let Ok(most) = adaptive.MaxSeekableWindowSize() {
                                    adaptive.SetDesiredSeekableWindowSize(&most)?;
                                }
                            }
                            let source = MediaSource::CreateFromAdaptiveMediaSource(&adaptive)?;
                            Loaded { item: MediaPlaybackItem::Create(&source)?, adaptive: Some(adaptive) }
                        }
                        // A plain video file.
                        AdaptiveMediaSourceCreationStatus::UnsupportedManifestContentType => {
                            let source = MediaSource::CreateFromUri(&plain)?;
                            Loaded { item: MediaPlaybackItem::Create(&source)?, adaptive: None }
                        }
                        _ => return Err(answer.ExtendedError().unwrap_or_default().into()),
                    };
                    let mut place = lock(&shared.loaded);
                    if shared.number.load(Ordering::Acquire) != number {
                        return Ok(());
                    }
                    player.SetSource(&loaded.item)?;
                    *place = Some(loaded);
                    if shared.wanted.load(Ordering::Relaxed) {
                        player.Play()?;
                    }
                    Ok(())
                };
                if let Err(e) = play() && shared.number.load(Ordering::Acquire) == number {
                    *lock(&shared.failed) = Some(e.message());
                }
            })
        })();
        if let Err(e) = asked {
            *lock(&self.shared.failed) = Some(e.message());
        }
    }

    fn seek(&self, to: f64) {
        self.shared.moving.store(true, Ordering::Release);
        self.shared.drawn.store(false, Ordering::Release);
        if self.session.SetPosition(span(to)).is_err() {
            self.shared.moving.store(false, Ordering::Release);
        }
    }

    fn loaded(&self) -> Option<Loaded> {
        lock(&self.shared.loaded).clone()
    }

    fn playback(&self) -> Playback {
        if let Some(why) = lock(&self.shared.failed).clone() {
            return Playback::Failed(why);
        }
        if self.graphics.is_lost() {
            return Playback::Failed(String::new());
        }
        let wanted = self.shared.wanted.load(Ordering::Relaxed);
        match self.session.PlaybackState() {
            _ if !wanted => Playback::Paused,
            Ok(MediaPlaybackState::Playing) if self.loaded().is_some() => Playback::Playing,
            _ => Playback::Loading,
        }
    }

    fn timeline(&self) -> Option<Timeline> {
        self.loaded()?;
        let ranges = self.session.GetSeekableRanges().ok()?;
        let range = ranges.GetAt(ranges.Size().ok()?.checked_sub(1)?).ok()?;
        let (start, end) = (seconds(range.Start), seconds(range.End));
        let at = seconds(self.session.Position().ok()?);
        (end > start).then_some(Timeline { start, end, at })
    }

    fn place(&self) -> Option<Place> {
        let t = self.timeline()?;
        let date = || {
            let times = self.loaded()?.adaptive?.GetCorrelatedTimes().ok()?;
            let (known, at) = (times.ProgramDateTime().ok()?.Value().ok()?, times.Position().ok()?.Value().ok()?);
            Some(known.UniversalTime as f64 / 1e7 - SINCE_1601 + t.at - seconds(at))
        };
        let ranges = self.session.GetBufferedRanges().ok();
        let loaded = ranges.and_then(|r| {
            r.into_iter().map(|r| (seconds(r.Start), seconds(r.End))).find(|(a, b)| (*a..*b).contains(&t.at))
        });
        let reach = loaded.map_or(t.end, |(_, end)| t.end.max(end - AT_HAND));
        Some(Place { date: date(), behind: t.end - t.at, at: t.at, reach })
    }

    /// The subtitles' place among the item's tracks.
    fn words_track(&self) -> Option<(Loaded, u32)> {
        let loaded = self.loaded()?;
        let tracks = loaded.item.TimedMetadataTracks().ok()?;
        let track = (0..tracks.Size().ok()?).find(|i| {
            let kind = tracks.GetAt(*i).and_then(|t| t.TimedMetadataKind());
            matches!(kind, Ok(TimedMetadataKind::Subtitle | TimedMetadataKind::Caption))
        })?;
        Some((loaded, track))
    }

    fn watch(&self, on: bool) {
        lock(&self.shared.seen).clear();
        self.shared.watched.store(on, Ordering::Relaxed);
    }

    /// How wide and high the picture is, by any measure.
    fn shape(&self) -> (f32, f32) {
        match (self.session.NaturalVideoWidth(), self.session.NaturalVideoHeight()) {
            (Ok(w), Ok(h)) if w > 0 && h > 0 => (w as f32, h as f32),
            _ => (16.0, 9.0),
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.shared.number.fetch_add(1, Ordering::AcqRel);
        let _ = self.player.SetSource(None);
        let _ = self.player.Close();
    }
}

/// The layers in the place Rune keeps for the video: black, the picture, and the subtitles.
struct Stage {
    /// Rune's, which it may replace.
    generation: u64,
    device: IDCompositionDevice,
    layers: [IDCompositionVisual; 3],
}

impl Stage {
    fn new(slot: &NativeView, black: &Sheet, stream: &Stream) -> Option<Self> {
        let (generation, root, device) = (slot.dcomp_generation(), slot.dcomp_visual()?, slot.dcomp_device()?);
        // SAFETY: Rune hands out live objects of these kinds, used here on its own thread, and the
        // copies made of them count as their own.
        unsafe {
            let root = IDCompositionVisual::from_raw_borrowed(&root)?.clone();
            let device = IDCompositionDevice::from_raw_borrowed(&device)?.clone();
            root.RemoveAllVisuals().ok()?;
            let layer = || -> Result<IDCompositionVisual> {
                let layer = device.CreateVisual()?;
                layer.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
                // Above the ones before it.
                root.AddVisual(&layer, false, None)?;
                Ok(layer)
            };
            let layers = [layer().ok()?, layer().ok()?, layer().ok()?];
            layers[0].SetContent(&black.chain).ok()?;
            let stage = Self { generation, device, layers };
            stage.show(stream);
            Some(stage)
        }
    }

    fn show(&self, stream: &Stream) {
        // SAFETY: live objects on their own thread.
        unsafe {
            let _ = self.layers[1].SetContent(&stream.picture.chain);
            let _ = self.layers[2].SetContent(&stream.words.chain);
        }
    }

    /// Leaves only the black.
    fn empty(&self) {
        // SAFETY: live objects on their own thread.
        unsafe {
            let _ = self.layers[1].SetContent(None);
            let _ = self.layers[2].SetContent(None);
        }
    }

    /// Puts changes on screen, and waits until they are there.
    fn commit(&self) {
        // SAFETY: live objects on their own thread.
        unsafe {
            let _ = self.device.Commit();
            let _ = self.device.WaitForCommitCompletion();
        }
    }

    /// Fits everything into `size`, in pixels.
    fn fit(&self, size: (f32, f32), shape: (f32, f32)) {
        for (layer, place) in self.layers.iter().zip(places((0.0, 0.0), size, shape)) {
            // SAFETY: a live layer on its own thread, and the matrix outlives the call.
            unsafe {
                let _ = layer.SetTransform2(&place);
            }
        }
        // SAFETY: as above.
        unsafe {
            let _ = self.device.Commit();
        }
    }
}

/// Where black, the picture and the subtitles go in a place of `w` by `h` pixels at `left`, `top`.
fn places((left, top): (f32, f32), (w, h): (f32, f32), shape: (f32, f32)) -> Places {
    let scale = (w / shape.0).min(h / shape.1);
    let (wide, high) = ((shape.0 * scale).round(), (shape.1 * scale).round());
    let (x, y) = (((w - wide) / 2.0).round(), ((h - high) / 2.0).round());
    let full = (FULL.0 as f32, FULL.1 as f32);
    let at = |sx, sy, x, y| Matrix3x2 { M11: sx, M12: 0.0, M21: 0.0, M22: sy, M31: left + x, M32: top + y };
    let picture = at(wide / full.0, high / full.1, x, y);
    [at(w / BLACK.0 as f32, h / BLACK.1 as f32, 0.0, 0.0), picture, picture]
}

/// How long the picture takes to grow to the whole screen, or back.
const GROW: Duration = Duration::from_millis(240);
/// How long after it is laid out in a new size the window is sure to show it.
static SETTLE: LazyLock<Duration> = LazyLock::new(|| Duration::from_millis(if has_card() { 100 } else { 250 }));
/// How long the layout has to stay the same to be the final one.
const LAID_OUT: Duration = Duration::from_millis(40);
/// Nothing is covered longer than this, whatever goes wrong.
const LONGEST: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq)]
enum Turn {
    /// The picture grows, and then waits for the window to fill the screen behind it.
    Growing,
    /// The picture stays where it was until the window has its new size.
    Leaving,
    /// The picture moves to its place in the window.
    Landing,
}

struct Cover {
    curtain: Curtain,
    turn: Turn,
    since: Instant,
    /// The app's window, if it is out of sight meanwhile.
    hidden: Option<HWND>,
    /// The window comes into sight as the picture sets off, with an empty place for it.
    window_first: bool,
}

impl Drop for Cover {
    fn drop(&mut self) {
        if let Some(window) = self.hidden {
            hide(window, false);
            // SAFETY: takes nothing. The window has to be on screen before the curtain goes.
            unsafe {
                let _ = DwmFlush();
            }
        }
    }
}

/// Takes the window off the screen, though Windows and Rune go on as if it were there.
fn hide(window: HWND, on: bool) {
    let on = BOOL::from(on);
    // SAFETY: a live window or one that is gone, which only fails, and the value outlives the call.
    unsafe {
        let _ = DwmSetWindowAttribute(window, DWMWA_CLOAK, (&raw const on).cast(), size_of_val(&on) as u32);
    }
}

const BLACK: (u32, u32) = (16, 16);

/// A stream getting ready out of sight and without sound, to take over from the one playing.
struct Next {
    stream: Stream,
    handover: Handover,
}

pub struct TvPlayer {
    slot: NativeView,
    graphics: Graphics,
    black: Sheet,
    stream: Stream,
    next: Option<Next>,
    /// How much further behind than usual this stream was started. It counts that as live.
    back: f64,
    stage: Option<Stage>,
    /// Lies over everything while the window goes to or from full screen.
    cover: Option<Cover>,
    /// The corner of the picture's place in the window and its size, in points, and when that was told.
    corner: (f32, f32),
    size: (f32, f32),
    laid_out: Instant,
    /// What was last fitted into it.
    fitted: Option<((f32, f32), (f32, f32))>,
    awake: bool,
    window: Cell<HWND>,
}

/// Whether there is a graphics card that Rune can draw the window with. It wants DirectX 12, with
/// "resource binding" of the second tier.
pub fn has_card() -> bool {
    let fits = |card: &IDXGIAdapter1| -> Result<bool> {
        let mut device: Option<ID3D12Device> = None;
        let mut can = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
        // SAFETY: live objects, and places of the right size that outlive the calls.
        unsafe {
            if card.GetDesc1()?.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                return Ok(false);
            }
            D3D12CreateDevice(card, D3D_FEATURE_LEVEL_11_0, &mut device)?;
            let Some(device) = device else { return Ok(false) };
            device.CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS,
                (&raw mut can).cast(),
                size_of_val(&can) as u32,
            )?;
        }
        Ok(can.ResourceBindingTier.0 >= D3D12_RESOURCE_BINDING_TIER_2.0)
    };
    // SAFETY: plain questions.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory2>() else { return false };
        (0..).map_while(|i| factory.EnumAdapters1(i).ok()).any(|card| fits(&card).unwrap_or(false))
    }
}

/// Rune may leave the window without one. It is the first in the program's own file.
fn set_icon(window: HWND) {
    // SAFETY: a live window, and an icon that Windows keeps as long as the program runs.
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else { return };
        for (kind, size) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
            let size = GetSystemMetricsForDpi(size, GetDpiForWindow(window));
            if let Ok(icon) = LoadImageW(Some(module.into()), PCWSTR(1 as _), IMAGE_ICON, size, size, LR_SHARED) {
                SendMessageW(window, WM_SETICON, Some(WPARAM(kind as usize)), Some(LPARAM(icon.0 as isize)));
            }
        }
    }
}

/// The app's own window.
pub fn find_window() -> Option<HWND> {
    unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
        let mut title = [0; 32];
        // SAFETY: `found` is the place below, which outlives the search.
        unsafe {
            let length = GetWindowTextW(window, &mut title) as usize;
            if IsWindowVisible(window).as_bool() && String::from_utf16_lossy(&title[..length]) == "Imbakassinn" {
                *(found.0 as *mut HWND) = window;
                return false.into();
            }
        }
        true.into()
    }
    let mut found = HWND::default();
    // SAFETY: the callback has the right shape, and the place outlives the call.
    unsafe {
        let _ = EnumThreadWindows(GetCurrentThreadId(), Some(look), LPARAM(&raw mut found as isize));
    }
    (!found.is_invalid()).then_some(found)
}

impl TvPlayer {
    /// Windows has no way for an app to send over AirPlay.
    pub const SENDS_TO_TV: bool = false;

    pub fn new(video: &NativeView, _: &NativeView) -> Option<Self> {
        let made = || -> Result<Self> {
            let graphics = Graphics::new()?;
            let black = Sheet::new(&graphics, BLACK, DXGI_ALPHA_MODE_IGNORE)?;
            black.clear(&graphics, [0.0, 0.0, 0.0, 1.0]);
            black.show()?;
            Ok(Self {
                slot: video.clone(),
                stream: Stream::new(&graphics)?,
                black,
                graphics,
                next: None,
                back: 0.0,
                stage: None,
                cover: None,
                corner: (0.0, 0.0),
                size: (0.0, 0.0),
                laid_out: Instant::now(),
                fitted: None,
                awake: false,
                window: Cell::default(),
            })
        };
        made().inspect_err(|e| eprintln!("no player: {e}")).ok()
    }

    fn window(&self) -> Option<HWND> {
        // SAFETY: only asks whether the window is still there.
        if !unsafe { IsWindow(Some(self.window.get())) }.as_bool() {
            let window = find_window()?;
            self.window.set(window);
            set_icon(window);
        }
        Some(self.window.get())
    }

    fn scale(&self) -> f32 {
        // SAFETY: a live window.
        self.window().map_or(1.0, |w| unsafe { GetDpiForWindow(w) } as f32 / 96.0)
    }

    /// The place the picture has in the window, in points.
    pub fn lay_out(&mut self, [x, y, w, h]: [f32; 4]) {
        (self.corner, self.size, self.laid_out) = ((x, y), (w, h), Instant::now());
        self.arrange();
    }

    fn hang(&self, screen: RECT, at: Places) -> Option<Curtain> {
        let layers = [&self.black.chain, &self.stream.picture.chain, &self.stream.words.chain];
        let device = self.graphics.device.cast().ok()?;
        Curtain::new(screen, layers, &device, at).inspect_err(|e| eprintln!("no curtain: {e}")).ok()
    }

    /// The layers over the whole of `screen`.
    fn filling(&self, screen: RECT) -> Places {
        let size = ((screen.right - screen.left) as f32, (screen.bottom - screen.top) as f32);
        places((0.0, 0.0), size, self.stream.shape())
    }

    /// The layers over the picture's place in the window.
    fn in_window(&self, screen: RECT) -> Option<Places> {
        let (window, scale, mut at) = (self.window()?, self.scale(), POINT::default());
        // SAFETY: a live window, and the place outlives the call.
        unsafe { ClientToScreen(window, &mut at) }.ok().ok()?;
        let corner = (
            (at.x - screen.left) as f32 + (self.corner.0 * scale).round(),
            (at.y - screen.top) as f32 + (self.corner.1 * scale).round(),
        );
        Some(places(corner, (self.size.0 * scale, self.size.1 * scale), self.stream.shape()))
    }

    /// Lets the picture grow over the screen. The window should follow after that many seconds.
    pub fn grow(&mut self) -> Option<f64> {
        let screen = self.monitor()?.rcMonitor;
        let mut curtain = self.hang(screen, self.in_window(screen)?)?;
        curtain.move_to(self.filling(screen), GROW.as_secs_f64()).ok()?;
        self.cover = Some(Cover { curtain, turn: Turn::Growing, since: Instant::now(), hidden: None, window_first: false });
        Some(GROW.as_secs_f64())
    }

    /// Call just before the window leaves full screen.
    pub fn shrink(&mut self) {
        let Some(screen) = self.monitor().map(|m| m.rcMonitor) else { return };
        let curtain = self.hang(screen, self.filling(screen));
        self.cover = curtain.map(|curtain| Cover { curtain, turn: Turn::Leaving, since: Instant::now(), hidden: None, window_first: false });
    }

    /// Call just before the window gets another size and place, as for the mini player. The picture
    /// glides there by itself. The window comes into sight when it lands, or with `window_first` as it
    /// sets off.
    pub fn glide(&mut self, window_first: bool) {
        let Some(screen) = self.monitor().map(|m| m.rcMonitor).filter(|_| !self.is_full_screen()) else { return };
        let Some(curtain) = self.in_window(screen).and_then(|at| self.hang(screen, at)) else { return };
        let hidden = self.window();
        if let Some(window) = hidden {
            hide(window, true);
        }
        self.cover = Some(Cover { curtain, turn: Turn::Leaving, since: Instant::now(), hidden, window_first });
        self.fill_stage();
    }

    /// Whether the window is on its way to another size.
    pub fn is_turning(&self) -> bool {
        self.cover.is_some()
    }

    /// Moves that along. Call it often meanwhile.
    pub fn follow_turn(&mut self) {
        let Some(Cover { turn, since, hidden, window_first, .. }) = self.cover else { return };
        let quiet = self.laid_out.elapsed();
        let settled = self.laid_out > since && quiet > *SETTLE;
        // Out of sight, the window can catch up while the picture is on its way.
        let ready = settled || hidden.is_some() && !window_first && self.laid_out > since && quiet > LAID_OUT;
        let full = self.is_full_screen();
        let done = match turn {
            Turn::Growing => full && settled,
            Turn::Landing => since.elapsed() > GROW && quiet > *SETTLE,
            Turn::Leaving if !full && ready => {
                let to = self.monitor().and_then(|m| self.in_window(m.rcMonitor));
                let moved = self.cover.as_mut().zip(to).is_some_and(|(cover, to)| {
                    if cover.window_first && let Some(window) = cover.hidden.take() {
                        hide(window, false);
                    }
                    (cover.turn, cover.since) = (Turn::Landing, Instant::now());
                    cover.curtain.move_to(to, GROW.as_secs_f64()).is_ok()
                });
                !moved
            }
            Turn::Leaving => false,
        };
        if done || since.elapsed() > LONGEST {
            let cover = self.cover.take();
            if window_first {
                self.fill_stage();
            }
            drop(cover);
        }
    }

    /// The picture is in the window, unless it is on its way there.
    fn fill_stage(&self) {
        let Some(stage) = &self.stage else { return };
        if self.cover.as_ref().is_some_and(|c| c.window_first) {
            stage.empty();
        } else {
            stage.show(&self.stream);
        }
        stage.commit();
    }

    /// Puts the picture where it should be, if anything about that has changed.
    fn arrange(&mut self) {
        let generation = self.slot.dcomp_generation();
        if self.stage.as_ref().is_none_or(|s| s.generation != generation) {
            self.stage = Stage::new(&self.slot, &self.black, &self.stream);
            self.fitted = None;
            if self.cover.is_some() {
                self.fill_stage();
            }
        }
        let scale = self.scale();
        let place = ((self.size.0 * scale, self.size.1 * scale), self.stream.shape());
        if let Some(stage) = &self.stage && self.fitted != Some(place) {
            stage.fit(place.0, place.1);
            self.fitted = Some(place);
        }
    }

    fn monitor(&self) -> Option<MONITORINFO> {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: a live window, and the place outlives the call.
        unsafe { GetMonitorInfoW(MonitorFromWindow(self.window()?, MONITOR_DEFAULTTONEAREST), &mut info) }
            .as_bool()
            .then_some(info)
    }

    /// The window's frame and the free part of its screen, as `[x, y, w, h]` from the top left.
    pub fn window_and_screen(&self) -> Option<([f64; 4], [f64; 4])> {
        let (window, scale) = (self.window()?, f64::from(self.scale()));
        let (mut r, mut at) = (RECT::default(), POINT::default());
        // SAFETY: a live window, and the places outlive the calls.
        unsafe {
            GetClientRect(window, &mut r).ok()?;
            ClientToScreen(window, &mut at).ok().ok()?;
        }
        let points = |x: i32, y: i32, w: i32, h: i32| [x, y, w, h].map(|v| f64::from(v) / scale);
        let free = self.monitor()?.rcWork;
        Some((
            points(at.x, at.y, r.right, r.bottom),
            points(free.left, free.top, free.right - free.left, free.bottom - free.top),
        ))
    }

    /// Keeps the window above other apps.
    pub fn set_floating(&self, on: bool) {
        let Some(window) = self.window() else { return };
        let above = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
        // SAFETY: a live window.
        unsafe {
            let _ = SetWindowPos(window, Some(above), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }

    /// Rune draws them on Windows, so the view says whether they show.
    pub fn hide_window_buttons(&self, _: bool) {}

    pub fn is_full_screen(&self) -> bool {
        let (Some(window), Some(monitor)) = (self.window(), self.monitor()) else { return false };
        let mut frame = RECT::default();
        // SAFETY: a live window, and the place outlives the call.
        unsafe {
            GetWindowRect(window, &mut frame).is_ok() && frame == monitor.rcMonitor && !IsZoomed(window).as_bool()
        }
    }

    /// It comes back when it moves, as Windows then asks the window for one.
    pub fn hide_pointer(&self) {
        // SAFETY: takes no arguments that could be wrong.
        unsafe { SetCursor(None) };
    }

    pub fn load(&mut self, url: &str) {
        self.load_live(url, 0.0);
    }

    /// Starts a live stream `back` seconds further from the newest moment than usual.
    pub fn load_live(&mut self, url: &str, back: f64) {
        self.drop_next();
        self.back = back;
        if self.graphics.is_lost() {
            self.start_over();
        }
        self.stream.load(url, back);
    }

    /// The graphics card was reset or taken away, and everything drawn with it.
    fn start_over(&mut self) {
        let (slot, corner, size) = (self.slot.clone(), self.corner, self.size);
        let Some(mut new) = Self::new(&slot, &slot) else { return };
        let _ = new.stream.player.SetVolume(self.stream.player.Volume().unwrap_or(1.0));
        let _ = new.stream.player.SetIsMuted(self.stream.player.IsMuted().unwrap_or(false));
        (new.corner, new.size, new.back) = (corner, size, self.back);
        *self = new;
    }

    /// Changes to another address of the same broadcast without a break: it gets ready out of sight,
    /// and `follow_next` lets it take over.
    pub fn change_to(&mut self, url: &str) {
        if matches!(self.playback(), Playback::Failed(_)) || self.stream.loaded().is_none() {
            return self.load(url);
        }
        self.drop_next();
        let Ok(stream) = Stream::new(&self.graphics) else { return self.load(url) };
        let _ = stream.player.SetIsMuted(true);
        stream.load(url, 0.0);
        stream.watch(true);
        self.stream.watch(true);
        self.next = Some(Next { stream, handover: Handover::new() });
    }

    /// Something on screen is about to change, so it should be looked at often.
    pub fn is_changing(&self) -> bool {
        self.next.is_some()
            || self.stage.is_none()
            || self.fitted.is_none_or(|(_, shape)| shape != self.stream.shape())
    }

    pub fn drop_next(&mut self) {
        self.next = None;
        self.stream.watch(false);
    }

    /// Lets the next stream take over once it shows the same moment as this one. Waits while the
    /// viewer is `busy` moving about in the stream, or has paused it.
    pub fn follow_next(&mut self, busy: bool) {
        self.arrange();
        let current = self.playback();
        let Some(next) = &mut self.next else { return };
        for (stream, seen) in [(&self.stream, &mut next.handover.here), (&next.stream, &mut next.handover.there)] {
            for (at, picture) in lock(&stream.shared.seen).drain(..) {
                seen.add(at, picture);
            }
        }
        let ready = next.stream.playback();
        let shows = ready == Playback::Playing && next.stream.shared.drawn.load(Ordering::Acquire);
        let now = Now { here: &current, there: &ready, shows, busy };
        let step = next.handover.step(now, self.back, || Some((self.stream.place()?, next.stream.place()?)));
        match step {
            Step::Wait => {}
            Step::Move(to) => next.stream.seek(to),
            Step::TakeOver => self.take_over(),
            Step::GiveUp => self.drop_next(),
        }
    }

    fn take_over(&mut self) {
        let Some(next) = self.next.take() else { return };
        self.back = 0.0;
        let subtitles = self.subtitles();
        let old = std::mem::replace(&mut self.stream, next.stream);
        self.stream.watch(false);
        if let Some(on) = subtitles {
            self.set_subtitles(on);
        }
        if let Some(stage) = &self.stage {
            stage.show(&self.stream);
        }
        self.fitted = None;
        self.arrange();
        let _ = self.stream.player.SetVolume(old.player.Volume().unwrap_or(1.0));
        let _ = self.stream.player.SetIsMuted(old.player.IsMuted().unwrap_or(false));
        let _ = old.player.SetIsMuted(true);
    }

    pub fn unload(&mut self) {
        self.drop_next();
        self.stream.clear();
    }

    pub fn toggle(&self) {
        let play = !self.stream.shared.wanted.load(Ordering::Relaxed);
        self.stream.shared.wanted.store(play, Ordering::Relaxed);
        if self.stream.loaded().is_some() {
            let _ = if play { self.stream.player.Play() } else { self.stream.player.Pause() };
        }
    }

    /// The app's own sound, as a signal level from 0 to 1. The computer's volume is left alone.
    pub fn set_sound(&self, gain: f32, muted: bool) {
        let _ = self.stream.player.SetVolume(f64::from(gain));
        let _ = self.stream.player.SetIsMuted(muted);
    }

    /// The sound always comes from this computer.
    pub fn output(&mut self) -> Option<Output> {
        None
    }

    pub fn set_output_level(&mut self, _: f32) {}

    pub fn level_before_silence(&self) -> f32 {
        1.0
    }

    pub fn timeline(&self) -> Option<Timeline> {
        self.stream.timeline()
    }

    pub fn seek(&self, to: f64) {
        self.stream.seek(to);
    }

    /// Whether subtitles show, or `None` when the stream has none.
    pub fn subtitles(&self) -> Option<bool> {
        let (loaded, track) = self.stream.words_track()?;
        let mode = loaded.item.TimedMetadataTracks().ok()?.GetPresentationMode(track).ok()?;
        Some(mode == TimedMetadataTrackPresentationMode::PlatformPresented)
    }

    pub fn set_subtitles(&self, on: bool) {
        let Some((loaded, track)) = self.stream.words_track() else { return };
        let mode = if on {
            TimedMetadataTrackPresentationMode::PlatformPresented
        } else {
            TimedMetadataTrackPresentationMode::Disabled
        };
        let _ = loaded.item.TimedMetadataTracks().and_then(|t| t.SetPresentationMode(track, mode));
        if !on {
            self.stream.clear_words();
        }
    }

    pub fn set_airplay_help(&self, _: &str) {}

    pub fn on_tv(&self) -> bool {
        false
    }

    pub fn playback(&self) -> Playback {
        self.stream.playback()
    }

    pub fn keep_awake(&mut self, on: bool) {
        if on != self.awake {
            self.awake = on;
            let what = if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED } else { ES_CONTINUOUS };
            // SAFETY: plain flags.
            unsafe { SetThreadExecutionState(what) };
        }
    }
}

