//! 帶 PrintScreen 的快捷鍵改用鍵盤低階攔截接，並把那一下吞掉。
//!
//! Windows 11 預設按 PrintScreen 會打開系統的剪取工具，而它不是用 `RegisterHotKey` 登記的：
//! 柚伴照樣註冊得到，按下去兩邊都收到，系統的框選畫面蓋在柚伴的上面。
//! 低階攔截排在系統分派按鍵之前，接走的那一下吞掉，剪取工具就不會開（設定程式錄快捷鍵也靠這個，見 `hotkey_record.rs`）。
//!
//! 只在有設這種快捷鍵時才掛：掛著的時候整台電腦每個按鍵都會先經過這裡。
//! 掛在自己的執行緒：主執行緒拍螢幕、開框選畫面會忙上一百多毫秒，攔截掛在那裡的話這段時間打字會卡。
//! 接到了就對主視窗丟一個 `WM_HOTKEY`，跟 `RegisterHotKey` 的走同一條路。

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use petkit::hotkey::Hotkey;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_SNAPSHOT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, PeekMessageW,
    PostMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WM_HOTKEY, WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::log;

/// 要攔的組合與它的快捷鍵編號（`WM_HOTKEY` 帶回去的）。
static KEYS: Mutex<Vec<(i32, Hotkey)>> = Mutex::new(Vec::new());
/// 收 `WM_HOTKEY` 的主視窗。
static TARGET: AtomicIsize = AtomicIsize::new(0);
/// 掛著攔截的執行緒（0 = 沒掛）。
static THREAD: AtomicU32 = AtomicU32::new(0);

thread_local! {
    /// 按下那一下吞掉了，放開也要吞（剪取工具是放開時才開的）；按著不放的自動重複也吞。
    static SWALLOWING: Cell<bool> = const { Cell::new(false) };
}

/// 這組快捷鍵要不要靠攔截接（`RegisterHotKey` 搶不贏系統的）。
pub fn needs_hook(key: &Hotkey) -> bool {
    key.key == u32::from(VK_SNAPSHOT.0)
}

/// 換成攔這幾組；空的就把攔截拿掉。
pub fn set(target: HWND, keys: Vec<(i32, Hotkey)>) {
    TARGET.store(target.0 as isize, Ordering::SeqCst);
    let empty = keys.is_empty();
    *KEYS.lock().unwrap_or_else(|e| e.into_inner()) = keys;
    if empty {
        stop();
    } else if THREAD.load(Ordering::SeqCst) == 0 {
        start();
    }
}

fn start() {
    std::thread::spawn(|| unsafe {
        let mut msg = MSG::default();
        // 先建好訊息佇列，`stop` 才送得到 WM_QUIT。
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        let me = GetCurrentThreadId();
        THREAD.store(me, Ordering::SeqCst);
        let module = GetModuleHandleW(None).ok();
        match SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), module.map(Into::into), 0) {
            Ok(hook) => {
                log!("key hook installed");
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
                let _ = UnhookWindowsHookEx(hook);
                log!("key hook removed");
            }
            Err(e) => log!("key hook failed: {e}"),
        }
        let _ = THREAD.compare_exchange(me, 0, Ordering::SeqCst, Ordering::SeqCst);
    });
}

fn stop() {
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

/// 現在按下的這一下是哪一組攔的快捷鍵。攔截裡讀到的是這一下之前的狀態：先按著的修飾鍵看得到。
fn matching(vk: u32) -> Option<i32> {
    let pressed = Hotkey {
        ctrl: held(VK_CONTROL),
        alt: held(VK_MENU),
        shift: held(VK_SHIFT),
        win: held(VK_LWIN) || held(VK_RWIN),
        key: vk,
    };
    KEYS.lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(_, k)| *k == pressed)
        .map(|&(id, _)| id)
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let vk = unsafe { (*(lparam.0 as *const KBDLLHOOKSTRUCT)).vkCode };
        if vk == u32::from(VK_SNAPSHOT.0) {
            let message = wparam.0 as u32;
            let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
            let up = message == WM_KEYUP || message == WM_SYSKEYUP;
            if SWALLOWING.get() {
                if up {
                    SWALLOWING.set(false);
                }
                return LRESULT(1);
            }
            if down && let Some(id) = matching(vk) {
                SWALLOWING.set(true);
                let target = HWND(TARGET.load(Ordering::SeqCst) as _);
                unsafe {
                    let _ = PostMessageW(Some(target), WM_HOTKEY, WPARAM(id as usize), LPARAM(0));
                }
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}
