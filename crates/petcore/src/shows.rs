//! 隨機節目：小蟲飛來、鑽紙箱、變分身這類「偶爾演一齣」的事，由這裡統一排時間、抽演哪一齣。
//! 只有一個鬧鐘，所以兩齣之間一定隔開，使用者離開再回來也不會連演好幾齣。
//! 跟時間、天氣綁在一起的（中午的便當、頭上的天氣）不在這裡。
//! 純邏輯（時間、亂數由呼叫端餵、可以測）；真的開演、牠在不在忙由 `app.rs` 判斷。

use serde::{Deserialize, Serialize};

/// 使用者在電腦前時，多久演一齣（秒，隨機範圍）。
pub const SHOW_EVERY_SECS: (f32, f32) = (12.0 * 60.0, 20.0 * 60.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Show {
    Critter,
    Box,
    Clones,
}

impl Show {
    const ALL: [Show; 3] = [Show::Critter, Show::Box, Show::Clones];

    /// 抽中的機會（相對）。
    fn weight(self) -> f32 {
        match self {
            Show::Critter => 2.0,
            Show::Box => 1.5,
            Show::Clones => 1.0,
        }
    }

    /// 「安靜」是待在原地只做小動作：不叫小蟲來追、不變分身；抽到就跳過這一輪（時間照樣往後排），
    /// 所以安靜模式的紙箱也不會因此變多。
    pub fn calm_ok(self) -> bool {
        self == Show::Box
    }
}

#[derive(Debug)]
pub struct Shows {
    /// 下一齣什麼時候演（這次執行的秒數）。
    next_at: f64,
    /// 輪到了、抽好了，在等牠閒下來開演的那一齣。抽好就不換，不然不挑時機的（小蟲）會一直被抽中。
    pending: Option<Show>,
    /// 上一齣：下一齣不跟它一樣。
    last: Option<Show>,
}

impl Shows {
    /// `in_secs`：上次關掉時還剩多久（重開接著倒數）；沒有就從頭排。
    pub fn new(now: f64, in_secs: Option<f32>, last: Option<Show>) -> Self {
        let wait = in_secs
            .unwrap_or(SHOW_EVERY_SECS.0)
            .clamp(0.0, SHOW_EVERY_SECS.1);
        Self {
            next_at: now + wait as f64,
            pending: None,
            last,
        }
    }

    pub fn due(&self, now: f64) -> bool {
        now >= self.next_at
    }

    /// 這一輪要演的那齣：已經抽好的就沿用，還沒抽就照權重抽一齣（不跟上一齣一樣）。
    pub fn pick(&mut self, rand: f32) -> Show {
        if let Some(show) = self.pending {
            return show;
        }
        let choices: Vec<Show> = Show::ALL
            .into_iter()
            .filter(|s| Some(*s) != self.last)
            .collect();
        let total: f32 = choices.iter().map(|s| s.weight()).sum();
        let mut left = rand * total;
        let mut show = choices[choices.len() - 1];
        for s in choices {
            if left < s.weight() {
                show = s;
                break;
            }
            left -= s.weight();
        }
        self.pending = Some(show);
        show
    }

    /// 這一輪結束了（演了，或安靜模式跳過）：排下一齣。
    pub fn done(&mut self, now: f64, rand: f32) {
        self.last = self.pending.take().or(self.last);
        let (lo, hi) = SHOW_EVERY_SECS;
        self.next_at = now + (lo + (hi - lo) * rand) as f64;
    }

    /// 存檔用：還剩多久輪到下一齣。
    pub fn in_secs(&self, now: f64) -> f32 {
        (self.next_at - now).max(0.0) as f32
    }

    pub fn last(&self) -> Option<Show> {
        self.last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_show_at_a_time_never_the_same_twice_in_a_row() {
        let mut shows = Shows::new(0.0, None, None);
        assert!(!shows.due(SHOW_EVERY_SECS.0 as f64 - 1.0));
        let mut now = SHOW_EVERY_SECS.0 as f64;
        let mut prev = None;
        for i in 0..200 {
            assert!(shows.due(now));
            let rand = (i as f32 * 0.37) % 1.0;
            let show = shows.pick(rand);
            assert_ne!(Some(show), prev);
            shows.done(now, rand);
            assert!(!shows.due(now + SHOW_EVERY_SECS.0 as f64 - 1.0), "隔開");
            now = shows.next_at;
            prev = Some(show);
        }
    }

    #[test]
    fn keeps_the_picked_show_while_the_pet_is_busy() {
        let mut shows = Shows::new(0.0, Some(0.0), None);
        let first = shows.pick(0.0);
        for rand in [0.3, 0.6, 0.99] {
            assert_eq!(shows.pick(rand), first, "牠在忙：同一齣等牠閒下來");
            assert!(shows.due(1.0));
        }
    }

    #[test]
    fn countdown_carries_over_a_restart() {
        let mut shows = Shows::new(0.0, None, None);
        let now = SHOW_EVERY_SECS.0 as f64;
        let show = shows.pick(0.5);
        shows.done(now, 0.5);
        let left = shows.in_secs(now + 100.0);
        let back = Shows::new(5.0, Some(left), shows.last());
        assert_eq!(back.in_secs(5.0), left);
        assert_eq!(back.last(), Some(show));
    }
}
