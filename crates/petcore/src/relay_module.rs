//! 傳話模組：AI 或其他程式用 `Youban.exe --confirm/--notice` 送來的話，跳確認框或提示框（用詞見 `CONTEXT.md`）。
//!
//! 好幾個來源可能同時送、也可能一直送：
//! - 確認框每則一個，疊在頭上的下面那區（排在使用者自己的提醒後面，見 `card_stack`）。
//!   一次最多放 `MAX_SHOWN` 個上去，其餘在這裡排隊，按掉一個補一個；排隊的則數算進頭上的「+N」。
//! - 提示框每則一個；同時有好幾則時，核心把它們（連同別的功能的提示框）併成一個提示清單（`card_stack`）。
//!   頭上同時最多 `MAX_SHOWN` 個，再來的擠掉最舊的，不會把核心的框佇列塞滿。
//!
//! 確認框（排隊中、跳著的、按了稍後的）存在 `relay-state.json`，重開柚伴還會再跳；提示框不存，重開就算了。
//! 每一則另外記進傳話紀錄（`petkit::relay_log`），這個模組是唯一寫它的地方；頭上看不到的，紀錄裡都還在。

use std::path::PathBuf;

use chrono::{Duration, NaiveDateTime};
use petkit::config::{load_json, write_atomic};
use petkit::ipc::{
    CMD_RELAY, CMD_RELAY_DONE, CMD_RELAY_LOG_CLEAR, CMD_RELAY_LOG_SEEN, Relay, relay_key,
};
use petkit::relay_log::{LogEntry, RelayLog};
use petkit::reminders::Style;
use serde::{Deserialize, Serialize};

use crate::bubble::{Card, CardAction, card_time};
use crate::icons::Icon;
use crate::log;
use crate::modules::{Ctx, Module, ModuleEvent, Request};

pub const ID: &str = "relay";
/// 確認框、提示框各自一次最多幾個放上頭頂：一直送的程式不會把核心的框佇列塞滿（也就擠不掉使用者自己的提醒）。
pub const MAX_SHOWN: usize = 8;
/// 沒帶 `id` 的傳話，卡片代號是這個前綴 + 流水號（帶 `id` 的是 JSON 陣列，不會撞到）。
const SEQ_KEY_PREFIX: &str = "#";
const ICON: Icon = Icon::MessageDots;
/// 卡片上來源跟時間中間的分隔。
const FROM_SEPARATOR: &str = " · ";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    key: String,
    title: String,
    from: Option<String>,
    at: NaiveDateTime,
}

impl Message {
    fn time_line(&self, now: NaiveDateTime) -> String {
        let time = card_time(self.at, now.date());
        match &self.from {
            Some(from) => format!("{from}{FROM_SEPARATOR}{time}"),
            None => time,
        }
    }

    fn confirm_card(&self, now: NaiveDateTime) -> Card {
        Card::Confirm {
            title: self.title.clone(),
            time: self.time_line(now),
            snooze_open: false,
            icon: ICON,
            rain: None,
        }
    }

    fn notice_card(&self, now: NaiveDateTime) -> Card {
        Card::Notice {
            title: self.title.clone(),
            time: self.time_line(now),
            icon: ICON,
            rain: None,
        }
    }
}

/// 只存確認框：跳著的存檔時放在排隊的最前面（核心有沒有存到那些卡不一定，這裡自己負責再跳）。
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct State {
    waiting: Vec<Message>,
    snoozed: Vec<(Message, NaiveDateTime)>,
    next_seq: u64,
}

pub struct RelayModule {
    state_path: PathBuf,
    log_path: PathBuf,
    log: RelayLog,
    waiting: Vec<Message>,
    /// 放上頭頂的確認框（最多 `MAX_SHOWN` 個），照進來的先後。
    shown: Vec<Message>,
    snoozed: Vec<(Message, NaiveDateTime)>,
    /// 放上頭頂、還沒收掉的提示框（最多 `MAX_SHOWN` 個），照進來的先後。
    notices: Vec<Message>,
    next_seq: u64,
}

impl RelayModule {
    pub fn new(state_path: PathBuf, log_path: PathBuf) -> Self {
        let state: State = load_json(&state_path).unwrap_or_else(|e| {
            log!("relay state unreadable ({e}); starting fresh");
            State::default()
        });
        let log = RelayLog::load(&log_path).unwrap_or_else(|e| {
            log!("relay log unreadable ({e}); starting fresh");
            RelayLog::default()
        });
        Self {
            state_path,
            log_path,
            log,
            waiting: state.waiting,
            shown: Vec::new(),
            snoozed: state.snoozed,
            notices: Vec::new(),
            next_seq: state.next_seq,
        }
    }

    fn receive(&mut self, relay: Relay, ctx: &mut Ctx) {
        if relay.title.trim().is_empty() {
            log!("relay without title ignored");
            return;
        }
        let key = match &relay.id {
            Some(id) => relay_key(relay.from.as_deref(), id),
            None => {
                self.next_seq += 1;
                format!("{SEQ_KEY_PREFIX}{}", self.next_seq)
            }
        };
        self.log.record(
            LogEntry {
                key: key.clone(),
                title: relay.title.clone(),
                detail: relay.detail,
                from: relay.from.clone(),
                at: ctx.now,
                style: relay.style,
                done: false,
            },
            ctx.config.relay_retention(),
        );
        self.save_log();
        let msg = Message {
            key,
            title: relay.title,
            from: relay.from,
            at: ctx.now,
        };
        self.waiting.retain(|m| m.key != msg.key);
        self.snoozed.retain(|(m, _)| m.key != msg.key);
        let shown_at = self.shown.iter().position(|m| m.key == msg.key);
        let noticed_at = self.notices.iter().position(|m| m.key == msg.key);
        match relay.style {
            Style::Confirm => {
                if let Some(i) = noticed_at {
                    self.notices.remove(i);
                    ctx.out.push(Request::Withdraw {
                        key: msg.key.clone(),
                    });
                }
                match shown_at {
                    Some(i) => {
                        ctx.card(msg.key.clone(), msg.confirm_card(ctx.now));
                        self.shown[i] = msg;
                    }
                    None => self.waiting.push(msg),
                }
            }
            Style::Notice => {
                if let Some(i) = shown_at {
                    self.shown.remove(i);
                    ctx.out.push(Request::Withdraw {
                        key: msg.key.clone(),
                    });
                }
                ctx.card(msg.key.clone(), msg.notice_card(ctx.now));
                match noticed_at {
                    Some(i) => self.notices[i] = msg,
                    None => self.notices.push(msg),
                }
                if self.notices.len() > MAX_SHOWN {
                    let oldest = self.notices.remove(0);
                    ctx.out.push(Request::Withdraw { key: oldest.key });
                }
            }
        }
        self.pump(ctx);
        self.save();
    }

    /// 頭上還有空位就補上排最前面的。
    fn pump(&mut self, ctx: &mut Ctx) {
        while self.shown.len() < MAX_SHOWN && !self.waiting.is_empty() {
            let msg = self.waiting.remove(0);
            ctx.card(msg.key.clone(), msg.confirm_card(ctx.now));
            self.shown.push(msg);
        }
    }

    /// 傳話紀錄上按了「完成」、或送的那一方 `--done`：跳著的就收掉（提示框也是），還在排隊或稍後的就不用再跳了。
    fn done(&mut self, key: &str, ctx: &mut Ctx) {
        if let Some(i) = self.shown.iter().position(|m| m.key == key) {
            self.shown.remove(i);
            ctx.out.push(Request::Withdraw { key: key.into() });
        }
        if let Some(i) = self.notices.iter().position(|m| m.key == key) {
            self.notices.remove(i);
            ctx.out.push(Request::Withdraw { key: key.into() });
        }
        self.waiting.retain(|m| m.key != key);
        self.snoozed.retain(|(m, _)| m.key != key);
        self.log.mark_done(key);
        self.save_log();
        self.pump(ctx);
        self.save();
    }

    fn save_log(&self) {
        if let Err(e) = self.log.save(&self.log_path) {
            log!("save relay log failed: {e}");
        }
    }

    fn save(&self) {
        let state = State {
            waiting: self.shown.iter().chain(&self.waiting).cloned().collect(),
            snoozed: self.snoozed.clone(),
            next_seq: self.next_seq,
        };
        match serde_json::to_vec_pretty(&state) {
            Ok(bytes) => {
                if let Err(e) = write_atomic(&self.state_path, &bytes) {
                    log!("save relay state failed: {e}");
                }
            }
            Err(e) => log!("serialize relay state failed: {e}"),
        }
    }
}

impl Module for RelayModule {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        "傳話"
    }

    fn tick(&mut self, ctx: &mut Ctx) {
        // 柚伴剛開、設定改了、或只是日子過去：紀錄也要照設定的天數、則數清（不等下一則傳話進來）。
        if self.log.prune(ctx.now, ctx.config.relay_retention()) {
            self.save_log();
        }
        let any_due = self.snoozed.iter().any(|(_, until)| *until <= ctx.now);
        if any_due {
            let (mut due, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.snoozed)
                .into_iter()
                .partition(|(_, until)| *until <= ctx.now);
            self.snoozed = rest;
            due.sort_by_key(|(_, until)| *until);
            for (i, (m, _)) in due.into_iter().enumerate() {
                self.waiting.insert(i, m);
            }
        }
        // 重開後排隊裡的確認框（核心沒存到的那些）也是在這裡補上。
        let room = self.shown.len() < MAX_SHOWN && !self.waiting.is_empty();
        if any_due || room {
            self.pump(ctx);
            self.save();
        }
    }

    fn on_event(&mut self, event: &ModuleEvent, ctx: &mut Ctx) {
        match event {
            ModuleEvent::Command(v) if v["cmd"].as_str() == Some(CMD_RELAY) => {
                match serde_json::from_value::<Relay>((*v).clone()) {
                    Ok(relay) => self.receive(relay, ctx),
                    Err(e) => log!("bad relay ({e})"),
                }
            }
            ModuleEvent::Command(v) => match v["cmd"].as_str() {
                Some(CMD_RELAY_DONE) => {
                    if let Some(key) = v["key"].as_str() {
                        self.done(key, ctx);
                    }
                }
                Some(CMD_RELAY_LOG_SEEN) => {
                    self.log.seen_until = Some(ctx.now);
                    self.save_log();
                }
                Some(CMD_RELAY_LOG_CLEAR) => {
                    let from = v.get("from").map(|f| f.as_str());
                    self.log.clear(from);
                    self.save_log();
                }
                _ => {}
            },
            ModuleEvent::Card { key, action } => {
                if let Some(i) = self.notices.iter().position(|m| m.key == *key) {
                    self.notices.remove(i);
                } else if let Some(i) = self.shown.iter().position(|m| m.key == *key) {
                    match action {
                        CardAction::OpenSnooze | CardAction::CloseSnooze => return,
                        CardAction::Snooze(minutes) => {
                            let until = ctx.now + Duration::minutes(i64::from(*minutes));
                            self.snoozed.push((self.shown.remove(i), until));
                        }
                        CardAction::Done | CardAction::Dismiss => {
                            self.shown.remove(i);
                            self.log.mark_done(key);
                            self.save_log();
                        }
                    }
                }
                self.pump(ctx);
                self.save();
            }
            _ => {}
        }
    }

    /// 重開時核心還回來的確認框：還在排隊、頭上也還有空位就放上去；換日時跳著的照今天重畫（時間加上日期）。
    /// 核心沒存到的，第一次 tick 會從排隊裡自己補上，所以這裡說不要也不會漏。
    fn restore_card(&mut self, key: &str, _card: Card, now: NaiveDateTime) -> Option<Card> {
        if let Some(m) = self.shown.iter().find(|m| m.key == key) {
            return Some(m.confirm_card(now));
        }
        if self.shown.len() >= MAX_SHOWN {
            return None;
        }
        let i = self.waiting.iter().position(|m| m.key == key)?;
        let msg = self.waiting.remove(i);
        let card = msg.confirm_card(now);
        self.shown.push(msg);
        Some(card)
    }

    fn waiting(&self) -> usize {
        self.waiting.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use petkit::config::Config;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn dt(d: u32, h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 11, d)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
    }

    fn state_path() -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "petcore-relay-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("relay-state.json")
    }

    fn open(state: &std::path::Path) -> RelayModule {
        RelayModule::new(state.to_path_buf(), state.with_file_name("relay-log.json"))
    }

    #[test]
    fn done_in_the_log_closes_the_card() {
        let path = state_path();
        let mut m = open(&path);
        send(
            &mut m,
            dt(24, 9, 0),
            Style::Confirm,
            "回信",
            Some("Claude"),
            None,
        );
        send(
            &mut m,
            dt(24, 9, 0),
            Style::Confirm,
            "審 PR",
            Some("Claude"),
            None,
        );
        let v = serde_json::json!({ "cmd": CMD_RELAY_DONE, "key": "#1" });
        let out = run(&mut m, dt(24, 9, 5), |m, ctx| {
            m.on_event(&ModuleEvent::Command(&v), ctx)
        });
        assert!(out.contains(&Request::Withdraw { key: "#1".into() }));
        let log = RelayLog::load(&path.with_file_name("relay-log.json")).unwrap();
        let done: Vec<bool> = log.entries.iter().map(|e| e.done).collect();
        assert_eq!(done, [true, false]);
    }

    fn run(
        m: &mut RelayModule,
        now: NaiveDateTime,
        f: impl FnOnce(&mut RelayModule, &mut Ctx),
    ) -> Vec<Request> {
        let mut out = Vec::new();
        f(
            m,
            &mut Ctx {
                now,
                config: &Config::default(),
                out: &mut out,
            },
        );
        out
    }

    fn send(
        m: &mut RelayModule,
        now: NaiveDateTime,
        style: Style,
        title: &str,
        from: Option<&str>,
        id: Option<&str>,
    ) -> Vec<Request> {
        let mut v = serde_json::to_value(Relay {
            style,
            title: title.into(),
            from: from.map(Into::into),
            id: id.map(Into::into),
            detail: None,
        })
        .unwrap();
        v["cmd"] = CMD_RELAY.into();
        run(m, now, |m, ctx| m.on_event(&ModuleEvent::Command(&v), ctx))
    }

    fn press(
        m: &mut RelayModule,
        now: NaiveDateTime,
        key: &str,
        action: CardAction,
    ) -> Vec<Request> {
        run(m, now, |m, ctx| {
            m.on_event(&ModuleEvent::Card { key, action }, ctx)
        })
    }

    fn cards(reqs: &[Request]) -> Vec<(String, Card)> {
        reqs.iter()
            .filter_map(|r| match r {
                Request::Card { key, card, .. } => Some((key.clone(), card.clone())),
                _ => None,
            })
            .collect()
    }

    fn titles(reqs: &[Request]) -> Vec<String> {
        cards(reqs)
            .into_iter()
            .map(|(_, c)| match c {
                Card::Confirm { title, .. } | Card::Notice { title, .. } => title,
                other => panic!("unexpected card {other:?}"),
            })
            .collect()
    }

    #[test]
    fn done_from_the_sender_closes_a_notice_too() {
        let mut m = open(&state_path());
        send(
            &mut m,
            dt(24, 9, 0),
            Style::Notice,
            "等你回答",
            Some("Claude"),
            Some("ask"),
        );
        let v =
            serde_json::json!({ "cmd": CMD_RELAY_DONE, "key": relay_key(Some("Claude"), "ask") });
        let out = run(&mut m, dt(24, 9, 1), |m, ctx| {
            m.on_event(&ModuleEvent::Command(&v), ctx)
        });
        assert!(out.contains(&Request::Withdraw {
            key: relay_key(Some("Claude"), "ask")
        }));
    }

    #[test]
    fn shows_the_sender_and_time_on_the_card() {
        let mut m = open(&state_path());
        let out = send(
            &mut m,
            dt(24, 14, 2),
            Style::Confirm,
            "建置失敗",
            Some("Claude"),
            None,
        );
        assert_eq!(
            cards(&out),
            vec![(
                "#1".into(),
                Card::Confirm {
                    title: "建置失敗".into(),
                    time: "Claude · 14:02".into(),
                    snooze_open: false,
                    icon: ICON,
                    rain: None,
                }
            )]
        );
    }

    #[test]
    fn a_flood_shows_up_to_max_confirms_and_max_notices() {
        let mut m = open(&state_path());
        let mut shown = Vec::new();
        let senders = 50;
        for i in 0..senders {
            let from = format!("AI{i}");
            shown.extend(send(
                &mut m,
                dt(24, 9, 0),
                Style::Confirm,
                "要看",
                Some(&from),
                None,
            ));
            shown.extend(send(
                &mut m,
                dt(24, 9, 0),
                Style::Notice,
                "好了",
                Some(&from),
                None,
            ));
        }
        // 確認框最多 MAX_SHOWN 個在頭上，其餘在排隊（算進頭上的「+N」）。
        let confirms = cards(&shown)
            .iter()
            .filter(|(_, c)| matches!(c, Card::Confirm { .. }))
            .count();
        assert_eq!(confirms, MAX_SHOWN);
        assert_eq!(m.waiting(), senders - MAX_SHOWN);
        // 提示框每則都跳，但頭上最多 MAX_SHOWN 個：再來的擠掉最舊的。
        let withdrawn = shown
            .iter()
            .filter(|r| matches!(r, Request::Withdraw { .. }))
            .count();
        assert_eq!(withdrawn, senders - MAX_SHOWN);
        assert_eq!(m.notices.len(), MAX_SHOWN);
        // 確認框按掉一個補一個。
        let next = press(&mut m, dt(24, 9, 1), "#1", CardAction::Done);
        assert_eq!(
            cards(&next)[0].1,
            Card::Confirm {
                title: "要看".into(),
                time: format!("AI{MAX_SHOWN} · 09:00"),
                snooze_open: false,
                icon: ICON,
                rain: None,
            }
        );
        // 提示框收掉就看過了，不會再跳。
        let last = m.notices.last().unwrap().key.clone();
        let next = press(&mut m, dt(24, 9, 1), &last, CardAction::Dismiss);
        assert!(cards(&next).is_empty());
        assert!(m.notices.iter().all(|n| n.key != last));
    }

    #[test]
    fn same_sender_and_id_updates_instead_of_piling_up() {
        let mut m = open(&state_path());
        let first = send(
            &mut m,
            dt(24, 9, 0),
            Style::Confirm,
            "建置中",
            Some("Claude"),
            Some("build"),
        );
        let key = cards(&first)[0].0.clone();
        let out = send(
            &mut m,
            dt(24, 9, 1),
            Style::Confirm,
            "建置失敗",
            Some("Claude"),
            Some("build"),
        );
        assert_eq!(cards(&out)[0].0, key);
        assert_eq!(titles(&out), ["建置失敗"]);
        // 別的來源用同一個 id 是另一則。
        let other = send(
            &mut m,
            dt(24, 9, 2),
            Style::Confirm,
            "部署好了",
            Some("Codex"),
            Some("build"),
        );
        assert_ne!(cards(&other)[0].0, key);
    }

    #[test]
    fn updating_the_shown_card_replaces_it_in_place() {
        let mut m = open(&state_path());
        send(
            &mut m,
            dt(24, 9, 0),
            Style::Notice,
            "建置中",
            Some("Claude"),
            Some("build"),
        );
        let out = send(
            &mut m,
            dt(24, 9, 1),
            Style::Notice,
            "建置完成",
            Some("Claude"),
            Some("build"),
        );
        assert_eq!(cards(&out)[0].0, relay_key(Some("Claude"), "build"));
        assert_eq!(titles(&out), ["建置完成"]);
        // 從提示框改成確認框：提示框收掉，改跳確認框。
        let out = send(
            &mut m,
            dt(24, 9, 2),
            Style::Confirm,
            "建置失敗",
            Some("Claude"),
            Some("build"),
        );
        assert!(out.contains(&Request::Withdraw {
            key: relay_key(Some("Claude"), "build")
        }));
        assert_eq!(titles(&out), ["建置失敗"]);
    }

    #[test]
    fn snoozed_confirm_comes_back_later() {
        let mut m = open(&state_path());
        send(&mut m, dt(24, 9, 0), Style::Confirm, "回信", None, None);
        assert!(cards(&press(&mut m, dt(24, 9, 1), "#1", CardAction::Snooze(5))).is_empty());
        assert!(cards(&run(&mut m, dt(24, 9, 5), |m, ctx| m.tick(ctx))).is_empty());
        assert_eq!(
            titles(&run(&mut m, dt(24, 9, 6), |m, ctx| m.tick(ctx))),
            ["回信"]
        );
    }

    #[test]
    fn confirms_survive_a_restart_but_notices_do_not() {
        let path = state_path();
        let mut m = open(&path);
        send(&mut m, dt(24, 9, 0), Style::Confirm, "按掉的", None, None);
        send(&mut m, dt(24, 9, 0), Style::Confirm, "跳著的", None, None);
        send(&mut m, dt(24, 9, 0), Style::Notice, "提示", None, None);
        send(
            &mut m,
            dt(24, 9, 0),
            Style::Confirm,
            "稍後的",
            Some("Claude"),
            Some("x"),
        );
        let snoozed_key = relay_key(Some("Claude"), "x");
        press(&mut m, dt(24, 9, 1), "#1", CardAction::Done);
        press(&mut m, dt(24, 9, 1), &snoozed_key, CardAction::Snooze(60));

        // 關掉再開：核心還回跳著的那張（照今天重畫）；稍後的時間到了再跳；按掉的、提示框都不會再跳。
        let mut m = open(&path);
        let card = Card::Confirm {
            title: String::new(),
            time: String::new(),
            snooze_open: false,
            icon: ICON,
            rain: None,
        };
        let back = m.restore_card("#2", card, dt(25, 8, 0)).unwrap();
        assert!(
            matches!(back, Card::Confirm { title, time, .. } if title == "跳著的" && time == "11/24 09:00")
        );
        assert_eq!(
            titles(&run(&mut m, dt(25, 8, 0), |m, ctx| m.tick(ctx))),
            ["稍後的"]
        );
        assert!(cards(&run(&mut m, dt(25, 8, 1), |m, ctx| m.tick(ctx))).is_empty());
    }

    #[test]
    fn old_log_entries_go_away_after_a_restart_and_when_the_setting_shrinks() {
        let path = state_path();
        let log_path = path.with_file_name("relay-log.json");
        let mut m = open(&path);
        send(&mut m, dt(3, 9, 0), Style::Notice, "八天前", None, None);
        send(&mut m, dt(9, 9, 0), Style::Notice, "前天", None, None);
        send(&mut m, dt(10, 9, 0), Style::Notice, "昨天", None, None);

        // 關掉再開，沒有新的傳話進來：過了 7 天的照樣清掉。
        let mut m = open(&path);
        run(&mut m, dt(11, 9, 0), |m, ctx| m.tick(ctx));
        let titles = |p: &std::path::Path| -> Vec<String> {
            RelayLog::load(p)
                .unwrap()
                .entries
                .into_iter()
                .map(|e| e.title)
                .collect()
        };
        assert_eq!(titles(&log_path), ["前天", "昨天"]);

        // 設定改成只留 1 天：下一次 tick 就清。
        let config = Config {
            relay_keep_days: 1,
            ..Config::default()
        };
        let mut out = Vec::new();
        m.tick(&mut Ctx {
            now: dt(11, 9, 0),
            config: &config,
            out: &mut out,
        });
        assert_eq!(titles(&log_path), ["昨天"]);
    }

    #[test]
    fn a_shown_confirm_the_core_did_not_save_still_comes_back() {
        let path = state_path();
        let mut m = open(&path);
        send(&mut m, dt(24, 9, 0), Style::Confirm, "回信", None, None);
        let mut m = open(&path);
        let first = run(&mut m, dt(24, 10, 0), |m, ctx| m.tick(ctx));
        assert_eq!(titles(&first), ["回信"]);
    }
}
