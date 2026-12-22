//! Frames per second of the game in front, from Windows event tracing (ETW).
//!
//! Windows already announces every frame an app shows. This listens to that, as
//! PresentMon does. Nothing is loaded into the game and its memory is never read.
//! The listening stops as soon as a `Reader` is dropped.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::ERROR_ALREADY_EXISTS;
use windows::Win32::System::Diagnostics::Etw::*;
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::core::{Error, GUID, PCWSTR, PWSTR, Result, w};

const NAME: PCWSTR = w!("Float FPS");
/// DirectX 10 to 12.
const DXGI: GUID = GUID::from_u128(0xca11c036_0102_4a2d_a6ad_f03cfed5d3c9);
const D3D9: GUID = GUID::from_u128(0x783aca0a_790e_4d7f_8451_aa850511c6b9);
/// The part of Windows below all of them. Only used for games that show up in neither,
/// such as Vulkan and OpenGL ones.
const KERNEL: GUID = GUID::from_u128(0x802ec45a_1e99_4b83_9920_87c98277ba9d);
const KERNEL_PRESENT: u16 = 184;
/// Asks whether a frame could be shown, without showing one.
const PRESENT_TEST: u32 = 1;
/// Event times are in steps of 100 ns.
const SECOND: i64 = 10_000_000;

/// When each frame was shown, per swap chain or window.
#[derive(Default)]
struct Frames {
    directx: HashMap<u64, Vec<i64>>,
    kernel: HashMap<u64, Vec<i64>>,
}

impl Frames {
    /// Frames in the last second there is news of. `None` if that was too long ago.
    fn rate(&mut self, now: i64) -> Option<u32> {
        let newest = |m: &HashMap<u64, Vec<i64>>| m.values().flatten().max().copied();
        let recent = |t: &i64| now - *t < 5 * SECOND / 2;
        let from = match newest(&self.directx).filter(recent) {
            Some(_) => &self.directx,
            None => &self.kernel,
        };
        let last = newest(from).filter(recent)?;
        // Overlays and video inside a game have their own. The game is the busiest.
        let best = from.values().filter_map(|t| per_second(t, last)).max();
        for m in [&mut self.directx, &mut self.kernel] {
            m.values_mut().for_each(|t| t.retain(|t| last - *t <= SECOND));
            m.retain(|_, t| !t.is_empty());
        }
        best
    }
}

fn per_second(times: &[i64], last: i64) -> Option<u32> {
    let mut span: Option<(i64, i64)> = None;
    let mut gaps = -1;
    for t in times.iter().copied().filter(|t| last - t <= SECOND) {
        span = Some(span.map_or((t, t), |(a, b)| (a.min(t), b.max(t))));
        gaps += 1;
    }
    let (a, b) = span?;
    (b > a).then(|| (gaps as f64 * SECOND as f64 / (b - a) as f64).round() as u32)
}

/// What the listening thread works with.
struct Listener {
    pid: u32,
    frames: Mutex<Frames>,
}

pub struct Reader {
    session: CONTROLTRACE_HANDLE,
    listener: Arc<Listener>,
}

/// Session settings, with room for the name Windows copies in behind them.
#[repr(C)]
struct Properties {
    about: EVENT_TRACE_PROPERTIES,
    name: [u16; 64],
}

fn properties() -> Properties {
    let mut p = Properties { about: Default::default(), name: [0; 64] };
    p.about.Wnode.BufferSize = size_of::<Properties>() as u32;
    p.about.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    // Precise time stamps.
    p.about.Wnode.ClientContext = 1;
    p.about.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    // Hand events over once a second. The numbers change no more often than that.
    p.about.FlushTimer = 1;
    p.about.BufferSize = 16;
    p.about.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
    p
}

fn stop(session: CONTROLTRACE_HANDLE, name: PCWSTR) {
    let mut p = properties();
    let _ = unsafe { ControlTraceW(session, name, &mut p.about, EVENT_TRACE_CONTROL_STOP) };
}

impl Reader {
    /// Fails with "access denied" without the permission in `access.rs`.
    pub fn start(pid: u32) -> Result<Self> {
        unsafe {
            let mut session = CONTROLTRACE_HANDLE::default();
            let mut begin = || StartTraceW(&mut session, NAME, &mut properties().about);
            let mut done = begin();
            if done == ERROR_ALREADY_EXISTS {
                // Left behind by a Float that was ended by force.
                stop(CONTROLTRACE_HANDLE::default(), NAME);
                done = begin();
            }
            done.ok()?;
            let listener = Arc::new(Listener { pid, frames: Mutex::default() });
            // From here on, dropping this ends the session.
            let reader = Self { session, listener: listener.clone() };
            // Any one of these is enough, so a game may still work if another fails.
            let some = [
                listen(session, &DXGI, 0x2, &[42, 55], Some(pid)),
                listen(session, &D3D9, 0x2, &[1], Some(pid)),
                listen(session, &KERNEL, 0x8000000, &[KERNEL_PRESENT], None),
            ];
            if some.iter().all(|r| r.is_err()) {
                return some.into_iter().next().unwrap().map(|_| reader);
            }
            std::thread::Builder::new()
                .name("fps".into())
                .stack_size(256 << 10)
                .spawn(move || follow(&listener))
                .map_err(|_| Error::from_thread())?;
            Ok(reader)
        }
    }

    pub fn latest(&self) -> Option<u32> {
        let now = unsafe { GetSystemTimePreciseAsFileTime() };
        let now = (now.dwHighDateTime as i64) << 32 | now.dwLowDateTime as i64;
        self.listener.frames.lock().unwrap().rate(now)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // This also makes the thread finish.
        stop(self.session, PCWSTR::null());
    }
}

/// Ask for a few kinds of event only, and where possible from one program only.
fn listen(
    session: CONTROLTRACE_HANDLE,
    from: &GUID,
    keyword: u64,
    ids: &[u16],
    pid: Option<u32>,
) -> Result<()> {
    // An EVENT_FILTER_EVENT_ID: let these in, how many, and which.
    let mut wanted = vec![1, ids.len() as u16];
    wanted.extend(ids);
    let mut filters = vec![EVENT_FILTER_DESCRIPTOR {
        Ptr: wanted.as_ptr() as u64,
        Size: wanted.len() as u32 * 2,
        Type: EVENT_FILTER_TYPE_EVENT_ID,
    }];
    if let Some(pid) = &pid {
        filters.push(EVENT_FILTER_DESCRIPTOR {
            Ptr: pid as *const u32 as u64,
            Size: 4,
            Type: EVENT_FILTER_TYPE_PID,
        });
    }
    let how = ENABLE_TRACE_PARAMETERS {
        Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
        EnableFilterDesc: filters.as_mut_ptr(),
        FilterDescCount: filters.len() as u32,
        ..Default::default()
    };
    let on = EVENT_CONTROL_CODE_ENABLE_PROVIDER.0;
    unsafe { EnableTraceEx2(session, from, on, 5, keyword, 0, 0, Some(&how)).ok() }
}

/// Runs on its own thread until the session ends.
fn follow(listener: &Listener) {
    let mut name: Vec<u16> = unsafe { NAME.as_wide() }.iter().copied().chain(Some(0)).collect();
    let mut log = EVENT_TRACE_LOGFILEW {
        LoggerName: PWSTR(name.as_mut_ptr()),
        Context: (listener as *const Listener).cast_mut().cast(),
        ..Default::default()
    };
    log.Anonymous1.ProcessTraceMode =
        PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
    log.Anonymous2.EventRecordCallback = Some(on_event);
    unsafe {
        let trace = OpenTraceW(&mut log);
        if trace.Value != u64::MAX {
            let _ = ProcessTrace(&[trace], None, None);
            let _ = CloseTrace(trace);
        }
    }
}

unsafe extern "system" fn on_event(e: *mut EVENT_RECORD) {
    let e = unsafe { &*e };
    let listener = unsafe { &*e.UserContext.cast::<Listener>() };
    let head = &e.EventHeader;
    if head.ProcessId != listener.pid {
        return;
    }
    let data = match e.UserDataLength {
        0 => &[][..],
        n => unsafe { std::slice::from_raw_parts(e.UserData.cast::<u8>(), n as usize) },
    };
    let mut frames = listener.frames.lock().unwrap();
    // A swap chain and flags, or a context, window and more.
    let (to, key) = if head.ProviderId == KERNEL {
        (&mut frames.kernel, data.get(4..12))
    } else if head.ProviderId == DXGI || head.ProviderId == D3D9 {
        let flags = data.get(8..12).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
        if head.ProviderId == DXGI && flags & PRESENT_TEST != 0 {
            return;
        }
        (&mut frames.directx, data.get(..8))
    } else {
        return;
    };
    let key = key.map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()));
    to.entry(key).or_default().push(head.TimeStamp);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steady(fps: i64, from: i64, secs: i64) -> Vec<i64> {
        (0..=fps * secs).map(|i| from + i * SECOND / fps).collect()
    }

    #[test]
    fn counts_the_last_second() {
        let mut f = Frames::default();
        f.directx.insert(1, steady(60, 0, 3));
        assert_eq!(f.rate(3 * SECOND), Some(60));
        // Older frames are thrown away.
        assert!(f.directx[&1].len() <= 61);
    }

    #[test]
    fn the_busiest_swap_chain_is_the_game() {
        let mut f = Frames::default();
        f.directx.insert(1, steady(144, 0, 1));
        f.directx.insert(2, steady(30, 0, 1));
        assert_eq!(f.rate(SECOND), Some(144));
    }

    #[test]
    fn directx_goes_before_the_kernel() {
        let mut f = Frames::default();
        f.kernel.insert(1, steady(90, 0, 1));
        assert_eq!(f.rate(SECOND), Some(90));
        f.kernel.insert(1, steady(120, 0, 1));
        f.directx.insert(1, steady(60, 0, 1));
        assert_eq!(f.rate(SECOND), Some(60));
    }

    #[test]
    fn old_news_is_no_news() {
        let mut f = Frames::default();
        assert_eq!(f.rate(0), None);
        f.directx.insert(1, steady(60, 0, 1));
        assert_eq!(f.rate(4 * SECOND), None);
    }
}
