//! Two small windows for trying file drops: one to drag a file from, one to drop it on.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering::SeqCst};
use std::thread::JoinHandle;

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Ref, Result, implement, w};

static SOURCE: Mutex<Option<PathBuf>> = Mutex::new(None);
pub static DROPPED: Mutex<Option<String>> = Mutex::new(None);
static FROM: AtomicIsize = AtomicIsize::new(0);

#[implement(IDropTarget)]
struct Target;

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        _: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        unsafe { *effect = DROPEFFECT_COPY };
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe { *effect = DROPEFFECT_COPY };
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        Ok(())
    }
    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let want = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        unsafe {
            *effect = DROPEFFECT_COPY;
            let mut medium = data.ok()?.GetData(&want)?;
            let mut name = [0u16; 1024];
            let n = DragQueryFileW(HDROP(medium.u.hGlobal.0), 0, Some(&mut name)) as usize;
            *DROPPED.lock().unwrap() = Some(String::from_utf16_lossy(&name[..n]));
            ReleaseStgMedium(&mut medium);
        }
        Ok(())
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_LBUTTONDOWN && h.0 as isize == FROM.load(SeqCst) {
        let file = SOURCE.lock().unwrap().clone();
        let _ = float::drop::drag_out(h, &[file.expect("a file to drag")]);
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

/// Show both windows, 200 x 120 each. They run on their own thread, as dragging needs.
pub fn show(file: PathBuf, from: POINT, to: POINT) -> JoinHandle<()> {
    *SOURCE.lock().unwrap() = Some(file);
    std::thread::spawn(move || unsafe {
        OleInitialize(None).unwrap();
        let instance: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let class = w!("FloatProbeDrag");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            lpszClassName: class,
            ..Default::default()
        });
        let make = |at: POINT| {
            let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
            let style = WS_POPUP | WS_VISIBLE;
            let on = Some(instance);
            CreateWindowExW(ex, class, class, style, at.x, at.y, 200, 120, None, None, on, None)
                .unwrap()
        };
        FROM.store(make(from).0 as isize, SeqCst);
        let target: IDropTarget = Target.into();
        RegisterDragDrop(make(to), &target).unwrap();
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    })
}
