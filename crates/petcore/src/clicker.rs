//! 連點：按一下快捷鍵，在滑鼠游標現在的位置連點，每兩下之間隔設定的時間。
//!
//! 點擊用 `mouse_event` 送進系統的輸入佇列，跟真的滑鼠走同一條路。讀原始輸入（Raw Input）的遊戲
//! （Unreal 引擎做的多半是）不看寄給視窗的 `WM_LBUTTONDOWN`，只認這種。按下、放開之間不等。
//!
//! 只點按下快捷鍵時正在用的那個視窗：切到別的視窗、或滑鼠移出那個視窗就暫停，回來就繼續
//! （點擊落在滑鼠所在的位置，只看前景是哪個視窗的話，滑鼠移到另一個螢幕還是會點下去）。
//! 間隔可以長到一小時，所以「點固定次數」也可能點很久，一樣要能暫停、能按停。
//!
//! 點在另一條執行緒上，不卡住桌寵的畫面。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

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
/// 等下一下的時候多久看一次「要不要停」「還在不在那個視窗上」：間隔長的時候按停要馬上停。
const WAIT_SLICE: Duration = Duration::from_millis(20);

/// 這次按快捷鍵要怎麼點（從設定取出來，帶進點擊的執行緒）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    pub button: ClickerButton,
    pub mode: ClickerMode,
    pub count: u32,
    pub interval: Duration,
    /// 停止跟開始是同一個鍵：點的時候再按一次 = 停。
    pub toggle: bool,
}

impl Plan {
    pub fn from_config(c: &Config) -> Self {
        Self {
            button: c.clicker_button,
            mode: c.clicker_mode,
            count: c.clicker_count(),
            interval: Duration::from_millis(c.clicker_interval_ms().into()),
            toggle: c.clicker_stop_key.is_none(),
        }
    }
}

type Sender = dyn Fn(ClickerButton) + Send + Sync;
/// 視窗代號（`HWND` 的值；`HWND` 本身不能跨執行緒帶）。
type Window = isize;

pub struct Clicker {
    /// 有一輪正在點：再按開始的鍵不疊第二輪（開始、停止同一個鍵時是停）。
    busy: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    /// 修飾鍵放開了、正在點（等修飾鍵的那一下不算）。
    clicking: Arc<AtomicBool>,
    /// 離開了要點的那個視窗，先停著。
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
            clicking: Arc::new(AtomicBool::new(false)),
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

    /// 按了開始的快捷鍵。
    pub fn start(&self, plan: Plan) {
        if self.busy.load(Ordering::SeqCst) {
            if plan.toggle {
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
        let (clicking, paused, on) = (self.clicking.clone(), self.paused.clone(), self.on.clone());
        let target = (self.foreground)();
        std::thread::spawn(move || {
            let stopped = || stop.load(Ordering::SeqCst);
            while held() && !stopped() {
                std::thread::sleep(MODIFIER_POLL);
            }
            clicking.store(true, Ordering::SeqCst);
            let mut left = (plan.mode == ClickerMode::Burst).then_some(plan.count);
            let all_at_once = plan.mode == ClickerMode::Burst && plan.interval.is_zero();
            'run: while left != Some(0) {
                // 不在那個視窗上就等，回來馬上點。
                loop {
                    if stopped() {
                        break 'run;
                    }
                    let here = on(target);
                    paused.store(!here, Ordering::SeqCst);
                    if here {
                        break;
                    }
                    std::thread::sleep(WAIT_SLICE);
                }
                if all_at_once {
                    // 間隔 0：只在開始前看一次視窗，接著一下接一下送完，中間什麼都不做。
                    // 遊戲要在同一個畫面裡收到全部的點擊，結果才跟間隔 1 毫秒不一樣。
                    for _ in 0..plan.count {
                        if stopped() {
                            break;
                        }
                        send(plan.button);
                    }
                    break;
                }
                send(plan.button);
                if let Some(n) = left.as_mut() {
                    *n -= 1;
                    if *n == 0 {
                        break;
                    }
                }
                let next = Instant::now() + plan.interval;
                while !stopped() {
                    let rest = next.saturating_duration_since(Instant::now());
                    if rest.is_zero() {
                        break;
                    }
                    std::thread::sleep(rest.min(WAIT_SLICE));
                    paused.store(!on(target), Ordering::SeqCst);
                }
            }
            clicking.store(false, Ordering::SeqCst);
            paused.store(false, Ordering::SeqCst);
            busy.store(false, Ordering::SeqCst);
        });
    }

    /// 正在點的停下來（按了停止的鍵、功能關掉、設定改了、鎖定螢幕）。
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    /// 正在點：桌寵頭上要標出來，忘了關的話看得到。
    pub fn clicking(&self) -> bool {
        self.clicking.load(Ordering::SeqCst)
    }

    /// 正在點但離開了那個視窗，先停著。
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
        || old.clicker_stop_key != new.clicker_stop_key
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
        interval: Duration::from_millis(10),
        toggle: true,
    };
    const REPEAT: Plan = Plan {
        mode: ClickerMode::Repeat,
        interval: Duration::from_millis(50),
        ..BURST
    };

    #[test]
    fn burst_clicks_the_set_count_spaced_by_the_interval() {
        let (c, n) = counting(Duration::ZERO);
        let started = Instant::now();
        c.start(Plan {
            count: 5,
            interval: Duration::from_millis(40),
            ..BURST
        });
        wait_idle(&c);
        assert_eq!(n.load(Ordering::SeqCst), 5);
        assert!(
            started.elapsed() >= Duration::from_millis(160),
            "4 gaps of 40 ms between 5 clicks, took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn a_zero_interval_clicks_them_all_at_once_with_nothing_in_between() {
        let (c, n) = counting(Duration::ZERO);
        let looked = Arc::new(AtomicU32::new(0));
        let looks = looked.clone();
        let c = Clicker {
            on: Arc::new(move |_| {
                looks.fetch_add(1, Ordering::SeqCst);
                true
            }),
            ..c
        };
        c.start(Plan {
            count: 100,
            interval: Duration::ZERO,
            ..BURST
        });
        wait_idle(&c);
        assert_eq!(n.load(Ordering::SeqCst), 100);
        assert_eq!(
            looked.load(Ordering::SeqCst),
            1,
            "the window is checked once before, not between clicks"
        );
    }

    #[test]
    fn a_shared_key_pressed_again_stops_but_a_start_only_key_is_ignored_meanwhile() {
        let slow = Plan {
            interval: Duration::from_millis(50),
            ..BURST
        };
        let (c, n) = counting(Duration::ZERO);
        c.start(slow);
        std::thread::sleep(Duration::from_millis(80));
        c.start(slow);
        wait_idle(&c);
        assert!(
            n.load(Ordering::SeqCst) < 10,
            "same key: second press stops"
        );

        let (c, n) = counting(Duration::ZERO);
        let start_only = Plan {
            toggle: false,
            ..slow
        };
        c.start(start_only);
        std::thread::sleep(Duration::from_millis(80));
        c.start(start_only);
        wait_idle(&c);
        assert_eq!(
            n.load(Ordering::SeqCst),
            10,
            "separate stop key: pressing start again neither stops nor doubles"
        );
    }

    #[test]
    fn a_long_interval_still_stops_right_away() {
        let (c, n) = counting(Duration::ZERO);
        c.start(Plan {
            interval: Duration::from_secs(3600),
            ..REPEAT
        });
        std::thread::sleep(Duration::from_millis(50));
        let asked = Instant::now();
        c.stop();
        wait_idle(&c);
        assert!(asked.elapsed() < Duration::from_millis(500));
        assert_eq!(n.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn repeat_keeps_clicking_until_pressed_again() {
        let (c, n) = counting(Duration::ZERO);
        c.start(REPEAT);
        std::thread::sleep(Duration::from_millis(300));
        c.start(REPEAT);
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
        c.start(BURST);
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
        c.start(REPEAT);
        std::thread::sleep(Duration::from_millis(100));
        assert!(n.load(Ordering::SeqCst) > 0 && !c.paused());
        away.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(100));
        let before = n.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(n.load(Ordering::SeqCst), before, "no clicks while away");
        assert!(c.paused() && c.clicking(), "paused, not stopped");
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
        c.start(REPEAT);
        std::thread::sleep(Duration::from_millis(100));
        c.stop();
        wait_idle(&c);
        let clicked = n.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(n.load(Ordering::SeqCst), clicked);
    }
}
