//! CPU, GPU and RAM use. The reader only exists while the numbers are on screen.

use std::collections::HashMap;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Performance::*;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::w;

/// Percentages. `None` until there is a reading.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Load {
    pub cpu: Option<u32>,
    pub gpu: Option<u32>,
    pub ram: Option<u32>,
}

pub struct Reader {
    /// Dropping this ends the thread.
    _stop: Sender<()>,
    latest: Arc<Mutex<Load>>,
}

impl Reader {
    /// `changed` is called on the reader's thread after each reading.
    pub fn start(changed: impl Fn() + Send + 'static) -> Self {
        let (stop, stopped) = channel::<()>();
        let latest = Arc::new(Mutex::new(Load::default()));
        let out = latest.clone();
        let _ = std::thread::Builder::new().name("load".into()).stack_size(256 << 10).spawn(
            move || {
                let gpu = Gpu::open();
                let mut before = cpu_times();
                // Use is measured between two looks, so make the first gap short.
                let mut gap = Duration::from_millis(300);
                while stopped.recv_timeout(gap) == Err(RecvTimeoutError::Timeout) {
                    let now = cpu_times();
                    *out.lock().unwrap() = Load {
                        cpu: busy(before, now),
                        gpu: gpu.as_ref().and_then(Gpu::read),
                        ram: ram(),
                    };
                    before = now;
                    changed();
                    gap = Duration::from_secs(1);
                }
            },
        );
        Self { _stop: stop, latest }
    }

    pub fn latest(&self) -> Load {
        *self.latest.lock().unwrap()
    }
}

/// Idle and total processor time so far.
fn cpu_times() -> (u64, u64) {
    let (mut idle, mut kernel, mut user) = Default::default();
    let _ = unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) };
    let t = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    // Kernel time already includes idle time.
    (t(idle), t(kernel) + t(user))
}

fn busy(a: (u64, u64), b: (u64, u64)) -> Option<u32> {
    let (idle, total) = (b.0.checked_sub(a.0)?, b.1.checked_sub(a.1)?);
    (total > 0)
        .then(|| (100.0 * (1.0 - idle as f64 / total as f64)).clamp(0.0, 100.0).round() as u32)
}

fn ram() -> Option<u32> {
    let mut m =
        MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok().then_some(m.dwMemoryLoad)
}

struct Gpu {
    query: PDH_HQUERY,
    engines: PDH_HCOUNTER,
}

impl Gpu {
    fn open() -> Option<Self> {
        unsafe {
            let mut g = Self { query: Default::default(), engines: Default::default() };
            if PdhOpenQueryW(None, 0, &mut g.query) != 0 {
                std::mem::forget(g);
                return None;
            }
            let path = w!("\\GPU Engine(*)\\Utilization Percentage");
            if PdhAddEnglishCounterW(g.query, path, 0, &mut g.engines) != 0 {
                return None;
            }
            PdhCollectQueryData(g.query);
            Some(g)
        }
    }

    fn read(&self) -> Option<u32> {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            let (mut bytes, mut count) = (0, 0);
            PdhGetFormattedCounterArrayW(
                self.engines,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                None,
            );
            if bytes == 0 {
                return None;
            }
            // The buffer holds the items, then the names they point at.
            let mut buffer = vec![0u64; (bytes as usize).div_ceil(8)];
            let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            let done = PdhGetFormattedCounterArrayW(
                self.engines,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                Some(items),
            );
            if done != 0 {
                return None;
            }
            let items = std::slice::from_raw_parts(items, count as usize);
            Some(busiest(items.iter().filter(|i| i.FmtValue.CStatus == 0).map(|i| {
                (i.szName.to_string().unwrap_or_default(), i.FmtValue.Anonymous.doubleValue)
            })))
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

/// Windows reports each app's share of each part of the GPU. Add the apps up,
/// then take the busiest part, which is what Task Manager shows.
fn busiest(items: impl Iterator<Item = (String, f64)>) -> u32 {
    let mut parts: HashMap<String, f64> = HashMap::new();
    for (name, share) in items {
        // pid_1234_luid_0x..._phys_0_eng_3_engtype_3D
        let part = name.find("luid").map_or(name.as_str(), |i| &name[i..]);
        *parts.entry(part.to_string()).or_default() += share;
    }
    parts.values().fold(0.0, |a: f64, b| a.max(*b)).clamp(0.0, 100.0).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_adds_apps_and_takes_the_busiest_part() {
        let items = [
            ("pid_1_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 20.0),
            ("pid_2_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 14.4),
            ("pid_2_luid_0x0_0x1_phys_0_eng_1_engtype_Copy", 30.0),
        ];
        assert_eq!(busiest(items.iter().map(|(n, v)| (n.to_string(), *v))), 34);
        assert_eq!(busiest(std::iter::empty()), 0);
    }

    #[test]
    fn cpu_is_the_share_that_was_not_idle() {
        assert_eq!(busy((0, 0), (88, 100)), Some(12));
        assert_eq!(busy((5, 5), (5, 5)), None);
    }

    #[test]
    fn this_pc_has_readable_ram() {
        assert!((1..=100).contains(&ram().unwrap()));
    }
}
