//! Which monitor the notch is on, and whether a game fills it.

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Parts of Windows, and Float itself, that can cover a monitor without being a game.
const SHELL: [&str; 8] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "XamlExplorerHostIslandWindow",
    "Windows.UI.Core.CoreWindow",
    "FloatHost",
    "FloatInput",
];

#[derive(Clone, Copy, Debug)]
pub struct Screen {
    id: HMONITOR,
    pub area: RECT,
    /// 1 at 100%, 1.5 at 150%.
    pub scale: f64,
}

impl Screen {
    /// `None` once the monitor is unplugged.
    fn read(id: HMONITOR) -> Option<Self> {
        unsafe {
            let mut info =
                MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(id, &mut info).as_bool() {
                return None;
            }
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(id, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            Some(Self { id, area: info.rcMonitor, scale: x as f64 / 96.0 })
        }
    }

    pub fn main() -> Self {
        let id = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
        Self::read(id).unwrap_or(Self { id, area: RECT::default(), scale: 1.0 })
    }

    /// The monitor with the window in use. The desktop and taskbar don't count, so
    /// clicking those leaves the notch on `self`.
    pub fn in_use(&self) -> Self {
        front()
            .and_then(|w| Self::read(unsafe { MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) }))
            .or_else(|| Self::read(self.id))
            .unwrap_or_else(Self::main)
    }

    pub fn is(&self, other: &Self) -> bool {
        self.id == other.id && self.area == other.area && self.scale == other.scale
    }

    /// Whether a game covers this monitor.
    pub fn game(&self) -> Game {
        if front().is_some_and(|w| self.filled_by(w)) {
            return Game::InFront;
        }
        // A borderless game stays visible while something on another monitor is in use.
        let m = self.area;
        let middle = POINT { x: (m.left + m.right) / 2, y: (m.top + m.bottom) / 2 };
        let top = unsafe { GetAncestor(WindowFromPoint(middle), GA_ROOT) };
        if ordinary(top) && self.filled_by(top) { Game::Behind } else { Game::None }
    }

    fn filled_by(&self, w: HWND) -> bool {
        let mut r = RECT::default();
        unsafe {
            GetWindowRect(w, &mut r).is_ok()
                && fills(r, self.area, GetWindowLongW(w, GWL_STYLE) as u32, IsZoomed(w).as_bool())
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Game {
    None,
    InFront,
    /// On screen, but the person is using something on another monitor.
    Behind,
}

/// The window in use, unless it is part of Windows.
fn front() -> Option<HWND> {
    Some(unsafe { GetForegroundWindow() }).filter(|w| ordinary(*w))
}

fn ordinary(w: HWND) -> bool {
    if w.is_invalid() {
        return false;
    }
    let mut name = [0u16; 64];
    let n = unsafe { GetClassNameW(w, &mut name) } as usize;
    !SHELL.contains(&String::from_utf16_lossy(&name[..n]).as_str())
}

/// Whether a window covers a monitor as games do.
fn fills(r: RECT, m: RECT, style: u32, zoomed: bool) -> bool {
    let has = |s: WINDOW_STYLE| style & s.0 == s.0;
    if has(WS_CAPTION) {
        // Ordinary windows can be as big as the screen too, or a little bigger. They have
        // a title bar, which games leave out, so only an exact fit counts for those.
        r == m && !zoomed
    } else if has(WS_THICKFRAME) && zoomed {
        // An app that draws its own title bar, on a monitor without a taskbar.
        false
    } else {
        r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: RECT = RECT { left: 0, top: 0, right: 2560, bottom: 1440 };
    /// Portrait, to the left of the main one.
    const SIDE: RECT = RECT { left: -1080, top: -200, right: 0, bottom: 1720 };

    #[test]
    fn a_game_only_fills_its_own_monitor() {
        for (m, other) in [(MAIN, SIDE), (SIDE, MAIN)] {
            assert!(fills(m, m, WS_POPUP.0, false));
            assert!(!fills(m, other, WS_POPUP.0, false));
        }
    }

    #[test]
    fn maximised_apps_are_not_games() {
        let bigger = RECT { left: -1088, top: -208, right: 8, bottom: 1728 };
        assert!(!fills(bigger, SIDE, WS_OVERLAPPEDWINDOW.0, true));
        assert!(!fills(bigger, SIDE, (WS_POPUP | WS_THICKFRAME).0, true));
        assert!(fills(bigger, SIDE, WS_POPUP.0, false));
    }
}
