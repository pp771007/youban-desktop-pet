//! 連點：按一下快捷鍵，在滑鼠游標現在的位置連點。
//!
//! 點擊用 `mouse_event` 送進系統的輸入佇列，跟真的滑鼠走同一條路。讀原始輸入（Raw Input）的遊戲
//! （Unreal 引擎做的多半是）不看寄給視窗的 `WM_LBUTTONDOWN`，只認這種。按下、放開之間不等，
//! 「點固定次數」也一口氣點完：遊戲裡連續放東西時就是要這麼快。
//!
//! 點在另一條執行緒上，不卡住桌寵的畫面。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use petkit::config::{ClickerButton, ClickerMode, Config};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, mouse_event,
};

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

pub struct Clicker {
    /// 有一輪正在點：「點固定次數」時再按快捷鍵不疊第二輪，「一直點」時再按 = 停。
    busy: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    send: Arc<Sender>,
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
            send: Arc::new(send),
        }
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
        let (busy, stop, send) = (self.busy.clone(), self.stop.clone(), self.send.clone());
        std::thread::spawn(move || {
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
                    let gap = Duration::from_secs(1) / plan.rate.max(1);
                    while !stop.load(Ordering::SeqCst) {
                        send(plan.button);
                        std::thread::sleep(gap);
                    }
                }
            }
            busy.store(false, Ordering::SeqCst);
        });
    }

    /// 正在點的停下來（功能關掉、設定改了）。
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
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
        let clicker = Clicker::with_sender(move |_| {
            seen.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(delay);
        });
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
