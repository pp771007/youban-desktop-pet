//! 使用者設定（`%APPDATA%\youban-desktop-pet\config.json`）：設定程式寫、核心程式讀（核心只在從托盤換桌寵時寫）。
//! 缺的欄位一律用預設值，舊版設定檔照樣讀得進來。
//! 核心程式自己的執行狀態（桌寵位置等）不放這裡，免得兩支程式搶著寫同一個檔。

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use chrono::NaiveTime;
use serde::{Deserialize, Serialize};

use crate::hotkey::Hotkey;
use crate::relay_log;
use crate::reminders::Style;
use crate::weather::Source;

/// 天氣預設幾點講：今天的在上班前，明天的在晚上（還來得及準備傘、外套）。
const DEFAULT_WEATHER_TODAY_AT: (u32, u32) = (8, 30);
const DEFAULT_WEATHER_TOMORROW_AT: (u32, u32) = (20, 0);

/// 休息提醒預設連續用多久提醒一次（分鐘）：研究上每坐 30 分鐘起來走幾分鐘，降血糖、血壓的效果最好，
/// 拉到一小時就差很多。
pub const DEFAULT_REST_EVERY_MINUTES: u32 = 30;

/// 截圖、釘圖的預設快捷鍵：單按一個鍵最快，F1、F3 平常很少用到。
pub const DEFAULT_SNIP_KEY: Hotkey = Hotkey::plain(0x70);
pub const DEFAULT_PIN_KEY: Hotkey = Hotkey::plain(0x72);
/// 釘圖全部藏起來／叫回來：釘圖鍵加 Shift，一起記。
pub const DEFAULT_PINS_HIDE_KEY: Hotkey = Hotkey {
    shift: true,
    ..DEFAULT_PIN_KEY
};

/// 連點的預設快捷鍵：F2。
pub const DEFAULT_CLICKER_KEY: Hotkey = Hotkey::plain(0x71);

/// 柚伴自己的每一組快捷鍵：(設定檔的欄位名, 屬於哪個功能——`Features` 在設定檔裡的欄位名)，照登記的順序。
/// 快捷鍵的規則只有一份，就是底下 `Config` 這幾個用到它的方法（設定程式錄鍵、打開功能、讀設定檔都照它）：
/// 功能關著時它的鍵留著、不登記，跟誰一樣都不算撞；打開時用回原本的鍵，跟開著的功能撞了才空出來。
pub const HOTKEY_FIELDS: [(&str, &str); 5] = [
    ("snipKey", "snip"),
    ("pinKey", "snip"),
    ("pinsHideKey", "snip"),
    ("clickerKey", "clicker"),
    ("clickerStopKey", "clicker"),
];
/// 「點固定次數」按一下點幾次，與設定裡能填的範圍。
pub const DEFAULT_CLICKER_COUNT: u32 = 10;
pub const CLICKER_COUNT_RANGE: std::ops::RangeInclusive<u32> = 1..=100;
/// 連點每兩下之間隔多久（毫秒，同類程式都填毫秒），與設定裡能填的範圍：0 = 不等、一口氣點完，最慢一小時。
pub const DEFAULT_CLICKER_INTERVAL_MS: u32 = 100;
pub const CLICKER_INTERVAL_MS_RANGE: std::ops::RangeInclusive<u32> = 0..=3_600_000;

pub const DEFAULT_PET: &str = "capybara";
/// 中尺寸：桌寵身高 128 DIP（100% 縮放時 128 像素）。
pub const DEFAULT_SIZE_DIP: u32 = 128;
/// 設定畫面的三種大小。
pub const SIZE_CHOICES_DIP: [u32; 3] = [96, DEFAULT_SIZE_DIP, 176];
/// 「不擋路」這一組：設定頁那一段與右鍵選單那一層同名、同順序（穿透、透明度、活潑程度）。
pub const UNBLOCK_TITLE: &str = "不擋路";
pub const CLICK_THROUGH_LABEL: &str = "滑鼠穿透";
pub const OPACITY_LABEL: &str = "透明度";
pub const ACTIVITY_LABEL: &str = "活潑程度";
/// 滑鼠穿透時怎麼點到牠（設定頁那一項底下、右鍵選單那一行右邊共用）。
pub const CLICK_THROUGH_HINT: &str = "按住 Ctrl 就點得到牠";
/// 桌寵不透明度（%）與它的名稱（設定頁、右鍵選單共用），第一個是預設。
/// 最淡那檔還看得出牠在哪：淡到看不見就找不到牠了。
pub const PET_OPACITY_CHOICES: [(u32, &str); 4] = [
    (100, "不透明"),
    (70, "淡一點"),
    (45, "半透明"),
    (25, "很淡"),
];
/// 多久沒碰電腦就睡著。
pub const DEFAULT_SLEEP_AFTER_SECS: u64 = 300;

/// 確認框按「稍後」最多展開幾個選項：框上一排放 3 個，最多兩排。
pub const SNOOZE_MAX: usize = 6;
pub const DEFAULT_SNOOZE_MINUTES: [u32; 3] = [5, 15, 60];
/// 設定裡「稍後」的時間可以挑哪些（分鐘）。
pub const SNOOZE_OPTIONS: [u32; 14] = [1, 2, 3, 5, 10, 15, 20, 30, 45, 60, 90, 120, 180, 240];
/// 專注、休息提醒的「稍後」是把剛結束的那一段延長：只列這個以內的，延長太久沒有意義。
pub const SNOOZE_SHORT_MAX: u32 = 60;

/// 自己消失的框（提示框、提示清單）留幾秒：比一般通知久，人轉頭過來還看得到。
pub const DEFAULT_NOTICE_SECS: u32 = 15;
/// 設定裡可以挑的秒數；設定檔被手改成範圍外的，照最近的那頭算。
pub const NOTICE_SECS_CHOICES: [u32; 5] = [5, 10, DEFAULT_NOTICE_SECS, 30, 60];

/// 「稍後」按鈕上的字（提醒卡與設定程式共用）：整點寫幾小時，其他寫幾分鐘。
pub fn snooze_label(minutes: u32) -> String {
    if minutes >= 60 && minutes.is_multiple_of(60) {
        format!("{} 小時", minutes / 60)
    } else {
        format!("{minutes} 分鐘")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub pet: String,
    /// 使用者幫每隻桌寵取的名字（桌寵 id → 名字）；沒取的用桌寵包自己的名字。放這裡不放 `pet.json`：
    /// 內建桌寵的資料夾更新時會整個換掉。
    pub pet_names: BTreeMap<String, String>,
    /// 桌寵怎麼叫使用者（打招呼、歡迎回來時加在前面）；空的就不叫名字。
    pub user_name: String,
    pub size_dip: u32,
    pub sleep_after_secs: u64,
    pub activity: Activity,
    pub roam: Roam,
    /// `Roam::Inside` 用的範圍（只有一個框）。
    pub allowed_area: Option<Area>,
    /// `Roam::Avoid` 用的範圍：碰到就爬上去、從頂端走過去。
    pub forbidden_areas: Vec<Area>,
    pub talk: Talk,
    /// 掉下來時可以落在視窗頂端、在上面散步。
    pub stand_on_windows: bool,
    /// 有全螢幕程式（影片、簡報、遊戲）時躲起來，提醒卡先排隊。
    pub hide_in_fullscreen: bool,
    /// 桌寵和牠身邊的東西（點心、球、便當、小蟲、落地的煙）多不透明（%，`PET_OPACITY_CHOICES` 其中一個）；
    /// 用的時候讀 `pet_alpha`。要讀字的（框、講話泡泡、倒數、幫我決定的紙條）不套，淡了就看不清楚。
    pub pet_opacity: u32,
    /// 滑鼠點得穿桌寵，點到後面的東西；按住 Ctrl 時接得住（摸、拖、右鍵）。
    pub click_through: bool,
    /// 提醒卡跳出來時響一聲（用 Windows 音效配置裡的「提醒」音效）。
    pub reminder_sound: bool,
    /// 全螢幕時桌寵躲起來了，提醒卡照樣跳（放在螢幕右下角）；關著就等離開全螢幕才跳。
    pub remind_in_fullscreen: bool,
    /// 確認框按「稍後」展開的選項（分鐘）；畫的時候照 `snooze_choices` 整理過。
    pub snooze_minutes: Vec<u32>,
    /// 自己消失的框留幾秒（只算人在、滑鼠沒停在框上的時間）；用的時候讀 `notice_linger_secs`。
    pub notice_secs: u32,
    /// 每天看一次有沒有新版，有就自動下載、找空檔換上。
    pub auto_update: bool,
    /// 設定程式、提醒卡、講話泡泡、右鍵選單用淺色還是深色。
    pub color_scheme: ColorScheme,
    /// 視窗歸位自動記下新開的視窗時，桌寵說一聲。
    pub announce_new_windows: bool,
    /// 螢幕重新接上、視窗歸位自動搬回視窗後跳通知框。手動按「恢復」的不看這個：那是在回應使用者，一定要有回音。
    pub announce_restore: bool,
    /// 休息提醒：連續用電腦 `rest_every_minutes` 分鐘跳一張卡（中間離開五分鐘算休息過，重新算）。
    pub rest_reminder: bool,
    pub rest_every_minutes: u32,
    /// 休息提醒的卡片要按完成，還是自己消失。
    pub rest_style: Style,
    /// 專注（番茄鐘）：專注多久、短休息、長休息（分鐘），幾輪一次長休息。
    pub focus_minutes: u32,
    pub short_break_minutes: u32,
    pub long_break_minutes: u32,
    pub focus_rounds_before_long: u32,
    /// 休息完自動開始下一輪專注（關著就停在那裡，要再從選單開始）。
    pub focus_auto_continue: bool,
    /// 每段結束的卡片要按完成，還是自己消失。
    pub focus_style: Style,
    /// 桌寵旁邊的倒數：一直顯示，或滑鼠移到桌寵上才顯示。
    pub focus_countdown: Countdown,
    /// 天氣：哪個鄉鎮（`weather::Town::code`；空的 = 還沒選，什麼都不做）。
    pub weather_town: String,
    /// 每天幾點講今天的天氣、幾點講明天的，各自可以關。
    pub weather_today: bool,
    #[serde(with = "crate::reminders::hhmm")]
    pub weather_today_at: NaiveTime,
    pub weather_tomorrow: bool,
    #[serde(with = "crate::reminders::hhmm")]
    pub weather_tomorrow_at: NaiveTime,
    /// 天氣的框要按完成，還是自己消失。
    pub weather_style: Style,
    /// 氣象署的授權碼不在這裡，在 `secrets`。
    pub weather_source: Source,
    /// 傳話紀錄留幾天、最多幾則；用的時候讀 `relay_retention`。
    pub relay_keep_days: u32,
    pub relay_max_entries: u32,
    pub features: Features,
    /// 區域截圖、把圖釘在螢幕上的快捷鍵；`None` = 不用快捷鍵（右鍵選單照樣有）。
    pub snip_key: Option<Hotkey>,
    pub pin_key: Option<Hotkey>,
    /// 釘圖全部藏起來／叫回來。
    pub pins_hide_key: Option<Hotkey>,
    /// 截圖時桌寵（連同牠的泡泡、點心）、滑鼠游標要不要一起截進去。
    pub snip_pet: bool,
    pub snip_cursor: bool,
    /// 快速存檔（Ctrl+Shift+S）存到哪；`None` = 圖片資料夾底下的「柚伴截圖」。
    pub snip_save_dir: Option<String>,
    /// 連點的快捷鍵；`None` = 不用（連點只能靠快捷鍵叫）。
    pub clicker_key: Option<Hotkey>,
    /// 停止連點的快捷鍵；`None` = 跟開始同一個鍵（點的時候再按一次就停）。
    pub clicker_stop_key: Option<Hotkey>,
    pub clicker_button: ClickerButton,
    pub clicker_mode: ClickerMode,
    /// `ClickerMode::Burst` 按一下點幾次；用的時候讀 `clicker_count`。
    pub clicker_count: u32,
    /// 每兩下之間隔幾毫秒；用的時候讀 `clicker_interval_ms`。
    pub clicker_interval_ms: u32,
    /// 0.25 版存的「每秒點幾下」：讀進來時換算成 `clicker_interval_ms`，不再寫回去。
    #[serde(rename = "clickerRate", skip_serializing)]
    pub legacy_clicker_rate: Option<u32>,
}

/// 連點點哪一顆滑鼠鍵。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClickerButton {
    #[default]
    Left,
    Right,
}

/// 按一下快捷鍵之後怎麼點。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClickerMode {
    /// 點 `clicker_count` 次，點完自己停。
    #[default]
    Burst,
    /// 一直點，按停止的快捷鍵才停。
    Repeat,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Countdown {
    #[default]
    Always,
    Hover,
}

/// 哪些功能要開。關掉的功能核心完全不載入（不跑、不佔記憶體）。
/// 每個功能一個欄位；舊設定檔缺的欄位用 `Default` 的值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Features {
    /// 提醒（連同辦公日曆的背景更新）。
    pub reminders: bool,
    /// 預設關：會自己搬動使用者的視窗，要使用者自己決定打開。
    pub window_restore: bool,
    /// 專注（番茄鐘）：沒有開始就什麼都不做，只有右鍵選單多一項。
    pub focus: bool,
    /// 傳話：沒有程式送來就什麼都不做。
    pub relay: bool,
    /// 預設關：要先選地點，而且會把那個鄉鎮的座標送給天氣網站。
    pub weather: bool,
    /// 預設關：會開程式、搬視窗。
    pub workspaces: bool,
    /// 截圖（連同釘圖）。預設關：快捷鍵 F1、F3 在別的程式是「說明」「找下一個」，
    /// 一打開就被搶走，要使用者自己決定打開。
    /// 做在核心裡、不是模組：關掉 = 放掉它的快捷鍵、右鍵選單不放它；已經釘在畫面上的圖不收。
    pub snip: bool,
    /// 連點。預設關：快捷鍵 F2 在檔案總管是「重新命名」，一打開就被搶走。
    /// 做在核心裡、不是模組：關掉 = 放掉快捷鍵、正在點的停下來。
    pub clicker: bool,
}

impl Default for Features {
    fn default() -> Self {
        Self {
            reminders: true,
            window_restore: false,
            focus: true,
            relay: true,
            weather: false,
            workspaces: false,
            snip: false,
            clicker: false,
        }
    }
}

/// 活潑程度。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Activity {
    Lively,
    #[default]
    Normal,
    /// 待在原地，只做小動作。
    Calm,
}

impl Activity {
    /// 設定頁、右鍵選單列出來的順序與名稱。
    pub const CHOICES: [(Activity, &'static str); 3] = [
        (Activity::Lively, "活潑"),
        (Activity::Normal, "普通"),
        (Activity::Calm, "安靜"),
    ];
}

/// 活動範圍。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Roam {
    /// 舊版的「只在附近」拿掉了，讀到就當整個螢幕。
    #[default]
    #[serde(alias = "nearby")]
    Screen,
    /// 只在 `allowed_area` 裡面活動。
    Inside,
    /// 不進 `forbidden_areas`。
    Avoid,
}

/// 使用者在螢幕上畫的一個框（螢幕實體像素，多螢幕時是整個虛擬桌面的座標）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    /// 從兩個角（拖曳的起點與終點，順序不拘）組成一個框。
    pub fn from_corners((x0, y0): (i32, i32), (x1, y1): (i32, i32)) -> Self {
        Self {
            left: x0.min(x1),
            top: y0.min(y1),
            right: x0.max(x1),
            bottom: y0.max(y1),
        }
    }

    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

/// 深淺色。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ColorScheme {
    /// 跟著 Windows 的「應用程式模式」。
    #[default]
    System,
    Light,
    Dark,
}

/// 講話頻率。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Talk {
    Often,
    #[default]
    Sometimes,
    Never,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            pet: DEFAULT_PET.to_owned(),
            pet_names: BTreeMap::new(),
            user_name: String::new(),
            size_dip: DEFAULT_SIZE_DIP,
            sleep_after_secs: DEFAULT_SLEEP_AFTER_SECS,
            activity: Activity::default(),
            roam: Roam::default(),
            allowed_area: None,
            forbidden_areas: Vec::new(),
            talk: Talk::default(),
            stand_on_windows: true,
            hide_in_fullscreen: true,
            pet_opacity: PET_OPACITY_CHOICES[0].0,
            click_through: false,
            reminder_sound: true,
            remind_in_fullscreen: false,
            snooze_minutes: DEFAULT_SNOOZE_MINUTES.to_vec(),
            notice_secs: DEFAULT_NOTICE_SECS,
            auto_update: true,
            color_scheme: ColorScheme::default(),
            announce_new_windows: true,
            announce_restore: true,
            rest_reminder: true,
            rest_every_minutes: DEFAULT_REST_EVERY_MINUTES,
            rest_style: Style::Notice,
            // 標準番茄鐘：25 分鐘專注、5 分鐘短休息，每 4 輪一次 15 分鐘長休息。
            focus_minutes: 25,
            short_break_minutes: 5,
            long_break_minutes: 15,
            focus_rounds_before_long: 4,
            focus_auto_continue: true,
            focus_style: Style::Notice,
            focus_countdown: Countdown::default(),
            weather_town: String::new(),
            weather_today: true,
            weather_today_at: hm(DEFAULT_WEATHER_TODAY_AT),
            weather_tomorrow: true,
            weather_tomorrow_at: hm(DEFAULT_WEATHER_TOMORROW_AT),
            weather_style: Style::Notice,
            weather_source: Source::default(),
            relay_keep_days: relay_log::DEFAULT_KEEP_DAYS,
            relay_max_entries: relay_log::DEFAULT_MAX_ENTRIES,
            features: Features::default(),
            snip_key: Some(DEFAULT_SNIP_KEY),
            pin_key: Some(DEFAULT_PIN_KEY),
            pins_hide_key: Some(DEFAULT_PINS_HIDE_KEY),
            snip_pet: true,
            snip_cursor: false,
            snip_save_dir: None,
            clicker_key: Some(DEFAULT_CLICKER_KEY),
            clicker_stop_key: None,
            clicker_button: ClickerButton::default(),
            clicker_mode: ClickerMode::default(),
            clicker_count: DEFAULT_CLICKER_COUNT,
            clicker_interval_ms: DEFAULT_CLICKER_INTERVAL_MS,
            legacy_clicker_rate: None,
        }
    }
}

fn hm((h, m): (u32, u32)) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, 0).expect("valid default time")
}

impl Config {
    /// 檔案不存在 → 預設值；檔案壞掉 → 回傳錯誤，讓呼叫端決定（不要默默蓋掉使用者的設定）。
    pub fn load(path: &Path) -> io::Result<Self> {
        let mut c: Self = load_json(path)?;
        c.drop_repeated_hotkeys();
        if let Some(rate) = c.legacy_clicker_rate.take() {
            c.clicker_interval_ms = 1000 / rate.max(1);
        }
        Ok(c)
    }

    /// 柚伴自己的快捷鍵，跟 `HOTKEY_FIELDS` 同一個順序。
    fn hotkeys(&self) -> [Option<Hotkey>; HOTKEY_FIELDS.len()] {
        [
            self.snip_key,
            self.pin_key,
            self.pins_hide_key,
            self.clicker_key,
            self.clicker_stop_key,
        ]
    }

    fn hotkeys_mut(&mut self) -> [&mut Option<Hotkey>; HOTKEY_FIELDS.len()] {
        [
            &mut self.snip_key,
            &mut self.pin_key,
            &mut self.pins_hide_key,
            &mut self.clicker_key,
            &mut self.clicker_stop_key,
        ]
    }

    /// `Features` 裡叫 `feature` 的那個功能開著沒（名字是設定檔裡的寫法）。
    fn feature_on(&self, feature: &str) -> bool {
        serde_json::to_value(self.features).expect("features serialize")[feature]
            .as_bool()
            .unwrap_or_else(|| panic!("no feature {feature:?}"))
    }

    /// 第 `i` 組鍵現在用 `key` 的話跟哪一組撞（回傳欄位名）：同一個功能的、開著的功能的才算。
    /// 關著的功能不登記快捷鍵，它的鍵留著等打開時用，跟誰一樣都不算撞。
    fn clash_at(&self, i: usize, key: Hotkey) -> Option<&'static str> {
        let feature = HOTKEY_FIELDS[i].1;
        HOTKEY_FIELDS
            .iter()
            .zip(self.hotkeys())
            .enumerate()
            .find(|&(j, (&(_, other_feature), other))| {
                j != i
                    && other == Some(key)
                    && (other_feature == feature || self.feature_on(other_feature))
            })
            .map(|(_, (&(field, _), _))| field)
    }

    /// 欄位 `field` 要改成 `key` 的話跟哪一組撞（設定程式錄到新的鍵時問）；`None` = 不是快捷鍵的欄位。
    pub fn hotkey_clash(&self, field: &str, key: Hotkey) -> Option<Option<&'static str>> {
        let i = HOTKEY_FIELDS.iter().position(|&(f, _)| f == field)?;
        Some(self.clash_at(i, key))
    }

    /// 功能剛打開：它的鍵照舊（關掉前設的），跟開著的功能撞了的改成不用快捷鍵。
    /// 回傳空出來的那幾組：(欄位名, 撞到的欄位名)。
    pub fn yield_clashing_hotkeys(&mut self, feature: &str) -> Vec<(&'static str, &'static str)> {
        let mut yielded = Vec::new();
        for (i, &(field, of)) in HOTKEY_FIELDS.iter().enumerate() {
            let Some(key) = self.hotkeys()[i].filter(|_| of == feature) else {
                continue;
            };
            if let Some(other) = self.clash_at(i, key) {
                *self.hotkeys_mut()[i] = None;
                yielded.push((field, other));
            }
        }
        yielded
    }

    /// 這個功能的快捷鍵（關著的也列）。
    pub fn hotkeys_of(&self, feature: &str) -> Vec<Hotkey> {
        HOTKEY_FIELDS
            .iter()
            .zip(self.hotkeys())
            .filter_map(|(&(_, of), key)| key.filter(|_| of == feature))
            .collect()
    }

    /// 開著的功能裡同一組鍵出現兩次，後面那個改成不用快捷鍵：設定檔是文字檔，可能被手改過
    /// （設定程式本身不讓人設成一樣）。關著的功能的鍵不動。
    fn drop_repeated_hotkeys(&mut self) {
        let on = HOTKEY_FIELDS.map(|(_, feature)| self.feature_on(feature));
        let mut seen = Vec::new();
        for (on, key) in on.into_iter().zip(self.hotkeys_mut()) {
            match *key {
                Some(k) if on && seen.contains(&k) => *key = None,
                Some(k) if on => seen.push(k),
                _ => {}
            }
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        write_atomic(
            path,
            &serde_json::to_vec_pretty(self).map_err(io::Error::other)?,
        )
    }

    /// 框上「稍後」要列哪些：由小排到大、0 和重複的拿掉、最多 `SNOOZE_MAX` 個（設定檔是文字檔，可能被手改過）。
    /// `short` = 專注、休息提醒的框，只留 `SNOOZE_SHORT_MAX` 以內的；一個都不剩就用預設的。
    pub fn snooze_choices(&self, short: bool) -> Vec<u32> {
        let fits = |m: &u32| *m > 0 && (!short || *m <= SNOOZE_SHORT_MAX);
        let mut v: Vec<u32> = self.snooze_minutes.iter().copied().filter(fits).collect();
        if v.is_empty() {
            v = DEFAULT_SNOOZE_MINUTES.into_iter().filter(fits).collect();
        }
        v.sort_unstable();
        v.dedup();
        v.truncate(SNOOZE_MAX);
        v
    }

    /// `pet_opacity` 換算成 0～1；設定檔被手改成範圍外的，照最近的那頭算。
    pub fn pet_alpha(&self) -> f32 {
        let (most, least) = (
            PET_OPACITY_CHOICES[0].0,
            PET_OPACITY_CHOICES[PET_OPACITY_CHOICES.len() - 1].0,
        );
        self.pet_opacity.clamp(least, most) as f32 / 100.0
    }

    pub fn notice_linger_secs(&self) -> u32 {
        self.notice_secs.clamp(
            NOTICE_SECS_CHOICES[0],
            NOTICE_SECS_CHOICES[NOTICE_SECS_CHOICES.len() - 1],
        )
    }

    /// 設定檔被手改成範圍外的，照最近的那頭算（改成 0 天會把紀錄全清掉）。
    pub fn relay_retention(&self) -> relay_log::Retention {
        let clamp = |v: u32, choices: &[u32]| v.clamp(choices[0], choices[choices.len() - 1]);
        relay_log::Retention {
            keep_days: clamp(self.relay_keep_days, &relay_log::KEEP_DAYS_CHOICES),
            max_entries: clamp(self.relay_max_entries, &relay_log::MAX_ENTRIES_CHOICES),
        }
    }

    /// 設定檔被手改成範圍外的，照最近的那頭算。
    pub fn clicker_count(&self) -> u32 {
        self.clicker_count
            .clamp(*CLICKER_COUNT_RANGE.start(), *CLICKER_COUNT_RANGE.end())
    }

    /// 設定檔被手改成範圍外的，照最近的那頭算。
    pub fn clicker_interval_ms(&self) -> u32 {
        self.clicker_interval_ms.clamp(
            *CLICKER_INTERVAL_MS_RANGE.start(),
            *CLICKER_INTERVAL_MS_RANGE.end(),
        )
    }

    /// 這隻桌寵叫什麼：使用者取的名字，沒取就是桌寵包的名字（`species`，例如「水豚」）。
    pub fn pet_name<'a>(&'a self, id: &str, species: &'a str) -> &'a str {
        self.given_name(id).unwrap_or(species)
    }

    /// 使用者幫這隻桌寵取的名字；沒取過是 `None`。
    pub fn given_name(&self, id: &str) -> Option<&str> {
        self.pet_names
            .get(id)
            .map(|n| n.trim())
            .filter(|n| !n.is_empty())
    }

    /// 桌寵怎麼叫使用者；沒設是 `None`。
    pub fn user_name(&self) -> Option<&str> {
        Some(self.user_name.trim()).filter(|n| !n.is_empty())
    }
}

/// 讀 JSON 檔；不存在就回傳預設值。
pub fn load_json<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> io::Result<T> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(io::Error::other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e),
    }
}

/// 先寫暫存檔再改名：寫到一半斷電、或另一支程式剛好在讀，都不會看到半份檔案。
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snooze_choices_are_tidied_and_short_cards_only_get_short_ones() {
        let c = Config {
            snooze_minutes: vec![240, 15, 0, 90, 15, 5, 10, 20, 30],
            ..Config::default()
        };
        assert_eq!(c.snooze_choices(false), [5, 10, 15, 20, 30, 90]);
        assert_eq!(c.snooze_choices(true), [5, 10, 15, 20, 30]);
        let long_only = Config {
            snooze_minutes: vec![120, 240],
            ..Config::default()
        };
        assert_eq!(long_only.snooze_choices(true), DEFAULT_SNOOZE_MINUTES);
        let old: Config = serde_json::from_str(r#"{ "snoozeMinutes": [5, 15, 60] }"#).unwrap();
        assert_eq!(
            old.snooze_choices(false),
            [5, 15, 60],
            "a three-slot file from before still loads"
        );
    }

    #[test]
    fn missing_fields_take_defaults() {
        let c: Config = serde_json::from_str(r#"{ "pet": "cat" }"#).unwrap();
        assert_eq!(c.pet, "cat");
        assert_eq!(c.size_dip, DEFAULT_SIZE_DIP);
        assert_eq!(c.pet_alpha(), 1.0, "an old file keeps the pet opaque");
        assert!(!c.click_through, "an old file keeps the pet clickable");
        assert_eq!(
            c.features,
            Features::default(),
            "features missing from an old file take defaults"
        );
        assert!(!c.features.window_restore, "window restore starts off");
        let c: Config =
            serde_json::from_str(r#"{ "features": { "windowRestore": true } }"#).unwrap();
        assert_eq!(
            c.features,
            Features {
                reminders: true,
                window_restore: true,
                focus: true,
                relay: true,
                weather: false,
                workspaces: false,
                snip: false,
                clicker: false,
            }
        );
        let c: Config = serde_json::from_str(r#"{ "roam": "nearby" }"#).unwrap();
        assert_eq!(
            c.roam,
            Roam::Screen,
            "the removed 'nearby' choice reads as the whole screen"
        );
    }

    #[test]
    fn a_hand_edited_opacity_of_zero_still_leaves_the_pet_findable() {
        let c: Config = serde_json::from_str(r#"{ "petOpacity": 0 }"#).unwrap();
        assert!(c.pet_alpha() > 0.0);
    }

    #[test]
    fn an_old_file_whose_snip_key_is_f2_does_not_hand_f2_to_the_clicker_too() {
        let path = std::env::temp_dir().join(format!("petkit-dup-{}.json", std::process::id()));
        fs::write(
            &path,
            r#"{ "snipKey": "F2", "features": { "snip": true, "clicker": true } }"#,
        )
        .unwrap();
        let c = Config::load(&path).unwrap();
        let _ = fs::remove_file(path);
        assert_eq!(c.snip_key, Hotkey::parse("F2"));
        assert_eq!(
            c.clicker_key, None,
            "the clicker's default F2 is already the snip key"
        );
    }

    #[test]
    fn a_key_of_a_feature_that_is_off_clashes_with_nothing() {
        let path = std::env::temp_dir().join(format!("petkit-off-{}.json", std::process::id()));
        fs::write(
            &path,
            r#"{ "snipKey": "F2", "clickerKey": "F2", "features": { "snip": true, "clicker": false } }"#,
        )
        .unwrap();
        let c = Config::load(&path).unwrap();
        let _ = fs::remove_file(path);
        assert_eq!(c.snip_key, Hotkey::parse("F2"));
        assert_eq!(c.clicker_key, Hotkey::parse("F2"), "kept for when it is on");
    }

    #[test]
    fn turning_a_feature_on_keeps_its_keys_unless_a_feature_that_is_on_took_one() {
        let key = |text| Hotkey::parse(text).unwrap();
        let mut c = Config {
            features: Features {
                snip: true,
                clicker: false,
                ..Features::default()
            },
            snip_key: Some(key("F4")),
            clicker_key: Some(key("F4")),
            clicker_stop_key: Some(key("F6")),
            ..Config::default()
        };
        assert_eq!(
            c.hotkey_clash("pinKey", key("F6")),
            Some(None),
            "the clicker is off: its keys are free"
        );
        assert_eq!(
            c.hotkey_clash("clickerStopKey", key("F4")),
            Some(Some("snipKey")),
            "but the clicker cannot take a key of a feature that is on"
        );
        c.features.clicker = true;
        assert_eq!(
            c.yield_clashing_hotkeys("clicker"),
            [("clickerKey", "snipKey")]
        );
        assert_eq!(c.clicker_key, None);
        assert_eq!(c.clicker_stop_key, Some(key("F6")), "its own key is back");
        assert_eq!(c.snip_key, Some(key("F4")));
    }

    #[test]
    fn hotkey_fields_name_the_settings_they_stand_for() {
        let mut c = Config {
            features: Features {
                snip: true,
                clicker: true,
                ..Features::default()
            },
            ..Config::default()
        };
        for (n, key) in c.hotkeys_mut().into_iter().enumerate() {
            *key = Hotkey::parse(&format!("F{}", n + 5));
        }
        let json = serde_json::to_value(&c).unwrap();
        for (n, (field, feature)) in HOTKEY_FIELDS.into_iter().enumerate() {
            assert_eq!(json[field], format!("F{}", n + 5), "{field}");
            assert!(c.feature_on(feature), "{feature}");
        }
    }

    #[test]
    fn an_old_clicks_per_second_setting_becomes_the_matching_interval() {
        let path = std::env::temp_dir().join(format!("petkit-rate-{}.json", std::process::id()));
        fs::write(&path, r#"{ "clickerRate": 5 }"#).unwrap();
        let c = Config::load(&path).unwrap();
        assert_eq!(c.clicker_interval_ms, 200, "5 a second = every 0.2 s");
        c.save(&path).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        let _ = fs::remove_file(path);
        assert!(
            !saved.contains("clickerRate"),
            "the old field is not written back"
        );
    }

    #[test]
    fn save_then_load_round_trips() {
        let path = std::env::temp_dir().join(format!("petkit-config-{}.json", std::process::id()));
        let c = Config {
            size_dip: 176,
            ..Config::default()
        };
        c.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), c);
        let _ = fs::remove_file(path);
    }
}
