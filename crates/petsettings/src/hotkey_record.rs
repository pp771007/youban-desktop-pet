//! 錄快捷鍵：在這段時間掛一個鍵盤低階攔截，按下的組合由這裡接走，畫面收到 `RECORDED`。
//!
//! 不在網頁裡聽 keydown：已經被別的程式（或柚伴自己）註冊走的組合，Windows 直接交給那個程式，
//! 網頁根本收不到 —— 偏偏那正是最需要說「被用走了」的情況。低階攔截排在系統分派快捷鍵之前，
//! 接走的按鍵吞掉，所以也不會觸發佔著它的那個程式。
//!
//! 只在設定視窗在最前面時接：切到別的視窗打字不受影響，畫面也會在失去焦點時停止錄。
//!
//! 設定程式要關掉 Tauri 的原始輸入（`main.rs` 的 `device_event_filter`）：同一個程式登記了原始輸入的話，
//! Windows 不會呼叫它的低階攔截 —— 掛得上去、不報錯，就是一個鍵都收不到。

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU32, Ordering};

use petkit::hotkey::{self, Hotkey};
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_LCONTROL, VK_LMENU,
    VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, HC_ACTION,
    KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, PeekMessageW, PostQuitMessage, PostThreadMessageW,
    SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_QUIT,
    WM_SYSKEYDOWN, WM_SYSKEYUP,
};

/// 錄到了（`Recorded`）。
pub const RECORDED: &str = "hotkey-recorded";

/// 沒有對應任何按鍵的虛擬鍵碼：按著 Win 錄到組合時補按一下，放開 Win 才不會跳出開始選單
/// （開始選單看到 Win 單獨按下又放開就會打開，中間那個鍵被這裡吞掉了）。
const VK_UNASSIGNED: u16 = 0xE8;

const MODIFIERS: [VIRTUAL_KEY; 11] = [
    VK_CONTROL,
    VK_LCONTROL,
    VK_RCONTROL,
    VK_MENU,
    VK_LMENU,
    VK_RMENU,
    VK_SHIFT,
    VK_LSHIFT,
    VK_RSHIFT,
    VK_LWIN,
    VK_RWIN,
];

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Recorded {
    /// 單按 Esc：不錄了。
    Cancel,
    /// 不能當快捷鍵的鍵。
    Bad,
    /// 錄到的組合（`Ctrl+Shift+A` 這種寫法）；能不能用另外問 `check_hotkey`。
    Key { text: String },
}

/// 正在錄的那條執行緒（0 = 沒在錄）。
static THREAD: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static APP: RefCell<Option<AppHandle>> = const { RefCell::new(None) };
    /// 已經錄到了，等那個鍵放開（放開也吞掉，PrintScreen 這類放開時才動作的鍵才不會觸發）。
    static WAIT_UP: Cell<Option<u32>> = const { Cell::new(None) };
}

pub fn start(app: AppHandle) {
    stop();
    std::thread::spawn(move || unsafe {
        let mut msg = MSG::default();
        // 先建好訊息佇列，`stop` 才送得到 WM_QUIT。
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        let me = GetCurrentThreadId();
        THREAD.store(me, Ordering::SeqCst);
        APP.with(|a| *a.borrow_mut() = Some(app));
        let module = GetModuleHandleW(None).ok();
        match SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), module.map(Into::into), 0) {
            Ok(hook) => {
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
                let _ = UnhookWindowsHookEx(hook);
            }
            Err(e) => eprintln!("hotkey record hook failed: {e}"),
        }
        let _ = THREAD.compare_exchange(me, 0, Ordering::SeqCst, Ordering::SeqCst);
    });
}

pub fn stop() {
    let thread = THREAD.swap(0, Ordering::SeqCst);
    if thread != 0 {
        unsafe {
            let _ = PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

fn held(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk.0.into()) < 0 }
}

fn own_foreground() -> bool {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        pid == GetCurrentProcessId()
    }
}

fn recorded(vk: u32) -> Recorded {
    // 攔截裡讀到的是這一下之前的狀態：先按著的修飾鍵看得到。
    let key = Hotkey {
        ctrl: held(VK_CONTROL),
        alt: held(VK_MENU),
        shift: held(VK_SHIFT),
        win: held(VK_LWIN) || held(VK_RWIN),
        key: vk,
    };
    let plain = !(key.ctrl || key.alt || key.shift || key.win);
    if plain && vk == u32::from(VK_ESCAPE.0) {
        Recorded::Cancel
    } else if hotkey::key_name(vk).is_none() {
        Recorded::Bad
    } else {
        if key.win {
            tap_unassigned();
        }
        Recorded::Key {
            text: key.to_string(),
        }
    }
}

fn tap_unassigned() {
    let input = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(VK_UNASSIGNED),
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let inputs = [input(KEYBD_EVENT_FLAGS(0)), input(KEYEVENTF_KEYUP)];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let vk = unsafe { (*(lparam.0 as *const KBDLLHOOKSTRUCT)).vkCode };
        let message = wparam.0 as u32;
        let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
        let up = message == WM_KEYUP || message == WM_SYSKEYUP;
        match WAIT_UP.get() {
            Some(waiting) if up && vk == waiting => {
                unsafe { PostQuitMessage(0) };
                return LRESULT(1);
            }
            Some(_) => {}
            None if down
                && vk != u32::from(VK_UNASSIGNED)
                && !MODIFIERS.iter().any(|m| u32::from(m.0) == vk)
                && own_foreground() =>
            {
                let result = recorded(vk);
                APP.with(|a| {
                    if let Some(app) = a.borrow().as_ref() {
                        let _ = app.emit(RECORDED, result);
                    }
                });
                WAIT_UP.set(Some(vk));
                return LRESULT(1);
            }
            None => {}
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}
