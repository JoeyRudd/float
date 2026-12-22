//! The small piece of memory Float shares with the layer: a finished picture of the
//! number, and where it goes. The layer trusts none of it.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::*, fence};

pub const MAX_W: usize = 160;
pub const MAX_H: usize = 96;
const MAGIC: u32 = 0x464c_5431;
/// Without news from Float for this long, it was closed or got stuck.
const STALE_MS: u64 = 3000;

#[repr(C)]
struct Page {
    magic: AtomicU32,
    /// Odd while Float is writing.
    turn: AtomicU32,
    /// Milliseconds since Windows started, at the last sign of life.
    beat: AtomicU64,
    /// The one game this is for. 0 means show nothing.
    pid: AtomicU32,
    width: AtomicU32,
    height: AtomicU32,
    /// From the top, and from the left or right edge, in pixels.
    top: AtomicU32,
    side: AtomicU32,
    right: AtomicU32,
    /// 0xAARRGGBB, row by row.
    pixels: [AtomicU32; MAX_W * MAX_H],
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub top: u32,
    pub side: u32,
    pub right: bool,
    pub pixels: Vec<u32>,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileMappingW(
        f: isize,
        sa: *const c_void,
        p: u32,
        hi: u32,
        lo: u32,
        n: *const u16,
    ) -> isize;
    fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> isize;
    fn MapViewOfFile(h: isize, access: u32, hi: u32, lo: u32, size: usize) -> *mut c_void;
    fn UnmapViewOfFile(p: *const c_void) -> i32;
    fn CloseHandle(h: isize) -> i32;
    fn GetTickCount64() -> u64;
}

pub struct Shared {
    handle: isize,
    page: *const Page,
}

// Everything in the page is atomic.
unsafe impl Send for Shared {}

impl Drop for Shared {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.page.cast());
            CloseHandle(self.handle);
        }
    }
}

/// A mark a game leaves while the layer can draw in it.
pub fn sign(pid: u32) -> String {
    format!("Local\\Float.Fps.{pid}")
}

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain(Some(0)).collect()
}

impl Shared {
    pub const NAME: &str = "Local\\Float.Fps";

    /// For the side that draws the picture.
    pub fn create(name: &str) -> Option<Self> {
        let size = size_of::<Page>() as u32;
        let h =
            unsafe { CreateFileMappingW(-1, std::ptr::null(), 4, 0, size, wide(name).as_ptr()) };
        let new = Self::map(h, 6)?;
        new.page().magic.store(MAGIC, Release);
        Some(new)
    }

    /// For the side that shows it. Can only read.
    pub fn open(name: &str) -> Option<Self> {
        Self::map(unsafe { OpenFileMappingW(4, 0, wide(name).as_ptr()) }, 4)
    }

    fn map(handle: isize, access: u32) -> Option<Self> {
        if handle == 0 {
            return None;
        }
        let page = unsafe { MapViewOfFile(handle, access, 0, 0, size_of::<Page>()) };
        if page.is_null() {
            unsafe { CloseHandle(handle) };
            return None;
        }
        Some(Self { handle, page: page.cast() })
    }

    fn page(&self) -> &Page {
        unsafe { &*self.page }
    }

    /// Say that Float is still there and the picture still counts.
    pub fn beat(&self) {
        self.page().beat.store(unsafe { GetTickCount64() }, Release);
    }

    pub fn write(&self, pid: u32, p: &Picture) {
        let to = self.page();
        let fits = p.width as usize <= MAX_W
            && p.height as usize <= MAX_H
            && p.pixels.len() == (p.width * p.height) as usize;
        let turn = to.turn.load(Relaxed) | 1;
        to.turn.store(turn, Relaxed);
        fence(Release);
        to.pid.store(if fits { pid } else { 0 }, Relaxed);
        if fits {
            to.width.store(p.width, Relaxed);
            to.height.store(p.height, Relaxed);
            to.top.store(p.top, Relaxed);
            to.side.store(p.side, Relaxed);
            to.right.store(p.right as u32, Relaxed);
            for (to, from) in to.pixels.iter().zip(&p.pixels) {
                to.store(*from, Relaxed);
            }
        }
        to.turn.store(turn.wrapping_add(1), Release);
        self.beat();
    }

    /// Changes whenever the picture does. `None` while there is nothing to show.
    pub fn turn(&self, pid: u32) -> Option<u32> {
        let p = self.page();
        let turn = p.turn.load(Acquire);
        let age = unsafe { GetTickCount64() }.saturating_sub(p.beat.load(Acquire));
        let ours = p.magic.load(Acquire) == MAGIC && p.pid.load(Relaxed) == pid;
        (ours && turn.is_multiple_of(2) && age < STALE_MS).then_some(turn)
    }

    /// Whether there is nothing to show, rather than Float just being busy writing.
    pub fn quiet(&self, pid: u32) -> bool {
        self.page().turn.load(Acquire).is_multiple_of(2) && self.turn(pid).is_none()
    }

    /// The picture, unless Float was just writing it.
    pub fn read(&self, turn: u32) -> Option<Picture> {
        let p = self.page();
        let (width, height) = (p.width.load(Relaxed), p.height.load(Relaxed));
        if width == 0 || height == 0 || width as usize > MAX_W || height as usize > MAX_H {
            return None;
        }
        let n = (width * height) as usize;
        let out = Picture {
            width,
            height,
            top: p.top.load(Relaxed),
            side: p.side.load(Relaxed),
            right: p.right.load(Relaxed) != 0,
            pixels: p.pixels[..n].iter().map(|v| v.load(Relaxed)).collect(),
        };
        fence(Acquire);
        (p.turn.load(Relaxed) == turn).then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hands_over_a_picture() {
        let name = "Local\\Float.Fps.Test";
        let (from, to) = (Shared::create(name).unwrap(), Shared::open(name).unwrap());
        assert_eq!(to.turn(7), None);
        let p = Picture { width: 2, height: 1, top: 3, side: 4, right: true, pixels: vec![5, 6] };
        from.write(7, &p);
        let turn = to.turn(7).unwrap();
        assert_eq!(to.read(turn), Some(p.clone()));
        // Not for other games.
        assert_eq!(to.turn(8), None);
        // Too big, or not what it says.
        from.write(7, &Picture { width: 9000, ..p.clone() });
        assert_eq!(to.turn(7), None);
        from.write(7, &Picture { height: 2, ..p });
        assert_eq!(to.turn(7), None);
    }
}
