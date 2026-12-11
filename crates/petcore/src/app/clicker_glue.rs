//! 連點接進核心：按快捷鍵、點不到系統管理員開的視窗時跳的框、用系統管理員身分重開柚伴。

use super::*;
use crate::elevation;

/// 「點不到系統管理員開的視窗」那個框的 key：點底下的鈕用系統管理員身分重開柚伴。
pub(super) const CLICKER_ELEVATE_KEY: &str = "clicker-elevate";

impl App {
    pub(super) fn clicker_hotkey(&mut self) {
        // 要停的時候不用看：正在點的本來就點得到。
        let blocked = !self.clicker.running()
            && !elevation::is_elevated()
            && elevation::window_elevated(unsafe { GetForegroundWindow() });
        if blocked {
            log!("clicker: foreground window runs as administrator");
            self.enqueue_reply(
                "core",
                CLICKER_ELEVATE_KEY.into(),
                crate::clicker::blocked_card(),
            );
            return;
        }
        self.clicker
            .start(crate::clicker::Plan::from_config(&self.config));
    }

    pub(super) fn clicker_stop_hotkey(&self) {
        self.clicker.stop();
    }

    /// UAC 要等使用者按完：放到別的執行緒，桌寵照樣會動；新的開好了才結束這一隻（新的會等這隻結束再接手）。
    pub(super) fn relaunch_elevated(&self) {
        let hwnd = self.hwnd.0 as isize;
        std::thread::spawn(move || match elevation::relaunch() {
            Ok(()) => {
                log!("relaunched as administrator");
                unsafe {
                    let _ =
                        PostMessageW(Some(HWND(hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            Err(e) => log!("relaunch as administrator not done: {e}"),
        });
    }
}
