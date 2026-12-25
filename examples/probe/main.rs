//! Runs the built app on this PC and checks it from the outside.
//!
//!     cargo build --release
//!     cargo run --release --example probe -- check     # motion, clicks, game shortcut, window and tray
//!     cargo run --release --example probe -- live      # music, volume and mic
//!     cargo run --release --example probe -- settings  # the settings window
//!     cargo run --release --example probe -- arrange   # moving pieces around, and hiding, about 20 s
//!     cargo run --release --example probe -- files     # file drop and timer, about 70 s
//!     cargo run --release --example probe -- direct    # how game frames reach the screen, about 40 s
//!     cargo run --release --example probe -- delay     # delay added to a game's frames, about 40 s
//!     cargo run --release --example probe -- monitors  # needs a second monitor, about 20 s
//!     cargo run --release --example probe -- measure   # RAM and CPU, about 70 s
//!     cargo run --release --example probe -- shots DIR # one .bmp per state
//!
//! `check` moves the pointer and shows a fullscreen window for a few seconds.
//! `settings` presses keys and `files` drags with the real pointer.
//!
//! Float runs with its own settings file here, so yours is left alone.

mod dragging;
mod game;
mod music;

use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::thread::sleep;
use std::time::{Duration, Instant};

use float::app::*;
use float::arrange::{Arrange, Do, HEIGHT, ZOOM};
use float::layout::{BENCH_TOP, Plan, Rect, SHAPES, View, WIN_H, WIN_W, seat};
use float::motion::MOVE;
use float::pieces::{Piece, Step, When, grid, placed, resting};
use float::settings::*;
use music::{Music, SONGS};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WindowsProgramming::QueryProcessCycleTime;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, w};

const BACK: u32 = 0x7d898b;
/// Ids Float gives its two shortcuts.
const OPEN_OR_CLOSE: usize = 1;
const CLOSE: usize = 2;
static CLICKS: AtomicU32 = AtomicU32::new(0);

struct Float {
    music: Music,
    child: Child,
    host: HWND,
    input: HWND,
    x: i32,
    y: i32,
    k: f64,
}

fn shapes(view: View) -> [Rect; SHAPES] {
    Plan::new(view).shapes()
}

/// The closed notch while it shows these.
fn resting_with(rest: &[Piece]) -> [Rect; SHAPES] {
    Plan { rest: rest.to_vec(), ..Plan::new(View::Rest) }.shapes()
}

fn settings_file() -> PathBuf {
    std::env::temp_dir().join("float-probe-settings.txt")
}

fn saved() -> Settings {
    Settings::from_text(&std::fs::read_to_string(settings_file()).unwrap_or_default())
}

fn start(args: &[&str]) -> Child {
    let exe = std::env::current_exe().unwrap();
    let exe = exe.parent().unwrap().parent().unwrap().join("float.exe");
    Command::new(exe)
        .args(args)
        .env("FLOAT_SETTINGS", settings_file())
        .spawn()
        .expect("build float.exe first")
}

impl Drop for Float {
    fn drop(&mut self) {
        self.command(CMD_QUIT);
        wait(300);
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Let time pass while this program's own windows stay responsive.
fn wait(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        pump();
        sleep(Duration::from_millis(2));
    }
}

fn pump() {
    let mut m = MSG::default();
    unsafe {
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&m);
        }
    }
}

impl Float {
    fn start() -> Self {
        Self::with(&Settings::default())
    }

    fn with(settings: &Settings) -> Self {
        std::fs::write(settings_file(), settings.to_text()).unwrap();
        Self::again()
    }

    /// Start with the settings the last run left behind.
    fn again() -> Self {
        Self::launch(&[IN_TRAY])
    }

    fn launch(args: &[&str]) -> Self {
        let music = Music::start().expect("stand-in music app");
        wait(500);
        assert!(
            music::is_current(),
            "Something else is playing. Pause it first, so the probe doesn't press its buttons."
        );
        assert!(
            unsafe { FindWindowW(HOST_CLASS, None) }.is_err(),
            "Float is already running. Quit it from the tray first."
        );
        let mut child = start(args);
        for _ in 0..100 {
            wait(50);
            unsafe {
                if let (Ok(host), Ok(input)) =
                    (FindWindowW(HOST_CLASS, None), FindWindowW(INPUT_CLASS, None))
                    && IsWindowVisible(host).as_bool()
                {
                    let mut r = RECT::default();
                    GetWindowRect(host, &mut r).unwrap();
                    let k = (r.right - r.left) as f64 / WIN_W;
                    wait(700);
                    return Self { music, child, host, input, x: r.left, y: r.top, k };
                }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("Float did not show a window");
    }

    fn host_is_there(&self) -> bool {
        unsafe { IsWindow(Some(self.host)) }.as_bool()
    }

    fn command(&self, id: usize) {
        let _ = unsafe { PostMessageW(Some(self.host), WM_COMMAND, WPARAM(id), LPARAM(0)) };
    }

    fn hotkey(&self, id: usize) {
        let _ = unsafe { PostMessageW(Some(self.host), WM_HOTKEY, WPARAM(id), LPARAM(0)) };
    }

    fn wheel(&self, up: bool) {
        let turn = if up { 120u16 } else { -120i16 as u16 } as usize;
        let _ =
            unsafe { PostMessageW(Some(self.input), WM_MOUSEWHEEL, WPARAM(turn << 16), LPARAM(0)) };
    }

    /// Click at a point in the notch window without moving the real pointer.
    fn click(&self, x: f64, y: f64) {
        let at = LPARAM(((y * self.k) as isize) << 16 | (x * self.k) as isize);
        unsafe {
            let _ = PostMessageW(Some(self.input), WM_LBUTTONDOWN, WPARAM(1), at);
            let _ = PostMessageW(Some(self.input), WM_LBUTTONUP, WPARAM(0), at);
        }
    }

    fn screen(&self, x: f64, y: f64) -> POINT {
        POINT { x: self.x + (x * self.k) as i32, y: self.y + (y * self.k) as i32 }
    }

    fn under(&self, x: f64, y: f64) -> HWND {
        unsafe { WindowFromPoint(self.screen(x, y)) }
    }
}

unsafe extern "system" fn back_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_LBUTTONDOWN {
        CLICKS.fetch_add(1, SeqCst);
    }
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

/// A plain window: a stand-in for the app, or the game, behind the notch.
fn backdrop(x: i32, y: i32, w: i32, h: i32, top: bool) -> HWND {
    window(x, y, w, h, top, WS_POPUP)
}

fn window(x: i32, y: i32, w: i32, h: i32, top: bool, style: WINDOW_STYLE) -> HWND {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let bgr = (BACK & 0xff) << 16 | BACK & 0xff00 | BACK >> 16;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(back_proc),
            hInstance: instance,
            hbrBackground: CreateSolidBrush(COLORREF(bgr)),
            lpszClassName: w!("FloatProbe"),
            ..Default::default()
        });
        let ex = if top { WS_EX_TOPMOST | WS_EX_TOOLWINDOW } else { WINDOW_EX_STYLE(0) };
        let style = style | WS_VISIBLE;
        let name = w!("FloatProbe");
        CreateWindowExW(ex, name, name, style, x, y, w, h, None, None, Some(instance), None)
            .unwrap()
    }
}

/// Copy part of the screen as rows of 0x00RRGGBB, top row first.
fn capture(x: i32, y: i32, w: i32, h: i32) -> Vec<u32> {
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bmp.into());
        BitBlt(dc, 0, 0, w, h, Some(screen), x, y, SRCCOPY).unwrap();
        SelectObject(dc, old);
        let mut info = BITMAPINFO {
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
        let mut px = vec![0u32; (w * h) as usize];
        GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        px.iter().map(|p| p & 0xffffff).collect()
    }
}

fn send(inputs: &[INPUT]) {
    unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
}

fn key(scan: u16, up: bool) -> INPUT {
    let flags = KEYEVENTF_SCANCODE | if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    let ki = KEYBDINPUT { wScan: scan, dwFlags: flags, ..Default::default() };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
}

fn real_click() {
    let press = |flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, ..Default::default() } },
    };
    send(&[press(MOUSEEVENTF_LEFTDOWN), press(MOUSEEVENTF_LEFTUP)]);
}

fn point_at(p: POINT) {
    let _ = unsafe { SetCursorPos(p.x, p.y) };
}

struct Report(bool);
impl Report {
    fn line(&mut self, ok: bool, what: &str, detail: String) {
        println!(
            "{} {what}{}{detail}",
            if ok { "ok  " } else { "FAIL" },
            if detail.is_empty() { "" } else { ": " }
        );
        self.0 &= ok;
    }
}

fn open_now(f: &Float) -> bool {
    f.under(130.0, 90.0) == f.input
}

fn check() -> bool {
    let mut r = Report(true);
    let mut pointer = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pointer) };
    let before = unsafe { GetForegroundWindow() };
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let height = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    // Keep the real pointer away from the notch for the first part.
    point_at(POINT { x: width / 2, y: height - 200 });
    let back = backdrop(width / 2 - 450, 0, 900, 220, true);
    wait(200);
    let f = Float::start();

    // Motion: follow the left edge while it opens and compare it with the CSS curve.
    let (from, to) = (shapes(View::Rest)[0].l * f.k, shapes(View::Full)[0].l * f.k);
    let row = (26.0 * f.k) as i32;
    let mut seen = Vec::new();
    f.hotkey(OPEN_OR_CLOSE);
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(650) {
        let a = start.elapsed().as_secs_f64();
        let px = capture(f.x, f.y + row, (WIN_W * f.k) as i32 / 2, 1);
        let b = start.elapsed().as_secs_f64();
        let edge = px.iter().position(|p| p >> 16 != BACK >> 16 && *p != BACK);
        seen.push(((a + b) / 2.0, edge.unwrap_or(0) as f64));
    }
    // The outline is one pixel outside the shape.
    let expect = |t: f64| from + (to - from) * MOVE.value(t / 0.4) - 1.0;
    let error = |t0: f64| {
        let sum: f64 = seen.iter().map(|(t, x)| (x - expect(t - t0)).powi(2)).sum();
        (sum / seen.len() as f64).sqrt()
    };
    let t0 = (0..150).map(|i| i as f64 / 1000.0).min_by(|a, b| error(*a).total_cmp(&error(*b)));
    let e = error(t0.unwrap());
    let peak = seen.iter().map(|s| s.1).fold(f64::MAX, f64::min);
    let steps = seen.windows(2).filter(|w| w[0].1 != w[1].1).count();
    r.line(
        e < 4.0 && steps > 10,
        "opening follows the prototype's curve",
        format!(
            "off by {e:.1} px on average over a {:.0} px move, {steps} positions seen, started after {:.0} ms, overshoot {:.1} px (design {:.1})",
            from - to,
            t0.unwrap() * 1000.0,
            to - 1.0 - peak,
            (from - to) * 0.0072
        ),
    );

    // Gaps, asked of Windows itself.
    r.line(open_now(&f), "open notch takes clicks", String::new());
    let gaps = [(525.0, 60.0), (590.0, 64.0), (350.0, 126.0), (34.0, 60.0), (350.0, 3.0)];
    let through = gaps.iter().filter(|(x, y)| f.under(*x, *y) == back).count();
    r.line(
        through == gaps.len(),
        "gaps reach the window behind",
        format!("{through} of {}", gaps.len()),
    );
    let clicks = CLICKS.load(SeqCst);
    if f.under(525.0, 60.0) == back {
        point_at(f.screen(525.0, 60.0));
        wait(30);
        real_click();
        wait(100);
    }
    let got = CLICKS.load(SeqCst) - clicks;
    r.line(got == 1, "a real click in the gap lands behind", format!("{got} click"));

    // Hover. The pointer was in a gap, so the notch is still open: close it first.
    point_at(f.screen(350.0, 60.0));
    wait(100);
    point_at(POINT { x: width / 2, y: height - 200 });
    let gone = Instant::now();
    while open_now(&f) && gone.elapsed().as_millis() < 1500 {
        wait(2);
    }
    let ms = gone.elapsed().as_millis();
    r.line(
        (240..=400).contains(&ms),
        "closes after the pointer leaves",
        format!("{ms} ms, design 260"),
    );
    wait(600);
    point_at(f.screen(350.0, 20.0));
    let over = Instant::now();
    while !open_now(&f) && over.elapsed().as_millis() < 1500 {
        wait(2);
    }
    let ms = over.elapsed().as_millis();
    r.line((130..=260).contains(&ms), "opens on hover", format!("{ms} ms, design 140"));
    point_at(POINT { x: width / 2, y: height - 200 });
    wait(900);
    let _ = unsafe { DestroyWindow(back) };

    // An ordinary window that happens to be slightly bigger than the screen.
    let big = window(-8, 0, width + 16, height + 8, false, WS_OVERLAPPEDWINDOW);
    let _ = unsafe { SetForegroundWindow(big) };
    wait(1700);
    let front = unsafe { GetForegroundWindow() } == big;
    let kept = unsafe { IsWindowVisible(f.host) }.as_bool();
    r.line(front && kept, "a screen-sized ordinary window is not a game", String::new());
    let _ = unsafe { DestroyWindow(big) };

    // A borderless fullscreen window, as a game would use.
    let game = backdrop(0, 0, width, height, false);
    unsafe {
        let _ = SetForegroundWindow(game);
    }
    if unsafe { GetForegroundWindow() } != game && f.under(350.0, 400.0) == game {
        real_click();
    }
    wait(1900);
    let front = || unsafe { GetForegroundWindow() } == game;
    r.line(front(), "stand-in game has focus", String::new());
    if front() {
        let hidden =
            || !unsafe { IsWindowVisible(f.host) }.as_bool() && f.under(350.0, 3.0) == game;
        r.line(hidden(), "nothing shows over the game", String::new());
        send(&[key(0x38, false), key(0x29, false), key(0x29, true), key(0x38, true)]);
        wait(700);
        let r0 = shapes(View::Full)[0];
        let p = f.screen(r0.l + 250.0, r0.t + 60.0);
        let drawn = capture(p.x, p.y, 1, 1)[0] == 0;
        r.line(open_now(&f) && drawn, "Alt + ` opens it over the game", String::new());
        r.line(front(), "the game keeps focus", String::new());
        send(&[key(0x01, false), key(0x01, true)]);
        wait(1100);
        r.line(hidden(), "Esc closes it", String::new());

        // Nobody touches it: it goes away. The pointer is on it: it stays.
        let closes = || {
            let start = Instant::now();
            while open_now(&f) && start.elapsed().as_millis() < 8000 {
                wait(5);
            }
            start.elapsed().as_millis()
        };
        point_at(POINT { x: width / 2, y: height - 200 });
        f.hotkey(OPEN_OR_CLOSE);
        wait(200);
        let was = open_now(&f);
        let ms = closes() + 200;
        let ok = was && (3800..=4400).contains(&ms);
        r.line(ok, "closes by itself over the game", format!("{ms} ms, design 4000"));
        wait(1000);
        r.line(hidden(), "and is gone from the screen", String::new());
        f.hotkey(OPEN_OR_CLOSE);
        wait(500);
        point_at(p);
        wait(5000);
        r.line(open_now(&f), "stays while the pointer is on it", String::new());
        point_at(POINT { x: width / 2, y: height - 200 });
        let ms = closes();
        let ok = (900..=1300).contains(&ms);
        r.line(ok, "closes after the pointer leaves", format!("{ms} ms, design 1000"));
        r.line(front(), "the game kept focus throughout", String::new());
    }
    let _ = unsafe { DestroyWindow(game) };
    let _ = unsafe { SetForegroundWindow(before) };
    point_at(pointer);
    window_and_tray(f, &mut r);
    r.0
}

/// Opening Float as an app, and sending it back to the tray.
fn window_and_tray(mut f: Float, r: &mut Report) {
    let window = || unsafe { FindWindowW(SETTINGS_CLASS, None) }.ok();
    let mut again = |args: &[&str]| {
        let mut second = start(args);
        wait(900);
        let left = matches!(second.try_wait(), Ok(Some(s)) if s.success());
        if !left {
            let _ = second.kill();
        }
        left && matches!(f.child.try_wait(), Ok(None))
    };
    r.line(window().is_none(), "starts in the tray without a window", String::new());
    let one = again(&[IN_TRAY]);
    r.line(one && window().is_none(), "a second start in the tray changes nothing", String::new());
    let one = again(&[]);
    r.line(one && window().is_some(), "opening Float again opens its window", String::new());
    let front = window().is_some_and(|w| unsafe { GetForegroundWindow() } == w);
    r.line(front, "the window comes to the front", String::new());
    let post = |to: Option<HWND>, msg, wp: u32, lp: u32| {
        let _ = unsafe { PostMessageW(to, msg, WPARAM(wp as usize), LPARAM(lp as isize)) };
        wait(500);
    };
    for (msg, wp, how) in [(WM_SYSCOMMAND, SC_MINIMIZE, "minimising"), (WM_CLOSE, 0, "closing")] {
        post(Some(f.host), WM_TRAY, 0, WM_LBUTTONUP);
        let opened = window();
        post(opened, msg, wp, 0);
        let running = matches!(f.child.try_wait(), Ok(None)) && f.host_is_there();
        let ok = opened.is_some() && window().is_none() && running;
        r.line(ok, &format!("a tray click opens it, {how} sends it back"), String::new());
    }
    drop(f);
    wait(500);
    let _f = Float::launch(&[]);
    r.line(window().is_some(), "starting Float as an app opens its window", String::new());
}

/// The level control of the default speakers or microphone.
fn level(flow: EDataFlow, role: ERole) -> Option<IAudioEndpointVolume> {
    unsafe {
        let all: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        all.GetDefaultAudioEndpoint(flow, role).ok()?.Activate(CLSCTX_ALL, None).ok()
    }
}

/// Real readings and controls, against a stand-in music app. Anything it changes on
/// this PC is put back straight away.
fn live() -> bool {
    let mut r = Report(true);
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let back = backdrop(width / 2 - 450, 0, 900, 220, true);
    wait(200);
    let f = Float::start();
    let o = shapes(View::Full)[0];
    let pixel = |x: f64, y: f64| {
        let p = f.screen(o.l + x, o.t + y);
        capture(p.x, p.y, 1, 1)[0]
    };
    let near =
        |a: u32, b: u32| [0, 8, 16].iter().all(|s| (a >> s & 255).abs_diff(b >> s & 255) < 6);
    // Dims after 5 s and takes 1.2 s over it. After that only the bars can change.
    wait(6500);
    let pill = shapes(View::Rest)[0];
    let at = f.screen(pill.l + 188.0, pill.t);
    let mut seen = Vec::new();
    for _ in 0..8 {
        let now = capture(at.x, at.y, (14.0 * f.k) as i32, (36.0 * f.k) as i32);
        if !seen.contains(&now) {
            seen.push(now);
        }
        wait(70);
    }
    let ok = seen.len() > 3;
    r.line(ok, "the bars keep moving once dimmed", format!("{} pictures of 8", seen.len()));

    f.hotkey(OPEN_OR_CLOSE);
    wait(700);
    let (cover, bar) = (pixel(56.0, 20.0), pixel(176.0, 88.0));
    let want = SONGS[0].2;
    r.line(near(cover, want), "shows the song's cover", format!("{cover:06x}, sent {want:06x}"));
    r.line(near(bar, want), "takes the accent from the cover", format!("{bar:06x}"));

    // Posted clicks have no pointer behind them, so the notch closes after each one.
    let press = |x: f64, y: f64| {
        if !open_now(&f) {
            f.hotkey(OPEN_OR_CLOSE);
            wait(600);
        }
        f.click(o.l + x, o.t + y);
        wait(250);
    };
    press(298.0, 88.0);
    let sought = f.music.state.lock().unwrap().sought;
    let half = SONGS[0].3 as f64 / 2.0;
    let ok = sought.is_some_and(|s| (s - half).abs() < 2.0);
    r.line(ok, "seek reaches the music app", format!("{sought:?} s, wanted {half}"));
    press(452.0, 32.0);
    r.line(f.music.state.lock().unwrap().song == 1, "next reaches the music app", String::new());
    wait(700);
    if !open_now(&f) {
        f.hotkey(OPEN_OR_CLOSE);
        wait(600);
    }
    let cover = pixel(56.0, 20.0);
    r.line(near(cover, SONGS[1].2), "then shows the new cover", format!("{cover:06x}"));
    press(408.0, 32.0);
    r.line(f.music.state.lock().unwrap().paused, "pause reaches the music app", String::new());
    f.hotkey(CLOSE);
    wait(1600);
    let visible = || unsafe { IsWindowVisible(f.host) }.as_bool();
    r.line(!visible(), "hides once nothing plays", String::new());

    if let Some(v) = level(eRender, eConsole) {
        unsafe {
            let before = v.GetMasterVolumeLevelScalar().unwrap();
            let muted = v.GetMute().unwrap().as_bool();
            let nudge = if before > 0.5 { before - 0.03 } else { before + 0.03 };
            v.SetMasterVolumeLevelScalar(nudge, std::ptr::null()).unwrap();
            wait(500);
            r.line(muted || visible(), "shows a volume change made elsewhere", String::new());
            f.wheel(before <= 0.5);
            wait(300);
            let now = v.GetMasterVolumeLevelScalar().unwrap();
            let moved = (now - nudge).abs();
            v.SetMasterVolumeLevelScalar(before, std::ptr::null()).unwrap();
            v.SetMute(muted, std::ptr::null()).unwrap();
            let ok = muted || (0.01..0.035).contains(&moved);
            r.line(ok, "scrolling changes the volume", format!("by {:.1}%", moved * 100.0));
        }
    } else {
        println!("skip no speakers");
    }
    match level(eCapture, eCommunications) {
        // Never unmute a mic that someone has muted.
        Some(m) if !unsafe { m.GetMute().unwrap() }.as_bool() => unsafe {
            f.command(CMD_MIC);
            wait(300);
            let muted = m.GetMute().unwrap().as_bool();
            f.command(CMD_MIC);
            wait(300);
            let back = !m.GetMute().unwrap().as_bool();
            let _ = m.SetMute(false, std::ptr::null());
            r.line(muted && back, "mutes and unmutes the real mic", String::new());
        },
        Some(_) => println!("skip the mic is muted, so it was left alone"),
        None => println!("skip no microphone"),
    }
    let _ = unsafe { DestroyWindow(back) };
    r.0
}

/// The settings window, in the prototype's pixels.
struct Window(HWND);

impl Window {
    fn open(f: &Float) -> Self {
        // Windows only lets an app come forward if the one in front agrees.
        let _ = unsafe { AllowSetForegroundWindow(f.child.id()) };
        f.command(CMD_SETTINGS);
        wait(700);
        Self(unsafe { FindWindowW(SETTINGS_CLASS, None) }.expect("settings window"))
    }

    fn k(&self) -> f64 {
        unsafe { GetDpiForWindow(self.0) as f64 / 96.0 }
    }

    fn click(&self, x: f64, y: f64) {
        let at = LPARAM(((y * self.k()) as isize) << 16 | (x * self.k()) as isize);
        unsafe {
            let _ = PostMessageW(Some(self.0), WM_LBUTTONDOWN, WPARAM(1), at);
            let _ = PostMessageW(Some(self.0), WM_LBUTTONUP, WPARAM(0), at);
        }
        wait(250);
    }

    /// 0 is Look, 4 is Games.
    fn page(&self, n: usize) {
        self.click(92.0, 76.0 + 42.0 * n as f64);
    }
}

fn settings() -> bool {
    let mut r = Report(true);
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let back = backdrop(width / 2 - 450, 0, 900, 220, true);
    wait(200);
    let f = Float::start();
    let inside_open = |f: &Float| {
        let p = f.screen(420.0, 60.0);
        capture(p.x, p.y, 1, 1)[0]
    };
    let win = Window::open(&f);
    win.click(745.0, 140.0);
    wait(500);
    let c = inside_open(&f);
    r.line(c == 0xffffff && open_now(&f), "Light shows at once", format!("{c:06x}"));
    wait(2300);
    r.line(!open_now(&f), "the notch closes again by itself", String::new());
    win.click(828.0, 318.0);
    wait(600);
    let mut size = RECT::default();
    unsafe { GetWindowRect(f.host, &mut size).unwrap() };
    let (got, want) = ((size.right - size.left) as f64, WIN_W * f.k * 1.15);
    r.line((got - want).abs() < 2.0, "Large makes it bigger", format!("{got} px, wanted {want}"));
    win.page(1);
    // Show the whole cover, and leave out RAM.
    win.click(810.0, 202.0);
    win.click(810.0, 267.0);
    win.page(2);
    // Open by a click, hide, no volume pop-ups, no animation.
    win.click(820.0, 137.0);
    win.click(830.0, 202.0);
    win.click(730.0, 267.0);
    win.click(830.0, 332.0);
    win.page(3);
    win.click(830.0, 137.0);
    win.click(830.0, 202.0);
    win.page(4);
    win.click(830.0, 137.0);
    let want = Settings {
        theme: Theme::Light,
        size: Size::Large,
        cover: Cover::Whole,
        hide: true,
        load: [true, true, false],
        popups: [false, true],
        open_on: OpenOn::Click,
        motion: Motion::Off,
        dim: false,
        shift: false,
        games: false,
        ..Settings::default()
    };
    r.line(saved() == want, "every page saves its choices", String::new());

    // Shortcut, with real keys. 0x25 is K, 0x43 is F9, 0x1d Ctrl, 0x38 Alt.
    let front = unsafe { GetForegroundWindow() } == win.0;
    r.line(front, "settings has the keyboard", String::new());
    let combo = |keys: &[u16]| {
        let mut all: Vec<INPUT> = keys.iter().map(|k| key(*k, false)).collect();
        all.extend(keys.iter().rev().map(|k| key(*k, true)));
        send(&all);
        wait(300);
    };
    if front {
        win.click(790.0, 202.0);
        combo(&[0x25]);
        let refused = saved().shortcut == Shortcut::default();
        combo(&[0x1d, 0x38, 0x43]);
        let new = saved().shortcut;
        let ok = refused && new.name() == "Ctrl + Alt + F9";
        r.line(ok, "records a shortcut, but not a plain letter", new.name());
        combo(&[0x1d, 0x38, 0x43]);
        wait(300);
        r.line(open_now(&f), "the new shortcut opens the notch", String::new());
        f.hotkey(CLOSE);
        wait(300);
    }
    let kept = saved();
    drop(f);
    wait(500);
    let f = Float::again();
    f.hotkey(OPEN_OR_CLOSE);
    wait(500);
    let c = inside_open(&f);
    r.line(c == 0xffffff && saved() == kept, "all of it survives a restart", String::new());
    f.hotkey(CLOSE);
    wait(300);

    // That run was set to hide, open on click and stay out of games.
    let mut pointer = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pointer) };
    let height = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let away = POINT { x: width / 2, y: height - 200 };
    let (edge, p) = (f.screen(350.0, 2.0), f.screen(350.0, 20.0));
    let visible = || unsafe { IsWindowVisible(f.host) }.as_bool();
    point_at(away);
    wait(900);
    let hidden = !visible();
    point_at(edge);
    wait(900);
    r.line(hidden && visible(), "hides until the pointer is there", String::new());
    // The bottom left corner of the open notch, whatever the size setting is.
    let opened = || capture(f.screen(130.0, 90.0).x, f.screen(130.0, 90.0).y, 1, 1)[0] != BACK;
    point_at(p);
    wait(600);
    let hovered = opened();
    real_click();
    wait(300);
    r.line(!hovered && opened(), "opens on a click, not on hover", String::new());
    point_at(away);
    wait(700);
    r.line(!visible(), "hides again once the pointer has left", String::new());
    let game = backdrop(0, 0, width, height, false);
    let _ = unsafe { SetForegroundWindow(game) };
    if unsafe { GetForegroundWindow() } != game && f.under(350.0, 400.0) == game {
        real_click();
    }
    wait(1700);
    let front = unsafe { GetForegroundWindow() } == game;
    f.hotkey(OPEN_OR_CLOSE);
    wait(400);
    let shut = !unsafe { IsWindowVisible(f.host) }.as_bool();
    r.line(front && shut, "stays shut over games when told to", String::new());
    let _ = unsafe { DestroyWindow(game) };
    point_at(pointer);
    wait(1200);

    let win = Window::open(&f);
    win.click(92.0, 476.0);
    r.line(saved() == Settings::default(), "Restore defaults", String::new());
    win.click(856.0, 20.0);
    let gone = unsafe { FindWindowW(SETTINGS_CLASS, None) }.is_err();
    r.line(gone, "the close button closes it", String::new());
    let _ = unsafe { DestroyWindow(back) };
    r.0
}

/// Clicks and drags in arrange mode, posted so the real pointer stays put.
struct Bench<'a> {
    f: &'a Float,
    /// What the notch should be doing, worked out by the same code.
    a: Arrange,
}

impl Bench<'_> {
    fn area(&self) -> RECT {
        let mut r = RECT::default();
        unsafe { GetWindowRect(self.f.host, &mut r).unwrap() };
        r
    }

    fn post(&self, msg: u32, (x, y): (f64, f64)) {
        let r = self.area();
        let (w, h) = ((r.right - r.left) as f64, (r.bottom - r.top) as f64);
        let k = (self.f.k * ZOOM).min(w / WIN_W * 0.96).min(h / HEIGHT);
        let left = ((w - WIN_W * k) / 2.0).round();
        let at = LPARAM(((y * k) as isize) << 16 | (left + x * k) as isize);
        let _ = unsafe { PostMessageW(Some(self.f.input), msg, WPARAM(1), at) };
    }

    fn middle(&self, what: Do) -> (f64, f64) {
        let s = saved();
        if let Do::Piece(p) = what {
            let i = s.open.iter().position(|o| o.piece == p).expect("in the open notch");
            return seat(grid(&s.open).unwrap()[i], BENCH_TOP).middle();
        }
        let bench = self.a.bench(&s);
        for (area, panel) in [(bench.bar, false), (bench.panel, true)] {
            if let Some(c) = self.a.controls(&s, panel).iter().find(|c| c.what == what) {
                let (x, y) = c.at.middle();
                return (area.l + x, area.t + y);
            }
        }
        panic!("{what:?} is not on screen");
    }

    fn click(&mut self, what: Do) {
        let at = self.middle(what);
        self.a.act(&mut saved(), what);
        self.post(WM_LBUTTONDOWN, at);
        self.post(WM_LBUTTONUP, at);
        wait(500);
    }

    /// Leaves the button down.
    fn pull(&self, what: Do, to: (f64, f64)) {
        let from = self.middle(what);
        self.post(WM_LBUTTONDOWN, from);
        for i in 1..=30 {
            let t = i as f64 / 30.0;
            let at = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            self.post(WM_MOUSEMOVE, at);
            wait(10);
        }
        wait(500);
    }

    fn drop(&mut self, what: Piece, at: (f64, f64)) {
        self.post(WM_LBUTTONUP, at);
        self.a.picked = Some(what);
        wait(500);
    }

    fn picture(&self, dir: Option<&String>, name: &str) {
        if let Some(dir) = dir {
            std::fs::create_dir_all(dir).unwrap();
            let r = self.area();
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            save(format!("{dir}/arrange-{name}.bmp"), r.left, r.top, w, h);
        }
    }
}

/// Moving pieces around on the notch, and a notch that hides.
fn arrange(dir: Option<&String>) -> bool {
    let mut r = Report(true);
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let back = backdrop(width / 2 - 450, 0, 900, 220, true);
    wait(200);
    let f = Float::start();
    let small = |f: &Float| {
        let mut at = RECT::default();
        unsafe { GetWindowRect(f.host, &mut at).unwrap() };
        ((at.right - at.left) as f64 - WIN_W * f.k).abs() < 2.0
    };
    let _ = unsafe { AllowSetForegroundWindow(f.child.id()) };
    f.command(CMD_ARRANGE);
    wait(900);
    let mut b = Bench { f: &f, a: Arrange::default() };
    r.line(!small(&f), "arranging takes the whole monitor", String::new());
    b.picture(dir, "1-start");
    b.pull(Do::Shelf(Piece::Timer), (100.0, 60.0));
    b.picture(dir, "2-dragging");
    b.drop(Piece::Timer, (100.0, 60.0));
    let first = saved().open.first().map(|p| p.piece);
    r.line(first == Some(Piece::Timer), "a dragged piece lands where it is let go", String::new());
    b.picture(dir, "3-dropped");
    b.pull(Do::Piece(Piece::Clock), (350.0, 400.0));
    b.post(WM_LBUTTONUP, (350.0, 400.0));
    b.a.picked = None;
    wait(500);
    let gone = !saved().open.iter().any(|p| p.piece == Piece::Clock);
    r.line(gone, "dragging it off puts it away", String::new());
    b.click(Do::Piece(Piece::Music));
    b.click(Do::Cover(Cover::Whole));
    r.line(saved().cover == Cover::Whole, "the whole cover can be shown", String::new());
    b.picture(dir, "4-music");
    b.click(Do::Closed(true));
    b.click(Do::Shelf(Piece::Clock));
    let ok = saved().closed.last() == Some(&resting(Piece::Clock, When::Always));
    r.line(ok, "a click adds a piece to the closed notch", String::new());
    b.picture(dir, "5-closed");
    b.click(Do::Hide);
    b.click(Do::Done);
    wait(900);
    let visible = || unsafe { IsWindowVisible(f.host) }.as_bool();
    r.line(small(&f) && !visible(), "done hides it when told to", String::new());
    f.hotkey(OPEN_OR_CLOSE);
    wait(700);
    r.line(visible(), "the shortcut still opens it", String::new());
    b.picture(dir, "6-open");
    let _ = unsafe { DestroyWindow(back) };
    r.0
}

/// A real drag onto the notch and back out, then a one minute timer until it ends.
/// Saves pictures on the way when given a folder.
fn files(dir: Option<&String>) -> bool {
    let mut r = Report(true);
    let mut pointer = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pointer) };
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let back = backdrop(width / 2 - 450, 0, 900, 220, true);
    let file = std::env::temp_dir().join("float-probe-brief.txt");
    std::fs::write(&file, "Made by Float's probe. Safe to delete.").unwrap();
    let (from, to) = (POINT { x: width / 2 - 400, y: 300 }, POINT { x: width / 2 + 200, y: 300 });
    dragging::show(file.clone(), from, to);
    wait(300);
    let f = Float::with(&Settings {
        open: vec![
            placed(Piece::Music, Step::Large),
            placed(Piece::Clock, Step::Medium),
            placed(Piece::Timer, Step::Medium),
        ],
        minutes: 2,
        ..Settings::default()
    });

    let notch = |name: &str| {
        if let Some(dir) = dir {
            std::fs::create_dir_all(dir).unwrap();
            let (w, h) = ((WIN_W * f.k) as i32, (WIN_H * f.k) as i32);
            save(format!("{dir}/file-{name}.bmp"), f.x, f.y, w, h);
        }
    };

    // Scroll over the timer bubble, then tap it.
    f.hotkey(OPEN_OR_CLOSE);
    wait(600);
    let bubble =
        Plan { open: saved().open, ..Plan::new(View::Full) }.shapes()[Piece::Timer as usize];
    let at = f.screen(bubble.l + 60.0, bubble.t + 26.0);
    let down = (-120i16 as u16 as usize) << 16;
    let at = LPARAM((at.y as isize) << 16 | at.x as isize);
    let _ = unsafe { PostMessageW(Some(f.input), WM_MOUSEWHEEL, WPARAM(down), at) };
    wait(300);
    r.line(saved().minutes == 1, "scrolling sets the timer", format!("{} min", saved().minutes));
    f.click(bubble.l + 60.0, bubble.t + 26.0);
    let started = Instant::now();
    wait(300);
    f.hotkey(CLOSE);
    wait(700);
    let side = resting_with(&[Piece::Music, Piece::Timer])[Piece::Timer as usize];
    let on = |s: Rect| f.under(s.l + s.w / 2.0, s.t + s.h / 2.0) == f.input;
    r.line(on(side), "the timer joins the song", String::new());

    let glide = |a: POINT, b: POINT| {
        for i in 0..=25 {
            point_at(POINT { x: a.x + (b.x - a.x) * i / 25, y: a.y + (b.y - a.y) * i / 25 });
            wait(12);
        }
    };
    let middle = |p: POINT| POINT { x: p.x + 100, y: p.y + 60 };
    let button = |flags| {
        let mi = MOUSEINPUT { dwFlags: flags, ..Default::default() };
        send(&[INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } }]);
        wait(120);
    };
    let files = Piece::Files as usize;
    let held = resting_with(&[Piece::Music, Piece::Timer, Piece::Files])[files];
    point_at(middle(from));
    wait(100);
    button(MOUSEEVENTF_LEFTDOWN);
    glide(middle(from), f.screen(350.0, 24.0));
    wait(400);
    let catching = f.under(350.0, 60.0) == f.input;
    r.line(catching, "opens up for a dragged file", String::new());
    notch("1-over");
    button(MOUSEEVENTF_LEFTUP);
    point_at(middle(from));
    wait(500);
    notch("2-kept");
    wait(1800);
    notch("3-held");
    r.line(on(held), "keeps the file beside the song", String::new());

    f.hotkey(OPEN_OR_CLOSE);
    wait(600);
    notch("4-open");
    let big = Plan { open: saved().open_holding(true), ..Plan::new(View::Full) }.shapes()[files];
    r.line(on(big), "the open notch shows the file too", String::new());
    f.hotkey(CLOSE);
    wait(600);
    let grab = f.screen(held.l + 18.0, held.t + 18.0);
    point_at(grab);
    wait(400);
    r.line(!open_now(&f), "pointing at the file doesn't open the notch", String::new());
    button(MOUSEEVENTF_LEFTDOWN);
    glide(grab, middle(to));
    wait(200);
    button(MOUSEEVENTF_LEFTUP);
    wait(900);
    let got = dragging::DROPPED.lock().unwrap().clone();
    let same = got.as_deref().is_some_and(|g| g.ends_with("float-probe-brief.txt"));
    r.line(same, "drags the file out again", String::new());
    r.line(file.exists(), "the file itself was not moved", String::new());
    r.line(!on(held), "then lets go of it", String::new());
    point_at(pointer);

    f.music.pause(true);
    wait(1500);
    notch("5-timer");
    let done = shapes(View::Done)[0];
    // Wider than the timer it replaces.
    let ended = || f.under(done.l + 6.0, done.t + 18.0) == f.input;
    r.line(!ended(), "still counting", String::new());
    while !ended() && started.elapsed() < Duration::from_secs(70) {
        wait(20);
    }
    let secs = started.elapsed().as_secs_f64();
    wait(400);
    notch("6-done");
    r.line((59.5..61.0).contains(&secs), "says when time is up", format!("{secs:.1} s"));
    let _ = std::fs::remove_file(file);
    let _ = unsafe { DestroyWindow(back) };
    r.0
}

/// Whether Windows can still send a borderless game's frames straight to the screen with
/// Float around. Variable refresh rate works best that way.
fn direct() -> bool {
    let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    println!(
        "{:<28} {:>8} {:>10} {:>5} {:>7} {:>10}",
        "", "composed", "own layer", "none", "failed", "no answer"
    );
    let states: [(&str, bool, bool); 3] = [
        ("without Float", false, false),
        ("Float, nothing showing", true, false),
        ("notch open", true, true),
    ];
    let mut r = Report(true);
    for (name, float, open) in states {
        let f = float.then(Float::start);
        let hwnd = backdrop(0, 0, width, height, false);
        let game = game::Game::flip(hwnd).expect("a DirectX 11 game");
        unsafe {
            let _ = SetForegroundWindow(hwnd);
            if GetForegroundWindow() != hwnd {
                real_click();
            }
        }
        wait(300);
        let focus = unsafe { GetForegroundWindow() } == hwnd;
        // Give Float time to notice the game and hide.
        game.paths(144.0, 2.0);
        if let (Some(f), true) = (&f, open) {
            f.hotkey(OPEN_OR_CLOSE);
        }
        game.paths(144.0, 0.6);
        // It closes by itself after 4 s.
        let [a, b, c, d, e] = game.paths(144.0, 3.0);
        println!("{name:<28} {a:>8} {b:>10} {c:>5} {d:>7} {e:>10}");
        r.line(focus, "game has focus", String::new());
        drop(game);
        let _ = unsafe { DestroyWindow(hwnd) };
        drop(f);
        wait(500);
    }
    r.0
}

/// The delay Float adds to a game, borderless and with the screen to itself.
fn delay() -> bool {
    let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let mut r = Report(true);
    println!("{:<38} {:>8} {:>8} {:>8}", "", "median", "95%", "frames");
    for exclusive in [false, true] {
        for (state, float, open) in [
            ("without Float", false, false),
            ("Float, nothing showing", true, false),
            ("notch open", true, true),
        ] {
            let kind = if exclusive { "exclusive" } else { "borderless" };
            let name = format!("{kind}, {state}");
            let f = float.then(Float::start);
            let hwnd = backdrop(0, 0, width, height, false);
            let _ = unsafe { SetForegroundWindow(hwnd) };
            if unsafe { GetForegroundWindow() } != hwnd {
                real_click();
            }
            wait(300);
            match game::Game::new(hwnd, exclusive) {
                Ok(game) => {
                    // Give Float time to notice the game and hide.
                    game.delays(2.0);
                    let ready = unsafe { GetForegroundWindow() } == hwnd
                        && game.is_exclusive() == exclusive;
                    r.line(ready, "game is set up", String::new());
                    if let (Some(f), true) = (&f, open) {
                        f.hotkey(OPEN_OR_CLOSE);
                    }
                    game.delays(0.6);
                    // It closes by itself after 4 s.
                    let ms = game.delays(2.8);
                    let at = |p: f64| ms.get((ms.len() as f64 * p) as usize).copied();
                    let show = |v: Option<f64>| v.map_or("none".into(), |v| format!("{v:.2} ms"));
                    println!(
                        "{name:<38} {:>8} {:>8} {:>8}",
                        show(at(0.5)),
                        show(at(0.95)),
                        ms.len()
                    );
                    let kept = unsafe { GetForegroundWindow() } == hwnd
                        && game.is_exclusive() == exclusive;
                    if exclusive && open && !kept {
                        // Known, and in the README. Only a graphics hook could avoid it.
                        println!("note the notch took the game out of fullscreen");
                    } else {
                        r.line(kept, "game keeps focus and its screen", String::new());
                    }
                    if let Some(f) = &f {
                        let shown = unsafe { IsWindowVisible(f.host) }.as_bool();
                        r.line(shown == open, "notch is as expected", String::new());
                    }
                }
                Err(e) => r.line(false, &name, e.message()),
            }
            let _ = unsafe { DestroyWindow(hwnd) };
            drop(f);
            wait(500);
        }
    }
    r.0
}

/// Every monitor's rectangle, the main one first.
fn all_monitors() -> Vec<RECT> {
    unsafe extern "system" fn each(_: HMONITOR, _: HDC, r: *mut RECT, out: LPARAM) -> BOOL {
        unsafe { (*(out.0 as *mut Vec<RECT>)).push(*r) };
        BOOL(1)
    }
    let mut all: Vec<RECT> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut all as isize)) };
    all.sort_by_key(|r| (r.left, r.top) != (0, 0));
    all
}

/// A game on one monitor while another is in use, and following the monitor in use.
fn monitors() -> bool {
    let all = all_monitors();
    let [main, side, ..] = all[..] else {
        println!("skip needs a second monitor");
        return true;
    };
    let mut r = Report(true);
    let before = unsafe { GetForegroundWindow() };
    let mut pointer = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pointer) };
    let size = |m: RECT| (m.right - m.left, m.bottom - m.top);
    let app = |m: RECT| window(m.left + 60, m.top + 300, 600, 400, false, WS_OVERLAPPEDWINDOW);
    let game = |m: RECT| backdrop(m.left, m.top, size(m).0, size(m).1, false);
    let focus = |w: HWND| {
        let _ = unsafe { SetForegroundWindow(w) };
        let mut at = RECT::default();
        let _ = unsafe { GetWindowRect(w, &mut at) };
        let p = POINT { x: (at.left + at.right) / 2, y: (at.top + at.bottom) / 2 };
        if unsafe { GetForegroundWindow() } != w {
            point_at(p);
            wait(50);
            if unsafe { WindowFromPoint(p) } == w {
                real_click();
            }
        }
        wait(1500);
        unsafe { GetForegroundWindow() == w }
    };
    let visible = |f: &Float| unsafe { IsWindowVisible(f.host) }.as_bool();
    // Centred at the top of this monitor, give or take the OLED shift.
    let on = |f: &Float, m: RECT| {
        let mut n = RECT::default();
        unsafe { GetWindowRect(f.host, &mut n).unwrap() };
        let off = (n.left + n.right) / 2 - (m.left + m.right) / 2;
        off.abs() <= 3 && (0..=3).contains(&(n.top - m.top)) && size(n).0 <= size(m).0
    };

    let f = Float::start();
    r.line(on(&f, main), "starts on the main monitor", String::new());
    let (g, a) = (game(main), app(side));
    let ok = focus(g) && !visible(&f);
    r.line(ok, "hides for a game on the main monitor", String::new());
    let ok = focus(a) && !visible(&f);
    r.line(ok, "stays hidden while the other monitor is used", String::new());
    let _ = unsafe { DestroyWindow(g) };
    wait(2800);
    r.line(visible(&f), "comes back when that game closes", String::new());
    let g = game(side);
    let ok = focus(g) && visible(&f) && on(&f, main);
    r.line(ok, "a game on the other monitor doesn't hide it", String::new());
    let _ = unsafe { DestroyWindow(g) };
    drop(f);
    wait(500);

    let f = Float::with(&Settings { show_on: ShowOn::InUse, ..Settings::default() });
    let b = app(main);
    r.line(focus(b) && on(&f, main), "follows to the main monitor", String::new());
    r.line(focus(a) && on(&f, side), "follows to the other monitor", String::new());
    let g = game(side);
    let ok = focus(g) && on(&f, side) && !visible(&f);
    r.line(ok, "hides for a game there", String::new());
    f.hotkey(OPEN_OR_CLOSE);
    wait(700);
    r.line(visible(&f) && on(&f, side), "the shortcut opens it there", String::new());
    f.hotkey(CLOSE);
    let ok = focus(b) && visible(&f) && on(&f, main);
    r.line(ok, "and shows again on the main monitor", String::new());
    for w in [a, b, g] {
        let _ = unsafe { DestroyWindow(w) };
    }
    drop(f);
    let _ = unsafe { SetForegroundWindow(before) };
    point_at(pointer);
    r.0
}

fn measure() -> bool {
    let f = Float::start();
    let handle = unsafe {
        OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, f.child.id()).unwrap()
    };
    let cpu = || unsafe {
        let (mut a, mut b, mut k, mut u) = Default::default();
        GetProcessTimes(handle, &mut a, &mut b, &mut k, &mut u).unwrap();
        let t = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
        let mut cycles = 0;
        QueryProcessCycleTime(handle, &mut cycles).unwrap();
        ((t(k) + t(u)) as f64 / 1e7, cycles)
    };
    println!(
        "{:<28}{:>14}{:>13}{:>13}{:>12}{:>14}",
        "state", "Task Mgr RAM", "working set", "committed", "CPU, 1 core", "Mcycles/s"
    );
    let mut all_right = true;
    let mut sample = |name: &str, visible: bool| {
        let ((c0, y0), t) = (cpu(), Instant::now());
        wait(4500);
        let right = unsafe { IsWindowVisible(f.host) }.as_bool() == visible;
        if !right {
            println!(
                "FAIL Float should be {} in the next line",
                if visible { "visible" } else { "hidden" }
            );
        }
        all_right &= right;
        wait(4500);
        let ((c1, y1), secs) = (cpu(), t.elapsed().as_secs_f64());
        let mut m = PROCESS_MEMORY_COUNTERS_EX2::default();
        let size = size_of_val(&m) as u32;
        unsafe { GetProcessMemoryInfo(handle, (&raw mut m).cast(), size).unwrap() };
        let mb = |b: usize| format!("{:.1} MB", b as f64 / 1048576.0);
        println!(
            "{name:<28}{:>14}{:>13}{:>13}{:>12}{:>14.2}",
            mb(m.PrivateWorkingSetSize),
            mb(m.WorkingSetSize),
            mb(m.PrivateUsage),
            format!("{:.3}%", (c1 - c0) / secs * 100.0),
            (y1 - y0) as f64 / 1e6 / secs,
        );
    };
    wait(5500);
    sample("playing, dimmed", true);
    f.command(CMD_TIMER);
    wait(1000);
    sample("playing, timer counting", true);
    f.command(CMD_TIMER);
    f.hotkey(OPEN_OR_CLOSE);
    wait(1000);
    sample("open, playing", true);
    f.music.pause(true);
    f.hotkey(CLOSE);
    wait(1500);
    sample("hidden", false);
    let win = Window::open(&f);
    wait(1000);
    sample("settings open", false);
    win.click(856.0, 20.0);
    wait(1500);
    sample("hidden, settings closed", false);
    all_right
}

fn save(path: String, x: i32, y: i32, w: i32, h: i32) {
    let px = capture(x, y, w, h);
    let mut out = b"BM".to_vec();
    let bytes = 54 + px.len() as u32 * 4;
    for v in [bytes, 0, 54, 40, w as u32, -h as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    px.iter().for_each(|p| out.extend(p.to_le_bytes()));
    std::fs::write(path, out).unwrap();
}

fn shots(dir: &str) -> bool {
    std::fs::create_dir_all(dir).unwrap();
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let _back = backdrop(width / 2 - 450, 0, 900, 220, true);
    wait(200);
    for (t, theme) in ["black", "dark", "light"].iter().zip(Theme::ALL) {
        let f = Float::with(&Settings { theme: *theme, ..Settings::default() });
        let notch = |name: &str| {
            let (w, h) = ((WIN_W * f.k) as i32, (WIN_H * f.k) as i32);
            save(format!("{dir}/{t}-{name}.bmp"), f.x, f.y, w, h);
        };
        f.command(CMD_TIMER);
        wait(700);
        notch("1-playing-timer");
        f.hotkey(OPEN_OR_CLOSE);
        wait(700);
        notch("2-open");
        f.wheel(true);
        wait(700);
        notch("3-volume");
        f.wheel(false);
        f.hotkey(CLOSE);
        let win = Window::open(&f);
        for page in 0..5 {
            win.page(page);
            let mut r = RECT::default();
            unsafe { GetWindowRect(win.0, &mut r).unwrap() };
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            save(format!("{dir}/{t}-settings-{page}.bmp"), r.left, r.top, w, h);
        }
        win.page(1);
        win.click(810.0, 202.0);
        wait(700);
        notch("4-open-whole-cover");
        if *theme == Theme::Black {
            f.hotkey(CLOSE);
            f.music.pause(true);
            wait(8000);
            notch("5-timer-dimmed");
        }
        drop(f);
        wait(500);
    }
    true
}

fn main() {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).unwrap() };
    let args: Vec<String> = std::env::args().collect();
    let ok = match args.get(1).map(String::as_str) {
        Some("check") => check(),
        Some("live") => live(),
        Some("settings") => settings(),
        Some("arrange") => arrange(args.get(2)),
        Some("files") => files(args.get(2)),
        Some("direct") => direct(),
        Some("delay") => delay(),
        Some("monitors") => monitors(),
        Some("measure") => measure(),
        Some("shots") => shots(args.get(2).map_or("shots", |s| s)),
        _ => {
            println!(
                "use: probe check | live | settings | arrange | files | direct | delay | monitors | measure | shots DIR"
            );
            false
        }
    };
    std::process::exit(!ok as i32);
}
