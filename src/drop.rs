//! Files dragged onto the notch and back out of it.
//!
//! Float remembers where a file is. It never copies, moves or opens one, and dragging
//! out only offers a copy or a link, so nothing can go missing.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use windows::Win32::Foundation::{HWND, POINTL};
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IBindCtx, IDataObject, TYMED_HGLOBAL,
};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, Ref, Result, implement};

use crate::app;

#[implement(IDropTarget)]
struct Target {
    /// The drag that is over the notch has files in it that Float can keep.
    wanted: AtomicBool,
}

/// Let files be dropped on a window. Needs `OleInitialize` first.
pub fn accept(hwnd: HWND) -> Result<()> {
    let target: IDropTarget = Target { wanted: AtomicBool::new(false) }.into();
    unsafe { RegisterDragDrop(hwnd, &target) }
}

impl Target_Impl {
    fn answer(&self, effect: *mut DROPEFFECT) {
        // Never a move: the app the file came from would delete its own copy.
        let offered = unsafe { *effect };
        let take = [DROPEFFECT_LINK, DROPEFFECT_COPY].into_iter().find(|e| offered.contains(*e));
        let take = take.filter(|_| self.wanted.load(Relaxed)).unwrap_or(DROPEFFECT_NONE);
        unsafe { *effect = take };
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let files = files(data.ok()?);
        self.wanted.store(!files.is_empty() && app::drag_enter(&files), Relaxed);
        self.answer(effect);
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.answer(effect);
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if self.wanted.swap(false, Relaxed) {
            app::drag_leave();
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.answer(effect);
        if self.wanted.swap(false, Relaxed) {
            app::drag_drop(files(data.ok()?));
        }
        Ok(())
    }
}

/// The files in a drag. Empty for text, pictures from a web page and so on.
fn files(data: &IDataObject) -> Vec<PathBuf> {
    let want = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    unsafe {
        let Ok(mut medium) = data.GetData(&want) else { return Vec::new() };
        let list = HDROP(medium.u.hGlobal.0);
        let out = (0..DragQueryFileW(list, u32::MAX, None))
            .map(|i| {
                let mut name = vec![0; DragQueryFileW(list, i, None) as usize + 1];
                let n = DragQueryFileW(list, i, Some(&mut name)) as usize;
                PathBuf::from(OsString::from_wide(&name[..n]))
            })
            .collect();
        ReleaseStgMedium(&mut medium);
        out
    }
}

/// Drag files out of a window. Returns once they are let go, with true if something
/// took them. Runs its own message loop, so it must not hold the app.
pub fn drag_out(hwnd: HWND, files: &[PathBuf]) -> Result<bool> {
    unsafe {
        let ids: Vec<_> = files
            .iter()
            .map(|f| ILCreateFromPathW(&HSTRING::from(f.as_os_str())).cast_const())
            .filter(|id| !id.is_null())
            .collect();
        let data = SHCreateShellItemArrayFromIDLists(&ids)
            .and_then(|a| a.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject));
        ids.iter().for_each(|id| ILFree(Some(*id)));
        let allowed = DROPEFFECT_COPY | DROPEFFECT_LINK;
        Ok(SHDoDragDrop(Some(hwnd), &data?, None::<&IDropSource>, allowed)? != DROPEFFECT_NONE)
    }
}
