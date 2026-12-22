//! Windows, input, timers and the tray icon.
//!
//! Two windows sit on top of each other. `host` shows the notch and ignores the
//! mouse completely. `input` is invisible and its region is cut to exactly the
//! shapes on screen, so Windows itself sends every other click to the app behind.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use windows::Win32::Foundation::*;
use windows::Win32::Globalization::*;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{CreateMutexW, Sleep};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

use crate::art::Art;
use crate::audio::{Audio, Change};
use crate::counter::{self, Counter};
use crate::draw::{Fonts, Pointer};
use crate::fps;
use crate::layout::{self, Button, CATCH, EDGE, Hit, Rect, View, WIN_H, WIN_W, shapes};
use crate::load::Reader;
use crate::media::{Ask, Media};
use crate::model::{Event, Model, Song, name_of};
use crate::render::{Renderer, Scene};
use crate::settings::{Bubble, Key, OpenOn, Settings, Shortcut};
use crate::{drop, prefs};

pub const HOST_CLASS: PCWSTR = w!("FloatHost");
pub const INPUT_CLASS: PCWSTR = w!("FloatInput");
pub const SETTINGS_CLASS: PCWSTR = prefs::CLASS;
pub const COUNTER_CLASS: PCWSTR = counter::CLASS;

/// From the tray icon.
pub const WM_TRAY: u32 = WM_APP + 1;
const WM_CHECK_GAME: u32 = WM_APP + 2;
const WM_APPBAR: u32 = WM_APP + 3;
const WM_MEDIA: u32 = WM_APP + 4;
const WM_AUDIO: u32 = WM_APP + 5;
const WM_LOAD: u32 = WM_APP + 6;
const WM_DRAG_OUT: u32 = WM_APP + 7;

const HOTKEY_TOGGLE: i32 = 1;
const HOTKEY_ESC: i32 = 2;
/// Only held for a moment, to see if a new shortcut is free.
const HOTKEY_TRY: i32 = 3;
/// Scan code of the key left of 1.
const BACKQUOTE: u32 = 0x29;

/// Start with only the notch and the tray icon, as when Windows starts Float.
pub const IN_TRAY: &str = "--tray";

/// Tray menu commands. Also what the probe sends to put Float in a known state.
pub const CMD_MUSIC: usize = 101;
pub const CMD_TIMER: usize = 102;
pub const CMD_PAUSE: usize = 103;
pub const CMD_MIC: usize = 104;
pub const CMD_LET_GO: usize = 105;
pub const CMD_SETTINGS: usize = 106;
pub const CMD_QUIT: usize = 199;
/// Plus a number of minutes: start a timer that long.
const CMD_MINUTES: usize = 1000;

#[derive(Clone, Copy)]
#[repr(usize)]
enum Timer {
    Hover = 1,
    Leave,
    Event,
    /// The countdown reached zero.
    End,
    /// Showing off a changed setting.
    Peek,
    Quiet,
    Shift,
    Tick,
    Settle,
    Game,
    Rest,
    Clock,
    /// Once a second while frames are being counted.
    Fps,
}

const HOVER_MS: u32 = 140;
const LEAVE_MS: u32 = 260;
const EVENT_MS: u32 = 1600;
/// "Time's up" can be missed, so it stays longer than other messages.
const DONE_MS: u32 = 10_000;
const PEEK_MS: u32 = 1800;
/// How far a file has to be pulled before it counts as a drag, not a click.
const PULL: f64 = 4.0;
const QUIET_MS: u32 = 5000;
/// The prototype shifts every 6 s so it can be seen. A minute is plenty for OLED.
const SHIFT_MS: u32 = 60_000;
const SETTLE_MS: u32 = 500;
/// Games often resize after they take focus, so look a second time.
const GAME_MS: u32 = 1000;
/// Music apps often stop for a moment between songs. Don't hide for that.
const REST_MS: u32 = 700;
const SHIFTS: [(i32, i32); 6] = [(0, 0), (1, 0), (2, 1), (1, 2), (0, 1), (-1, 0)];

struct App {
    host: HWND,
    input: HWND,
    fonts: Rc<Fonts>,
    render: Option<Renderer>,
    model: Model,
    media: Media,
    audio: Option<Audio>,
    /// Exists only while PC load is on screen.
    load: Option<Reader>,
    /// The program in front, while it is a game.
    game_pid: Option<u32>,
    /// The game whose frames are being counted, even if that didn't work.
    fps_for: Option<u32>,
    fps: Option<fps::Reader>,
    /// Exists only while there is a number to show.
    counter: Option<Counter>,
    born: Instant,
    scale: f64,
    animate: bool,
    /// Pointer is over the notch.
    inside: bool,
    over: Option<layout::Button>,
    press: Option<Hit>,
    /// Where the button went down.
    press_at: (f64, f64),
    /// Pointer is over the held file, which is there to be grabbed, not to open the notch.
    on_file: bool,
    /// The held files are being dragged out right now.
    dragging: bool,
    shown: bool,
    esc: bool,
    /// The settings window is waiting for a new shortcut, so keep off the keyboard.
    recording: bool,
    ticking: bool,
    shift: usize,
    hotkey_ok: bool,
    taskbar_created: u32,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Run `f` on the app, unless it is already busy further up the stack.
/// Windows calls back into the window procedure from inside many of its functions.
fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn show_error(text: &str) {
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Float could not start"), MB_ICONERROR) };
}

/// Float is already running, so have that one open its window.
fn wake() {
    unsafe {
        // It may only just have started.
        for _ in 0..20 {
            if let Ok(host) = FindWindowW(HOST_CLASS, None) {
                let mut pid = 0;
                GetWindowThreadProcessId(host, Some(&mut pid));
                // Windows lets us come forward, because we were just clicked. Pass that on.
                let _ = AllowSetForegroundWindow(pid);
                let _ = PostMessageW(Some(host), WM_COMMAND, WPARAM(CMD_SETTINGS), LPARAM(0));
                return;
            }
            Sleep(100);
        }
    }
}

pub fn run(in_tray: bool) -> Result<()> {
    unsafe {
        let _one = CreateMutexW(None, false, w!("Local\\Float.SingleInstance"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if !in_tray {
                wake();
            }
            return Ok(());
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        // COM, plus what dragging files needs.
        OleInitialize(None)?;
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        for class in [HOST_CLASS, INPUT_CLASS] {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: class,
                ..Default::default()
            });
        }
        let base = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let make = |class, extra| {
            CreateWindowExW(
                base | extra,
                class,
                w!("Float"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
        };
        let host = make(HOST_CLASS, WS_EX_LAYERED | WS_EX_TRANSPARENT)?;
        SetLayeredWindowAttributes(host, COLORREF(0), 255, LWA_ALPHA)?;
        let input = make(INPUT_CLASS, WINDOW_EX_STYLE(0))?;

        let app = App {
            host,
            input,
            fonts: Rc::new(Fonts::new()?),
            render: None,
            model: Model { settings: Settings::load(), ..Model::default() },
            media: Media::start(post(host, WM_MEDIA)),
            audio: Audio::new(host.0 as isize, audio_changed).ok(),
            load: None,
            game_pid: None,
            fps_for: None,
            fps: None,
            counter: None,
            born: Instant::now(),
            scale: 1.0,
            animate: true,
            inside: false,
            over: None,
            press: None,
            press_at: (0.0, 0.0),
            on_file: false,
            dragging: false,
            shown: false,
            esc: false,
            recording: false,
            ticking: false,
            shift: 0,
            hotkey_ok: false,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        };
        APP.with(|a| *a.borrow_mut() = Some(app));
        with(|a| {
            a.use_shortcut();
            a.show_tray(NIM_ADD);
            a.read_audio();
            a.rebuild()?;
            a.touch();
            Ok::<_, windows::core::Error>(())
        })
        .expect("app was just stored")?;
        // Everything else still works if Windows won't let files be dropped.
        let _ = drop::accept(input);

        // Out of context: Windows posts these to us, nothing is loaded into other apps.
        let hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        // Tells us when something on this monitor goes fullscreen without a focus change.
        let mut bar = appbar(host);
        SHAppBarMessage(ABM_NEW, &mut bar);
        let _ = PostMessageW(Some(host), WM_CHECK_GAME, WPARAM(0), LPARAM(0));

        if !in_tray {
            let _ = PostMessageW(Some(host), WM_COMMAND, WPARAM(CMD_SETTINGS), LPARAM(0));
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }

        prefs::close();
        let _ = UnhookWinEvent(hook);
        SHAppBarMessage(ABM_REMOVE, &mut bar);
        let _ = Shell_NotifyIconW(NIM_DELETE, &tray(host));
        APP.with(|a| a.borrow_mut().take());
        Ok(())
    }
}

/// A way for other threads to tell the main one that something changed.
fn post(host: HWND, msg: u32) -> impl Fn() + Send + 'static {
    let host = host.0 as isize;
    move || unsafe {
        let _ = PostMessageW(Some(HWND(host as _)), msg, WPARAM(0), LPARAM(0));
    }
}

fn audio_changed(host: isize, what: Change) {
    unsafe {
        let _ = PostMessageW(Some(HWND(host as _)), WM_AUDIO, WPARAM(what as usize), LPARAM(0));
    }
}

fn appbar(host: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: host,
        uCallbackMessage: WM_APPBAR,
        ..Default::default()
    }
}

fn tray(host: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: host,
        uID: 1,
        ..Default::default()
    }
}

unsafe extern "system" fn foreground_changed(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    with(|a| unsafe {
        let _ = PostMessageW(Some(a.host), WM_CHECK_GAME, WPARAM(0), LPARAM(0));
        a.after(Timer::Game, GAME_MS);
    });
}

/// The program in front, if its window covers the whole main monitor as games do.
fn game_in_front() -> Option<u32> {
    unsafe {
        let front = GetForegroundWindow();
        if front.is_invalid() {
            return None;
        }
        let mut name = [0u16; 64];
        let n = GetClassNameW(front, &mut name) as usize;
        let name = String::from_utf16_lossy(&name[..n]);
        let shell = [
            "Progman",
            "WorkerW",
            "Shell_TrayWnd",
            "XamlExplorerHostIslandWindow",
            "Windows.UI.Core.CoreWindow",
            "FloatHost",
        ];
        if shell.contains(&name.as_str()) {
            return None;
        }
        let mut r = RECT::default();
        if GetWindowRect(front, &mut r).is_err() {
            return None;
        }
        let m = monitor().0;
        // Ordinary windows can be as big as the screen too, or a little bigger. They have
        // a title bar, which games leave out, so only an exact fit counts for those.
        let style = GetWindowLongW(front, GWL_STYLE) as u32;
        let covers = if style & WS_CAPTION.0 == WS_CAPTION.0 {
            r == m && !IsZoomed(front).as_bool()
        } else {
            r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
        };
        let mut pid = 0;
        GetWindowThreadProcessId(front, Some(&mut pid));
        covers.then_some(pid)
    }
}

/// The main monitor's rectangle and scale.
fn monitor() -> (RECT, f64) {
    unsafe {
        let m = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut info =
            MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut info);
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        (info.rcMonitor, x as f64 / 96.0)
    }
}

impl App {
    fn now(&self) -> f64 {
        self.born.elapsed().as_secs_f64()
    }

    fn after(&self, t: Timer, ms: u32) {
        unsafe { SetTimer(Some(self.host), t as usize, ms, None) };
    }

    fn cancel(&self, t: Timer) {
        let _ = unsafe { KillTimer(Some(self.host), t as usize) };
    }

    /// Start again for the current monitor, scale and graphics device.
    fn rebuild(&mut self) -> Result<()> {
        self.scale = monitor().1 * self.model.settings.size.zoom();
        let mut on = BOOL(1);
        let _ = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut on).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        self.animate = on.as_bool();
        self.render = None;
        // The software driver uses far less memory than a graphics card driver, and
        // the app only draws a few small pictures. The animation runs in Windows.
        let first = if std::env::var_os("FLOAT_GPU").is_some() {
            D3D_DRIVER_TYPE_HARDWARE
        } else {
            D3D_DRIVER_TYPE_WARP
        };
        // Already on screen: stay put instead of sliding in again.
        let rest = if self.shown {
            self.model.plan().shapes()
        } else {
            shapes(View::Hide, Default::default())
        };
        let theme = self.model.settings.theme;
        self.render = Some(Renderer::new(self.host, self.scale, self.animate, first, rest, theme)?);
        self.place();
        self.draw(false)
    }

    fn place(&self) {
        let (m, _) = monitor();
        let (w, h) = ((WIN_W * self.scale).round() as i32, (WIN_H * self.scale).round() as i32);
        let (dx, dy) = SHIFTS[self.shift];
        let x = m.left + (m.right - m.left - w) / 2 + dx;
        for hwnd in [self.host, self.input] {
            unsafe {
                let _ =
                    SetWindowPos(hwnd, None, x, m.top + dy, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
            }
        }
    }

    /// Count frames while someone wants to see them, and stop straight after.
    fn follow_fps(&mut self) {
        let want = self.game_pid.filter(|_| self.model.wants_fps());
        if want == self.fps_for {
            return;
        }
        self.fps_for = want;
        self.fps = None;
        self.model.fps = None;
        self.fps = want.and_then(|pid| fps::Reader::start(pid).ok());
        if self.fps.is_some() {
            self.after(Timer::Fps, 1000);
        } else {
            self.cancel(Timer::Fps);
        }
    }

    /// Without a reading there is no counter. That also keeps it off fullscreen videos,
    /// which another part of the browser draws.
    fn show_counter(&mut self) {
        let had = self.counter.is_some();
        let on = self.model.game && self.model.settings.fps;
        match self.model.fps.filter(|_| on) {
            Some(fps) => {
                let inside = self.game_pid.is_some_and(counter::fits_inside);
                if self.counter.as_ref().is_none_or(|c| c.is_inside() != inside) {
                    self.counter = None;
                    self.counter = Counter::new(self.game_pid).ok();
                }
                let s = &self.model.settings;
                let (corner, theme, by) = (s.corner, s.theme, SHIFTS[self.shift]);
                if let Some(c) = &mut self.counter {
                    let _ = c.show(fps, monitor(), corner, theme, by, &self.fonts);
                }
            }
            None => self.counter = None,
        }
        if had != self.counter.is_some() && !self.shown {
            if self.counter.is_some() && self.model.settings.shift {
                self.after(Timer::Shift, SHIFT_MS);
            } else {
                self.cancel(Timer::Shift);
            }
        }
    }

    fn draw(&mut self, tick: bool) -> Result<()> {
        let Some(render) = &mut self.render else { return Ok(()) };
        let plan = self.model.plan();
        let scene = Scene {
            rects: plan.shapes(),
            contents: plan.contents(),
            model: &self.model,
            pointer: Pointer { over: self.over, down: self.press.is_some() },
            tick,
        };
        render.show(&scene, &self.fonts, self.born.elapsed().as_secs_f64())
    }

    /// Bring everything on screen in line with the model.
    fn refresh(&mut self) {
        self.update(false);
    }

    fn update(&mut self, tick: bool) {
        let view = self.model.view();
        let visible = view != View::Hide;
        self.set_region(view);
        if visible && !self.shown {
            self.shown = true;
            for hwnd in [self.host, self.input] {
                unsafe {
                    // Go back on top of anything else that is also topmost.
                    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
                    let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
                }
            }
            if self.model.settings.shift {
                self.after(Timer::Shift, SHIFT_MS);
            }
        }
        self.follow();
        self.follow_fps();
        self.show_counter();
        // The graphics device can disappear, for example after a driver update.
        if self.draw(tick).is_err() {
            let _ = self.rebuild();
        }
        if !tick {
            self.after(Timer::Settle, SETTLE_MS);
        }

        let ticks = self.model.ticks();
        if ticks != self.ticking {
            self.ticking = ticks;
            if ticks { self.after(Timer::Tick, 1000) } else { self.cancel(Timer::Tick) }
        }
        self.set_esc(self.model.open && !self.recording);
    }

    /// Read the clock and PC load, but only while they are on screen.
    fn follow(&mut self) {
        if !self.model.shows_load() {
            self.load = None;
        } else if self.load.is_none() {
            self.load = Some(Reader::start(post(self.host, WM_LOAD)));
        }
        if self.model.shows_time() {
            let (time, date, left) = local_time();
            self.model.time = time;
            self.model.date = date;
            self.after(Timer::Clock, left);
        } else {
            self.cancel(Timer::Clock);
        }
    }

    /// Something happened: undim, and dim again if nothing else does.
    fn touch(&mut self) {
        self.model.quiet = false;
        self.after(Timer::Quiet, QUIET_MS);
        self.refresh();
    }

    /// Esc belongs to other apps, so only borrow it while the notch is open.
    fn set_esc(&mut self, on: bool) {
        if on != self.esc {
            self.esc = on;
            unsafe {
                let _ = if on {
                    RegisterHotKey(Some(self.host), HOTKEY_ESC, MOD_NOREPEAT, VK_ESCAPE.0 as u32)
                } else {
                    UnregisterHotKey(Some(self.host), HOTKEY_ESC)
                };
            }
        }
    }

    /// Cut the input window to the shapes, so clicks anywhere else pass through.
    fn set_region(&self, view: View) {
        let k = self.scale;
        let px = |v: f64| (v * k).round() as i32;
        unsafe {
            let all = CreateRectRgn(0, 0, 0, 0);
            let whole = |r: Rect| {
                let _ = SetRectRgn(all, px(r.l), px(r.t), px(r.l + r.w), px(r.t + r.h));
            };
            if self.model.incoming.is_some() {
                whole(CATCH);
            } else if view == View::Hide {
                if !self.model.game {
                    whole(EDGE);
                }
            } else {
                let plan = self.model.plan();
                for (r, c) in plan.shapes().iter().zip(plan.contents()) {
                    if c.is_none() {
                        continue;
                    }
                    // GDI leaves out the last row and column of a rounded region.
                    let one = CreateRoundRectRgn(
                        px(r.l),
                        px(r.t),
                        px(r.l + r.w) + 1,
                        px(r.t + r.h) + 1,
                        px(r.r * 2.0),
                        px(r.r * 2.0),
                    );
                    CombineRgn(Some(all), Some(all), Some(one), RGN_OR);
                    let _ = DeleteObject(one.into());
                }
            }
            // Windows owns the region from here.
            SetWindowRgn(self.input, Some(all), false);
            let _ = ShowWindow(
                self.input,
                if view == View::Hide && self.model.game { SW_HIDE } else { SW_SHOWNOACTIVATE },
            );
        }
    }

    fn settle(&mut self) {
        self.cancel(Timer::Settle);
        if let Some(r) = &mut self.render {
            let _ = r.settle();
        }
        if self.model.view() == View::Hide {
            // Off the screen by now. Hiding the window lets games skip the compositor.
            self.shown = false;
            if self.counter.is_none() {
                self.cancel(Timer::Shift);
            }
            self.cancel(Timer::Quiet);
            let _ = unsafe { ShowWindow(self.host, SW_HIDE) };
        }
    }

    fn flash(&mut self, event: Event, ms: u32) {
        if !self.model.may_flash() {
            return;
        }
        self.model.event = Some(event);
        if self.inside {
            self.cancel(Timer::Event)
        } else {
            self.after(Timer::Event, ms)
        }
        self.touch();
    }

    fn set_open(&mut self, open: bool) {
        self.cancel(Timer::Hover);
        self.cancel(Timer::Peek);
        self.model.open = open;
        self.over = None;
        self.touch();
    }

    /// Open for a moment to show what a setting changed.
    fn peek(&mut self) {
        self.model.event = None;
        self.set_open(true);
        self.after(Timer::Peek, PEEK_MS);
    }

    fn apply(&mut self, new: Settings, show: bool) {
        let old = std::mem::replace(&mut self.model.settings, new);
        let new = &self.model.settings;
        // Without a place to save, the choice still holds until Float quits.
        let _ = new.save();
        let (shortcut, size) = (new.shortcut != old.shortcut, new.size != old.size);
        if new.shift != old.shift {
            if new.shift && (self.shown || self.counter.is_some()) {
                self.after(Timer::Shift, SHIFT_MS);
            } else {
                self.cancel(Timer::Shift);
                self.shift = 0;
                self.place();
            }
        }
        if shortcut {
            self.use_shortcut();
            self.show_tray(NIM_MODIFY);
        }
        if size {
            let _ = self.rebuild();
        }
        if show {
            self.peek()
        } else {
            self.touch()
        }
        prefs::refresh();
    }

    fn use_shortcut(&mut self) {
        self.hotkey_ok = register(self.host, HOTKEY_TOGGLE, &self.model.settings.shortcut);
    }

    fn may_hover(&self) -> bool {
        self.model.settings.open_on == OpenOn::Hover
            && !self.model.game
            && !self.model.open
            && self.model.event.is_none()
    }

    fn enter(&mut self) {
        self.inside = true;
        self.on_file = false;
        if self.model.game {
            return;
        }
        self.cancel(Timer::Leave);
        self.cancel(Timer::Event);
        if self.may_hover() {
            self.after(Timer::Hover, HOVER_MS);
        }
    }

    fn leave(&mut self) {
        self.inside = false;
        if self.over.take().is_some() {
            self.refresh();
        }
        if self.model.game {
            return;
        }
        self.cancel(Timer::Hover);
        if self.model.event.is_some() {
            self.after(Timer::Event, EVENT_MS);
        }
        self.after(Timer::Leave, LEAVE_MS);
    }

    fn spot(&self, at: LPARAM) -> (f64, f64) {
        let part = |shift: u32| (at.0 >> shift & 0xffff) as u16 as i16 as f64 / self.scale;
        (part(0), part(16))
    }

    fn hit(&self, at: LPARAM) -> Option<Hit> {
        let (x, y) = self.spot(at);
        self.model.plan().hit(x, y)
    }

    fn mouse_move(&mut self, at: LPARAM) {
        if !self.inside {
            let mut t = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.input,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut t) };
            self.enter();
        }
        let (hit, (x, y)) = (self.hit(at), self.spot(at));
        let main = self.model.plan().shapes()[0].l;
        match self.press {
            Some(Hit::Seek(_)) => {
                let bar = layout::seek_bar(self.model.length());
                return self.slide(Hit::Seek(layout::along(bar, x - main)));
            }
            Some(Hit::Volume(_)) => {
                return self.act(Hit::Volume(layout::along(layout::VOLUME, x - main)));
            }
            Some(Hit::File) if !self.model.held.is_empty() => {
                if (x - self.press_at.0).hypot(y - self.press_at.1) > PULL {
                    self.press = None;
                    // Dragging runs its own message loop, so start it from outside.
                    post(self.host, WM_DRAG_OUT)();
                }
                return;
            }
            _ => {}
        }
        let on_file = hit == Some(Hit::File);
        if on_file != self.on_file {
            self.on_file = on_file;
            if on_file {
                self.cancel(Timer::Hover);
            } else if self.may_hover() {
                self.after(Timer::Hover, HOVER_MS);
            }
        }
        let over = match hit {
            Some(Hit::Button(b)) => Some(b),
            _ => None,
        };
        if over != self.over {
            self.over = over;
            self.refresh();
        }
    }

    fn mouse_down(&mut self, at: LPARAM) {
        self.press = self.hit(at);
        self.press_at = self.spot(at);
        unsafe { SetCapture(self.input) };
        match self.press {
            Some(h @ Hit::Seek(_)) => self.slide(h),
            Some(h @ Hit::Volume(_)) => self.act(h),
            Some(_) => self.refresh(),
            None => {}
        }
    }

    fn mouse_up(&mut self, at: LPARAM) {
        let Some(pressed) = self.press.take() else { return };
        if let Hit::Seek(_) = pressed {
            // Only ask once, on letting go. Some music apps stutter otherwise.
            self.media.ask(Ask::Seek(self.model.song.as_ref().map_or(0.0, |s| s.at.0)));
            self.refresh();
        } else if !matches!(pressed, Hit::Volume(_)) && self.hit(at) == Some(pressed) {
            self.act(pressed);
        } else {
            self.refresh();
        }
    }

    /// Follow the pointer along the seek bar.
    fn slide(&mut self, h: Hit) {
        let now = self.now();
        if let (Hit::Seek(to), Some(s)) = (h, &mut self.model.song) {
            s.at = (to * s.length, now);
            self.touch();
        }
    }

    fn act(&mut self, h: Hit) {
        match h {
            Hit::Open => self.set_open(true),
            Hit::Seek(_) => self.slide(h),
            Hit::Button(b) => {
                self.media.ask(match b {
                    Button::Toggle => Ask::Toggle,
                    Button::Next => Ask::Next,
                    Button::Prev => Ask::Previous,
                });
                self.touch();
            }
            Hit::Volume(to) => self.set_volume((to * 100.0).round() as i32),
            Hit::Bubble(Bubble::Timer) => {
                let now = self.now();
                self.model.tap_timer(now);
                self.timer_changed();
            }
            Hit::Bubble(Bubble::Mic) => {
                self.toggle_mic();
                self.touch();
            }
            Hit::Bubble(_) => {}
            // Shows which file it is.
            Hit::File => self.flash(Event::File, EVENT_MS),
            Hit::Done => {
                self.model.event = None;
                self.touch();
            }
            Hit::Mic => {
                self.toggle_mic();
                self.flash(Event::Mic, EVENT_MS);
            }
            Hit::Output => {
                // Windows reports the new device back, which updates the picture.
                if self.model.levels.can_switch
                    && let Some(a) = &self.audio
                    && a.switch_output().is_err()
                {
                    self.model.levels.can_switch = false;
                }
                self.flash(Event::Volume, EVENT_MS);
            }
        }
    }

    fn toggle_mic(&mut self) {
        if let Some(a) = &self.audio {
            a.toggle_mic();
        }
        self.read_audio();
    }

    /// Ask Windows for one wake-up when the timer ends, however long that is.
    fn timer_changed(&mut self) {
        match self.model.timer {
            Some(t) if t.running() => {
                self.after(Timer::End, (t.left(self.now()) * 1000.0) as u32 + 20)
            }
            _ => self.cancel(Timer::End),
        }
        self.touch();
    }

    fn start_timer(&mut self, minutes: u32) {
        if minutes != self.model.settings.minutes {
            self.model.settings.minutes = minutes;
            let _ = self.model.settings.save();
        }
        let now = self.now();
        self.model.start_timer(now);
        self.timer_changed();
    }

    fn scroll(&mut self, up: bool, at: LPARAM) {
        let mut p = POINT { x: at.0 as i16 as i32, y: (at.0 >> 16) as i16 as i32 };
        let _ = unsafe { ScreenToClient(self.input, &mut p) };
        let (x, y) = (p.x as f64 / self.scale, p.y as f64 / self.scale);
        if self.model.plan().hit(x, y) == Some(Hit::Bubble(Bubble::Timer)) {
            let now = self.now();
            self.model.nudge_timer(up, now);
            let _ = self.model.settings.save();
            self.timer_changed();
        } else {
            let to = self.model.levels.volume.unwrap_or(0) + if up { 2 } else { -2 };
            self.set_volume(to);
        }
    }

    fn set_volume(&mut self, to: i32) {
        if let Some(a) = &self.audio {
            a.set_volume(to.clamp(0, 100));
        }
        self.read_audio();
        self.flash(Event::Volume, EVENT_MS);
    }

    fn read_audio(&mut self) {
        self.model.levels = self.audio.as_ref().map(Audio::levels).unwrap_or_default();
    }

    /// Something outside Float changed a level or a device.
    fn audio_changed(&mut self, what: usize) {
        if what == Change::Devices as usize
            && let Some(a) = &mut self.audio
        {
            a.reopen();
        }
        let before = self.model.levels;
        self.read_audio();
        let now = self.model.levels;
        if what == Change::Output as usize && now.volume != before.volume {
            self.flash(Event::Volume, EVENT_MS);
        } else if what == Change::Mic as usize && now.mic_muted != before.mic_muted {
            self.flash(Event::Mic, EVENT_MS);
        } else if now != before {
            self.refresh();
        }
    }

    fn media_changed(&mut self) {
        let still = self.media.latest().is_some_and(|p| p.playing);
        if self.model.playing() && !still && !self.model.open {
            self.after(Timer::Rest, REST_MS);
        } else {
            self.cancel(Timer::Rest);
            self.take_song();
        }
    }

    fn take_song(&mut self) {
        // Don't move the bar away from someone who is dragging it.
        if matches!(self.press, Some(Hit::Seek(_))) {
            return;
        }
        let now = self.now();
        let new = self.media.latest().map(|p| Song {
            at: (p.at, now - p.taken.elapsed().as_secs_f64()),
            title: p.title,
            artist: p.artist,
            playing: p.playing,
            length: p.length,
            art: p.art,
        });
        let key = |s: &Option<Song>| s.as_ref().map(|s| (s.title.clone(), s.playing));
        let changed = key(&new) != key(&self.model.song);
        self.model.song = new;
        // Apps report their position often. That alone shouldn't wake a dimmed notch.
        if changed {
            self.touch();
            prefs::refresh();
        } else {
            self.refresh()
        }
    }

    fn command(&mut self, id: usize) {
        match id {
            CMD_MUSIC => self.act(Hit::Button(Button::Toggle)),
            CMD_TIMER => {
                if self.model.timer.take().is_some() {
                    self.timer_changed();
                } else {
                    self.start_timer(self.model.settings.minutes);
                }
            }
            CMD_PAUSE => self.act(Hit::Bubble(Bubble::Timer)),
            CMD_MIC => self.act(Hit::Mic),
            CMD_LET_GO => {
                self.model.held.clear();
                self.touch();
            }
            m if m > CMD_MINUTES => self.start_timer((m - CMD_MINUTES) as u32),
            CMD_QUIT => unsafe { PostQuitMessage(0) },
            _ => {}
        }
    }

    fn timer(&mut self, id: usize) {
        // Everything except the ticks and the OLED shift runs once.
        let is = |t: Timer| id == t as usize;
        if !is(Timer::Tick) && !is(Timer::Shift) && !is(Timer::Fps) {
            let _ = unsafe { KillTimer(Some(self.host), id) };
        }
        if is(Timer::Hover) {
            self.set_open(true);
        } else if is(Timer::Leave) {
            if self.model.open {
                self.set_open(false);
            }
        } else if is(Timer::Event) {
            self.model.event = None;
            self.touch();
        } else if is(Timer::End) {
            let now = self.now();
            if self.model.timer.is_some_and(|t| t.left(now) <= 0.0) {
                self.model.timer = None;
                // The sound also plays in a game, where nothing may show.
                let _ = unsafe { MessageBeep(MB_ICONASTERISK) };
                self.touch();
                self.flash(Event::Done, DONE_MS);
            } else {
                self.timer_changed();
            }
        } else if is(Timer::Peek) {
            if !self.inside {
                self.set_open(false);
            }
        } else if is(Timer::Quiet) {
            if self.model.settings.dim
                && !self.model.open
                && self.model.event.is_none()
                && self.model.view() != View::Hide
            {
                self.model.quiet = true;
                self.refresh();
            }
        } else if is(Timer::Shift) {
            self.shift = (self.shift + 1) % SHIFTS.len();
            self.place();
            self.show_counter();
        } else if is(Timer::Fps) {
            if let Some(c) = &self.counter {
                c.beat();
            }
            let new = self.fps.as_ref().and_then(fps::Reader::latest);
            if new != self.model.fps {
                self.model.fps = new;
                self.show_counter();
                if self.model.view() == View::Full {
                    self.refresh();
                }
            }
        } else if is(Timer::Tick) {
            self.update(true);
        } else if is(Timer::Rest) {
            self.take_song();
        } else if is(Timer::Clock) {
            self.refresh();
        } else if is(Timer::Settle) {
            self.settle();
        } else if is(Timer::Game) {
            self.check_game();
        }
    }

    fn check_game(&mut self) {
        let pid = game_in_front();
        let (game, other) = (pid.is_some(), pid != self.game_pid);
        self.game_pid = pid;
        if game == self.model.game {
            if other {
                // Straight from one game to another.
                self.refresh();
            }
        } else {
            self.model.game = game;
            self.model.event = None;
            for t in [Timer::Hover, Timer::Leave, Timer::Event] {
                self.cancel(t);
            }
            self.set_open(false);
        }
    }

    fn show_tray(&self, how: NOTIFY_ICON_MESSAGE) {
        let mut t = tray(self.host);
        t.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        t.uCallbackMessage = WM_TRAY;
        t.hIcon = pill_icon().unwrap_or_default();
        let tip = if self.hotkey_ok {
            "Float".into()
        } else {
            let keys = self.model.settings.shortcut.name();
            format!("Float: another app is using the {keys} shortcut")
        };
        for (to, from) in t.szTip.iter_mut().zip(tip.encode_utf16()) {
            *to = from;
        }
        unsafe {
            let _ = Shell_NotifyIconW(how, &t);
            let _ = DestroyIcon(t.hIcon);
        }
    }
}

/// What the settings window needs to draw itself.
pub(crate) struct Preview {
    pub fonts: Rc<Fonts>,
    pub settings: Settings,
    pub art: Option<Arc<Art>>,
    pub accent: u32,
}

pub(crate) fn preview() -> Option<Preview> {
    with(|a| Preview {
        fonts: a.fonts.clone(),
        settings: a.model.settings.clone(),
        art: a.model.song.as_ref().and_then(|s| s.art.clone()),
        accent: a.model.accent(),
    })
}

/// Change settings, use them at once and save them. `show` opens the notch briefly.
pub(crate) fn change(show: bool, f: impl FnOnce(&mut Settings)) {
    with(|a| {
        let mut new = a.model.settings.clone();
        f(&mut new);
        a.apply(new, show);
    });
}

/// Give up the shortcut for a while, so its keys reach the settings window.
pub(crate) fn pause_shortcut(on: bool) {
    with(|a| {
        a.recording = on;
        a.set_esc(a.model.open && !on);
        if on {
            let _ = unsafe { UnregisterHotKey(Some(a.host), HOTKEY_TOGGLE) };
        } else {
            a.use_shortcut();
        }
    });
}

/// False when another app has already claimed these keys.
pub(crate) fn shortcut_is_free(s: &Shortcut) -> bool {
    with(|a| {
        let free = register(a.host, HOTKEY_TRY, s);
        let _ = unsafe { UnregisterHotKey(Some(a.host), HOTKEY_TRY) };
        free
    })
    .unwrap_or(false)
}

fn register(host: HWND, id: i32, s: &Shortcut) -> bool {
    let mut mods = MOD_NOREPEAT;
    for (on, m) in [(s.ctrl, MOD_CONTROL), (s.alt, MOD_ALT), (s.shift, MOD_SHIFT)] {
        if on {
            mods |= m;
        }
    }
    let key = match s.key {
        Key::Backquote => unsafe { MapVirtualKeyW(BACKQUOTE, MAPVK_VSC_TO_VK) },
        Key::Char(c) => c as u32,
        Key::F(n) => VK_F1.0 as u32 + n as u32 - 1,
        Key::Insert => VK_INSERT.0 as u32,
        Key::Home => VK_HOME.0 as u32,
        Key::End => VK_END.0 as u32,
        Key::PageUp => VK_PRIOR.0 as u32,
        Key::PageDown => VK_NEXT.0 as u32,
    };
    unsafe {
        let _ = UnregisterHotKey(Some(host), id);
        RegisterHotKey(Some(host), id, mods, key).is_ok()
    }
}

/// Which of the keys a shortcut may use this is.
pub(crate) fn key_of(vk: VIRTUAL_KEY, scan: u32) -> Option<Key> {
    Some(match vk {
        _ if scan == BACKQUOTE => Key::Backquote,
        VIRTUAL_KEY(c @ (0x30..=0x39 | 0x41..=0x5a)) => Key::Char(c as u8),
        VIRTUAL_KEY(f @ 0x70..=0x87) => Key::F((f - 0x6f) as u8),
        VK_INSERT => Key::Insert,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        _ => return None,
    })
}

/// Files are being dragged over the notch. Returns whether it wants them.
pub(crate) fn drag_enter(files: &[PathBuf]) -> bool {
    with(|a| {
        if a.dragging || a.model.game {
            return false;
        }
        for t in [Timer::Hover, Timer::Leave, Timer::Event, Timer::Peek] {
            a.cancel(t);
        }
        a.model.incoming = Some(name_of(files));
        a.model.event = Some(Event::File);
        a.touch();
        true
    })
    .unwrap_or(false)
}

pub(crate) fn drag_leave() {
    with(|a| {
        a.model.incoming = None;
        a.model.event = None;
        a.set_open(false);
    });
}

pub(crate) fn drag_drop(files: Vec<PathBuf>) {
    with(|a| {
        a.model.incoming = None;
        a.model.open = false;
        a.model.hold(files);
        // Something else, such as a volume change, may have shown meanwhile.
        a.model.event = Some(Event::File);
        a.after(Timer::Event, EVENT_MS);
        a.touch();
    });
}

/// Hand the held files to whatever they are dropped on, and let go of them.
fn drag_out(input: HWND) {
    let files = with(|a| {
        // Moved or deleted since.
        a.model.held.retain(|f| f.exists());
        a.dragging = !a.model.held.is_empty();
        a.model.held.clone()
    });
    let Some(files) = files else { return };
    let _ = unsafe { ReleaseCapture() };
    let taken = !files.is_empty() && drop::drag_out(input, &files).unwrap_or(false);
    with(|a| {
        a.dragging = false;
        if taken {
            a.model.held.clear();
        }
        if a.model.held.is_empty() && a.model.event == Some(Event::File) {
            a.model.event = None;
        }
        // Windows doesn't say where the pointer went during a drag.
        a.leave();
        a.touch();
    });
}

/// A white pill on a clear background.
fn pill_icon() -> Result<HICON> {
    const N: usize = 32;
    let mut px = [0u8; N * N * 4];
    for (i, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i % N) as f32 + 0.5, (i / N) as f32 + 0.5);
        let from_line = (x - x.clamp(9.0, 23.0)).hypot(y - 16.0);
        p.copy_from_slice(&[255, 255, 255, ((7.5 - from_line).clamp(0.0, 1.0) * 255.0) as u8]);
    }
    let mask = [0u8; N * N / 8];
    unsafe { CreateIcon(None, N as i32, N as i32, 1, 32, mask.as_ptr(), px.as_ptr()) }
}

fn command(id: usize) {
    if id == CMD_SETTINGS {
        // Making a window calls back into the app, so don't hold it.
        let _ = prefs::open();
    } else {
        with(|a| a.command(id));
    }
}

/// Runs its own message loop, so it must not hold the app while open.
fn tray_menu(host: HWND) -> Result<usize> {
    let Some((song, playing, muted, timer, minutes, held)) = with(|a| {
        let m = &a.model;
        let held = (!m.held.is_empty()).then(|| name_of(&m.held));
        let (muted, timer) = (m.levels.mic_muted, m.timer.map(|t| t.running()));
        (m.song.is_some(), m.playing(), muted, timer, m.settings.minutes, held)
    }) else {
        return Ok(0);
    };
    unsafe {
        let menu = CreatePopupMenu()?;
        let usable = |on| if on { MF_STRING } else { MF_GRAYED };
        AppendMenuW(menu, MF_STRING, CMD_SETTINGS, w!("Open Float"))?;
        SetMenuDefaultItem(menu, CMD_SETTINGS as u32, 0)?;
        AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
        let play = if playing { w!("Pause music") } else { w!("Play music") };
        AppendMenuW(menu, usable(song), CMD_MUSIC, play)?;
        let mic = if muted == Some(true) { w!("Unmute mic") } else { w!("Mute mic") };
        AppendMenuW(menu, usable(muted.is_some()), CMD_MIC, mic)?;
        if let Some(running) = timer {
            let pause = if running { w!("Pause timer") } else { w!("Resume timer") };
            AppendMenuW(menu, MF_STRING, CMD_PAUSE, pause)?;
            AppendMenuW(menu, MF_STRING, CMD_TIMER, w!("Stop timer"))?;
        } else {
            let lengths = CreatePopupMenu()?;
            let mut all = vec![1, 3, 5, 10, 15, 25, 45, 60, minutes];
            all.sort();
            all.dedup();
            for m in all {
                let name = HSTRING::from(format!("{m} min"));
                let mark = if m == minutes { MF_CHECKED } else { MF_STRING };
                AppendMenuW(lengths, mark, CMD_MINUTES + m as usize, &name)?;
            }
            // The menu it hangs from destroys it.
            AppendMenuW(menu, MF_POPUP, lengths.0 as usize, w!("Start timer"))?;
        }
        if let Some(name) = held {
            // A single & would underline the next letter.
            let name = HSTRING::from(format!("Let go of {}", name.replace('&', "&&")));
            AppendMenuW(menu, MF_STRING, CMD_LET_GO, &name)?;
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
        AppendMenuW(menu, MF_STRING, CMD_QUIT, w!("Quit Float"))?;
        let mut at = POINT::default();
        GetCursorPos(&mut at)?;
        // Without this the menu stays open when the user clicks elsewhere.
        let _ = SetForegroundWindow(host);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let id = TrackPopupMenu(menu, flags, at.x, at.y, None, host, None);
        DestroyMenu(menu)?;
        Ok(id.0 as usize)
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let handled = match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => with(|a| a.mouse_move(lp)),
        WM_MOUSELEAVE => with(|a| a.leave()),
        WM_LBUTTONDOWN => with(|a| a.mouse_down(lp)),
        WM_LBUTTONUP => {
            with(|a| a.mouse_up(lp));
            let _ = unsafe { ReleaseCapture() };
            Some(())
        }
        WM_CAPTURECHANGED => with(|a| a.press = None),
        WM_MOUSEWHEEL => with(|a| a.scroll((wp.0 >> 16) as u16 as i16 > 0, lp)),
        WM_TIMER => with(|a| a.timer(wp.0)),
        WM_HOTKEY => with(|a| match wp.0 as i32 {
            HOTKEY_TOGGLE if a.model.game && !a.model.settings.games => {}
            HOTKEY_TOGGLE => {
                a.model.event = None;
                a.set_open(!a.model.open);
            }
            _ => {
                a.model.event = None;
                a.set_open(false);
            }
        }),
        WM_COMMAND => {
            command(wp.0 & 0xffff);
            Some(())
        }
        WM_DRAG_OUT => {
            if let Some(input) = with(|a| a.input) {
                drag_out(input);
            }
            Some(())
        }
        WM_TRAY => {
            match lp.0 as u32 {
                WM_LBUTTONUP => command(CMD_SETTINGS),
                WM_RBUTTONUP => command(tray_menu(hwnd).unwrap_or(0)),
                _ => {}
            }
            Some(())
        }
        WM_MEDIA => with(|a| a.media_changed()),
        WM_AUDIO => with(|a| a.audio_changed(wp.0)),
        WM_LOAD => with(|a| {
            if let Some(l) = &a.load {
                a.model.load = l.latest();
                a.refresh();
            }
        }),
        WM_CHECK_GAME => with(|a| a.check_game()),
        WM_APPBAR => {
            if wp.0 as u32 == ABN_FULLSCREENAPP {
                with(|a| a.after(Timer::Game, 100));
            }
            Some(())
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE if hwnd_is_host(hwnd) => with(|a| {
            let _ = a.rebuild();
            a.refresh();
        }),
        _ => {
            let restarted = with(|a| {
                let yes = msg == a.taskbar_created;
                if yes {
                    a.show_tray(NIM_ADD);
                }
                yes
            });
            restarted.filter(|r| *r).map(|_| ())
        }
    };
    match handled {
        Some(()) => LRESULT(0),
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// The time, the date, and how many ms are left of this minute.
fn local_time() -> (String, String, u32) {
    unsafe {
        let t = GetLocalTime();
        let mut half = 0u32;
        let buffer = std::slice::from_raw_parts_mut((&raw mut half).cast::<u16>(), 2);
        // The person's own 12 or 24 hour setting. There is no room for AM and PM.
        GetLocaleInfoEx(None, LOCALE_ITIME | LOCALE_RETURN_NUMBER, Some(buffer));
        let hour = if half == 1 { t.wHour } else { (t.wHour + 11) % 12 + 1 };
        let mut day = [0u16; 32];
        let n =
            GetDateFormatEx(None, Default::default(), Some(&t), w!("ddd d"), Some(&mut day), None);
        let day = String::from_utf16_lossy(&day[..(n.max(1) - 1) as usize]);
        let left = 60_000 - (t.wSecond as u32 * 1000 + t.wMilliseconds as u32).min(59_000);
        (format!("{hour}:{:02}", t.wMinute), day, left + 20)
    }
}

fn hwnd_is_host(hwnd: HWND) -> bool {
    with(|a| a.host == hwnd).unwrap_or(false)
}
