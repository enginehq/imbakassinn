//! Covers the change to and from full screen.
//!
//! Rune's canvas gets a new size then, and Windows shows nothing at all of the window until the first
//! picture of that size is ready. So a window of our own, with the same live picture, lies over
//! everything meanwhile, and the picture grows or shrinks in it. Windows runs the movement by itself,
//! whatever the app is busy with.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::DirectComposition::{
    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR, DCompositionCreateDevice, IDCompositionDevice,
    IDCompositionMatrixTransform, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISwapChain1};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, SW_SHOWNOACTIVATE, ShowWindow, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{Result, w};
use windows_numerics::Matrix3x2;

/// Where the three layers go: black, the picture, and the subtitles.
pub type Places = [Matrix3x2; 3];

pub struct Curtain {
    window: HWND,
    device: IDCompositionDevice,
    _target: IDCompositionTarget,
    layers: [(IDCompositionVisual, IDCompositionMatrixTransform); 3],
    at: Places,
}

impl Curtain {
    /// Over all of `screen`, with the layers at `at`, counted from its corner.
    pub fn new(screen: RECT, layers: [&IDXGISwapChain1; 3], graphics: &IDXGIDevice, at: Places) -> Result<Self> {
        // SAFETY: live objects on the window's own thread, and a class that Windows has itself.
        unsafe {
            let device: IDCompositionDevice = DCompositionCreateDevice(graphics)?;
            // Clicks fall through it, which also tells Rune that the app's window isn't hidden.
            let window = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP,
                w!("Static"),
                None,
                WS_POPUP,
                screen.left,
                screen.top,
                screen.right - screen.left,
                screen.bottom - screen.top,
                None,
                None,
                None,
                None,
            )?;
            let hung = || -> Result<_> {
                let target = device.CreateTargetForHwnd(window, true)?;
                let root = device.CreateVisual()?;
                let hang = |chain: &IDXGISwapChain1| -> Result<_> {
                    let (layer, place) = (device.CreateVisual()?, device.CreateMatrixTransform()?);
                    layer.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
                    layer.SetContent(chain)?;
                    layer.SetTransform(&place)?;
                    // Above the ones before it.
                    root.AddVisual(&layer, false, None)?;
                    Ok((layer, place))
                };
                let layers = [hang(layers[0])?, hang(layers[1])?, hang(layers[2])?];
                target.SetRoot(&root)?;
                Ok((target, layers))
            };
            match hung() {
                Ok((target, layers)) => {
                    let curtain = Self { window, device, _target: target, layers, at };
                    for ((_, place), at) in curtain.layers.iter().zip(&at) {
                        place.SetMatrix(at)?;
                    }
                    curtain.device.Commit()?;
                    // Shown once there is something on it.
                    curtain.device.WaitForCommitCompletion()?;
                    let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
                    Ok(curtain)
                }
                Err(e) => {
                    let _ = DestroyWindow(window);
                    Err(e)
                }
            }
        }
    }

    /// Moves the layers to `to` in `seconds`, slower towards the end.
    pub fn move_to(&mut self, to: Places, seconds: f64) -> Result<()> {
        // SAFETY: live objects on their own thread.
        unsafe {
            for ((_, place), (from, to)) in self.layers.iter().zip(self.at.iter().zip(&to)) {
                let parts = [(0, 0, from.M11, to.M11), (1, 1, from.M22, to.M22), (2, 0, from.M31, to.M31), (2, 1, from.M32, to.M32)];
                for (row, column, from, to) in parts {
                    let movement = self.device.CreateAnimation()?;
                    let (way, d) = (to - from, seconds as f32);
                    movement.AddCubic(0.0, from, 3.0 * way / d, -3.0 * way / (d * d), way / (d * d * d))?;
                    movement.End(seconds, to)?;
                    place.SetMatrixElement(row, column, &movement)?;
                }
            }
            self.at = to;
            self.device.Commit()
        }
    }
}

impl Drop for Curtain {
    fn drop(&mut self) {
        // SAFETY: a window this made, on its own thread.
        unsafe {
            let _ = DestroyWindow(self.window);
        }
    }
}
