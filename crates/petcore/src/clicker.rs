//! 連點：按一下快捷鍵，在滑鼠游標現在的位置連點。
//!
//! 點擊用 `mouse_event` 送進系統的輸入佇列，跟真的滑鼠走同一條路。讀原始輸入（Raw Input）的遊戲
//! （Unreal 引擎做的多半是）不看寄給視窗的 `WM_LBUTTONDOWN`，只認這種。按下、放開之間不等，
//! 「點固定次數」也一口氣點完：遊戲裡連續放東西時就是要這麼快。
//!
//! 「一直點」只點按下快捷鍵時正在用的那個視窗：切到別的視窗、或滑鼠移出那個視窗就暫停，回來就繼續
//! （點擊落在滑鼠所在的位置，只看前景是哪個視窗的話，滑鼠移到另一個螢幕還是會點下去）。
//!
//! 點在另一條執行緒上，不卡住桌寵的畫面。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use petkit::config::{ClickerButton, ClickerMode, Config};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    mouse_event,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetCursorPos, GetForegroundWindow, WindowFromPoint,
};

/// 等修飾鍵放開時多久看一次。
const MODIFIER_POLL: Duration = Duration::from_millis(10);

/// 這次按快捷鍵要怎麼點（從設定取出來，帶進點擊的執行緒）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    pub button: ClickerButton,
    pub mode: ClickerMode,
    pub count: u32,
    pub rate: u32,
}

impl Plan {
    pub fn from_config(c: &Config) -> Self {
        Self {
            button: c.clicker_button,
            mode: c.clicker_mode,
            count: c.clicker_count(),
            rate: c.clicker_rate(),
        }
    }
}

type Sender = dyn Fn(ClickerButton) + Send + Sync;
/// 視窗代號（`HWND` 的值；`HWND` 本身不能跨執行緒帶）。
type Window = isize;

pub struct Clicker {
    /// 有一輪正在點：「點固定次數」時再按快捷鍵不疊第二輪，「一直點」時再按 = 停。
    busy: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    repeating: Arc<AtomicBool>,
    /// 「一直點」離開了要點的那個視窗，先停著。
    paused: Arc<AtomicBool>,
    send: Arc<Sender>,
    held: Arc<dyn Fn() -> bool + Send + Sync>,
    /// 現在正在用的視窗（按下快捷鍵時記下來，就是要點的那個）。
    foreground: Arc<dyn Fn() -> Window + Send + Sync>,
    /// 現在點下去會不會落在這個視窗上。
    on: Arc<dyn Fn(Window) -> bool + Send + Sync>,
}

impl Default for Clicker {
    fn default() -> Self {
        Self::with_sender(click)
    }
}

impl Clicker {
    fn with_sender(send: impl Fn(ClickerButton) + Send + Sync + 'static) -> Self {
        Self {
            busy: Arc::new(AtomicBool::new(false)),
            stop: Arc::new(AtomicBool::new(false)),
            repeating: Arc::new(AtomicBool::new(false)),
            paused: Arc::new(AtomicBool::new(false)),
            send: Arc::new(send),
            held: Arc::new(modifiers_held),
            foreground: Arc::new(foreground_window),
            on: Arc::new(lands_on),
        }
    }

    /// 有一輪正在點（再按快捷鍵是停，不是開始）。
    pub fn running(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    /// 按了快捷鍵。
    pub fn trigger(&self, plan: Plan) {
        if self.busy.load(Ordering::SeqCst) {
            if plan.mode == ClickerMode::Repeat {
                self.stop();
            }
            return;
        }
        self.busy.store(true, Ordering::SeqCst);
        self.stop.store(false, Ordering::SeqCst);
        let (busy, stop, send, held) = (
            self.busy.clone(),
            self.stop.clone(),
            self.send.clone(),
            self.held.clone(),
        );
        let (repeating, paused, on) =
            (self.repeating.clone(), self.paused.clone(), self.on.clone());
        let target = (self.foreground)();
        std::thread::spawn(move || {
            while held() && !stop.load(Ordering::SeqCst) {
                std::thread::sleep(MODIFIER_POLL);
            }
            match plan.mode {
                ClickerMode::Burst => {
                    for _ in 0..plan.count {
                        if stop.load(Ordering::SeqCst) {
                            break;
                        }
                        send(plan.button);
                    }
                }
                ClickerMode::Repeat => {
                    repeating.store(true, Ordering::SeqCst);
                    let gap = Duration::from_secs(1) / plan.rate.max(1);
                    while !stop.load(Ordering::SeqCst) {
                        let here = on(target);
                        paused.store(!here, Ordering::SeqCst);
                        if here {
                            send(plan.button);
                        }
                        std::thread::sleep(gap);
                    }
                    repeating.store(false, Ordering::SeqCst);
                    paused.store(false, Ordering::SeqCst);
                }
            }
            busy.store(false, Ordering::SeqCst);
        });
    }

    /// 正在點的停下來（功能關掉、設定改了、鎖定螢幕）。
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    /// 正在「一直點」：桌寵頭上要標出來，忘了關的話看得到。
    pub fn repeating(&self) -> bool {
        self.repeating.load(Ordering::SeqCst)
    }

    /// 「一直點」中但離開了那個視窗，先停著。
    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }
}

/// 現在在用的視窗（最外層那個：對話框、子視窗都算在它的主視窗上）。
fn foreground_window() -> Window {
    unsafe { GetAncestor(GetForegroundWindow(), GA_ROOT).0 as Window }
}

/// 點下去會落在 `target` 上：它還是前景，而且滑鼠在它上面。按下快捷鍵時沒有前景視窗的話不管。
fn lands_on(target: Window) -> bool {
    if target == 0 {
        return true;
    }
    if foreground_window() != target {
        return false;
    }
    let mut at = POINT::default();
    if unsafe { GetCursorPos(&mut at) }.is_err() {
        return false;
    }
    unsafe { GetAncestor(WindowFromPoint(at), GA_ROOT).0 as Window == target }
}

/// 連點點不到系統管理員開的視窗時跳的框：底下一顆鈕用系統管理員身分重開柚伴。
pub fn blocked_card() -> crate::bubble::Card {
    crate::bubble::Card::Info {
        title: "這個視窗我點不到耶～".into(),
        detail: Some("它是用系統管理員身分開的".into()),
        tone: crate::bubble::Tone::Warning,
        link: Some("用系統管理員身分重開我".into()),
    }
}

/// 設定改了之後，正在點的要不要停：功能關掉、點法改了，照舊的設定點下去不對。
/// 快捷鍵換了或清掉也停：還在點的話，已經沒有鍵能叫它停。
pub fn must_stop(old: &Config, new: &Config) -> bool {
    !new.features.clicker
        || Plan::from_config(old) != Plan::from_config(new)
        || old.clicker_key != new.clicker_key
}

/// Ctrl、Alt、Shift、Win 有沒有按著：快捷鍵帶這些鍵時，手還壓著就點，送出去的會是 Ctrl＋點擊。
fn modifiers_held() -> bool {
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .iter()
        .any(|vk| unsafe { GetAsyncKeyState(i32::from(vk.0)) } < 0)
}

/// 點一下：按下、放開各送一次，中間不等。
fn click(button: ClickerButton) {
    let (down, up): (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS) = match button {
        ClickerButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        ClickerButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
    };
    unsafe {
        mouse_event(down, 0, 0, 0, 0);
        mouse_event(up, 0, 0, 0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;
    use std::time::Instant;

    fn counting(delay: Duration) -> (Clicker, Arc<AtomicU32>) {
        let n = Arc::new(AtomicU32::new(0));
        let seen = n.clone();
        let clicker = Clicker {
            held: Arc::new(|| false),
            foreground: Arc::new(|| 0),
            on: Arc::new(|_| true),
            ..Clicker::with_sender(move |_| {
                seen.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(delay);
            })
        };
        (clicker, n)
    }

    fn wait_idle(c: &Clicker) {
        let start = Instant::now();
        while c.busy.load(Ordering::SeqCst) {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "clicker never finished"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    const BURST: Plan = Plan {
        button: ClickerButton::Left,
        mode: ClickerMode::Burst,
        count: 10,
        rate: 10,
    };
    const REPEAT: Plan = Plan {
        mode: ClickerMode::Repeat,
        rate: 20,
        ..BURST
    };

    #[test]
    fn burst_clicks_the_set_count_and_a_second_press_meanwhile_is_ignored() {
        let (c, n) = counting(Duration::from_millis(10));
        c.trigger(BURST);
        c.trigger(BURST);
        wait_idle(&c);
        assert_eq!(n.load(Ordering::SeqCst), 10);
        c.trigger(BURST);
        wait_idle(&c);
        assert_eq!(
            n.load(Ordering::SeqCst),
            20,
            "next press after it finished clicks again"
        );
    }

    #[test]
    fn repeat_keeps_clicking_until_pressed_again() {
        let (c, n) = counting(Duration::ZERO);
        c.trigger(REPEAT);
        std::thread::sleep(Duration::from_millis(300));
        c.trigger(REPEAT);
        wait_idle(&c);
        let clicked = n.load(Ordering::SeqCst);
        assert!(
            clicked >= 3,
            "only {clicked} clicks in 300 ms at 20 a second"
        );
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(n.load(Ordering::SeqCst), clicked, "stopped for good");
    }

    #[test]
    fn clearing_the_hotkey_stops_a_run_it_could_no_longer_stop() {
        let old = Config {
            features: petkit::config::Features {
                clicker: true,
                ..Default::default()
            },
            ..Config::default()
        };
        let cleared = Config {
            clicker_key: None,
            ..old.clone()
        };
        assert!(must_stop(&old, &cleared));
        assert!(
            !must_stop(&old, &old.clone()),
            "nothing changed: keep going"
        );
    }

    #[test]
    fn waits_for_held_modifier_keys_before_clicking() {
        let (c, n) = counting(Duration::ZERO);
        let held = Arc::new(AtomicBool::new(true));
        let still = held.clone();
        let c = Clicker {
            held: Arc::new(move || still.load(Ordering::SeqCst)),
            ..c
        };
        c.trigger(BURST);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(
            n.load(Ordering::SeqCst),
            0,
            "Ctrl is still down: no Ctrl+click"
        );
        held.store(false, Ordering::SeqCst);
        wait_idle(&c);
        assert_eq!(n.load(Ordering::SeqCst), 10);
    }

    #[test]
    fn only_a_repeat_run_counts_as_still_clicking() {
        let (c, _) = counting(Duration::from_millis(5));
        c.trigger(BURST);
        assert!(
            !c.repeating(),
            "a burst is over in a blink: nothing to show"
        );
        wait_idle(&c);
        c.trigger(REPEAT);
        std::thread::sleep(Duration::from_millis(50));
        assert!(c.repeating());
        c.stop();
        wait_idle(&c);
        assert!(!c.repeating());
    }

    #[test]
    fn repeat_pauses_away_from_the_window_it_started_on_and_resumes_back_on_it() {
        const GAME: Window = 42;
        let (c, n) = counting(Duration::ZERO);
        let away = Arc::new(AtomicBool::new(false));
        let is_away = away.clone();
        let c = Clicker {
            foreground: Arc::new(|| GAME),
            on: Arc::new(move |w| w == GAME && !is_away.load(Ordering::SeqCst)),
            ..c
        };
        c.trigger(REPEAT);
        std::thread::sleep(Duration::from_millis(100));
        assert!(n.load(Ordering::SeqCst) > 0 && !c.paused());
        away.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(100));
        let before = n.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(n.load(Ordering::SeqCst), before, "no clicks while away");
        assert!(c.paused() && c.repeating(), "paused, not stopped");
        away.store(false, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(150));
        assert!(
            n.load(Ordering::SeqCst) > before && !c.paused(),
            "back on it: clicking again"
        );
        c.stop();
        wait_idle(&c);
        assert!(!c.paused());
    }

    #[test]
    fn stop_ends_a_run() {
        let (c, n) = counting(Duration::ZERO);
        c.trigger(REPEAT);
        std::thread::sleep(Duration::from_millis(100));
        c.stop();
        wait_idle(&c);
        let clicked = n.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(n.load(Ordering::SeqCst), clicked);
    }
}
