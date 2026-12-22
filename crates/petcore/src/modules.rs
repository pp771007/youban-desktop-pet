//! 功能模組：提醒、視窗歸位，以及之後要加的功能都長這個樣子。
//!
//! 模組不能自己開計時器、執行緒或視窗：只能在 `tick`（每秒一次）裡看時間決定要不要做事，
//! 要顯示東西就往 `Ctx` 丟請求。所以停用一個模組 = 把它丟掉，它的東西一定跟著消失。
//! 模組出錯（panic）只會停掉那一個模組，桌寵本身不受影響。

use std::panic::{AssertUnwindSafe, catch_unwind};

use chrono::NaiveDateTime;
use petkit::config::Config;

use crate::bubble::{Card, CardAction};
use crate::card_stack::Showing;
use crate::icons::Icon;
use crate::log;

/// 模組丟給核心的請求。
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// 顯示一張卡；`key` 讓模組之後認得是哪一張（例如提醒的 id）。`show`：能不能併、要不要插隊。
    Card {
        key: String,
        card: Card,
        show: Showing,
    },
    /// 收掉自己丟出去、還沒被處理的卡（例如提醒被刪掉了）。
    Withdraw { key: String },
    /// 讓桌寵講一句（沒空講就算了：在全螢幕、有卡片、睡著時都不講）。
    Say { text: String },
    /// 去抓天氣（核心在背景抓，抓完寫快取、送 `ModuleEvent::WeatherUpdated`）。正在抓就不會再抓一份。
    FetchWeather,
    /// 打開設定程式的某一頁。
    OpenSettings { page: &'static str },
}

pub struct Ctx<'a> {
    pub now: NaiveDateTime,
    pub config: &'a Config,
    pub out: &'a mut Vec<Request>,
}

/// 剛丟出去的那張卡：要跟預設（`Showing::of`）不一樣就在這裡改，例如 `ctx.card(key, card).alone()`。
pub struct CardPost<'a>(&'a mut Showing);

#[allow(
    dead_code,
    reason = "alone / merge 是給功能改預設用的，現在每個功能都剛好用預設"
)]
impl CardPost<'_> {
    /// 單獨顯示，不跟別的併成提示清單。
    pub fn alone(self) -> Self {
        self.0.merge = false;
        self
    }

    /// 可以跟別的併成提示清單（只剩一行字：有第二行的通知只留短短一句時才用）。
    /// 帶降雨條的框照樣單獨顯示（`card_stack::mergeable`）。
    pub fn merge(self) -> Self {
        self.0.merge = true;
        self
    }

    /// 使用者剛做的事的結果（按了選單、設定裡改了什麼）：馬上顯示，換掉這個功能上一次回應的框。
    /// 排程、系統自己發生的事不要用。
    pub fn reply(self) -> Self {
        self.0.reply = true;
        self
    }
}

impl Ctx<'_> {
    pub fn card(&mut self, key: impl Into<String>, card: Card) -> CardPost<'_> {
        let show = Showing::of(&card);
        self.out.push(Request::Card {
            key: key.into(),
            card,
            show,
        });
        match self.out.last_mut() {
            Some(Request::Card { show, .. }) => CardPost(show),
            _ => unreachable!("just pushed a card"),
        }
    }

    pub fn info(&mut self, title: impl Into<String>, detail: Option<String>) -> CardPost<'_> {
        self.card("info", Card::success(title, detail))
    }

    pub fn warning(&mut self, title: impl Into<String>, detail: Option<String>) -> CardPost<'_> {
        self.card("info", Card::warning(title, detail))
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.out.push(Request::Say { text: text.into() });
    }

    pub fn fetch_weather(&mut self) {
        self.out.push(Request::FetchWeather);
    }
}

#[derive(Debug, Clone)]
pub enum ModuleEvent<'a> {
    /// 使用者點了這個模組提供的選單項目（模組自己的編號）。
    Menu(u32),
    /// 這個模組丟出的卡片上按了按鈕；自己消失的卡時間到也算一次 `Dismiss`。
    Card { key: &'a str, action: CardAction },
    /// 螢幕接上／拔掉／改解析度。
    DisplayChanged,
    /// 官方辦公日曆更新了。
    HolidaysUpdated,
    /// 天氣抓完了（成功或失敗都會送；結果在快取檔）。
    WeatherUpdated,
    /// 設定程式送來的指令。
    Command(&'a serde_json::Value),
}

pub trait Module {
    fn id(&self) -> &'static str;
    /// 給使用者看的名字（出錯時的通知用）。
    fn name(&self) -> &'static str;
    fn tick(&mut self, _ctx: &mut Ctx) {}
    fn on_event(&mut self, _event: &ModuleEvent, _ctx: &mut Ctx) {}
    /// 這個模組要放進右鍵選單的項目（編號是模組自己的）。選單上沒有功能名稱的小標題，文字要自己看得懂。
    fn menu(&self, _now: NaiveDateTime, _config: &Config) -> Vec<MenuRow> {
        Vec::new()
    }
    /// 正在進行的專注／休息（只有專注模組會有）：核心依它讓桌寵安靜、暫停休息提醒、顯示倒數。
    fn session(&self, _now: NaiveDateTime) -> Option<Session> {
        None
    }
    /// 柚伴重開後，核心把上次還沒按掉的卡（要按完成的那種，核心統一存）交回給丟出它的模組；
    /// 還沒按掉的卡跨過午夜時也會交回來一次（卡上「今天」的說法要換）。
    /// 回傳要重新跳的卡（可以換成最新的內容），`None` = 不用再跳（那筆提醒刪掉了之類）。
    /// 刻意不給預設：每個模組都要想清楚自己的卡重開後該怎樣；模組其他要跨重開的狀態自己存檔。
    fn restore_card(&mut self, key: &str, card: Card, now: NaiveDateTime) -> Option<Card>;
    /// 還沒放上頭頂、在模組這邊排隊的則數（頭上的「+N」會算進去）。
    fn waiting(&self) -> usize {
        0
    }
    /// 使用者點了桌寵問「等一下有什麼事」時，這個功能要講的。每件一張會自己消失的框，用牠的口氣。
    fn upcoming(&self, _now: NaiveDateTime, _config: &Config) -> Vec<Upcoming> {
        Vec::new()
    }
}

/// 點桌寵時講的一件事屬於哪一類：先講哪一類照這裡宣告的先後（`Ord`），同一類照 `Upcoming::at`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum UpcomingKind {
    /// 剛剛自己消失的提示框：一下就不見，最容易漏看。
    Missed,
    Reminder,
    Weather,
    Anniversary,
    Rest,
}

/// 點桌寵時講的一件事。
#[derive(Debug, Clone, PartialEq)]
pub struct Upcoming {
    pub kind: UpcomingKind,
    /// 這件事什麼時候發生（同一類裡越早的先講）。
    pub at: NaiveDateTime,
    pub card: Card,
}

/// 專注模組現在在哪一段、還剩多久。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    /// `true` = 專注中，`false` = 休息中。
    pub focusing: bool,
    pub secs_left: i64,
    /// 無條件進位的分鐘（還剩 30 秒算 1 分）。
    pub minutes_left: i64,
    /// 這一段在什麼時候結束、第幾輪（寫進 `FocusStatus` 用）。
    pub until: NaiveDateTime,
    pub round: u32,
    /// 這一輪專注從什麼時候開始（休息中、或從舊版的狀態檔接著跑時沒有）。
    pub since: Option<NaiveDateTime>,
}

/// 右鍵選單上的一個項目：(編號, 文字, 圖示)。
pub type MenuItem = (u32, String, Icon);

/// 下一層的一項。
#[derive(Debug, Clone, PartialEq)]
pub struct SubItem {
    pub item: MenuItem,
    /// 靠右淡淡寫的補充（工作區是哪時候存的）。
    pub note: Option<String>,
}

/// 右鍵選單上的一行。
#[derive(Debug, Clone, PartialEq)]
pub enum MenuRow {
    One(MenuItem),
    /// 左邊是功能的名稱，右邊幾個小按鈕：「天氣｜今天｜明天」。點名稱打開這個功能的設定頁
    /// （模組自己收 `item` 的編號，送 `Request::OpenSettings`）。
    Choices {
        item: MenuItem,
        /// (編號, 按鈕上的字, 字前面的圖示)。
        choices: Vec<(u32, String, Option<Icon>)>,
    },
    /// 有下一層的一行，滑鼠移上去展開 `children`（`None` 是分隔線）。
    Sub {
        item: MenuItem,
        children: Vec<Option<SubItem>>,
    },
}

impl MenuRow {
    fn renumber(self, f: impl Fn(u32) -> u32) -> Self {
        match self {
            Self::One((id, label, icon)) => Self::One((f(id), label, icon)),
            Self::Choices {
                item: (id, label, icon),
                choices,
            } => Self::Choices {
                item: (f(id), label, icon),
                choices: choices
                    .into_iter()
                    .map(|(id, l, i)| (f(id), l, i))
                    .collect(),
            },
            Self::Sub {
                item: (id, label, icon),
                children,
            } => Self::Sub {
                item: (f(id), label, icon),
                children: children
                    .into_iter()
                    .map(|c| {
                        c.map(|SubItem { item, note }| SubItem {
                            item: (f(item.0), item.1, item.2),
                            note,
                        })
                    })
                    .collect(),
            },
        }
    }
}

/// 右鍵選單上一個模組的那一組。
pub struct MenuGroup {
    pub module: &'static str,
    /// 編號已換成選單編號。
    pub rows: Vec<MenuRow>,
}

/// 選單編號：模組 `i` 的項目是 `MENU_BASE + i * MENU_STRIDE + 自己的編號`。
pub const MENU_BASE: u32 = 1000;
const MENU_STRIDE: u32 = 100;

pub struct ModuleHost {
    modules: Vec<Box<dyn Module>>,
}

impl ModuleHost {
    pub fn new(modules: Vec<Box<dyn Module>>) -> Self {
        Self { modules }
    }

    /// 讓載入的模組剛好是 `wanted`（照這個順序）：沒列到的丟掉，缺的用 `make` 建。
    /// 回傳被丟掉的模組 id，呼叫端要收掉它們留下的卡片。
    pub fn sync(
        &mut self,
        wanted: &[&'static str],
        make: impl Fn(&str) -> Box<dyn Module>,
    ) -> Vec<&'static str> {
        let mut old = std::mem::take(&mut self.modules);
        for &id in wanted {
            match old.iter().position(|m| m.id() == id) {
                Some(i) => self.modules.push(old.remove(i)),
                None => self.modules.push(make(id)),
            }
        }
        old.iter().map(|m| m.id()).collect()
    }

    pub fn ids(&self) -> Vec<&'static str> {
        self.modules.iter().map(|m| m.id()).collect()
    }

    pub fn tick(
        &mut self,
        now: NaiveDateTime,
        config: &Config,
        out: &mut Vec<(&'static str, Request)>,
    ) {
        self.each(now, config, out, |m, ctx| m.tick(ctx));
    }

    /// 送事件給全部模組。
    pub fn broadcast(
        &mut self,
        event: &ModuleEvent,
        now: NaiveDateTime,
        config: &Config,
        out: &mut Vec<(&'static str, Request)>,
    ) {
        self.each(now, config, out, |m, ctx| m.on_event(event, ctx));
    }

    /// 送事件給某一個模組。
    pub fn send(
        &mut self,
        id: &str,
        event: &ModuleEvent,
        now: NaiveDateTime,
        config: &Config,
        out: &mut Vec<(&'static str, Request)>,
    ) {
        self.each(now, config, out, |m, ctx| {
            if m.id() == id {
                m.on_event(event, ctx);
            }
        });
    }

    /// 每個模組一組（沒有項目的也給，呼叫端可能要往裡面加）。
    pub fn menu(&self, now: NaiveDateTime, config: &Config) -> Vec<MenuGroup> {
        self.modules
            .iter()
            .enumerate()
            .map(|(i, m)| MenuGroup {
                module: m.id(),
                rows: m
                    .menu(now, config)
                    .into_iter()
                    .map(|row| row.renumber(|local| MENU_BASE + i as u32 * MENU_STRIDE + local))
                    .collect(),
            })
            .collect()
    }

    pub fn session(&self, now: NaiveDateTime) -> Option<Session> {
        self.modules.iter().find_map(|m| m.session(now))
    }

    pub fn waiting(&self) -> usize {
        self.modules.iter().map(|m| m.waiting()).sum()
    }

    pub fn upcoming(&self, now: NaiveDateTime, config: &Config) -> Vec<Upcoming> {
        self.modules
            .iter()
            .flat_map(|m| m.upcoming(now, config))
            .collect()
    }

    /// 上次沒按掉的卡交給丟出它的模組；那個模組還在、也還要這張卡才回傳（連同模組 id）。
    pub fn restore_card(
        &mut self,
        owner: &str,
        key: &str,
        card: Card,
        now: NaiveDateTime,
    ) -> Option<(&'static str, Card)> {
        let m = self.modules.iter_mut().find(|m| m.id() == owner)?;
        let id = m.id();
        m.restore_card(key, card, now).map(|c| (id, c))
    }

    /// 選單編號 → 交給對應的模組。
    pub fn menu_clicked(
        &mut self,
        menu_id: u32,
        now: NaiveDateTime,
        config: &Config,
        out: &mut Vec<(&'static str, Request)>,
    ) {
        let Some(offset) = menu_id.checked_sub(MENU_BASE) else {
            return;
        };
        let (index, local) = ((offset / MENU_STRIDE) as usize, offset % MENU_STRIDE);
        let Some(id) = self.modules.get(index).map(|m| m.id()) else {
            return;
        };
        self.send(id, &ModuleEvent::Menu(local), now, config, out);
    }

    /// 對每個模組做一件事；出錯的模組直接移除，並發一張通知卡。
    fn each(
        &mut self,
        now: NaiveDateTime,
        config: &Config,
        out: &mut Vec<(&'static str, Request)>,
        mut f: impl FnMut(&mut dyn Module, &mut Ctx),
    ) {
        let mut failed = Vec::new();
        for (i, m) in self.modules.iter_mut().enumerate() {
            let mut requests = Vec::new();
            let mut ctx = Ctx {
                now,
                config,
                out: &mut requests,
            };
            let result = catch_unwind(AssertUnwindSafe(|| f(m.as_mut(), &mut ctx)));
            let id = m.id();
            out.extend(requests.into_iter().map(|r| (id, r)));
            if result.is_err() {
                log!("module '{id}' panicked; disabled");
                failed.push((i, m.name()));
            }
        }
        for (i, name) in failed.into_iter().rev() {
            self.modules.remove(i);
            let card = Card::warning(
                format!("「{name}」出了問題，已暫時停用"),
                Some("重新啟動柚伴後會再試一次".into()),
            );
            out.push((
                "core",
                Request::Card {
                    key: "info".into(),
                    show: Showing::of(&card),
                    card,
                },
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Boom;
    impl Module for Boom {
        fn id(&self) -> &'static str {
            "boom"
        }
        fn name(&self) -> &'static str {
            "會壞的功能"
        }
        fn tick(&mut self, _ctx: &mut Ctx) {
            panic!("broken");
        }
        fn restore_card(&mut self, _key: &str, _card: Card, _now: NaiveDateTime) -> Option<Card> {
            None
        }
    }

    struct Fine(u32);
    impl Module for Fine {
        fn id(&self) -> &'static str {
            "fine"
        }
        fn name(&self) -> &'static str {
            "正常的功能"
        }
        fn tick(&mut self, ctx: &mut Ctx) {
            self.0 += 1;
            ctx.info("tick", None);
        }
        fn restore_card(&mut self, _key: &str, card: Card, _now: NaiveDateTime) -> Option<Card> {
            Some(card)
        }
        fn menu(&self, _now: NaiveDateTime, _config: &Config) -> Vec<MenuRow> {
            vec![MenuRow::One((3, "做事".into(), Icon::Check))]
        }
        fn on_event(&mut self, event: &ModuleEvent, ctx: &mut Ctx) {
            if let ModuleEvent::Menu(3) = event {
                ctx.info("menu", None);
            }
        }
    }

    #[test]
    fn sync_turns_modules_off_and_back_on() {
        let now = || {
            chrono::NaiveDate::from_ymd_opt(2026, 1, 1)
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap()
        };
        let make = |id: &str| -> Box<dyn Module> {
            match id {
                "fine" => Box::new(Fine(0)),
                _ => Box::new(Boom),
            }
        };
        let mut host = ModuleHost::new(Vec::new());
        assert!(host.sync(&["fine"], make).is_empty());
        assert_eq!(host.ids(), ["fine"]);
        assert_eq!(host.menu(now(), &Config::default()).len(), 1);
        assert_eq!(
            host.sync(&[], make),
            ["fine"],
            "turned off → reported so its cards can be withdrawn"
        );
        assert!(host.ids().is_empty());
        assert!(
            host.menu(now(), &Config::default()).is_empty(),
            "a turned-off module leaves nothing in the menu"
        );
        host.sync(&["fine"], make);
        assert_eq!(host.ids(), ["fine"]);
    }

    #[test]
    fn panicking_module_is_removed_and_others_keep_running() {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let mut host = ModuleHost::new(vec![Box::new(Boom), Box::new(Fine(0))]);
        let config = Config::default();
        let mut out = Vec::new();
        host.tick(now, &config, &mut out);
        assert!(out.iter().any(|(id, _)| *id == "fine"));
        assert!(out.iter().any(|(id, r)| *id == "core" && matches!(r, Request::Card { card: Card::Info { title, .. }, .. } if title.contains("會壞的功能"))));
        out.clear();
        host.tick(now, &config, &mut out);
        assert_eq!(out.len(), 1, "boom is gone, fine still ticks");
        let menu = host.menu(now, &config);
        assert_eq!(menu.len(), 1);
        out.clear();
        let MenuRow::One((id, ..)) = &menu[0].rows[0] else {
            panic!("one item");
        };
        host.menu_clicked(*id, now, &config, &mut out);
        assert!(
            matches!(&out[0].1, Request::Card { card: Card::Info { title, .. }, .. } if title == "menu")
        );
    }
}
