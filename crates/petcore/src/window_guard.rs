//! 工作區剛開好、搬到定位的視窗：程式自己跳回它上次的位置（有的一出現就跳，有的過好幾秒）就搬回來，
//! 使用者一碰它（拖、拉、點進去用）就不再管。
//!
//! 看的是 Windows 的視窗事件（位置變了才通知），不是定時去看：只掛在被看著的那幾支程式上。
//! 「使用者碰過」＝ 它在前景、到前景之後有輸入、而且滑鼠在它上面（點進去用、按標題列的放大鈕）；
//! 或搬動的當下有人在拖它、按著 Win 鍵（Win+方向鍵貼齊）。
//! 程式自己搶到前景時，使用者在別處移動滑鼠不算 —— 只看「有沒有輸入」的話，這種情況一下就被當成碰過了（實測）。

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::Entry as Slot;

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO, VK_LWIN, VK_RWIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, GA_ROOTOWNER,
    GUI_INMOVESIZE, GUITHREADINFO, GetAncestor, GetCursorPos, GetForegroundWindow,
    GetGUIThreadInfo, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
    IsZoomed, OBJID_WINDOW, SW_MAXIMIZE, ShowWindow, WINEVENT_OUTOFCONTEXT,
};

use petkit::workspace::WindowState;

use crate::log;
use crate::window_restore::{self, Entry, Placed};

/// 程式一直跟我們搶（搬回來又跑走）就放棄，不要無止盡地來回。
const MAX_PUT_BACKS: u32 = 5;

/// 一個視窗該在的位置。
#[derive(Clone)]
pub struct Target {
    pub entry: Entry,
    pub state: WindowState,
}

/// 搬到 `target`，要最大化的再放大；要縮小的縮著搬（已經縮小的不會先跳出來）。
pub fn place(hwnd: HWND, target: &Target) -> Placed {
    if target.state == WindowState::Minimized {
        return window_restore::place_minimized(hwnd, &target.entry);
    }
    let placed = window_restore::place(hwnd, &target.entry);
    if target.state == WindowState::Maximized && !matches!(placed, Placed::Denied) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
        }
    }
    placed
}

/// 開始看著一個已經搬好的視窗。縮小的不看：使用者從工作列點開它時滑鼠在工作列上，
/// 認不出是使用者打開的，會被當成程式自己跳出來、又縮回去。
pub fn watch(hwnd: HWND, target: Target) {
    if target.state == WindowState::Minimized {
        return;
    }
    GUARD.with_borrow_mut(|g| g.watch(hwnd, target));
}

/// 每秒一次：視窗關了、或使用者動過了，就不再看。
pub fn tick() {
    GUARD.with_borrow_mut(|g| g.tick());
}

/// 全部不看了（功能關掉時）。
pub fn clear() {
    GUARD.with_borrow_mut(|g| {
        g.windows.clear();
        g.unhook_unused();
    });
}

type Rect = (i32, i32, i32, i32);

/// 視窗現在的樣子。
#[derive(Clone, Copy, PartialEq, Debug)]
enum Seen {
    /// 縮小或藏起來了（縮到系統匣這類）：不跟它搶。
    Hidden,
    Maximized,
    Normal(Rect),
}

/// 程式自己把視窗搬走了嗎（`home`：我們上次搬好之後它實際停的位置 —— 比的是實際停的地方，
/// 不是記下的位置：視窗有最小尺寸、換到不同縮放的螢幕時，搬過去不會剛好等於記下的數字）。
fn drifted(seen: Seen, home: Rect, state: WindowState) -> bool {
    match seen {
        Seen::Hidden => false,
        Seen::Maximized => state != WindowState::Maximized,
        Seen::Normal(r) => state != WindowState::Normal || r != home,
    }
}

struct Guarded {
    hwnd: isize,
    pid: u32,
    target: Target,
    home: Rect,
    put_backs: u32,
}

#[derive(Default)]
struct Guard {
    windows: Vec<Guarded>,
    /// 每支被看著的程式一個「位置變了」的事件。
    hooks: HashMap<u32, HWINEVENTHOOK>,
    foreground_hook: Option<HWINEVENTHOOK>,
    /// 目前在前景的視窗，和它到前景的時間（`GetTickCount` 毫秒）。
    foreground: (isize, u32),
    /// 正在搬：自己搬造成的位置事件不算。
    busy: bool,
}

thread_local! {
    static GUARD: RefCell<Guard> = RefCell::new(Guard::default());
}

impl Guard {
    fn watch(&mut self, hwnd: HWND, target: Target) {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0 {
            return;
        }
        if let Slot::Vacant(slot) = self.hooks.entry(pid) {
            let hook = unsafe {
                SetWinEventHook(
                    EVENT_OBJECT_LOCATIONCHANGE,
                    EVENT_OBJECT_LOCATIONCHANGE,
                    None,
                    Some(on_event),
                    pid,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                )
            };
            if hook.is_invalid() {
                log!("guard: hook for pid {pid} failed");
                return;
            }
            slot.insert(hook);
        }
        if self.foreground_hook.is_none() {
            let hook = unsafe {
                SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(on_event),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                )
            };
            if !hook.is_invalid() {
                self.foreground_hook = Some(hook);
            }
            self.foreground = (unsafe { GetForegroundWindow() }.0 as isize, unsafe {
                GetTickCount()
            });
        }
        let hwnd = hwnd.0 as isize;
        self.windows.retain(|w| w.hwnd != hwnd);
        self.windows.push(Guarded {
            hwnd,
            pid,
            target,
            home: rect_of(hwnd),
            put_backs: 0,
        });
    }

    fn tick(&mut self) {
        if self.windows.is_empty() {
            return;
        }
        let input = last_input();
        let foreground = self.foreground;
        self.windows.retain(|w| {
            let alive = unsafe { IsWindow(Some(HWND(w.hwnd as _))) }.as_bool();
            alive && !touched(w.hwnd, foreground, input)
        });
        self.unhook_unused();
    }

    fn unhook_unused(&mut self) {
        let windows = &self.windows;
        self.hooks.retain(|pid, hook| {
            let used = windows.iter().any(|w| w.pid == *pid);
            if !used {
                unsafe {
                    let _ = UnhookWinEvent(*hook);
                }
            }
            used
        });
        if self.windows.is_empty()
            && let Some(hook) = self.foreground_hook.take()
        {
            unsafe {
                let _ = UnhookWinEvent(hook);
            }
        }
    }

    /// 被看著的視窗位置變了：要搬回去就回傳該在的位置。
    fn moved(&mut self, hwnd: isize) -> Option<Target> {
        if self.busy {
            return None;
        }
        let i = self.windows.iter().position(|w| w.hwnd == hwnd)?;
        if touched(hwnd, self.foreground, last_input()) || user_moving(hwnd) {
            self.windows.remove(i);
            return None;
        }
        let w = &mut self.windows[i];
        if !drifted(seen(hwnd), w.home, w.target.state) {
            return None;
        }
        w.put_backs += 1;
        if w.put_backs > MAX_PUT_BACKS {
            log!(
                "guard: '{}' keeps moving itself, leaving it",
                w.target.entry.title
            );
            self.windows.remove(i);
            return None;
        }
        log!(
            "guard: '{}' moved itself, putting it back",
            w.target.entry.title
        );
        self.busy = true;
        Some(w.target.clone())
    }

    fn settled(&mut self, hwnd: isize) {
        self.busy = false;
        if let Some(w) = self.windows.iter_mut().find(|w| w.hwnd == hwnd) {
            w.home = rect_of(hwnd);
        }
    }
}

unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    time: u32,
) {
    if object != OBJID_WINDOW.0 || child != CHILDID_SELF as i32 {
        return;
    }
    let hwnd_id = hwnd.0 as isize;
    // 搬視窗時 Windows 會等那支程式回應，這段時間可能又收到事件：借不到就略過這一個。
    let target = GUARD.with(|g| {
        let mut g = g.try_borrow_mut().ok()?;
        if event == EVENT_SYSTEM_FOREGROUND {
            g.foreground = (hwnd_id, time);
            return None;
        }
        g.moved(hwnd_id)
    });
    if let Some(target) = target {
        place(hwnd, &target);
        GUARD.with(|g| {
            if let Ok(mut g) = g.try_borrow_mut() {
                g.settled(hwnd_id);
            }
        });
    }
}

/// 使用者在用它：它在前景、到前景之後有輸入、滑鼠在它上面（`foreground`：誰在前景、從什麼時候開始）。
fn touched(hwnd: isize, foreground: (isize, u32), last_input: u32) -> bool {
    let (fg, since) = foreground;
    let root = unsafe { GetAncestor(HWND(fg as _), GA_ROOTOWNER) }.0 as isize;
    (fg == hwnd || root == hwnd) && (last_input.wrapping_sub(since) as i32) > 0 && cursor_over(hwnd)
}

/// 正在被使用者拖、拉（`GUI_INMOVESIZE`），或按著 Win 鍵（Win+方向鍵貼齊）。
fn user_moving(hwnd: isize) -> bool {
    let h = HWND(hwnd as _);
    let thread = unsafe { GetWindowThreadProcessId(h, None) };
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let dragging = unsafe { GetGUIThreadInfo(thread, &mut info) }.is_ok()
        && info.flags.contains(GUI_INMOVESIZE);
    let held = |vk: u16| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0;
    dragging || held(VK_LWIN.0) || held(VK_RWIN.0)
}

fn cursor_over(hwnd: isize) -> bool {
    let mut p = POINT::default();
    if unsafe { GetCursorPos(&mut p) }.is_err() {
        return false;
    }
    let (x, y, w, h) = rect_of(hwnd);
    p.x >= x && p.x < x + w && p.y >= y && p.y < y + h
}

fn last_input() -> u32 {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    unsafe {
        let _ = GetLastInputInfo(&mut info);
    }
    info.dwTime
}

fn seen(hwnd: isize) -> Seen {
    let h = HWND(hwnd as _);
    unsafe {
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            Seen::Hidden
        } else if IsZoomed(h).as_bool() {
            Seen::Maximized
        } else {
            Seen::Normal(rect_of(hwnd))
        }
    }
}

fn rect_of(hwnd: isize) -> Rect {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(HWND(hwnd as _), &mut r);
    }
    (r.left, r.top, r.right - r.left, r.bottom - r.top)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_window_the_program_moved_is_put_back() {
        use WindowState::{Maximized, Normal};
        let home = (100, 100, 800, 600);
        assert!(!drifted(Seen::Normal(home), home, Normal));
        assert!(drifted(Seen::Normal((900, 400, 800, 600)), home, Normal));
        assert!(drifted(Seen::Maximized, home, Normal), "maximized itself");
        assert!(!drifted(Seen::Maximized, home, Maximized));
        assert!(
            drifted(Seen::Normal(home), home, Maximized),
            "un-maximized itself"
        );
        assert!(
            !drifted(Seen::Hidden, home, Normal),
            "minimizing to the tray is left alone"
        );
    }
}
