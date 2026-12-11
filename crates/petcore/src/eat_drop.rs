//! 接住拖到桌寵身上的檔案、資料夾。
//!
//! 一般權限：OLE 拖放（`IDropTarget`），拖著經過時就知道，牠可以先停下來看著。
//! 系統管理員身分：Windows 不讓一般權限的檔案總管跟它講 OLE 拖放，只剩舊式的 `WM_DROPFILES`
//! （放開才收得到），要另外開三種訊息的例外才收得到。
//!
//! 只收檔案系統裡真的有的東西（拖的那一方允許「移動」）：網頁上的文字、手機裡的照片、
//! 壓縮檔裡的檔案這種只能複製的，游標顯示「不行」。

use std::cell::Cell;
use std::path::PathBuf;

use windows::Win32::Foundation::{HWND, POINTL};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_MOVE, DROPEFFECT_NONE, IDropTarget,
    IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, MSGFLT_ALLOW, WM_COPYDATA, WM_DROPFILES,
};
use windows::core::{Ref, implement};

use crate::log;

/// 舊式拖放跨權限時要放行的另一個訊息（`WM_COPYGLOBALDATA`，標頭檔沒有公開）。
const WM_COPYGLOBALDATA: u32 = 0x0049;

pub enum DropEvent {
    /// 拖著檔案經過牠（`true`）、離開了（`false`）。
    Hover(bool),
    Dropped(Vec<PathBuf>),
}

#[implement(IDropTarget)]
struct Target {
    on: Box<dyn Fn(DropEvent)>,
    accept: Cell<bool>,
}

fn files_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn files_in(data: &IDataObject) -> Vec<PathBuf> {
    unsafe {
        let Ok(mut medium) = data.GetData(&files_format()) else {
            return Vec::new();
        };
        let paths = paths_of(HDROP(medium.u.hGlobal.0));
        ReleaseStgMedium(&mut medium);
        paths
    }
}

/// 拖放的檔案清單裡的每一個路徑。
fn paths_of(drop: HDROP) -> Vec<PathBuf> {
    unsafe {
        let count = DragQueryFileW(drop, u32::MAX, None);
        (0..count)
            .filter_map(|i| {
                let len = DragQueryFileW(drop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                let got = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                (got > 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..got])))
            })
            .collect()
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let has_files = data
            .as_ref()
            .is_some_and(|d| unsafe { d.QueryGetData(&files_format()) }.is_ok());
        let movable = unsafe { (*effect).0 & DROPEFFECT_MOVE.0 != 0 };
        let ok = has_files && movable;
        self.accept.set(ok);
        unsafe {
            *effect = if ok { DROPEFFECT_MOVE } else { DROPEFFECT_NONE };
        }
        if ok {
            (self.on)(DropEvent::Hover(true));
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _keys: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        unsafe {
            *effect = if self.accept.get() {
                DROPEFFECT_MOVE
            } else {
                DROPEFFECT_NONE
            };
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        if self.accept.replace(false) {
            (self.on)(DropEvent::Hover(false));
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let accepted = self.accept.replace(false);
        // 回「複製」：回「移動」的話，檔案總管會當成柚伴已經收下、自己把原檔刪掉（不經過確認、也不進回收筒）。
        unsafe {
            *effect = if accepted {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            };
        }
        (self.on)(DropEvent::Hover(false));
        if accepted {
            let paths = data.as_ref().map(files_in).unwrap_or_default();
            if !paths.is_empty() {
                (self.on)(DropEvent::Dropped(paths));
            }
        }
        Ok(())
    }
}

/// 讓桌寵視窗接得住拖過來的檔案。`elevated`：柚伴是系統管理員身分（只能用舊式拖放）。
pub fn attach(hwnd: HWND, elevated: bool, on: Box<dyn Fn(DropEvent)>) {
    unsafe {
        if elevated {
            for msg in [WM_DROPFILES, WM_COPYDATA, WM_COPYGLOBALDATA] {
                let _ = ChangeWindowMessageFilterEx(hwnd, msg, MSGFLT_ALLOW, None);
            }
            DragAcceptFiles(hwnd, true);
            log!("eat: accepting dropped files (administrator: drop only)");
            return;
        }
        if let Err(e) = OleInitialize(None) {
            log!("eat: OLE not ready, can't accept dropped files: {e}");
            return;
        }
        let target: IDropTarget = Target {
            on,
            accept: Cell::new(false),
        }
        .into();
        match RegisterDragDrop(hwnd, &target) {
            Ok(()) => log!("eat: accepting dropped files"),
            Err(e) => log!("eat: can't accept dropped files: {e}"),
        }
    }
}

/// 舊式拖放（`WM_DROPFILES`）收到的檔案；收完把清單還給 Windows。
pub fn dropped_files(wparam: usize) -> Vec<PathBuf> {
    let drop = HDROP(wparam as *mut _);
    let paths = paths_of(drop);
    unsafe { DragFinish(drop) };
    paths
}
