//! The native half: AVKit's player view and AirPlay button, hosted in Rune's layout.
//!
//! AirPlay goes through `AVPlayer` itself (external playback) and not screen mirroring, so the TV
//! gets the full stream with sound while the Mac stays free for other things.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSColor, NSCursor, NSFloatingWindowLevel, NSNormalWindowLevel, NSScreen, NSView, NSWindow, NSWindowButton,
    NSWindowCollectionBehavior, NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_av_foundation::{
    AVMediaCharacteristicLegible, AVMediaSelectionGroup, AVPlayer, AVPlayerItem,
    AVPlayerItemStatus, AVPlayerItemVideoOutput, AVPlayerTimeControlStatus, NSValueAVFoundationExtensions as _,
};
use objc2_av_kit::{
    AVPlayerView, AVPlayerViewControlsStyle, AVRoutePickerView, AVRoutePickerViewButtonState,
};
use objc2_core_media::CMTime;
use objc2_core_video::{
    CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight, CVPixelBufferGetWidth,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    kCVPixelBufferHeightKey, kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
    kCVPixelFormatType_32BGRA, kCVReturnSuccess,
};
use objc2_foundation::{NSActivityOptions, NSDictionary, NSNumber, NSProcessInfo, NSString, NSURL};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use rune::NativeView;

use crate::handover::{AT_HAND, Handover, Now, Output, Place, Playback, Step, Timeline, USUAL};
use crate::matching::{HIGH, Pictures, WIDE};
use crate::tv_volume::TvVolume;

/// Takes tiny copies of the pictures a stream shows.
struct Watch {
    item: Retained<AVPlayerItem>,
    output: Retained<AVPlayerItemVideoOutput>,
}

impl Watch {
    fn new(item: Retained<AVPlayerItem>) -> Self {
        let number = |n: u32| Retained::<AnyObject>::from(NSNumber::new_u32(n));
        // SAFETY: the keys are Core Video's own, whose values are numbers.
        unsafe {
            let keys = [kCVPixelBufferWidthKey, kCVPixelBufferHeightKey, kCVPixelBufferPixelFormatTypeKey];
            let keys = keys.map(|k| NSString::from_str(&k.to_string()));
            let values: [Retained<AnyObject>; 3] =
                [number(WIDE as u32), number(HIGH as u32), number(kCVPixelFormatType_32BGRA)];
            let shape = NSDictionary::from_retained_objects(&[&*keys[0], &*keys[1], &*keys[2]], &values);
            let output = AVPlayerItemVideoOutput::initWithPixelBufferAttributes(
                AVPlayerItemVideoOutput::alloc(),
                Some(&shape),
            );
            item.addOutput(&output);
            Self { item, output }
        }
    }

    fn look(&self, player: &AVPlayer, seen: &mut Pictures) {
        // SAFETY: on the main thread, and the buffer is locked while it is read, within its bounds.
        unsafe {
            let now = player.currentTime();
            if !self.output.hasNewPixelBufferForItemTime(now) {
                return;
            }
            let mut at = now;
            let Some(buffer) = self.output.copyPixelBufferForItemTime_itemTimeForDisplay(now, &mut at) else {
                return;
            };
            let at = at.seconds();
            if !at.is_finite()
                || (CVPixelBufferGetWidth(&buffer), CVPixelBufferGetHeight(&buffer)) != (WIDE, HIGH)
                || CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags::ReadOnly) != kCVReturnSuccess
            {
                return;
            }
            let (start, row) = (CVPixelBufferGetBaseAddress(&buffer).cast::<u8>(), CVPixelBufferGetBytesPerRow(&buffer));
            if !start.is_null() {
                // Green is close enough to how light it is.
                let picture = std::array::from_fn(|i| *start.add(i / WIDE * row + i % WIDE * 4 + 1));
                seen.add(at, picture);
            }
            CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags::ReadOnly);
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: the output was added to this item, on the main thread, which `TvPlayer` can't leave.
        unsafe { self.item.removeOutput(&self.output) }
    }
}

/// A stream getting ready out of sight and without sound, to take over from the one playing.
struct Next {
    url: String,
    player: Retained<AVPlayer>,
    view: Retained<AVPlayerView>,
    here: Watch,
    there: Watch,
    handover: Handover,
}

pub struct TvPlayer {
    mtm: MainThreadMarker,
    player: Retained<AVPlayer>,
    view: Retained<AVPlayerView>,
    next: Option<Next>,
    /// How much further behind than usual this stream was started. It counts that as live.
    back: f64,
    picker: Retained<AVRoutePickerView>,
    tv_volume: TvVolume,
    /// Held while playing, so the Mac doesn't fall asleep and cut the TV off.
    awake: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

fn attach(slot: &NativeView, child: &NSView) {
    let Ok(handle) = slot.window_handle() else { return };
    if let RawWindowHandle::AppKit(h) = handle.as_raw() {
        // SAFETY: Rune hands out its live container `NSView`, and we are on the main thread.
        let host: &NSView = unsafe { h.ns_view.cast().as_ref() };
        child.setFrame(host.bounds());
        host.addSubview(child);
    }
}

fn picture(player: &AVPlayer, mtm: MainThreadMarker) -> Retained<AVPlayerView> {
    // SAFETY: plain AVKit setup on the main thread.
    unsafe {
        let view = AVPlayerView::new(mtm);
        view.setPlayer(Some(player));
        // AVKit's own controls give the player a new routing context once the stream loads. The
        // AirPlay button would then connect the TV without the player ever moving to it.
        view.setControlsStyle(AVPlayerViewControlsStyle::None);
        view
    }
}

/// The moment of the broadcast on screen, in seconds since 1970.
fn broadcast_time(player: &AVPlayer, _: MainThreadMarker) -> Option<f64> {
    // SAFETY: on the main thread.
    unsafe { Some(player.currentItem()?.currentDate()?.timeIntervalSince1970()) }
}

fn timeline_of(player: &AVPlayer, _: MainThreadMarker) -> Option<Timeline> {
    // SAFETY: on the main thread.
    unsafe {
        let item = player.currentItem()?;
        let range = item.seekableTimeRanges().lastObject()?.CMTimeRangeValue();
        let (start, length) = (range.start.seconds(), range.duration.seconds());
        let at = player.currentTime().seconds();
        (start.is_finite() && length > 0.0 && at.is_finite())
            .then_some(Timeline { start, end: start + length, at })
    }
}

fn place_of(player: &AVPlayer, mtm: MainThreadMarker) -> Option<Place> {
    let t = timeline_of(player, mtm)?;
    // SAFETY: on the main thread.
    let loaded = unsafe {
        let ranges = player.currentItem()?.loadedTimeRanges();
        let range = ranges.iter().map(|r| r.CMTimeRangeValue());
        range.map(|r| (r.start.seconds(), r.start.seconds() + r.duration.seconds())).find(|(a, b)| (*a..*b).contains(&t.at))
    };
    let reach = loaded.map_or(t.end, |(_, end)| t.end.max(end - AT_HAND));
    Some(Place { date: broadcast_time(player, mtm), behind: t.end - t.at, at: t.at, reach })
}

fn playback_of(player: &AVPlayer, _: MainThreadMarker) -> Playback {
    // SAFETY: on the main thread.
    unsafe {
        let Some(item) = player.currentItem() else { return Playback::Loading };
        if item.status() == AVPlayerItemStatus::Failed {
            let why = item.error().map(|e| e.localizedDescription().to_string());
            return Playback::Failed(why.unwrap_or_default());
        }
        match player.timeControlStatus() {
            AVPlayerTimeControlStatus::Playing => Playback::Playing,
            AVPlayerTimeControlStatus::Paused => Playback::Paused,
            _ => Playback::Loading,
        }
    }
}

impl TvPlayer {
    pub const SENDS_TO_TV: bool = true;

    /// `None` off the main thread, where AppKit can't be used.
    pub fn new(video: &NativeView, picker_slot: &NativeView) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        // SAFETY: plain AVFoundation/AVKit setup on the main thread.
        unsafe {
            let player = AVPlayer::new(mtm);
            player.setAllowsExternalPlayback(true);

            let view = picture(&player, mtm);
            attach(video, &view);

            let picker = AVRoutePickerView::new(mtm);
            picker.setPlayer(Some(&player));
            picker.setRoutePickerButtonBordered(false);
            picker.setRoutePickerButtonColor_forState(
                Some(&NSColor::whiteColor()),
                AVRoutePickerViewButtonState::Normal,
            );
            attach(picker_slot, &picker);

            Some(Self { mtm, player, view, next: None, back: 0.0, picker, tv_volume: TvVolume::default(), awake: None })
        }
    }

    fn window(&self) -> Option<Retained<NSWindow>> {
        // The view may be out of the window, as it is while browsing. The button never is.
        self.view.window().or_else(|| self.picker.window())
    }

    /// The window's frame and the free part of its screen, as `[x, y, w, h]` from the top left.
    pub fn window_and_screen(&self) -> Option<([f64; 4], [f64; 4])> {
        let window = self.window()?;
        // AppKit counts from the bottom of the first screen.
        let top = NSScreen::screens(self.mtm).firstObject()?.frame().size.height;
        let flip = |r: objc2_foundation::NSRect| {
            [r.origin.x, top - r.origin.y - r.size.height, r.size.width, r.size.height]
        };
        Some((flip(window.frame()), flip(window.screen()?.visibleFrame())))
    }

    /// Keeps the window above other apps, on every desktop.
    pub fn set_floating(&self, on: bool) {
        let Some(window) = self.window() else { return };
        window.setLevel(if on { NSFloatingWindowLevel } else { NSNormalWindowLevel });
        // A window can't both fill the screen itself and sit above other full-screen apps.
        let mut behavior = window.collectionBehavior();
        behavior.set(NSWindowCollectionBehavior::FullScreenPrimary, !on);
        behavior.set(NSWindowCollectionBehavior::CanJoinAllSpaces, on);
        behavior.set(NSWindowCollectionBehavior::FullScreenAuxiliary, on);
        window.setCollectionBehavior(behavior);
    }

    /// The close, minimise and zoom buttons.
    pub fn hide_window_buttons(&self, hide: bool) {
        let Some(window) = self.window() else { return };
        for button in [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton] {
            if let Some(button) = window.standardWindowButton(button).filter(|b| b.isHidden() != hide) {
                button.setHidden(hide);
            }
        }
    }

    pub fn is_full_screen(&self) -> bool {
        self.window().is_some_and(|w| w.styleMask().contains(NSWindowStyleMask::FullScreen))
    }

    /// A Mac moves the window to and from full screen by itself, so there is nothing to cover.
    pub fn grow(&mut self) -> Option<f64> {
        None
    }

    pub fn shrink(&mut self) {}

    pub fn glide(&mut self, _: bool) {}

    pub fn is_turning(&self) -> bool {
        false
    }

    pub fn follow_turn(&mut self) {}

    pub fn hide_pointer(&self) {
        NSCursor::setHiddenUntilMouseMoves(true);
    }

    pub fn load(&mut self, url: &str) {
        self.load_live(url, 0.0);
    }

    /// Starts a live stream `back` seconds further from the newest moment than usual.
    pub fn load_live(&mut self, url: &str, back: f64) {
        self.drop_next();
        self.back = back;
        let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) else { return };
        // SAFETY: a fresh item, used by this player only, on the main thread.
        unsafe {
            let item = AVPlayerItem::playerItemWithURL(&url, self.mtm);
            if back > 0.0 {
                item.setConfiguredTimeOffsetFromLive(CMTime::with_seconds(USUAL + back, 600));
            }
            self.player.replaceCurrentItemWithPlayerItem(Some(&item));
            self.player.play();
        }
    }

    /// Changes to another address of the same broadcast without a break: it gets ready out of sight,
    /// and `follow_next` lets it take over.
    pub fn change_to(&mut self, url: &str) {
        // The TV can only follow one player.
        if self.on_tv() || matches!(self.playback(), Playback::Failed(_)) {
            return self.load(url);
        }
        self.drop_next();
        // SAFETY: main thread, as `self` can't leave it.
        let Some(playing) = (unsafe { self.player.currentItem() }) else { return self.load(url) };
        let Some(address) = NSURL::URLWithString(&NSString::from_str(url)) else { return };
        // SAFETY: a fresh player, item and view, on the main thread.
        unsafe {
            let player = AVPlayer::new(self.mtm);
            player.setAllowsExternalPlayback(false);
            player.setMuted(true);
            let item = AVPlayerItem::playerItemWithURL(&address, self.mtm);
            player.replaceCurrentItemWithPlayerItem(Some(&item));
            player.play();
            let view = picture(&player, self.mtm);
            if let Some(host) = self.view.superview() {
                view.setFrame(self.view.frame());
                view.setAutoresizingMask(self.view.autoresizingMask());
                host.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, Some(&self.view));
            }
            self.next = Some(Next {
                url: url.to_owned(),
                player,
                view,
                here: Watch::new(playing),
                there: Watch::new(item),
                handover: Handover::new(),
            });
        }
    }

    pub fn is_changing(&self) -> bool {
        self.next.is_some()
    }

    pub fn drop_next(&mut self) {
        if let Some(next) = self.next.take() {
            next.view.removeFromSuperview();
            // SAFETY: main thread, as `self` can't leave it.
            unsafe { next.player.replaceCurrentItemWithPlayerItem(None) }
        }
    }

    /// Lets the next stream take over once it shows the same moment as this one. Waits while the
    /// viewer is `busy` moving about in the stream, or has paused it.
    pub fn follow_next(&mut self, busy: bool) {
        let (on_tv, current) = (self.on_tv(), self.playback());
        let Some(next) = &mut self.next else { return };
        if on_tv {
            let url = next.url.clone();
            return self.load(&url);
        }
        if next.view.frame() != self.view.frame() {
            next.view.setFrame(self.view.frame());
        }
        let ready = playback_of(&next.player, self.mtm);
        // SAFETY: main thread, as `self` can't leave it.
        let shows = ready == Playback::Playing && unsafe { next.view.isReadyForDisplay() };
        next.here.look(&self.player, &mut next.handover.here);
        next.there.look(&next.player, &mut next.handover.there);
        let now = Now { here: &current, there: &ready, shows, busy };
        let step = next.handover.step(now, self.back, || {
            Some((place_of(&self.player, self.mtm)?, place_of(&next.player, self.mtm)?))
        });
        match step {
            Step::Wait => {}
            // SAFETY: main thread, as `self` can't leave it.
            Step::Move(to) => unsafe {
                let exact = CMTime::with_seconds(0.0, 600);
                next.player.seekToTime_toleranceBefore_toleranceAfter(CMTime::with_seconds(to, 600), exact, exact);
            },
            Step::TakeOver => self.take_over(),
            Step::GiveUp => self.drop_next(),
        }
    }

    fn take_over(&mut self) {
        let Some(next) = self.next.take() else { return };
        self.back = 0.0;
        let subtitles = self.subtitles();
        let old = std::mem::replace(&mut self.player, next.player);
        let old_view = std::mem::replace(&mut self.view, next.view);
        if let Some(on) = subtitles {
            self.set_subtitles(on);
        }
        // SAFETY: main thread, as `self` can't leave it.
        unsafe {
            self.player.setVolume(old.volume());
            self.player.setMuted(old.isMuted());
            old.setMuted(true);
            old_view.removeFromSuperview();
            old.replaceCurrentItemWithPlayerItem(None);
            self.player.setAllowsExternalPlayback(true);
            self.picker.setPlayer(Some(&self.player));
        }
    }

    pub fn unload(&mut self) {
        self.drop_next();
        // SAFETY: main thread, as `self` can't leave it.
        unsafe { self.player.replaceCurrentItemWithPlayerItem(None) }
    }

    pub fn toggle(&self) {
        // SAFETY: main thread, as `self` can't leave it.
        unsafe {
            if self.player.timeControlStatus() == AVPlayerTimeControlStatus::Paused {
                self.player.play();
            } else {
                self.player.pause();
            }
        }
    }

    /// The app's own sound, as a signal level from 0 to 1. The Mac's volume is left alone.
    pub fn set_sound(&self, gain: f32, muted: bool) {
        // SAFETY: main thread, as `self` can't leave it.
        unsafe {
            self.player.setVolume(gain);
            self.player.setMuted(muted);
        }
    }

    /// The device picked in the AirPlay menu, or `None` when the sound comes from this Mac.
    pub fn output(&mut self) -> Option<Output> {
        self.tv_volume.read(&self.player)
    }

    pub fn set_output_level(&mut self, level: f32) {
        self.tv_volume.set(&self.player, level);
    }

    pub fn level_before_silence(&self) -> f32 {
        self.tv_volume.before_silence()
    }

    pub fn timeline(&self) -> Option<Timeline> {
        timeline_of(&self.player, self.mtm)
    }

    pub fn seek(&self, to: f64) {
        // SAFETY: main thread, as `self` can't leave it.
        unsafe { self.player.seekToTime(CMTime::with_seconds(to, 600)) }
    }

    fn subtitle_group(&self) -> Option<(Retained<AVPlayerItem>, Retained<AVMediaSelectionGroup>)> {
        // SAFETY: main thread, and a ready item has already loaded its groups, so this can't block.
        unsafe {
            let item = self.player.currentItem()?;
            if item.status() != AVPlayerItemStatus::ReadyToPlay {
                return None;
            }
            #[allow(deprecated)]
            let group =
                item.asset().mediaSelectionGroupForMediaCharacteristic(AVMediaCharacteristicLegible?)?;
            Some((item, group))
        }
    }

    /// Whether subtitles show, or `None` when the stream has none.
    pub fn subtitles(&self) -> Option<bool> {
        let (item, group) = self.subtitle_group()?;
        // SAFETY: the group belongs to this item.
        unsafe {
            let selection = item.currentMediaSelection();
            Some(selection.selectedMediaOptionInMediaSelectionGroup(&group).is_some())
        }
    }

    pub fn set_subtitles(&self, on: bool) {
        let Some((item, group)) = self.subtitle_group() else { return };
        // SAFETY: the option comes from the group, which belongs to this item.
        unsafe {
            let option = if on { group.options().firstObject() } else { None };
            item.selectMediaOption_inMediaSelectionGroup(option.as_deref(), &group);
        }
    }

    /// The button is a native view, so its hover text has to be native too.
    pub fn set_airplay_help(&self, text: &str) {
        self.picker.setToolTip(Some(&NSString::from_str(text)));
    }

    /// Playing on the TV rather than in the window.
    pub fn on_tv(&self) -> bool {
        // SAFETY: main thread, as `self` can't leave it.
        unsafe { self.player.isExternalPlaybackActive() }
    }

    pub fn playback(&self) -> Playback {
        playback_of(&self.player, self.mtm)
    }

    pub fn keep_awake(&mut self, on: bool) {
        let info = NSProcessInfo::processInfo();
        if on && self.awake.is_none() {
            self.awake = Some(info.beginActivityWithOptions_reason(
                NSActivityOptions::UserInitiated | NSActivityOptions::IdleSystemSleepDisabled,
                &NSString::from_str("Playing live TV"),
            ));
        } else if !on && let Some(token) = self.awake.take() {
            // SAFETY: the token came from `beginActivity` and is ended once.
            unsafe { info.endActivity(&token) };
        }
    }
}
