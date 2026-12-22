//! Windows, input, timers and the tray icon.
//!
//! Two windows sit on top of each other. `host` shows the notch and ignores the
//! mouse completely. `input` is invisible and its region is cut to exactly the
//! shapes on screen, so Windows itself sends every other click to the app behind.

use std::cell::RefCell;
use std::time::Instant;

use windows::Win32::Foundation::*;
use windows::Win32::Globalization::*;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

use crate::audio::{Audio, Change};
use crate::draw::{Fonts, Pointer};
use crate::layout::{self, Button, EDGE, Hit, View, WIN_H, WIN_W, contents, shapes};
use crate::load::Reader;
use crate::media::{Ask, Media};
use crate::model::{Event, Model, Song};
use crate::render::{Renderer, Scene};

pub const HOST_CLASS: PCWSTR = w!("FloatHost");
pub const INPUT_CLASS: PCWSTR = w!("FloatInput");

const WM_TRAY: u32 = WM_APP + 1;
const WM_CHECK_GAME: u32 = WM_APP + 2;
const WM_APPBAR: u32 = WM_APP + 3;
const WM_MEDIA: u32 = WM_APP + 4;
const WM_AUDIO: u32 = WM_APP + 5;
const WM_LOAD: u32 = WM_APP + 6;

const HOTKEY_TOGGLE: i32 = 1;
const HOTKEY_ESC: i32 = 2;

/// Tray menu commands. Also what the probe sends to put Float in a known state.
pub const CMD_MUSIC: usize = 101;
pub const CMD_TIMER: usize = 102;
pub const CMD_MIC: usize = 104;
pub const CMD_FILE: usize = 105;
pub const CMD_QUIT: usize = 199;

#[derive(Clone, Copy)]
#[repr(usize)]
enum Timer {
    Hover = 1,
    Leave,
    Event,
    Drop,
    Quiet,
    Shift,
    Tick,
    Settle,
    Game,
    Rest,
    Clock,
}

const HOVER_MS: u32 = 140;
const LEAVE_MS: u32 = 260;
const EVENT_MS: u32 = 1600;
const FILE_MS: u32 = 3200;
const DROP_MS: u32 = 1500;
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
    fonts: Fonts,
    render: Option<Renderer>,
    model: Model,
    media: Media,
    audio: Option<Audio>,
    /// Exists only while PC load is on screen.
    load: Option<Reader>,
    born: Instant,
    scale: f64,
    animate: bool,
    /// Pointer is over the notch.
    inside: bool,
    over: Option<layout::Button>,
    press: Option<Hit>,
    shown: bool,
    esc: bool,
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

pub fn run() -> Result<()> {
    unsafe {
        let _one = CreateMutexW(None, false, w!("Local\\Float.SingleInstance"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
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

        // The key left of 1, whatever the keyboard layout calls it.
        let key = MapVirtualKeyW(0x29, MAPVK_VSC_TO_VK);
        let hotkey_ok =
            RegisterHotKey(Some(host), HOTKEY_TOGGLE, MOD_ALT | MOD_NOREPEAT, key).is_ok();

        let app = App {
            host,
            input,
            fonts: Fonts::new()?,
            render: None,
            model: Model::default(),
            media: Media::start(post(host, WM_MEDIA)),
            audio: Audio::new(host.0 as isize, audio_changed).ok(),
            load: None,
            born: Instant::now(),
            scale: 1.0,
            animate: true,
            inside: false,
            over: None,
            press: None,
            shown: false,
            esc: false,
            ticking: false,
            shift: 0,
            hotkey_ok,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        };
        APP.with(|a| *a.borrow_mut() = Some(app));
        with(|a| {
            a.add_tray();
            a.read_audio();
            a.rebuild()?;
            a.touch();
            Ok::<_, windows::core::Error>(())
        })
        .expect("app was just stored")?;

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

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }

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

/// True when the window in front covers the whole main monitor, as games do.
fn fullscreen_in_front() -> bool {
    unsafe {
        let front = GetForegroundWindow();
        if front.is_invalid() {
            return false;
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
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(front, &mut r).is_err() {
            return false;
        }
        let m = monitor().0;
        // Ordinary windows can be as big as the screen too, or a little bigger. They have
        // a title bar, which games leave out, so only an exact fit counts for those.
        let style = GetWindowLongW(front, GWL_STYLE) as u32;
        if style & WS_CAPTION.0 == WS_CAPTION.0 {
            return r == m && !IsZoomed(front).as_bool();
        }
        r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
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
        self.scale = monitor().1;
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
        self.render = Some(Renderer::new(self.host, self.scale, self.animate, first)?);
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

    fn draw(&mut self, tick: bool) -> Result<()> {
        let Some(render) = &mut self.render else { return Ok(()) };
        let (view, timer) = (self.model.view(), self.model.side_timer());
        let scene = Scene {
            rects: shapes(view, timer),
            contents: contents(view, timer),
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
            self.after(Timer::Shift, SHIFT_MS);
        }
        self.follow(view);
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
        self.set_esc(self.model.open);
    }

    /// Read the clock and PC load, but only while they are on screen.
    fn follow(&mut self, view: View) {
        if !matches!(view, View::Full | View::Clock | View::Load) {
            self.load = None;
            self.cancel(Timer::Clock);
            return;
        }
        if self.load.is_none() {
            self.load = Some(Reader::start(post(self.host, WM_LOAD)));
        }
        let (time, date, left) = local_time();
        self.model.time = time;
        self.model.date = date;
        self.after(Timer::Clock, left);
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
            if view == View::Hide {
                if !self.model.game {
                    let r = EDGE;
                    let _ = SetRectRgn(all, px(r.l), px(r.t), px(r.l + r.w), px(r.t + r.h));
                }
            } else {
                let timer = self.model.side_timer();
                for (r, c) in shapes(view, timer).iter().zip(contents(view, timer)) {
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
            self.cancel(Timer::Shift);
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
        self.model.open = open;
        self.over = None;
        self.touch();
    }

    fn enter(&mut self) {
        self.inside = true;
        if self.model.game {
            return;
        }
        self.cancel(Timer::Leave);
        self.cancel(Timer::Event);
        if self.model.event.is_none() && !self.model.open {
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

    fn hit(&self, at: LPARAM) -> (Option<Hit>, f64) {
        let x = (at.0 & 0xffff) as u16 as i16 as f64 / self.scale;
        let y = ((at.0 >> 16) & 0xffff) as u16 as i16 as f64 / self.scale;
        (layout::hit(self.model.view(), self.model.side_timer(), self.model.length(), x, y), x)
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
        let (hit, x) = self.hit(at);
        let main = shapes(self.model.view(), self.model.side_timer())[0].l;
        match self.press {
            Some(Hit::Seek(_)) => {
                let bar = layout::seek_bar(self.model.length());
                return self.slide(Hit::Seek(layout::along(bar, x - main)));
            }
            Some(Hit::Volume(_)) => {
                return self.act(Hit::Volume(layout::along(layout::VOLUME, x - main)));
            }
            _ => {}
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
        self.press = self.hit(at).0;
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
        } else if !matches!(pressed, Hit::Volume(_)) && self.hit(at).0 == Some(pressed) {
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
            Hit::Mic => {
                if let Some(a) = &self.audio {
                    a.toggle_mic();
                }
                self.read_audio();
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
        if changed { self.touch() } else { self.refresh() }
    }
    fn command(&mut self, id: usize) {
        match id {
            CMD_MUSIC => self.act(Hit::Button(Button::Toggle)),
            CMD_TIMER => {
                let now = self.now();
                self.model.toggle_timer(now);
                self.touch();
            }
            CMD_MIC => self.act(Hit::Mic),
            CMD_FILE => {
                self.model.dropped = false;
                self.after(Timer::Drop, DROP_MS);
                self.flash(Event::File, FILE_MS);
            }
            CMD_QUIT => unsafe { PostQuitMessage(0) },
            _ => {}
        }
    }

    fn timer(&mut self, id: usize) {
        // Everything except the clock tick and the OLED shift runs once.
        let is = |t: Timer| id == t as usize;
        if !is(Timer::Tick) && !is(Timer::Shift) {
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
            self.model.dropped = false;
            self.touch();
        } else if is(Timer::Drop) {
            if self.model.event == Some(Event::File) {
                self.model.dropped = true;
                self.refresh();
            }
        } else if is(Timer::Quiet) {
            if !self.model.open && self.model.event.is_none() && self.model.view() != View::Hide {
                self.model.quiet = true;
                self.refresh();
            }
        } else if is(Timer::Shift) {
            self.shift = (self.shift + 1) % SHIFTS.len();
            self.place();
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
        let game = fullscreen_in_front();
        if game != self.model.game {
            self.model.game = game;
            self.model.event = None;
            for t in [Timer::Hover, Timer::Leave, Timer::Event] {
                self.cancel(t);
            }
            self.set_open(false);
        }
    }

    fn add_tray(&self) {
        let mut t = tray(self.host);
        t.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        t.uCallbackMessage = WM_TRAY;
        t.hIcon = pill_icon().unwrap_or_default();
        let tip = if self.hotkey_ok {
            "Float"
        } else {
            "Float: another app is using the Alt + ` shortcut"
        };
        for (to, from) in t.szTip.iter_mut().zip(tip.encode_utf16()) {
            *to = from;
        }
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &t);
            let _ = DestroyIcon(t.hIcon);
        }
    }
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

/// Runs its own message loop, so it must not hold the app while open.
fn tray_menu(host: HWND) -> Result<usize> {
    let Some((song, playing, timer)) =
        with(|a| (a.model.song.is_some(), a.model.playing(), a.model.side_timer()))
    else {
        return Ok(0);
    };
    unsafe {
        let menu = CreatePopupMenu()?;
        let ticked = |on| if on { MF_CHECKED } else { MF_STRING };
        let play = if playing { w!("Pause") } else { w!("Play") };
        AppendMenuW(menu, if song { MF_STRING } else { MF_GRAYED }, CMD_MUSIC, play)?;
        AppendMenuW(menu, MF_STRING, CMD_MIC, w!("Mute or unmute mic"))?;
        AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
        AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, w!("Placeholders"))?;
        AppendMenuW(menu, ticked(timer), CMD_TIMER, w!("Timer running"))?;
        AppendMenuW(menu, MF_STRING, CMD_FILE, w!("Drag a file in"))?;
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
        WM_MOUSEWHEEL => with(|a| {
            let up = (wp.0 >> 16) as u16 as i16 > 0;
            let to = a.model.levels.volume.unwrap_or(0) + if up { 2 } else { -2 };
            a.set_volume(to);
        }),
        WM_TIMER => with(|a| a.timer(wp.0)),
        WM_HOTKEY => with(|a| match wp.0 as i32 {
            HOTKEY_TOGGLE => {
                a.model.event = None;
                a.set_open(!a.model.open);
            }
            _ => {
                a.model.event = None;
                a.set_open(false);
            }
        }),
        WM_COMMAND => with(|a| a.command(wp.0 & 0xffff)),
        WM_TRAY => {
            if matches!(lp.0 as u32, WM_RBUTTONUP | WM_LBUTTONUP)
                && let Ok(id) = tray_menu(hwnd)
            {
                with(|a| a.command(id));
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
                    a.add_tray();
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
