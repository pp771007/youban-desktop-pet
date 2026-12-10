//! 頭上的框排在哪裡（用詞見 `CONTEXT.md`）。分兩區，從桌寵頭頂往上長：
//!
//! - **下面那區（貼著桌寵）**：要按的框（確認框、錯過的提醒）。最前面那個完整顯示，其他的疊在後面。
//!   使用者自己設的提醒排在傳話前面，同一層裡舊的在前面；只有使用者按了才會換下一個。
//! - **上面那區**：會自己消失的框（提示框、一般通知）。不用等下面那區按掉。可以併的（`Showing::merge`）
//!   同時有好幾則就併成一個提示清單一起顯示（`top_items`），不能併的照來的順序一次一個；
//!   使用者剛做的事的結果（`Showing::reply`）插隊，正在顯示的先暫停；同一個功能只留最新的那個回應。
//!
//! 新東西都長在上面，下面那個框的位置不會動，使用者正要按的按鈕就不會跑掉。
//! 只管排序與倒數，不管畫（畫在 `bubble`）；拆出來是為了不開視窗也能測。

use crate::bubble::{Card, LIST_MAX_ROWS, Tone};
use crate::relay_module;

/// 排隊中的框上限（`docs/PLAN.md`：沒有無上限的集合）。滿了先丟最舊的會自己消失的框。
/// 要按的框不靠這裡保存（各功能自己存著），傳話一次也最多放 `relay_module::MAX_SHOWN` 個進來，正常用不會撞到。
const MAX_CARDS: usize = 32;
/// 成功的一般通知留多久。提示框、警告留多久是使用者設的（`CardStack::notice_secs`）：
/// 警告多半要人去做某件事（「要用系統管理員身分開柚伴才行」），5 秒讀不完。
const INFO_SECS: f64 = 5.0;

/// 會自己消失的框怎麼排：丟出框的功能決定（`modules::Ctx::card` 回傳的 `CardPost` 改），沒改就是 `Showing::of`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Showing {
    /// 可以跟別的併成提示清單。
    pub merge: bool,
    /// 使用者剛做的事的結果（按了選單、設定裡改了什麼）：馬上顯示，正在顯示的先暫停，看完再接著倒數；
    /// 同一個功能上一次回應的框收掉，畫面上只留最新那個（按了今天天氣又按明天，就換成明天）。
    pub reply: bool,
}

impl Showing {
    /// 預設：提示框、只有一句話的成功通知可以併；警告、有第二行的通知單獨顯示（併進清單只剩一行字，
    /// 處理方法那句就不見了）。都不插隊。
    pub fn of(card: &Card) -> Self {
        let merge = match card {
            Card::Notice { .. } => true,
            Card::Info {
                tone, detail, link, ..
            } => *tone == Tone::Success && detail.is_none() && link.is_none(),
            _ => false,
        };
        Self {
            merge,
            reply: false,
        }
    }
}

/// 這則現在能不能併進提示清單：功能說可以，而且內容放得進清單的一行。
/// 帶降雨條的天氣框一律不併：清單一則只有一行字，條子會不見，而且畫面上看不出少了東西。
fn mergeable(card: &Card, show: Showing) -> bool {
    show.merge && matches!(card, Card::Notice { rain: None, .. } | Card::Info { .. })
}

/// 會自己消失的框（放上面那區）；`false` = 要使用者按掉。
pub fn lingers(card: &Card) -> bool {
    matches!(
        card,
        Card::Info { .. } | Card::Notice { .. } | Card::NoticeList { .. }
    )
}

/// 下面那區的先後：使用者自己設的（提醒、休息、新版本）先，別的程式傳來的後。
fn tier(owner: &str) -> u8 {
    u8::from(owner == relay_module::ID)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// 進來的順序，也是這一則在畫面上的身分（換成另一則時按鈕要先擋一下）。
    pub seq: u64,
    pub owner: &'static str,
    pub key: String,
    pub card: Card,
    pub show: Showing,
}

impl Item {
    fn mergeable(&self) -> bool {
        mergeable(&self.card, self.show)
    }
}

/// 被插隊的那則：輪回來時接著倒數。
#[derive(Debug, Clone, Copy)]
struct Paused {
    seq: u64,
    elapsed: f64,
    expanded: bool,
}

pub struct CardStack {
    /// 提示框、提示清單留幾秒（只算人在、滑鼠沒停在框上的時間）；核心每一格照設定更新。
    pub notice_secs: f64,
    items: Vec<Item>,
    next_seq: u64,
    /// 使用者在攤開的清單點了哪一則：它當最前面，直到處理掉。
    picked: Option<u64>,
    /// 目前顯示在下面那區最前面的。
    front: Option<u64>,
    /// 目前顯示在上面那區的，與它已經倒數了多久。
    top: Option<u64>,
    top_elapsed: f64,
    /// 被使用者剛做的事的結果插隊、等著接回來的那則。
    paused: Option<Paused>,
    /// 上面那區的提示清單點了「還有 N 則」：列出全部，直到這一區收掉。
    pub top_expanded: bool,
    /// 下面那區攤開成清單。
    pub expanded: bool,
}

impl Default for CardStack {
    fn default() -> Self {
        Self {
            notice_secs: f64::from(petkit::config::DEFAULT_NOTICE_SECS),
            items: Vec::new(),
            next_seq: 0,
            picked: None,
            front: None,
            top: None,
            top_elapsed: 0.0,
            paused: None,
            top_expanded: false,
            expanded: false,
        }
    }
}

impl CardStack {
    /// 會自己消失的框留幾秒；`None` = 要使用者按掉。
    fn linger_secs(&self, card: &Card) -> Option<f64> {
        match card {
            Card::Info {
                tone: Tone::Success,
                ..
            } => Some(INFO_SECS),
            Card::Info { .. } | Card::Notice { .. } | Card::NoticeList { .. } => {
                Some(self.notice_secs)
            }
            _ => None,
        }
    }

    /// 上面那區現在顯示的留幾秒：併成清單就照提示清單算（裡面有成功通知也一樣）。
    fn top_linger(&self) -> Option<f64> {
        match self.top_items().as_slice() {
            [] => None,
            [one] => self.linger_secs(&one.card),
            _ => Some(self.notice_secs),
        }
    }

    /// 照預設的排法（`Showing::of`）放進一個框，見 `push_with`。
    #[cfg(test)]
    pub fn push(&mut self, owner: &'static str, key: String, card: Card) -> bool {
        let show = Showing::of(&card);
        self.push_with(owner, key, card, show)
    }

    /// 放進一個框；同一個功能的同一個 `key` 原地換掉。回傳 `true` = 有新消息（新的一則、或內容變了），要響。
    /// `show`：會自己消失的框能不能併、要不要插隊。
    pub fn push_with(
        &mut self,
        owner: &'static str,
        key: String,
        card: Card,
        show: Showing,
    ) -> bool {
        if show.reply {
            self.items
                .retain(|q| !(q.owner == owner && q.show.reply && q.key != key));
        }
        // 上面那區正在顯示的框多了一則或內容變了：新的那則也要有完整的時間被看到。
        let joins_top = self.top().is_some_and(Item::mergeable) && mergeable(&card, show);
        let cuts_in = show.reply && lingers(&card) && !joins_top;
        if let Some(i) = self.position(owner, &key) {
            let item = &mut self.items[i];
            if item.card == card && item.show == show {
                return false;
            }
            let seq = item.seq;
            if self.top == Some(seq) || joins_top {
                self.top_elapsed = 0.0;
            }
            item.card = card;
            item.show = show;
            if cuts_in {
                self.cut_in(seq);
            }
            return true;
        }
        if joins_top {
            self.top_elapsed = 0.0;
        }
        if self.items.len() >= MAX_CARDS {
            let drop_at = self
                .items
                .iter()
                .position(|q| lingers(&q.card))
                .unwrap_or(0);
            let dropped = self.items.remove(drop_at);
            crate::log!("card queue full; dropped {}:{}", dropped.owner, dropped.key);
        }
        self.next_seq += 1;
        self.items.push(Item {
            seq: self.next_seq,
            owner,
            key,
            card,
            show,
        });
        if cuts_in {
            self.cut_in(self.next_seq);
        }
        true
    }

    /// 使用者剛做的事的結果插到上面那區：正在顯示的先停在倒數到的地方，等它看完再接回來。
    /// 正在顯示的也是插隊進來的（連按了兩個）就不搶，排在它後面（`refresh` 先挑插隊的）。
    fn cut_in(&mut self, seq: u64) {
        let Some(top) = self.top().map(|q| (q.seq, q.show.reply)) else {
            return;
        };
        if top.0 == seq || top.1 {
            return;
        }
        self.paused = Some(Paused {
            seq: top.0,
            elapsed: self.top_elapsed,
            expanded: self.top_expanded,
        });
        self.top = Some(seq);
        self.top_elapsed = 0.0;
        self.top_expanded = false;
    }

    pub fn withdraw(&mut self, owner: &str, key: &str) {
        self.items.retain(|q| !(q.owner == owner && q.key == key));
    }

    /// 功能被關掉：它留下的框全部收掉。
    pub fn remove_owner(&mut self, owner: &str) {
        self.items.retain(|q| q.owner != owner);
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Item> {
        self.items.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Item> {
        self.items.iter_mut()
    }

    /// 每一格呼叫一次，決定兩區各放哪一則。`hovered` = 滑鼠在框上：這時下面那區不換人（換了會按錯）。
    pub fn refresh(&mut self, hovered: bool) {
        if self.top.is_none_or(|seq| self.find(seq).is_none()) {
            // 先挑還在等的插隊的，再接回被插隊的那則（接著倒數），都沒有才照先後。
            let paused = self.paused.take().filter(|p| self.find(p.seq).is_some());
            let reply = self
                .items
                .iter()
                .find(|q| lingers(&q.card) && q.show.reply)
                .map(|q| q.seq);
            (self.top, self.top_elapsed, self.top_expanded) = match (reply, paused) {
                (Some(seq), paused) => {
                    self.paused = paused;
                    (Some(seq), 0.0, false)
                }
                (None, Some(p)) => (Some(p.seq), p.elapsed, p.expanded),
                (None, None) => (
                    self.items.iter().find(|q| lingers(&q.card)).map(|q| q.seq),
                    0.0,
                    false,
                ),
            };
        }
        if self.picked.is_some_and(|seq| self.find(seq).is_none()) {
            self.picked = None;
        }
        let keep = hovered && self.front.is_some_and(|seq| self.find(seq).is_some());
        if !keep {
            self.front = self
                .picked
                .or_else(|| self.pending().first().map(|q| q.seq));
        }
        if self.pending().len() <= 1 {
            self.expanded = false;
        }
    }

    /// 上面那區的倒數往前走 `dt` 秒（`frozen` = 滑鼠在框上或人不在，停住）。時間到就把那一區顯示的全部拿出來交給呼叫端收掉。
    pub fn tick(&mut self, dt: f64, frozen: bool) -> Vec<Item> {
        let Some(linger) = self.top_linger() else {
            return Vec::new();
        };
        if !frozen {
            self.top_elapsed += dt;
        }
        if self.top_elapsed < linger {
            return Vec::new();
        }
        self.take_top()
    }

    /// 上面那區顯示的全部拿出來（時間到，或按了 ✕）。
    pub fn take_top(&mut self) -> Vec<Item> {
        let seqs: Vec<u64> = self.top_items().iter().map(|q| q.seq).collect();
        self.top = None;
        seqs.into_iter().filter_map(|seq| self.take(seq)).collect()
    }

    /// 上面那區最早進來的那則（決定這一區現在是提示框還是一般通知）。
    pub fn top(&self) -> Option<&Item> {
        self.top.and_then(|seq| self.find(seq))
    }

    /// 上面那區現在顯示的：提示框同時有好幾則就全部一起（併成提示清單），一般通知一次一則。
    /// 誰丟的都一樣：哪個功能同時跳好幾個提示框，都不會有在後面排隊、看不到的。
    pub fn top_items(&self) -> Vec<&Item> {
        let Some(first) = self.top() else {
            return Vec::new();
        };
        if !first.mergeable() {
            return vec![first];
        }
        self.items.iter().filter(|q| q.mergeable()).collect()
    }

    /// 上面那區還在排隊、要等現在這則收掉才輪到的則數（頭上畫成疊起來的框加「+N」）。
    pub fn top_waiting(&self) -> usize {
        let shown = self.top_items().len();
        self.items
            .iter()
            .filter(|q| lingers(&q.card))
            .count()
            .saturating_sub(shown)
    }

    /// 上面那區要畫的框：一則照原樣，兩則以上併成提示清單（照進來的先後）。
    pub fn top_card(&self) -> Option<Card> {
        match self.top_items().as_slice() {
            [] => None,
            [one] => Some(one.card.clone()),
            many => {
                let mut rows: Vec<(String, String)> = many
                    .iter()
                    .filter_map(|q| match &q.card {
                        Card::Notice { title, time, .. } => Some((title.clone(), time.clone())),
                        Card::Info { title, detail, .. } => {
                            Some((title.clone(), detail.clone().unwrap_or_default()))
                        }
                        _ => None,
                    })
                    .collect();
                let shown = if self.top_expanded {
                    rows.len()
                } else {
                    LIST_MAX_ROWS
                };
                let more = rows.len().saturating_sub(shown);
                rows.truncate(shown);
                Some(Card::NoticeList { rows, more })
            }
        }
    }

    /// 上面那區倒數到哪裡（0 = 剛出現，1 = 要收了）。
    pub fn top_progress(&self) -> f32 {
        self.top_linger().map_or(0.0, |linger| {
            (self.top_elapsed / linger).clamp(0.0, 1.0) as f32
        })
    }

    pub fn front(&self) -> Option<&Item> {
        self.front.and_then(|seq| self.find(seq))
    }

    pub fn front_mut(&mut self) -> Option<&mut Item> {
        let seq = self.front?;
        self.items.iter_mut().find(|q| q.seq == seq)
    }

    /// 下面那區疊在最前面那則後面的，照先後。
    pub fn behind(&self) -> Vec<&Item> {
        self.pending()
            .into_iter()
            .filter(|q| Some(q.seq) != self.front)
            .collect()
    }

    /// 在攤開的清單點了某一則：讓它當最前面。
    pub fn pick(&mut self, seq: u64) {
        if self.find(seq).is_some() {
            self.picked = Some(seq);
            self.front = Some(seq);
        }
    }

    pub fn take(&mut self, seq: u64) -> Option<Item> {
        let i = self.items.iter().position(|q| q.seq == seq)?;
        Some(self.items.remove(i))
    }

    fn pending(&self) -> Vec<&Item> {
        let mut v: Vec<&Item> = self.items.iter().filter(|q| !lingers(&q.card)).collect();
        v.sort_by_key(|q| (tier(q.owner), q.seq));
        v
    }

    fn find(&self, seq: u64) -> Option<&Item> {
        self.items.iter().find(|q| q.seq == seq)
    }

    fn position(&self, owner: &str, key: &str) -> Option<usize> {
        self.items
            .iter()
            .position(|q| q.owner == owner && q.key == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons::Icon;
    use crate::reminder_module;

    fn confirm(title: &str) -> Card {
        Card::Confirm {
            title: title.into(),
            time: "14:00".into(),
            snooze_open: false,
            icon: Icon::BellRing,
            rain: None,
        }
    }

    fn notice(title: &str) -> Card {
        Card::Notice {
            title: title.into(),
            time: "14:00".into(),
            icon: Icon::MessageDots,
            rain: None,
        }
    }

    fn title(item: Option<&Item>) -> Option<&str> {
        match &item?.card {
            Card::Confirm { title, .. } | Card::Notice { title, .. } => Some(title),
            _ => None,
        }
    }

    #[test]
    fn a_notice_shows_right_away_even_when_a_confirm_is_waiting() {
        let mut s = CardStack::default();
        s.push(relay_module::ID, "a".into(), confirm("審 PR"));
        s.push(relay_module::ID, "n".into(), notice("建置好了"));
        s.refresh(false);
        assert_eq!(title(s.front()), Some("審 PR"));
        assert_eq!(title(s.top()), Some("建置好了"));
    }

    #[test]
    fn cards_waiting_behind_the_top_one_are_counted() {
        let mut s = CardStack::default();
        s.push(
            "windowRestore",
            "info".into(),
            Card::warning(
                "有 2 個視窗搬不動",
                Some("要用系統管理員身分開柚伴才行".into()),
            ),
        );
        s.push("weather", "today".into(), notice("今天多雲耶～"));
        s.push("reminders", "r".into(), notice("喝水"));
        s.push(relay_module::ID, "a".into(), confirm("審 PR"));
        s.refresh(false);
        assert!(matches!(s.top().map(|q| &q.card), Some(Card::Info { .. })));
        assert_eq!(
            s.top_waiting(),
            2,
            "two notices wait; the confirm is not in the top area"
        );
        s.take_top();
        s.refresh(false);
        assert_eq!(
            s.top_items().len(),
            2,
            "the two notices show together as one list"
        );
        assert_eq!(s.top_waiting(), 0);
    }

    #[test]
    fn countdown_stops_while_hovered_or_away() {
        let mut s = CardStack::default();
        s.push(relay_module::ID, "n".into(), notice("建置好了"));
        s.refresh(false);
        assert!(s.tick(s.notice_secs - 1.0, false).is_empty());
        // 停住的時候再久都不會收掉。
        assert!(s.tick(1000.0, true).is_empty());
        assert!(s.tick(0.5, false).is_empty());
        assert_eq!(title(s.tick(0.5, false).first()), Some("建置好了"));
        assert!(s.is_empty());
    }

    #[test]
    fn notices_from_any_feature_show_together_as_one_list() {
        let mut s = CardStack::default();
        s.push("weather", "today".into(), notice("今天多雲耶～"));
        s.refresh(false);
        s.tick(s.notice_secs - 1.0, false);
        // 後來的併進同一個清單，而且整個清單重新倒數，新的那則也看得完整。
        s.push("weather", "tomorrow".into(), notice("明天是大晴天耶～"));
        s.push(reminder_module::ID, "drink".into(), notice("喝水"));
        s.refresh(false);
        let Some(Card::NoticeList { rows, .. }) = s.top_card() else {
            panic!("expected a notice list, got {:?}", s.top_card());
        };
        let titles: Vec<&str> = rows.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(titles, ["今天多雲耶～", "明天是大晴天耶～", "喝水"]);
        assert!(s.tick(s.notice_secs - 1.0, false).is_empty());
        assert_eq!(s.tick(1.0, false).len(), 3);
        assert!(s.is_empty());
    }

    #[test]
    fn a_weather_notice_with_the_rain_strip_shows_on_its_own() {
        let weather = Card::Notice {
            title: "明天下午 2～5 點會下雨，記得帶傘喔～".into(),
            time: "西屯區 · 17～27 度 · 降雨 70%".into(),
            icon: Icon::CloudRain,
            rain: Some(crate::bubble::HourlyRain {
                chances: vec![Some(70); crate::bubble::HOURS_PER_DAY],
                past: 0,
            }),
        };
        let mut s = CardStack::default();
        s.push(reminder_module::ID, "drink".into(), notice("喝水"));
        s.push("weather", "tomorrow".into(), weather.clone());
        s.push(reminder_module::ID, "stretch".into(), notice("伸展"));
        s.refresh(false);
        // 天氣框沒有併進清單：先來的兩則提示框一起，天氣框排在後面，輪到時原樣顯示。
        assert_eq!(s.top_items().len(), 2);
        assert_eq!(s.top_waiting(), 1);
        assert_eq!(s.tick(s.notice_secs, false).len(), 2);
        s.refresh(false);
        assert_eq!(s.top_card(), Some(weather));
    }

    #[test]
    fn expanding_the_list_shows_every_notice_until_it_goes_away() {
        let mut s = CardStack::default();
        for i in 0..LIST_MAX_ROWS + 2 {
            s.push("weather", format!("w{i}"), notice(&format!("第 {i} 則")));
        }
        s.push(relay_module::ID, "r".into(), notice("傳話"));
        s.refresh(false);
        let rows_more = |s: &CardStack| match s.top_card() {
            Some(Card::NoticeList { rows, more }) => (rows.len(), more),
            other => panic!("expected a notice list, got {other:?}"),
        };
        assert_eq!(
            rows_more(&s),
            (LIST_MAX_ROWS, 3),
            "mixed features: collapsed with an overflow line"
        );
        s.top_expanded = true;
        assert_eq!(
            rows_more(&s),
            (LIST_MAX_ROWS + 3, 0),
            "expanded: every notice listed"
        );
        s.take_top();
        s.push("weather", "a".into(), notice("新的"));
        s.push("weather", "b".into(), notice("又一則"));
        s.refresh(false);
        assert!(!s.top_expanded, "the next list starts collapsed");
    }

    #[test]
    fn a_one_line_success_joins_the_list_but_a_warning_comes_on_its_own() {
        let mut s = CardStack::default();
        s.push("core", "info".into(), Card::success("存好了", None));
        s.push("weather", "today".into(), notice("今天多雲耶～"));
        s.refresh(false);
        let Some(Card::NoticeList { rows, .. }) = s.top_card() else {
            panic!("expected a notice list, got {:?}", s.top_card());
        };
        assert_eq!(rows[0], ("存好了".to_string(), String::new()));
        // 清單照提示框留的秒數算，不是成功通知的 5 秒。
        assert!(s.tick(INFO_SECS, false).is_empty());

        let mut s = CardStack::default();
        let warning = Card::warning("搬不動耶", Some("要用系統管理員身分開柚伴才行".into()));
        s.push("windows", "info".into(), warning.clone());
        s.push("weather", "today".into(), notice("今天多雲耶～"));
        s.refresh(false);
        assert_eq!(s.top_card(), Some(warning));
        // 警告要人去做某件事：跟提示框留一樣久。
        assert!(s.tick(INFO_SECS, false).is_empty());
        assert_eq!(s.tick(s.notice_secs - INFO_SECS, false).len(), 1);
    }

    #[test]
    fn the_answer_to_what_the_user_just_did_cuts_in_and_the_rest_resumes() {
        let mut s = CardStack::default();
        let weather = Card::Notice {
            title: "明天下午會下雨".into(),
            time: "西屯區".into(),
            icon: Icon::CloudRain,
            rain: Some(crate::bubble::HourlyRain {
                chances: vec![Some(70); crate::bubble::HOURS_PER_DAY],
                past: 0,
            }),
        };
        s.push("weather", "tomorrow".into(), weather.clone());
        s.refresh(false);
        s.tick(4.0, false);
        // 按了「恢復」，有東西搬不動：警告插隊，天氣停在倒數 4 秒的地方。
        let warning = Card::warning("搬不動耶", Some("要用系統管理員身分開柚伴才行".into()));
        let reply = Showing {
            reply: true,
            ..Showing::of(&warning)
        };
        s.push_with("windows", "info".into(), warning.clone(), reply);
        s.refresh(false);
        assert_eq!(s.top_card(), Some(warning));
        assert_eq!(s.top_progress(), 0.0);
        // 排程自己來的提示框照樣排隊，不插隊。
        s.push(reminder_module::ID, "drink".into(), notice("喝水"));
        s.refresh(false);
        assert_eq!(s.top_waiting(), 2);
        s.take_top();
        s.refresh(false);
        assert_eq!(s.top_card(), Some(weather));
        assert!((s.top_progress() - (4.0 / s.notice_secs) as f32).abs() < 1e-6);

        // 同一個功能再回應一次：換掉上一次的回應，別的功能的回應、排程來的都不動。
        let mut s = CardStack::default();
        let reply = Showing {
            reply: true,
            merge: false,
        };
        s.push("weather", "today".into(), notice("今天晴天"));
        s.push_with("windows", "info".into(), notice("記好囉"), reply);
        s.push_with("weather", "tomorrow".into(), notice("明天下雨"), reply);
        s.push_with("weather", "later".into(), notice("後天"), reply);
        let keys: Vec<&str> = s.iter().map(|q| q.key.as_str()).collect();
        assert_eq!(keys, ["today", "info", "later"]);

        // 能併進正在顯示的清單就直接併進去，不用插隊。
        let mut s = CardStack::default();
        s.push(reminder_module::ID, "drink".into(), notice("喝水"));
        s.refresh(false);
        let saved = Card::success("記好囉", None);
        let reply = Showing {
            reply: true,
            ..Showing::of(&saved)
        };
        s.push_with("windows", "info".into(), saved, reply);
        s.refresh(false);
        assert_eq!(s.top_items().len(), 2);
    }

    #[test]
    fn own_reminders_come_before_relayed_confirms_and_older_first() {
        let mut s = CardStack::default();
        s.push(relay_module::ID, "a".into(), confirm("AI 1"));
        s.push(relay_module::ID, "b".into(), confirm("AI 2"));
        s.push(reminder_module::ID, "r".into(), confirm("繳電話費"));
        s.refresh(false);
        assert_eq!(title(s.front()), Some("繳電話費"));
        let behind: Vec<_> = s.behind().into_iter().map(|q| title(Some(q))).collect();
        assert_eq!(behind, [Some("AI 1"), Some("AI 2")]);
    }

    #[test]
    fn the_front_card_does_not_change_under_the_mouse() {
        let mut s = CardStack::default();
        s.push(relay_module::ID, "a".into(), confirm("AI 1"));
        s.refresh(false);
        s.push(reminder_module::ID, "r".into(), confirm("繳電話費"));
        s.refresh(true);
        assert_eq!(title(s.front()), Some("AI 1"));
        s.refresh(false);
        assert_eq!(title(s.front()), Some("繳電話費"));
    }

    #[test]
    fn a_full_queue_drops_cards_that_would_vanish_anyway() {
        let mut s = CardStack::default();
        s.push(relay_module::ID, "n".into(), notice("提示"));
        for i in 0..MAX_CARDS {
            s.push(reminder_module::ID, i.to_string(), confirm("提醒"));
        }
        assert_eq!(s.len(), MAX_CARDS);
        assert!(s.iter().all(|q| !lingers(&q.card)));
    }

    #[test]
    fn a_notice_stays_as_long_as_the_user_set() {
        let mut s = CardStack {
            notice_secs: 60.0,
            ..CardStack::default()
        };
        s.push(relay_module::ID, "n".into(), notice("建置好了"));
        s.refresh(false);
        assert!(
            s.tick(59.0, false).is_empty(),
            "still there before the set time"
        );
        assert_eq!(title(s.tick(1.0, false).first()), Some("建置好了"));
    }
}
