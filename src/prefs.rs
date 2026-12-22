//! The settings window. It is made when opened and thrown away when closed, so it
//! costs nothing in between.
//!
//! Every paint also notes where each control ended up (`zones`), and clicks and keys
//! are looked up in that list. Positions are the prototype's pixels.

use std::cell::RefCell;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCWSTR, Result, w};
use windows_numerics::Matrix3x2;

use crate::access::{self, Access};
use crate::app::{self, Preview};
use crate::draw::{At, Canvas, color, span};
use crate::settings::*;
use crate::startup;
use crate::theme::Palette;

pub const CLASS: PCWSTR = w!("FloatSettings");
const WIDTH: f32 = 880.0;
const HEIGHT: f32 = 424.0;
const LEFT: f32 = 216.0;
const RIGHT: f32 = 848.0;
/// Top of the first thing under a page's heading.
const TOP: f32 = 104.0;
const ASK: &str = "Windows asks for permission once, then you sign out and back in";
/// The grey behind the little notches on the Look page.
const DESKTOP: u32 = 0x7d898b;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Page {
    Look,
    Contents,
    Behaviour,
    Care,
    Games,
}

/// What a control does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Do {
    Page(Page),
    Restore,
    Theme(Theme),
    Accent(Accent),
    Size(Size),
    Slot(usize),
    Bubble(Bubble),
    Idle(Idle),
    OpenOn(OpenOn),
    Motion(Motion),
    Startup,
    Dim,
    Shift,
    Games,
    Record,
    Fps,
    Corner(Corner),
    /// Go ahead with asking Windows for permission, or don't.
    Allow,
    NotNow,
    Minimize,
    Close,
}

struct Prefs {
    hwnd: HWND,
    target: Option<ID2D1HwndRenderTarget>,
    page: Page,
    /// The bubble being changed: 0 is the upper one.
    slot: usize,
    recording: bool,
    /// Why the last key press was turned down.
    refused: Option<&'static str>,
    startup: bool,
    access: Access,
    /// The FPS choice that is waiting for permission.
    asking: Option<Do>,
    zones: Vec<([f32; 4], Do)>,
    over: Option<Do>,
    down: Option<Do>,
    focus: Option<Do>,
    /// The keyboard was used last, so show where the focus is.
    keys: bool,
}

thread_local! {
    static PREFS: RefCell<Option<Prefs>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Prefs) -> R) -> Option<R> {
    PREFS.with(|p| p.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Redraw, if the window is open.
pub fn refresh() {
    with(|p| p.redraw());
}

/// Open the window, or bring it forward. Must not be called while holding the app.
pub fn open() -> Result<()> {
    unsafe {
        if let Some(hwnd) = with(|p| p.hwnd) {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
            return Ok(());
        }
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        // Does nothing the second time.
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            // The one `build.rs` puts in the exe.
            hIcon: LoadIconW(Some(instance), PCWSTR(1 as _)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        });
        let mut work = RECT::default();
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&raw mut work).cast()),
            Default::default(),
        )?;
        let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let (name, at) = (w!("Float"), (work.left, work.top));
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            CLASS,
            name,
            style,
            at.0,
            at.1,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;
        let k = GetDpiForWindow(hwnd) as f32 / 96.0;
        let (w, h) = ((WIDTH * k).round() as i32, (HEIGHT * k).round() as i32);
        let x = (work.left + work.right - w) / 2;
        let y = (work.top + work.bottom - h) / 2;
        PREFS.with(|p| {
            *p.borrow_mut() = Some(Prefs {
                hwnd,
                target: None,
                page: Page::Look,
                slot: 1,
                recording: false,
                refused: None,
                startup: startup::is_on(),
                access: access::now(),
                asking: None,
                zones: Vec::new(),
                over: None,
                down: None,
                focus: None,
                keys: false,
            })
        });
        // The window is all ours, but Windows still gives it a shadow and round corners.
        let _ =
            DwmExtendFrameIntoClientArea(hwnd, &MARGINS { cyTopHeight: 1, ..Default::default() });
        SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE)?;
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        Ok(())
    }
}

/// Close the window if it is open.
pub fn close() {
    if let Some(hwnd) = with(|p| p.hwnd) {
        let _ = unsafe { DestroyWindow(hwnd) };
    }
}

/// Draws a page and notes where its controls are.
struct Painter<'a> {
    c: Canvas<'a>,
    look: &'static Palette,
    zones: Vec<([f32; 4], Do)>,
}

impl Painter<'_> {
    fn zone(&mut self, x: f32, y: f32, w: f32, h: f32, what: Do) {
        self.zones.push(([x, y, w, h], what));
    }

    fn heading(&self, text: &str) -> Result<()> {
        self.c.text(&[span(text, 20.0, 600, self.look.text)], At::Left(LEFT), 77.0)
    }

    /// The line above a setting, and its name. Returns the middle of the row.
    fn row(&self, top: f32, name: &str, note: &str) -> Result<f32> {
        self.c.fill(LEFT, top, RIGHT - LEFT, 1.0, 0.0, self.look.hover)?;
        let mid = top + 33.0;
        let up = if note.is_empty() { 0.0 } else { 9.5 };
        self.c.text(&[span(name, 15.0, 500, self.look.text)], At::Left(LEFT), mid - up)?;
        if !note.is_empty() {
            let note = [span(note, 13.0, 500, self.look.muted)];
            self.c.text(&note, At::Left(LEFT), mid + 10.75)?;
        }
        Ok(mid)
    }

    /// A row of buttons with one chosen, ending at the right edge.
    fn choose<T: Copy + PartialEq>(
        &mut self,
        mid: f32,
        all: &[T],
        now: T,
        label: fn(T) -> &'static str,
        to: fn(T) -> Do,
    ) -> Result<()> {
        let word = |v: T| {
            let (weight, ink) =
                if v == now { (600, self.look.window) } else { (500, self.look.text) };
            [span(label(v), 14.0, weight, ink)]
        };
        let mut widths = Vec::new();
        for v in all {
            widths.push(self.c.measure(&word(*v))? + 28.0);
        }
        let total = widths.iter().sum::<f32>() + 4.0;
        let mut x = RIGHT - total;
        self.c.fill(x, mid - 22.0, total, 44.0, 6.0, self.look.field)?;
        x += 2.0;
        for (v, w) in all.iter().zip(widths) {
            if *v == now {
                self.c.fill(x, mid - 20.0, w, 40.0, 4.0, self.look.chosen)?;
            }
            self.c.text(&word(*v), At::Middle(x + w / 2.0), mid)?;
            self.zones.push(([x, mid - 20.0, w, 40.0], to(*v)));
            x += w;
        }
        Ok(())
    }

    fn switch(&mut self, mid: f32, on: bool, what: Do) -> Result<()> {
        let (l, t) = (RIGHT - 36.0, mid - 10.0);
        let (back, knob, at) = if on {
            (self.look.chosen, self.look.window, 26.0)
        } else {
            (self.look.field, self.look.muted, 10.0)
        };
        self.c.fill(l, t, 36.0, 20.0, 10.0, back)?;
        self.c.fill(l + at - 6.0, t + 4.0, 12.0, 12.0, 6.0, knob)?;
        self.zone(RIGHT - 40.0, mid - 22.0, 44.0, 44.0, what);
        Ok(())
    }

    /// Go ahead or not, in place of a switch.
    fn ask(&mut self, mid: f32) -> Result<()> {
        let yes = [span("Continue", 14.0, 600, self.look.text)];
        let no = [span("Not now", 14.0, 500, self.look.muted)];
        let w = self.c.measure(&yes)? + 32.0;
        let x = RIGHT - w;
        self.c.fill(x, mid - 22.0, w, 44.0, 6.0, self.look.field)?;
        self.c.text(&yes, At::Middle(x + w / 2.0), mid)?;
        let n = self.c.measure(&no)? + 24.0;
        self.c.text(&no, At::Middle(x - 8.0 - n / 2.0), mid)?;
        self.zone(x - 8.0 - n, mid - 22.0, n, 44.0, Do::NotNow);
        self.zone(x, mid - 22.0, w, 44.0, Do::Allow);
        Ok(())
    }

    /// Around the chosen one of a few tiles.
    fn chosen(&self, b: [f32; 5]) -> Result<()> {
        self.c.ring(b, 2.0, 2.0, self.look.chosen)
    }
}

impl Prefs {
    fn redraw(&self) {
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn scale(&self) -> f32 {
        unsafe { GetDpiForWindow(self.hwnd) as f32 / 96.0 }
    }

    fn paint(&mut self) -> Result<()> {
        let Some(p) = app::preview() else { return Ok(()) };
        let k = self.scale();
        unsafe {
            let mut r = RECT::default();
            GetClientRect(self.hwnd, &mut r)?;
            let size = D2D_SIZE_U { width: r.right as u32, height: r.bottom as u32 };
            if size.width == 0 || size.height == 0 {
                return Ok(());
            }
            let target = match &self.target {
                Some(t) => {
                    if t.GetPixelSize() != size {
                        t.Resize(&size)?;
                    }
                    t.clone()
                }
                None => {
                    let d2d: ID2D1Factory1 =
                        D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
                    // Like the notch, drawn without loading a graphics card driver.
                    let how = D2D1_RENDER_TARGET_PROPERTIES {
                        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                        dpiX: 96.0,
                        dpiY: 96.0,
                        ..Default::default()
                    };
                    let on = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                        hwnd: self.hwnd,
                        pixelSize: size,
                        presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                    };
                    self.target.insert(d2d.CreateHwndRenderTarget(&how, &on)?).clone()
                }
            };
            let dc: ID2D1DeviceContext = target.cast()?;
            let look = p.settings.theme.palette();
            // The one pixel line Windows draws around the window.
            let edge = COLORREF(outline(look));
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_BORDER_COLOR,
                (&raw const edge).cast(),
                size_of::<COLORREF>() as u32,
            );
            dc.BeginDraw();
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let base = Matrix3x2 { m11: k, m12: 0.0, m21: 0.0, m22: k, m31: 0.0, m32: 0.0 };
            dc.SetTransform(&base);
            dc.Clear(Some(&color(look.window)));
            let c = Canvas { dc: &dc, fonts: &p.fonts, base, look };
            let mut painter = Painter { c, look, zones: Vec::new() };
            let drawn = self.everything(&mut painter, &p);
            self.zones = painter.zones;
            dc.EndDraw(None, None)?;
            drawn
        }
    }

    fn everything(&self, d: &mut Painter, p: &Preview) -> Result<()> {
        self.frame(d)?;
        match self.page {
            Page::Look => self.look(d, p)?,
            Page::Contents => self.contents(d, p)?,
            Page::Behaviour => self.behaviour(d, &p.settings)?,
            Page::Care => care(d, &p.settings)?,
            Page::Games => self.games(d, &p.settings)?,
        }
        if self.keys
            && let Some((r, _)) = d.zones.iter().find(|(_, z)| Some(*z) == self.focus)
        {
            let [x, y, w, h] = *r;
            d.c.ring([x, y, w, h, 4.0], -2.0, 2.0, d.look.text)?;
        }
        Ok(())
    }

    fn frame(&self, d: &mut Painter) -> Result<()> {
        // The app icon, as in `design/icon.svg`.
        d.c.fill(24.0, 12.0, 16.0, 16.0, 3.5, 0x131312)?;
        d.c.fill(26.0, 17.5, 12.0, 5.0, 2.5, 0xe6e5e2)?;
        d.c.inside([26.0, 17.5, 12.0, 5.0, 2.5], || d.c.fill(26.0, 17.5, 4.5, 5.0, 0.0, 0xd9764f))?;
        d.c.text(&[span("Float", 13.0, 500, d.look.muted)], At::Left(48.0), 20.0)?;
        // Windows greys out this button on windows that can't be made bigger.
        let glyphs = [
            ("M1 6h10", d.look.muted),
            ("M47.500 1.500h9v9h-9z", d.look.track),
            ("M93 1l10 10M103 1L93 11", d.look.muted),
        ];
        for (path, ink) in glyphs {
            d.c.outline(path, 758.0, 14.0, 1.0, 1.0, ink)?;
        }
        let pages = [
            (Page::Look, "Look"),
            (Page::Contents, "Contents"),
            (Page::Behaviour, "Behaviour"),
            (Page::Care, "Screen care"),
            (Page::Games, "Games"),
        ];
        let mut y = 56.0;
        for (page, name) in pages {
            self.nav(d, y, name, Do::Page(page), page == self.page, d.look.text)?;
            y += 42.0;
        }
        self.nav(d, 368.0, "Restore defaults", Do::Restore, false, d.look.muted)?;
        d.zone(741.0, 0.0, 46.0, 40.0, Do::Minimize);
        d.zone(833.0, 0.0, 47.0, 40.0, Do::Close);
        Ok(())
    }

    fn nav(&self, d: &mut Painter, y: f32, name: &str, to: Do, on: bool, ink: u32) -> Result<()> {
        if on || self.over == Some(to) {
            d.c.fill(12.0, y, 160.0, 40.0, 4.0, d.look.field)?;
        }
        let weight = if on { 600 } else { 500 };
        d.c.text(&[span(name, 14.0, weight, ink)], At::Left(24.0), y + 20.0)?;
        d.zone(12.0, y, 160.0, 40.0, to);
        Ok(())
    }

    fn look(&self, d: &mut Painter, p: &Preview) -> Result<()> {
        // The dots always show the accents as they are on the dark themes, like the design.
        let s = &p.settings;
        d.heading("Look")?;
        let w = (RIGHT - LEFT - 24.0) / 3.0;
        for (i, theme) in Theme::ALL.iter().enumerate() {
            let x = LEFT + i as f32 * (w + 12.0);
            let look = theme.palette();
            d.c.fill(x, TOP, w, 76.0, 6.0, DESKTOP)?;
            let (l, t) = (x + (w - 108.0) / 2.0, TOP + 26.0);
            d.c.inside([l, t, 108.0, 24.0, 12.0], || {
                d.c.fill(0.0, 0.0, 108.0, 24.0, 0.0, look.notch)?;
                d.c.fill(0.0, 0.0, 24.0, 24.0, 0.0, p.accent)?;
                d.c.fill(32.0, 10.5, 64.0, 3.0, 0.0, look.text)
            })?;
            let on = *theme == s.theme;
            if on {
                d.chosen([x, TOP, w, 76.0, 6.0])?;
            }
            let name = [span(theme.label(), 14.0, if on { 600 } else { 500 }, d.look.text)];
            d.c.text(&name, At::Left(x), TOP + 93.0)?;
            d.zone(x, TOP, w, 102.0, Do::Theme(*theme));
        }

        let mid = d.row(220.0, "Accent", s.accent.label())?;
        for (i, accent) in Accent::ALL.iter().enumerate() {
            let x = 716.0 + 40.0 * i as f32;
            let dot = [x - 12.0, mid - 12.0, 24.0, 24.0, 12.0];
            match accent.colour(Theme::Black) {
                Some(c) => d.c.fill(dot[0], dot[1], 24.0, 24.0, 12.0, c)?,
                None => d.c.inside(dot, || d.c.cover(p.art.as_deref(), 24.0))?,
            }
            if *accent == s.accent {
                d.chosen(dot)?;
            }
            d.zone(x - 20.0, mid - 22.0, 40.0, 44.0, Do::Accent(*accent));
        }
        let mid = d.row(285.0, "Size", "")?;
        d.choose(mid, Size::ALL, s.size, Size::label, Do::Size)
    }

    fn contents(&self, d: &mut Painter, p: &Preview) -> Result<()> {
        let s = &p.settings;
        d.heading("Contents")?;
        d.c.inside([LEFT, TOP, 476.0, 96.0, 22.0], || {
            d.c.fill(0.0, 0.0, 476.0, 96.0, 0.0, d.look.field)?;
            d.c.cover(p.art.as_deref(), 96.0)
        })?;
        let music = [span("Music", 14.0, 500, d.look.muted)];
        d.c.text(&music, At::Left(LEFT + 114.0), TOP + 48.0)?;
        for (slot, bubble) in s.bubbles.iter().enumerate() {
            let (x, y) = (700.0, TOP + 52.0 * slot as f32);
            d.c.fill(x, y, 148.0, 44.0, 18.0, d.look.field)?;
            let on = slot == self.slot;
            if on {
                d.chosen([x, y, 148.0, 44.0, 18.0])?;
            }
            let name = [span(bubble.label(), 14.0, if on { 600 } else { 500 }, d.look.text)];
            d.c.text(&name, At::Middle(x + 74.0), y + 22.0)?;
            d.zone(x, y, 148.0, 44.0, Do::Slot(slot));
        }
        let name = ["Upper bubble shows", "Lower bubble shows"][self.slot];
        let mid = d.row(214.0, name, "")?;
        d.choose(mid, Bubble::ALL, s.bubbles[self.slot], Bubble::label, Do::Bubble)?;
        let mid = d.row(279.0, "With nothing playing", "")?;
        d.choose(mid, Idle::ALL, s.idle, Idle::label, Do::Idle)?;
        // Only while there is something to say about permission.
        if self.asking.is_some() {
            let mid = d.row(344.0, "FPS", ASK)?;
            d.ask(mid)?;
        } else if s.bubbles.contains(&Bubble::Fps) && self.access != Access::Ready {
            d.row(344.0, "FPS", self.fps_note())?;
        }
        Ok(())
    }

    fn fps_note(&self) -> &'static str {
        match self.access {
            Access::Ready => "A small dimmed number while you play",
            Access::AfterSignIn => "Sign out of Windows and back in to finish",
            Access::Missing => "Windows no longer allows this. Turn it off and on to ask again",
        }
    }

    fn behaviour(&self, d: &mut Painter, s: &Settings) -> Result<()> {
        d.heading("Behaviour")?;
        let mid = d.row(TOP, "Open the notch by", "")?;
        d.choose(mid, OpenOn::ALL, s.open_on, OpenOn::label, Do::OpenOn)?;
        let mid = d.row(TOP + 65.0, "Animation", "")?;
        d.choose(mid, Motion::ALL, s.motion, Motion::label, Do::Motion)?;
        let mid = d.row(TOP + 130.0, "Start with Windows", "")?;
        d.switch(mid, self.startup, Do::Startup)
    }

    fn games(&self, d: &mut Painter, s: &Settings) -> Result<()> {
        d.heading("Games")?;
        let note = "Works in borderless and most fullscreen games";
        let mid = d.row(TOP, "Open over games", note)?;
        d.switch(mid, s.games, Do::Games)?;
        let note = match self.refused {
            Some(why) => why,
            None if self.recording => "Esc cancels",
            None => "Select it, then press the keys you want",
        };
        let mid = d.row(TOP + 65.0, "Shortcut", note)?;
        let name = if self.recording { "Press keys".into() } else { s.shortcut.name() };
        let name = [span(&name, 14.0, 600, d.look.text)];
        let w = (d.c.measure(&name)? + 32.0).max(132.0);
        d.c.fill(RIGHT - w, mid - 22.0, w, 44.0, 6.0, d.look.field)?;
        d.c.text(&name, At::Middle(RIGHT - w / 2.0), mid)?;
        d.zone(RIGHT - w, mid - 22.0, w, 44.0, Do::Record);

        if self.asking.is_some() {
            let mid = d.row(TOP + 130.0, "FPS counter", ASK)?;
            return d.ask(mid);
        }
        let note = if s.fps { self.fps_note() } else { "A small dimmed number while you play" };
        let mid = d.row(TOP + 130.0, "FPS counter", note)?;
        d.switch(mid, s.fps, Do::Fps)?;
        if s.fps {
            let mid = d.row(TOP + 195.0, "Counter corner", "")?;
            d.choose(mid, Corner::ALL, s.corner, Corner::label, Do::Corner)?;
        }
        Ok(())
    }

    fn at(&self, x: f32, y: f32) -> Option<Do> {
        let hit = |[l, t, w, h]: [f32; 4]| x >= l && y >= t && x < l + w && y < t + h;
        self.zones.iter().find(|(r, _)| hit(*r)).map(|(_, d)| *d)
    }

    fn under(&self, lp: LPARAM) -> Option<Do> {
        let k = self.scale();
        let part = |shift: u32| (lp.0 >> shift & 0xffff) as u16 as i16 as f32 / k;
        self.at(part(0), part(16))
    }

    fn stop_recording(&mut self) {
        self.refused = None;
        if std::mem::take(&mut self.recording) {
            app::pause_shortcut(false);
        }
        self.redraw();
    }

    fn act(&mut self, what: Do) {
        if what != Do::Record {
            self.stop_recording();
        }
        match what {
            Do::Page(p) => {
                self.page = p;
                self.asking = None;
            }
            // Turning FPS on is the only time Float asks for anything.
            Do::Fps | Do::Bubble(Bubble::Fps)
                if self.access == Access::Missing && !self.has(what) =>
            {
                self.asking = Some(what);
            }
            Do::Fps => app::change(false, |s| s.fps = !s.fps),
            Do::Corner(v) => app::change(false, |s| s.corner = v),
            Do::NotNow => self.asking = None,
            Do::Restore => {
                self.slot = 1;
                self.asking = None;
                app::change(true, |s| *s = Settings::default());
            }
            Do::Theme(v) => app::change(true, |s| s.theme = v),
            Do::Accent(v) => app::change(true, |s| s.accent = v),
            Do::Size(v) => app::change(true, |s| s.size = v),
            Do::Motion(v) => app::change(true, |s| s.motion = v),
            Do::Slot(v) => self.slot = v,
            Do::Bubble(v) => {
                self.asking = None;
                let slot = self.slot;
                app::change(true, |s| s.set_bubble(slot, v));
            }
            Do::Idle(v) => app::change(false, |s| s.idle = v),
            Do::OpenOn(v) => app::change(false, |s| s.open_on = v),
            Do::Dim => app::change(false, |s| s.dim = !s.dim),
            Do::Shift => app::change(false, |s| s.shift = !s.shift),
            Do::Games => app::change(false, |s| s.games = !s.games),
            Do::Startup => {
                let _ = startup::set(!self.startup);
                self.startup = startup::is_on();
            }
            Do::Record => {
                self.recording = true;
                self.refused = None;
                // Otherwise the current shortcut would open the notch, not reach us.
                app::pause_shortcut(true);
            }
            Do::Allow | Do::Minimize | Do::Close => {}
        }
        self.redraw();
    }

    /// Whether an FPS choice is already on.
    fn has(&self, what: Do) -> bool {
        app::preview().is_some_and(|p| match what {
            Do::Fps => p.settings.fps,
            _ => p.settings.bubbles[self.slot] == Bubble::Fps,
        })
    }

    /// Windows has answered. Without its OK, FPS simply stays off.
    fn answered(&mut self) {
        self.access = access::now();
        if let Some(what) = self.asking.take()
            && self.access != Access::Missing
        {
            self.act(what);
        }
        self.redraw();
    }

    /// A key press while recording a shortcut.
    fn record(&mut self, vk: VIRTUAL_KEY, scan: u32) {
        if vk == VK_ESCAPE {
            return self.stop_recording();
        }
        if [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].contains(&vk) {
            return;
        }
        let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
        self.refused = match app::key_of(vk, scan) {
            None => Some(BAD_KEY),
            Some(key) => {
                let new = Shortcut {
                    ctrl: held(VK_CONTROL),
                    alt: held(VK_MENU),
                    shift: held(VK_SHIFT),
                    key,
                };
                match new.problem() {
                    Some(why) => Some(why),
                    None if !app::shortcut_is_free(&new) => {
                        Some("Another app is using that shortcut. Pick another.")
                    }
                    None => {
                        app::change(false, |s| s.shortcut = new);
                        return self.stop_recording();
                    }
                }
            }
        };
        self.redraw();
    }

    fn move_focus(&mut self, back: bool) {
        // Start with the pages, not the buttons in the title bar.
        let n = self.zones.len();
        if n == 0 {
            return;
        }
        let now = self.zones.iter().position(|(_, d)| Some(*d) == self.focus);
        let next = match (now, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        self.focus = Some(self.zones[next].1);
        self.keys = true;
        self.redraw();
    }

    /// Returns a control that the key pressed, if any.
    fn key(&mut self, vk: VIRTUAL_KEY, scan: u32) -> Option<Do> {
        if self.recording && vk != VK_TAB {
            self.record(vk, scan);
            return None;
        }
        match vk {
            VK_TAB => {
                self.stop_recording();
                self.move_focus(unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0);
                None
            }
            VK_SPACE | VK_RETURN => {
                self.keys = true;
                self.focus
            }
            _ => None,
        }
    }
}

fn care(d: &mut Painter, s: &Settings) -> Result<()> {
    d.heading("Screen care")?;
    let note = "Fades the text after a few seconds";
    let mid = d.row(TOP, "Dim when nothing changes", note)?;
    d.switch(mid, s.dim, Do::Dim)?;
    let note = "Moves by a pixel or two so nothing stays lit in one spot";
    let mid = d.row(TOP + 65.0, "Shift position", note)?;
    d.switch(mid, s.shift, Do::Shift)
}

/// The theme's outline over the window colour, as Windows wants it: 0x00BBGGRR.
fn outline(look: &Palette) -> u32 {
    let (light, a) = look.edge;
    [0, 8, 16].iter().fold(0, |out, shift| {
        let c = (look.window >> shift & 255) as f32;
        out << 8 | (c + (light * 255.0 - c) * a).round() as u32
    })
}

/// Carry out what a control does. Closing destroys the window, which comes back in
/// here, so it must happen without holding on to `PREFS`.
fn press(hwnd: HWND, what: Do) {
    unsafe {
        match what {
            // Both leave Float in the tray and give the window's memory back.
            Do::Close | Do::Minimize => {
                let _ = DestroyWindow(hwnd);
            }
            Do::Allow => {
                // Saying no is fine too, and `answered` looks at what really changed.
                let _ = access::ask();
                with(|p| p.answered());
            }
            _ => {
                with(|p| p.act(what));
            }
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            // Our own title bar: the whole window is ours to draw.
            WM_NCCALCSIZE if wp.0 != 0 => {}
            WM_NCHITTEST => {
                let mut at = POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
                let _ = ScreenToClient(hwnd, &mut at);
                let title = with(|p| {
                    let k = p.scale();
                    let (x, y) = (at.x as f32 / k, at.y as f32 / k);
                    y < 40.0 && p.at(x, y).is_none()
                });
                let what = if title == Some(true) { HTCAPTION } else { HTCLIENT };
                return LRESULT(what as isize);
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                BeginPaint(hwnd, &mut ps);
                with(|p| {
                    if p.paint().is_err() {
                        p.target = None;
                    }
                });
                let _ = EndPaint(hwnd, &ps);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_DPICHANGED => {
                let r = &*(lp.0 as *const RECT);
                let (w, h) = (r.right - r.left, r.bottom - r.top);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, w, h, SWP_NOZORDER);
                refresh();
            }
            WM_MOUSEMOVE => {
                with(|p| {
                    if p.over.is_none() {
                        let mut t = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut t);
                    }
                    let over = p.under(lp);
                    if over != p.over {
                        p.over = over;
                        p.redraw();
                    }
                });
            }
            WM_MOUSELEAVE => {
                with(|p| {
                    p.over = None;
                    p.redraw();
                });
            }
            WM_SETCURSOR if lp.0 as u32 & 0xffff == HTCLIENT => {
                let mut at = POINT::default();
                let _ = GetCursorPos(&mut at);
                let _ = ScreenToClient(hwnd, &mut at);
                let on = with(|p| {
                    let k = p.scale();
                    p.at(at.x as f32 / k, at.y as f32 / k).is_some()
                });
                let shape = if on == Some(true) { IDC_HAND } else { IDC_ARROW };
                SetCursor(LoadCursorW(None, shape).ok());
                return LRESULT(1);
            }
            WM_LBUTTONDOWN => {
                with(|p| {
                    p.down = p.under(lp);
                    p.focus = p.down;
                    p.keys = false;
                    if p.down.is_none() {
                        p.stop_recording();
                    }
                });
                SetCapture(hwnd);
            }
            WM_LBUTTONUP => {
                let what = with(|p| p.down.take().filter(|d| p.under(lp) == Some(*d)));
                let _ = ReleaseCapture();
                if let Some(what) = what.flatten() {
                    press(hwnd, what);
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let recording = with(|p| p.recording) == Some(true);
                if msg == WM_SYSKEYDOWN && !recording {
                    return DefWindowProcW(hwnd, msg, wp, lp);
                }
                let scan = (lp.0 >> 16) as u32 & 0xff;
                if let Some(what) = with(|p| p.key(VIRTUAL_KEY(wp.0 as u16), scan)).flatten() {
                    press(hwnd, what);
                }
            }
            // Letting go of Alt would otherwise open the window menu.
            WM_SYSKEYUP if with(|p| p.recording) == Some(true) => {}
            WM_KILLFOCUS => {
                with(|p| p.stop_recording());
            }
            // The taskbar button and Win + Down.
            WM_SYSCOMMAND if wp.0 as u32 & 0xfff0 == SC_MINIMIZE => press(hwnd, Do::Minimize),
            WM_DESTROY => {
                with(|p| p.stop_recording());
                PREFS.with(|p| p.borrow_mut().take());
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        LRESULT(0)
    }
}
