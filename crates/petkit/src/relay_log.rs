//! 傳話紀錄（用詞見 `CONTEXT.md`）：傳過來的話留在 `relay-log.json`，框收掉之後在設定程式裡還找得到。
//!
//! 只有核心寫這個檔；設定程式只讀，要改（按完成、清除、看過了）就送指令給核心，兩邊才不會互相蓋掉。

use std::io;
use std::path::Path;

use chrono::{Duration, NaiveDateTime};
use serde::{Deserialize, Serialize};

use crate::config::{load_json, write_atomic};
use crate::reminders::Style;

/// 預設留幾天，設定程式可以挑哪些。還沒按完成的確認框不算在內：框還在等使用者按，紀錄裡的「完成」也要在。
pub const DEFAULT_KEEP_DAYS: u32 = 7;
pub const KEEP_DAYS_CHOICES: [u32; 4] = [1, 3, DEFAULT_KEEP_DAYS, 30];
/// 預設最多留幾則，超過先刪最舊的（一樣不刪還沒按完成的確認框）。
/// 沒有「不限」：每進來一則都要整份重寫，檔案要有上限。
pub const DEFAULT_MAX_ENTRIES: u32 = 200;
pub const MAX_ENTRIES_CHOICES: [u32; 4] = [50, 100, DEFAULT_MAX_ENTRIES, 500];

/// 紀錄留多久、留幾則（`Config::relay_retention`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retention {
    pub keep_days: u32,
    pub max_entries: u32,
}

impl Default for Retention {
    fn default() -> Self {
        Self {
            keep_days: DEFAULT_KEEP_DAYS,
            max_entries: DEFAULT_MAX_ENTRIES,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    /// 跟核心卡片代號一樣：設定程式按「完成」時靠它認是哪一則。
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub from: Option<String>,
    pub at: NaiveDateTime,
    pub style: Style,
    #[serde(default)]
    pub done: bool,
}

impl LogEntry {
    pub fn waiting_for_done(&self) -> bool {
        self.style == Style::Confirm && !self.done
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RelayLog {
    /// 舊的在前。
    pub entries: Vec<LogEntry>,
    /// 上次打開傳話紀錄的時間：比它晚進來的算還沒看過。
    pub seen_until: Option<NaiveDateTime>,
}

impl RelayLog {
    pub fn load(path: &Path) -> io::Result<Self> {
        load_json(path)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        write_atomic(
            path,
            &serde_json::to_vec_pretty(self).map_err(io::Error::other)?,
        )
    }

    /// 同一個代號的（同一個來源、同一件事）換成新的這則，排到最後面。
    pub fn record(&mut self, entry: LogEntry, retention: Retention) {
        self.entries.retain(|e| e.key != entry.key);
        let now = entry.at;
        self.entries.push(entry);
        self.prune(now, retention);
    }

    pub fn mark_done(&mut self, key: &str) {
        for e in self.entries.iter_mut().filter(|e| e.key == key) {
            e.done = true;
        }
    }

    /// `from`：`None` = 全部，`Some(來源)` = 那一組（`Some(None)` 是沒署名的那組）。還沒按完成的確認框留著。
    pub fn clear(&mut self, from: Option<Option<&str>>) {
        self.entries
            .retain(|e| e.waiting_for_done() || from.is_some_and(|f| e.from.as_deref() != f));
    }

    pub fn unread(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| self.seen_until.is_none_or(|seen| e.at > seen))
            .count()
    }

    /// 刪掉超過天數、超過則數的；有刪到回 `true`（呼叫端才需要存檔）。
    /// 不只新的一則進來時做：沒人傳話的日子、設定改小的時候，舊的也要照設定消失。
    pub fn prune(&mut self, now: NaiveDateTime, retention: Retention) -> bool {
        let before = self.entries.len();
        let cutoff = now - Duration::days(i64::from(retention.keep_days));
        self.entries
            .retain(|e| e.waiting_for_done() || e.at >= cutoff);
        let max = usize::try_from(retention.max_entries).unwrap_or(usize::MAX);
        let mut extra = self.entries.len().saturating_sub(max);
        self.entries.retain(|e| {
            if extra > 0 && !e.waiting_for_done() {
                extra -= 1;
                false
            } else {
                true
            }
        });
        self.entries.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn dt(d: u32, h: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 11, d)
            .unwrap()
            .and_hms_opt(h, 0, 0)
            .unwrap()
    }

    fn entry(key: &str, from: Option<&str>, style: Style, at: NaiveDateTime) -> LogEntry {
        LogEntry {
            key: key.into(),
            title: key.into(),
            detail: None,
            from: from.map(Into::into),
            at,
            style,
            done: false,
        }
    }

    fn keys(log: &RelayLog) -> Vec<&str> {
        log.entries.iter().map(|e| e.key.as_str()).collect()
    }

    fn add(log: &mut RelayLog, e: LogEntry) {
        log.record(e, Retention::default());
    }

    #[test]
    fn old_entries_go_away_but_unfinished_confirms_stay() {
        let mut log = RelayLog::default();
        add(&mut log, entry("old-notice", None, Style::Notice, dt(1, 9)));
        add(
            &mut log,
            entry("old-confirm", None, Style::Confirm, dt(1, 9)),
        );
        add(&mut log, entry("new", None, Style::Notice, dt(20, 9)));
        assert_eq!(keys(&log), ["old-confirm", "new"]);
        let max = DEFAULT_MAX_ENTRIES as usize;
        for i in 0..max {
            add(
                &mut log,
                entry(&format!("n{i}"), None, Style::Notice, dt(20, 10)),
            );
        }
        // 超過的兩則刪最舊的 "new"、"n0"，沒按完成的確認框留著。
        assert_eq!(log.entries.len(), max);
        assert_eq!(keys(&log)[..2], ["old-confirm", "n1"]);
    }

    #[test]
    fn old_entries_go_away_with_no_new_message_and_when_the_setting_shrinks() {
        let mut log = RelayLog::default();
        add(&mut log, entry("a", None, Style::Notice, dt(1, 9)));
        add(&mut log, entry("b", None, Style::Notice, dt(5, 9)));
        add(&mut log, entry("c", None, Style::Notice, dt(6, 9)));
        assert!(!log.prune(dt(6, 10), Retention::default()));
        // 沒有新的一則進來，過了天數一樣會清。
        assert!(log.prune(dt(9, 10), Retention::default()));
        assert_eq!(keys(&log), ["b", "c"]);
        // 設定改小：當下就照新的天數、則數清。
        let small = Retention {
            keep_days: 1,
            max_entries: 1,
        };
        assert!(log.prune(dt(6, 10), small));
        assert_eq!(keys(&log), ["c"]);
    }

    #[test]
    fn clearing_a_sender_keeps_others_and_unfinished_confirms() {
        let mut log = RelayLog::default();
        add(
            &mut log,
            entry("a", Some("Claude"), Style::Notice, dt(20, 9)),
        );
        add(
            &mut log,
            entry("b", Some("Claude"), Style::Confirm, dt(20, 9)),
        );
        add(
            &mut log,
            entry("c", Some("Codex"), Style::Notice, dt(20, 9)),
        );
        add(&mut log, entry("d", None, Style::Notice, dt(20, 9)));
        log.clear(Some(Some("Claude")));
        assert_eq!(keys(&log), ["b", "c", "d"]);
        log.clear(Some(None));
        assert_eq!(keys(&log), ["b", "c"]);
        log.mark_done("b");
        log.clear(None);
        assert!(log.entries.is_empty());
    }

    #[test]
    fn unread_counts_what_came_after_the_last_look() {
        let mut log = RelayLog::default();
        add(&mut log, entry("a", None, Style::Notice, dt(20, 9)));
        assert_eq!(log.unread(), 1);
        log.seen_until = Some(dt(20, 9));
        add(&mut log, entry("b", None, Style::Notice, dt(20, 10)));
        assert_eq!(log.unread(), 1);
    }
}
