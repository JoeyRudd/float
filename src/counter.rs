//! The small FPS number in a corner of the screen while playing.
//!
//! Usually an ordinary see-through window that ignores the mouse. Any window over a game
//! can upset variable refresh rate, so where the Vulkan layer is at work the number goes
//! into the game's own frames instead. Either way it exists only while there is a number
//! to show, and is redrawn only when the number changes.

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface, PCWSTR, Result, w};
use windows_numerics::Matrix3x2;

use crate::draw::{At, Canvas, Fonts, span};
use crate::settings::{Corner, Theme};
use crate::shared::{self, Picture, Shared};
use crate::theme::Palette;

pub const CLASS: PCWSTR = w!("FloatCounter");
const W: f64 = 44.0;
const H: f64 = 24.0;
/// From the edges of the screen.
const GAP: f64 = 12.0;
/// As dim as the notch gets when nothing changes.
const DIM: f32 = 0.55;

pub struct Counter {
    d2d: ID2D1Factory1,
    place: Place,
    drawn: Option<Drawn>,
}

/// Number, theme, width, corner and OLED shift.
type Drawn = (u32, Theme, i32, Corner, (i32, i32));

enum Place {
    /// A window over the game.
    Over(HWND),
    /// In the game's own frames, by way of the layer in `layer/`.
    Inside(Shared, u32),
}

impl Drop for Counter {
    fn drop(&mut self) {
        match &self.place {
            Place::Over(hwnd) => drop(unsafe { DestroyWindow(*hwnd) }),
            Place::Inside(shared, _) => shared.write(0, &Picture::default()),
        }
    }
}

/// Whether the layer is at work in this game.
pub fn fits_inside(pid: u32) -> bool {
    Shared::open(&shared::sign(pid)).is_some()
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

impl Counter {
    /// For the game with this process id, inside its frames if that is possible.
    pub fn new(game: Option<u32>) -> Result<Self> {
        unsafe {
            let d2d = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            if let Some(pid) = game.filter(|pid| fits_inside(*pid))
                && let Some(shared) = Shared::create(Shared::NAME)
            {
                return Ok(Self { d2d, place: Place::Inside(shared, pid), drawn: None });
            }
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            // Does nothing the second time.
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: instance,
                lpszClassName: CLASS,
                ..Default::default()
            });
            let ex = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE;
            let on = Some(instance);
            let hwnd =
                CreateWindowExW(ex, CLASS, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, on, None)?;
            Ok(Self { d2d, place: Place::Over(hwnd), drawn: None })
        }
    }

    pub fn is_inside(&self) -> bool {
        matches!(self.place, Place::Inside(..))
    }

    /// Without this now and then, the layer takes the number away.
    pub fn beat(&self) {
        if let Place::Inside(shared, _) = &self.place {
            shared.beat();
        }
    }

    /// Show a number on a screen that has this rectangle and scale.
    pub fn show(
        &mut self,
        fps: u32,
        (screen, k): (RECT, f64),
        corner: Corner,
        theme: Theme,
        (dx, dy): (i32, i32),
        fonts: &Fonts,
    ) -> Result<()> {
        let px = |v: f64| (v * k).round() as i32;
        // One pixel all round for the outline.
        let (w, h) = (px(W) + 2, px(H) + 2);
        let x = match corner {
            Corner::Left => screen.left + px(GAP) - 1,
            Corner::Right => screen.right - px(GAP) + 1 - w,
        };
        let at = POINT { x: x + dx, y: screen.top + px(GAP) - 1 + dy };
        let new = (fps, theme, w, corner, (dx, dy));
        let changed = self.drawn != Some(new);
        let look = theme.palette();
        unsafe {
            match &self.place {
                Place::Over(hwnd) => {
                    if changed {
                        self.draw(fps, (w, h), k as f32, look, fonts, |hdc, _| {
                            update(*hwnd, hdc, at, (w, h))
                        })?;
                        // Also what the probe reads.
                        let _ = SetWindowTextW(*hwnd, &HSTRING::from(fps.to_string()));
                    }
                    let flags = SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
                    SetWindowPos(*hwnd, Some(HWND_TOPMOST), at.x, at.y, 0, 0, flags)?;
                }
                Place::Inside(shared, pid) if changed => {
                    let right = corner == Corner::Right;
                    let side = if right { screen.right - w - at.x } else { at.x - screen.left };
                    let mut picture = Picture {
                        width: w as u32,
                        height: h as u32,
                        top: (at.y - screen.top).max(0) as u32,
                        side: side.max(0) as u32,
                        right,
                        pixels: Vec::new(),
                    };
                    self.draw(fps, (w, h), k as f32, look, fonts, |_, bits| {
                        picture.pixels = bits.to_vec();
                        Ok(())
                    })?;
                    shared.write(*pid, &picture);
                }
                Place::Inside(..) => {}
            }
        }
        self.drawn = Some(new);
        Ok(())
    }

    unsafe fn draw(
        &self,
        fps: u32,
        (w, h): (i32, i32),
        k: f32,
        look: &'static Palette,
        fonts: &Fonts,
        then: impl FnOnce(HDC, &[u32]) -> Result<()>,
    ) -> Result<()> {
        unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let hdc = CreateCompatibleDC(None);
            let old = SelectObject(hdc, bitmap.into());
            let done = self.paint(fps, hdc, (w, h), k, look, fonts).and_then(|_| {
                let _ = GdiFlush();
                then(hdc, std::slice::from_raw_parts(bits.cast::<u32>(), (w * h) as usize))
            });
            SelectObject(hdc, old);
            let _ = DeleteDC(hdc);
            let _ = DeleteObject(bitmap.into());
            done
        }
    }

    unsafe fn paint(
        &self,
        fps: u32,
        hdc: HDC,
        (w, h): (i32, i32),
        k: f32,
        look: &'static Palette,
        fonts: &Fonts,
    ) -> Result<()> {
        unsafe {
            let target = self.d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            })?;
            target.BindDC(hdc, &RECT { left: 0, top: 0, right: w, bottom: h })?;
            let dc: ID2D1DeviceContext = target.cast()?;
            dc.BeginDraw();
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            dc.Clear(None);
            let base = Matrix3x2 { m11: k, m12: 0.0, m21: 0.0, m22: k, m31: 1.0, m32: 1.0 };
            let (light, a) = look.edge;
            let edge = D2D1_COLOR_F { r: light, g: light, b: light, a };
            let (w, h) = (w as f32, h as f32);
            let whole = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h },
                radiusX: h / 2.0,
                radiusY: h / 2.0,
            };
            dc.FillRoundedRectangle(&whole, &dc.CreateSolidColorBrush(&edge, None)?);
            dc.SetTransform(&base);
            let c = Canvas { dc: &dc, fonts, base, look };
            let text = fps.min(999).to_string();
            let drawn = c.fill(0.0, 0.0, W as f32, H as f32, 12.0, look.notch).and_then(|_| {
                let ink = mix(look.notch, look.text, DIM);
                c.text(&[span(&text, 13.0, 600, ink)], At::Middle(W as f32 / 2.0), 12.0)
            });
            dc.EndDraw(None, None)?;
            drawn
        }
    }
}

/// Give the window its new picture.
unsafe fn update(hwnd: HWND, hdc: HDC, at: POINT, (w, h): (i32, i32)) -> Result<()> {
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
        ..Default::default()
    };
    unsafe {
        UpdateLayeredWindow(
            hwnd,
            None,
            Some(&at),
            Some(&SIZE { cx: w, cy: h }),
            Some(hdc),
            Some(&POINT::default()),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        )
    }
}

/// `part` of the way from one colour to another.
fn mix(from: u32, to: u32, part: f32) -> u32 {
    [16, 8, 0].iter().fold(0, |out, shift| {
        let [a, b] = [from, to].map(|c| (c >> shift & 255) as f32);
        out << 8 | (a + (b - a) * part).round() as u32
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn mixes_each_channel() {
        assert_eq!(super::mix(0x000000, 0xff8000, 0.5), 0x804000);
        assert_eq!(super::mix(0xffffff, 0x000000, 1.0), 0);
    }
}
