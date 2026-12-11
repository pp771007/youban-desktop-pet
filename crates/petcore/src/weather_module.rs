//! 天氣：每天時間 A 講今天、時間 B 講明天，右鍵選單也能叫牠講。
//!
//! 天氣由核心在背景抓（`Request::FetchWeather` → `weather_sync`），抓完寫快取檔、送 `WeatherUpdated`；
//! 這裡只讀快取。時間到時柚伴沒在跑（關機、休眠），當天開起來補講一次，過了午夜就不補；
//! 人不在電腦前不用管：框在人不在時本來就不倒數。

use std::path::PathBuf;

use chrono::{NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Timelike};
use petkit::config::{Config, load_json, write_atomic};
use petkit::ipc;
use petkit::reminders::Style;
use petkit::weather::{self, Cache, FetchError, Hour, RAIN_LIKELY, Sky, Summary, Town};
use serde::{Deserialize, Serialize};

use crate::bubble::{Card, CardAction, HOURS_PER_DAY, HourlyRain, Tone, hour_word};
use crate::icons::Icon;
use crate::log;
use crate::modules::{Ctx, MenuRow, Module, ModuleEvent, Request, Upcoming, UpcomingKind};

pub const ID: &str = "weather";

const MENU_TODAY: u32 = 1;
const MENU_TOMORROW: u32 = 2;
/// 選單上「天氣」那幾個字：打開天氣的設定頁。
const MENU_SETTINGS: u32 = 3;
/// 設定程式的天氣頁；`-tomorrow` 的停在明天（`ui/app.js` 的 `WEATHER_TOMORROW_PAGE`）。
const SETTINGS_PAGE: &str = "weather";
const SETTINGS_PAGE_TOMORROW: &str = "weather-tomorrow";
/// 快取多新就直接拿來講。
const FRESH: TimeDelta = TimeDelta::minutes(60);
/// 平常多久更新一次（閒聊和頭上的特效要知道「現在」的天氣）。
pub const REFRESH: TimeDelta = TimeDelta::hours(3);
/// 快取超過幾次更新間隔還沒換新（一直抓不到），就當作不知道現在的天氣（閒聊、特效、點桌寵問的都不講）。
pub const STALE_AFTER_REFRESHES: i32 = 2;
/// 時間到要講卻抓不到（多半是剛開機網路還沒通）：多久後再試。
const RETRY: TimeDelta = TimeDelta::minutes(5);
/// 送出去這麼久還沒回來，當作丟了，可以再送。
const FETCH_TIMEOUT: TimeDelta = TimeDelta::minutes(2);
/// 明天的平均溫度比今天低這麼多就提醒變冷（中央氣象署的冷氣團、寒流都是一天掉 5 度以上）。
const COLDER_BY: i32 = 5;
/// 右鍵選單「天氣」那個名稱的圖示，也是還沒有預報時今天、明天小按鈕的圖示。
/// 名稱不跟著天氣換：今天的天氣已經畫在「今天」那顆上，再畫一次就重複了。
const WEATHER_ICON: Icon = Icon::CloudSun;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Day {
    Today,
    Tomorrow,
}

impl Day {
    fn label(self) -> &'static str {
        match self {
            Day::Today => "今天",
            Day::Tomorrow => "明天",
        }
    }

    fn key_prefix(self) -> &'static str {
        match self {
            Day::Today => "today",
            Day::Tomorrow => "tomorrow",
        }
    }
}

/// 點天氣的框打開設定的哪一頁：停在框講的那一天（`ui/app.js` 的 `WEATHER_TOMORROW_PAGE`）。
/// 抓不到天氣的框（授權碼、網路）也開天氣頁，那裡看得到原因、改得了授權碼。
pub fn settings_page(key: &str) -> &'static str {
    if key.starts_with(Day::Tomorrow.key_prefix()) {
        SETTINGS_PAGE_TOMORROW
    } else {
        SETTINGS_PAGE
    }
}

/// 要跨重開的狀態（`paths::weather_state_file`）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Saved {
    /// 時間 A／B 那一則最後在哪一天講過。
    today_said: Option<NaiveDate>,
    tomorrow_said: Option<NaiveDate>,
    /// 框上按了「稍後」：什麼時候再講哪一天的。
    snoozed: Vec<(NaiveDateTime, Day)>,
}

/// 等著要講的一則。`scheduled` = 時間 A／B 到了（抓不到時安靜地重試）；不是就是使用者叫的（抓不到要回話）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Want {
    day: Day,
    scheduled: bool,
}

pub struct Paths {
    pub state: PathBuf,
    pub cache: PathBuf,
    pub holiday_cache: PathBuf,
    pub reminders: PathBuf,
}

pub struct WeatherModule {
    paths: Paths,
    saved: Saved,
    cache: Option<Cache>,
    wants: Vec<Want>,
    requested_at: Option<NaiveDateTime>,
    retry_after: Option<NaiveDateTime>,
}

impl WeatherModule {
    /// 第一次打開（還沒有狀態檔）時，今天已經過了的時間 A／B 算講過了：
    /// 晚上打開功能，不會一口氣跳出今天、明天兩個框。
    pub fn new(paths: Paths, config: &Config, now: NaiveDateTime) -> Self {
        let saved = if paths.state.exists() {
            load_json(&paths.state).unwrap_or_else(|e| {
                log!("weather state unreadable ({e}); starting fresh");
                Saved::default()
            })
        } else {
            let past = |at: NaiveTime| (now.time() >= at).then_some(now.date());
            Saved {
                today_said: past(config.weather_today_at),
                tomorrow_said: past(config.weather_tomorrow_at),
                snoozed: Vec::new(),
            }
        };
        let cache = Cache::load(&paths.cache);
        let m = Self {
            paths,
            saved,
            cache,
            wants: Vec::new(),
            requested_at: None,
            retry_after: None,
        };
        m.save();
        m
    }

    fn save(&self) {
        let bytes = serde_json::to_vec(&self.saved).expect("state serializes");
        if let Err(e) = write_atomic(&self.paths.state, &bytes) {
            log!("save weather state failed: {e}");
        }
    }

    fn town(config: &Config) -> Option<&'static Town> {
        weather::town(&config.weather_town)
    }

    /// 快取是現在這個設定的（鄉鎮、來源都一樣）才算數。
    fn cache_for(&self, config: &Config) -> Option<&Cache> {
        self.cache
            .as_ref()
            .filter(|c| c.matches(&config.weather_town, config.weather_source))
    }

    fn fresh(&self, config: &Config, now: NaiveDateTime, within: TimeDelta) -> bool {
        self.cache_for(config)
            .and_then(|c| c.fetched_at)
            .is_some_and(|at| now - at < within && at <= now)
    }

    fn request(&mut self, ctx: &mut Ctx) {
        let now = ctx.now;
        if self
            .requested_at
            .is_some_and(|at| now - at < FETCH_TIMEOUT && at <= now)
            || self.retry_after.is_some_and(|at| now < at)
        {
            return;
        }
        self.requested_at = Some(now);
        ctx.fetch_weather();
    }

    fn mark_said(&mut self, day: Day, date: NaiveDate) {
        match day {
            Day::Today => self.saved.today_said = Some(date),
            Day::Tomorrow => self.saved.tomorrow_said = Some(date),
        }
    }

    /// 有等著要講的：資料夠新就講，不然去抓（抓完由 `fetched` 接手）。
    fn flush(&mut self, ctx: &mut Ctx) {
        if self.wants.is_empty() {
            return;
        }
        if self.fresh(ctx.config, ctx.now, FRESH) {
            self.deliver(ctx);
        } else {
            self.request(ctx);
        }
    }

    /// 剛抓完：失敗就排下一次重試（授權碼的問題不會自己好，隔久一點；換了授權碼設定程式會叫我馬上重抓）；
    /// 有等著要講的，抓到就講，沒抓到就照 `give_up` 回話或等。
    fn fetched(&mut self, ctx: &mut Ctx) {
        self.cache = Cache::load(&self.paths.cache);
        self.requested_at = None;
        let error = self.cache_for(ctx.config).and_then(|c| c.error);
        if let Some(e) = error {
            let wait = if key_problem(e) { REFRESH } else { RETRY };
            self.retry_after = Some(ctx.now + wait);
        }
        if self.wants.is_empty() {
            return;
        }
        if self.fresh(ctx.config, ctx.now, FRESH) {
            self.deliver(ctx);
        } else if let Some(e) = error {
            self.give_up(e, ctx);
        }
        // 快取不是現在這個設定的（抓的途中換了鄉鎮）：下一秒的 tick 會重抓。
    }

    fn deliver(&mut self, ctx: &mut Ctx) {
        let now = ctx.now;
        let mut missing = Vec::new();
        for want in std::mem::take(&mut self.wants) {
            match self.card(want.day, ctx.config, now) {
                Some(card) => {
                    let key = format!("{}:{}", want.day.key_prefix(), now.date());
                    let post = ctx.card(key, card);
                    // 右鍵選單按的：插隊，換掉上一次按出來的（按了今天又按明天，就換成明天）。
                    if want.scheduled {
                        self.mark_said(want.day, now.date());
                    } else {
                        post.reply();
                    }
                }
                // 抓到了卻沒涵蓋到那一天（資料少一截）：當成資料怪怪的。
                None => missing.push(want),
            }
        }
        self.save();
        if !missing.is_empty() {
            self.wants = missing;
            self.retry_after = Some(now + RETRY);
            self.give_up(FetchError::BadData, ctx);
        }
    }

    /// 抓不到：使用者叫的回一句（說接下來怎麼辦）；時間到的，授權碼的問題講一次就算了，
    /// 網路的問題安靜地等重試（剛開機網路還沒通是常態，不值得跳一個框）。
    fn give_up(&mut self, error: FetchError, ctx: &mut Ctx) {
        let mut told = false;
        let wants = std::mem::take(&mut self.wants);
        for want in wants {
            if !want.scheduled || key_problem(error) {
                if !told {
                    let post = ctx.card(
                        "error",
                        Card::Info {
                            title: error_line(error).to_owned(),
                            detail: None,
                            tone: Tone::Warning,
                            link: None,
                        },
                    );
                    if !want.scheduled {
                        post.reply();
                    }
                    told = true;
                }
                if want.scheduled {
                    self.mark_said(want.day, ctx.now.date());
                }
            } else {
                self.wants.push(want);
            }
        }
        self.save();
    }

    fn card(&self, day: Day, config: &Config, now: NaiveDateTime) -> Option<Card> {
        let town = Self::town(config)?;
        let hours = &self.cache_for(config)?.hours;
        let today = now.date();
        let ((summary, from, until), colder, day_off) = match day {
            Day::Today => (weather::summarize_rest_of_today(hours, now)?, false, false),
            Day::Tomorrow => {
                let s = weather::summarize_day(hours, today + TimeDelta::days(1))?;
                let colder = weather::summarize_day(hours, today)
                    .is_some_and(|(t, ..)| mean(&t) - mean(&s.0) >= COLDER_BY);
                (s, colder, self.day_off_tomorrow(today))
            }
        };
        let when = wet_when(hours, from, until, summary.sky, day);
        let title = line(day, &summary, when, colder, day_off);
        let caption = format!(
            "{} · {}～{} 度 · 降雨 {}%",
            town.name, summary.min, summary.max, summary.rain_chance
        );
        let icon = sky_icon(summary.sky);
        let rain = match day {
            Day::Today => hourly_rain(hours, today, now.hour() as usize),
            Day::Tomorrow => hourly_rain(hours, today + TimeDelta::days(1), 0),
        };
        Some(match config.weather_style {
            Style::Confirm => Card::Confirm {
                title,
                time: caption,
                snooze_open: false,
                icon,
                rain,
            },
            Style::Notice => Card::Notice {
                title,
                time: caption,
                icon,
                rain,
            },
        })
    }

    /// 今天要上班、明天放假（看辦公日曆，含提醒頁手動設的那幾天）。週六講週日不算（今天本來就放假）。
    fn day_off_tomorrow(&self, today: NaiveDate) -> bool {
        let overrides = petkit::reminders::ReminderFile::load(&self.paths.reminders)
            .map(|f| f.day_overrides)
            .unwrap_or_default();
        let (calendar, _) = petkit::holidays::load_calendar(&self.paths.holiday_cache, overrides);
        calendar.is_workday(today) && !calendar.is_workday(today + TimeDelta::days(1))
    }

    fn summary_icon(&self, config: &Config, now: NaiveDateTime, day: Day) -> Icon {
        let date = match day {
            Day::Today => now.date(),
            Day::Tomorrow => now.date() + TimeDelta::days(1),
        };
        self.cache_for(config)
            .and_then(|c| weather::summarize_day(&c.hours, date))
            .map_or(WEATHER_ICON, |(s, ..)| sky_icon(s.sky))
    }

    fn ask(&mut self, day: Day, ctx: &mut Ctx) {
        if !self.wants.contains(&Want {
            day,
            scheduled: false,
        }) {
            self.wants.push(Want {
                day,
                scheduled: false,
            });
        }
        // 使用者叫的不等重試的冷卻。
        self.retry_after = None;
        self.flush(ctx);
    }
}

fn key_problem(error: FetchError) -> bool {
    matches!(error, FetchError::NoKey | FetchError::BadKey)
}

fn mean(s: &Summary) -> i32 {
    (s.min + s.max) / 2
}

/// `sky`（雨、雷雨、雪）在 `[from, until)` 從幾點下到幾點，接在「今天／明天」後面：「下午 2～5 點」。
/// 斷斷續續好幾段只講最早那段，其他的看框上的降雨條；整段都在下就是「一整天都」（明天）或「接下來都」（今天）。
/// 一小時算不算看那一小時的天氣（已經照降雨機率對齊過，`Sky::settled`），句子才不會跟圖示、標題對不上。
fn wet_when(
    hours: &[Hour],
    from: NaiveDateTime,
    until: NaiveDateTime,
    sky: Sky,
    day: Day,
) -> String {
    if !sky.wet() {
        return String::new();
    }
    let mut span: Vec<&Hour> = hours
        .iter()
        .filter(|h| h.at >= from && h.at < until)
        .collect();
    span.sort_by_key(|h| h.at);
    let wet = |h: &Hour| h.sky == sky;
    let Some(start) = span.iter().position(|h| wet(h)) else {
        return String::new();
    };
    let end = span[start..]
        .iter()
        .position(|h| !wet(h))
        .map_or(span.len(), |n| start + n);
    if start == 0 && end == span.len() {
        return match day {
            Day::Today => "接下來都",
            Day::Tomorrow => "一整天都",
        }
        .to_owned();
    }
    let a = span[start].at.hour();
    let b = span[end - 1].at.hour() + 1;
    // 結束的鐘點跟著最後下雨那一小時：「下午 2～6 點」而不是「下午 2 點到晚上 6 點」。
    let (wa, wb) = (hour_word(a), hour_word(b - 1));
    if wa == wb {
        format!("{wa} {}～{} 點", clock(a), clock(b))
    } else {
        format!("{wa} {} 點到{wb} {} 點", clock(a), clock(b))
    }
}

/// 12 小時制的鐘點（0 點、12 點、24 點都念 12）。
fn clock(hour: u32) -> u32 {
    match hour % 12 {
        0 => 12,
        h => h,
    }
}

/// 那一天 0～24 點每小時的降雨機率；講今天時，現在這一小時以前的算已經過去。
/// 還沒過的鐘點都是 0（或沒有預報）就不畫：一整排空格子什麼都沒講，第二行的「降雨 0%」已經講了。
fn hourly_rain(hours: &[Hour], date: NaiveDate, past: usize) -> Option<HourlyRain> {
    let chances: Vec<Option<u8>> = (0..HOURS_PER_DAY)
        .map(|h| {
            let at = date.and_hms_opt(h as u32, 0, 0)?;
            hours.iter().find(|x| x.at == at).map(|x| x.rain_chance)
        })
        .collect();
    chances[past.min(HOURS_PER_DAY)..]
        .iter()
        .any(|c| c.is_some_and(|c| c > 0))
        .then_some(HourlyRain { chances, past })
}

/// 框上那句：天氣（會下東西的話加上 `when` 時段），加上最要緊的一個提醒（帶傘 > 變冷 > 放假）。
fn line(day: Day, s: &Summary, when: String, colder: bool, day_off: bool) -> String {
    let d = day.label();
    let sky = match s.sky {
        Sky::Clear => format!("{d}是大晴天"),
        Sky::PartlyCloudy => format!("{d}晴時多雲"),
        Sky::Cloudy => format!("{d}多雲"),
        Sky::Fog => format!("{d}有霧"),
        Sky::Rain => format!("{d}{when}會下雨"),
        Sky::Thunder => format!("{d}{when}可能有雷雨"),
        Sky::Snow => format!("{d}{when}可能會下雪"),
    };
    if s.rain_chance >= RAIN_LIKELY {
        format!("{sky}，記得帶傘喔～")
    } else if colder {
        format!("{sky}，會變冷，多穿一件喔～")
    } else if day_off {
        if s.sky.wet() {
            format!("{sky}，放假在家耍廢也不錯～")
        } else {
            format!("{sky}，放假可以出去走走耶～")
        }
    } else {
        format!("{sky}耶～")
    }
}

fn error_line(error: FetchError) -> &'static str {
    match error {
        FetchError::Network => "看不到天氣耶～網路好像不通，等一下再問我一次好嗎",
        FetchError::NoKey => "氣象署的授權碼還沒填耶～到設定的天氣那頁填一下好嗎",
        FetchError::BadKey => "氣象署說授權碼不對耶～到設定的天氣那頁看一下好嗎",
        FetchError::BadData => "天氣資料怪怪的耶～等一下再問我一次好嗎",
    }
}

pub fn sky_icon(sky: Sky) -> Icon {
    match sky {
        Sky::Clear => Icon::Sun,
        Sky::PartlyCloudy => Icon::CloudSun,
        Sky::Cloudy => Icon::Cloud,
        Sky::Fog => Icon::CloudFog,
        Sky::Rain => Icon::CloudRain,
        Sky::Thunder => Icon::CloudLightning,
        Sky::Snow => Icon::Snowflake,
    }
}

impl Module for WeatherModule {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        "天氣"
    }

    fn tick(&mut self, ctx: &mut Ctx) {
        let c = ctx.config;
        if Self::town(c).is_none() {
            return;
        }
        let now = ctx.now;
        let today = now.date();
        let due = [
            (
                Day::Today,
                c.weather_today,
                c.weather_today_at,
                self.saved.today_said,
            ),
            (
                Day::Tomorrow,
                c.weather_tomorrow,
                c.weather_tomorrow_at,
                self.saved.tomorrow_said,
            ),
        ];
        for (day, on, at, said) in due {
            let want = Want {
                day,
                scheduled: true,
            };
            if on && now.time() >= at && said != Some(today) && !self.wants.contains(&want) {
                self.wants.push(want);
            }
        }
        let (ready, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.saved.snoozed)
            .into_iter()
            .partition(|(at, _)| *at <= now);
        self.saved.snoozed = later;
        if !ready.is_empty() {
            for (_, day) in ready {
                self.wants.push(Want {
                    day,
                    scheduled: false,
                });
            }
            self.save();
        }
        if !self.wants.is_empty() {
            self.flush(ctx);
        } else if !self.fresh(ctx.config, now, REFRESH) {
            self.request(ctx);
        }
    }

    fn on_event(&mut self, event: &ModuleEvent, ctx: &mut Ctx) {
        match event {
            ModuleEvent::WeatherUpdated => self.fetched(ctx),
            ModuleEvent::Menu(MENU_TODAY) => self.ask(Day::Today, ctx),
            ModuleEvent::Menu(MENU_TOMORROW) => self.ask(Day::Tomorrow, ctx),
            ModuleEvent::Menu(MENU_SETTINGS) => ctx.out.push(Request::OpenSettings {
                page: SETTINGS_PAGE,
            }),
            ModuleEvent::Card {
                key,
                action: CardAction::Snooze(minutes),
            } => {
                let day = if key.starts_with(Day::Tomorrow.key_prefix()) {
                    Day::Tomorrow
                } else {
                    Day::Today
                };
                self.saved
                    .snoozed
                    .push((ctx.now + TimeDelta::minutes(i64::from(*minutes)), day));
                self.save();
            }
            ModuleEvent::Command(v) => match v["cmd"].as_str() {
                Some(ipc::CMD_WEATHER) => {
                    let day = if v["day"].as_str() == Some(ipc::WEATHER_TOMORROW) {
                        Day::Tomorrow
                    } else {
                        Day::Today
                    };
                    self.ask(day, ctx);
                }
                Some(ipc::CMD_WEATHER_REFRESH) => {
                    self.requested_at = None;
                    self.retry_after = None;
                    self.request(ctx);
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn menu(&self, now: NaiveDateTime, config: &Config) -> Vec<MenuRow> {
        if Self::town(config).is_none() {
            return Vec::new();
        }
        vec![MenuRow::Choices {
            item: (MENU_SETTINGS, "天氣".to_owned(), WEATHER_ICON),
            choices: vec![
                (
                    MENU_TODAY,
                    "今天".to_owned(),
                    Some(self.summary_icon(config, now, Day::Today)),
                ),
                (
                    MENU_TOMORROW,
                    "明天".to_owned(),
                    Some(self.summary_icon(config, now, Day::Tomorrow)),
                ),
            ],
        }]
    }

    /// 講今天的；過了每天講明天的那個時間（就算那則關著也照這個時間分），或今天已經沒剩幾個鐘點，就講明天的。
    /// 快取太舊（一直抓不到）就不講，不拿舊的預報充數。
    fn upcoming(&self, now: NaiveDateTime, config: &Config) -> Vec<Upcoming> {
        if !self.fresh(config, now, REFRESH * STALE_AFTER_REFRESHES) {
            return Vec::new();
        }
        let first = if now.time() >= config.weather_tomorrow_at {
            Day::Tomorrow
        } else {
            Day::Today
        };
        let card = self
            .card(first, config, now)
            .or_else(|| self.card(Day::Tomorrow, config, now));
        card.map(|card| Upcoming {
            kind: UpcomingKind::Weather,
            at: now,
            card: card.into_notice(),
        })
        .into_iter()
        .collect()
    }

    /// 要按完成的天氣框重開後：同一天的照樣再跳，過了那天就不跳（「今天」的框隔天看是錯的）。
    /// 跨午夜時核心也會交回來一次，同樣收掉。
    fn restore_card(&mut self, key: &str, card: Card, now: NaiveDateTime) -> Option<Card> {
        let (_, date) = key.split_once(':')?;
        (date.parse::<NaiveDate>().ok()? == now.date()).then_some(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use petkit::weather::{Hour, Source};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// 2026-12-01 是星期二。
    fn at(d: u32, h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, d)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
    }

    const TOWN: &str = "66000060";

    fn config() -> Config {
        Config {
            weather_town: TOWN.into(),
            ..Config::default()
        }
    }

    fn paths() -> Paths {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "petcore-weather-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Paths {
            state: dir.join("weather-state.json"),
            cache: dir.join("weather.json"),
            holiday_cache: dir.join("holidays"),
            reminders: dir.join("reminders.json"),
        }
    }

    /// 12/1 晴 18～26 度；12/2 起下雨、降雨 60%、11～15 度。
    fn write_cache(p: &Paths, fetched_at: Option<NaiveDateTime>, error: Option<FetchError>) {
        let mut hours = Vec::new();
        for d in 1..=3 {
            for h in 0..24 {
                let (temp, rain_chance, sky) = if d == 1 {
                    (18.0 + (h as f32 / 3.0).min(8.0), 0, Sky::Clear)
                } else {
                    (11.0 + (h as f32 / 6.0).min(4.0), 60, Sky::Rain)
                };
                hours.push(Hour {
                    at: at(d, h, 0),
                    temp,
                    rain_chance,
                    sky,
                });
            }
        }
        Cache {
            town: TOWN.into(),
            source: Source::OpenMeteo,
            fetched_at,
            hours,
            tried_at: fetched_at.unwrap_or(at(1, 0, 0)),
            error,
        }
        .save(&p.cache)
        .unwrap();
    }

    fn reopen(p: &Paths) -> Paths {
        Paths {
            state: p.state.clone(),
            cache: p.cache.clone(),
            holiday_cache: p.holiday_cache.clone(),
            reminders: p.reminders.clone(),
        }
    }

    fn run(
        m: &mut WeatherModule,
        config: &Config,
        now: NaiveDateTime,
        f: impl FnOnce(&mut WeatherModule, &mut Ctx),
    ) -> Vec<Request> {
        let mut out = Vec::new();
        f(
            m,
            &mut Ctx {
                now,
                config,
                out: &mut out,
            },
        );
        out
    }

    fn tick(m: &mut WeatherModule, config: &Config, now: NaiveDateTime) -> Vec<Request> {
        run(m, config, now, |m, ctx| m.tick(ctx))
    }

    fn event(
        m: &mut WeatherModule,
        config: &Config,
        now: NaiveDateTime,
        e: ModuleEvent,
    ) -> Vec<Request> {
        run(m, config, now, |m, ctx| m.on_event(&e, ctx))
    }

    fn card_keys(out: &[Request]) -> Vec<String> {
        out.iter()
            .filter_map(|r| match r {
                Request::Card { key, .. } => Some(key.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn says_today_at_time_a_and_tomorrow_at_time_b_once_each() {
        let p = paths();
        let c = config();
        write_cache(&p, Some(at(1, 8, 0)), None);
        let mut m = WeatherModule::new(reopen(&p), &c, at(1, 7, 0));
        assert!(card_keys(&tick(&mut m, &c, at(1, 8, 29))).is_empty());
        assert_eq!(
            card_keys(&tick(&mut m, &c, at(1, 8, 30))),
            ["today:2026-12-01"]
        );
        assert!(card_keys(&tick(&mut m, &c, at(1, 8, 31))).is_empty());
        // 晚上快取舊了：先抓，抓回來才講。
        assert_eq!(tick(&mut m, &c, at(1, 20, 0)), [Request::FetchWeather]);
        write_cache(&p, Some(at(1, 20, 0)), None);
        let out = event(&mut m, &c, at(1, 20, 0), ModuleEvent::WeatherUpdated);
        assert_eq!(card_keys(&out), ["tomorrow:2026-12-01"]);
        assert!(card_keys(&tick(&mut m, &c, at(1, 20, 1))).is_empty());
    }

    #[test]
    fn only_what_the_menu_asked_for_answers_the_user() {
        let replies = |out: &[Request]| -> Vec<bool> {
            out.iter()
                .filter_map(|r| match r {
                    Request::Card { show, .. } => Some(show.reply),
                    _ => None,
                })
                .collect()
        };
        let p = paths();
        let c = config();
        write_cache(&p, Some(at(1, 8, 0)), None);
        let mut m = WeatherModule::new(reopen(&p), &c, at(1, 7, 0));
        let out = event(&mut m, &c, at(1, 8, 10), ModuleEvent::Menu(MENU_TOMORROW));
        assert_eq!(replies(&out), [true]);
        assert_eq!(replies(&tick(&mut m, &c, at(1, 8, 30))), [false]);
    }

    #[test]
    fn a_switched_off_time_stays_quiet() {
        let p = paths();
        let c = Config {
            weather_today: false,
            ..config()
        };
        write_cache(&p, Some(at(1, 8, 0)), None);
        let mut m = WeatherModule::new(reopen(&p), &c, at(1, 7, 0));
        assert!(card_keys(&tick(&mut m, &c, at(1, 8, 30))).is_empty());
    }

    #[test]
    fn missed_while_closed_is_said_once_when_back_even_across_restarts() {
        let p = paths();
        let c = config();
        drop(WeatherModule::new(reopen(&p), &c, at(1, 7, 0)));
        write_cache(&p, Some(at(1, 10, 0)), None);
        let mut m = WeatherModule::new(reopen(&p), &c, at(1, 10, 0));
        assert_eq!(
            card_keys(&tick(&mut m, &c, at(1, 10, 0))),
            ["today:2026-12-01"]
        );
        let mut m = WeatherModule::new(reopen(&p), &c, at(1, 10, 5));
        assert!(card_keys(&tick(&mut m, &c, at(1, 10, 5))).is_empty());
        // 前一晚的「明天」沒講到，隔天早上也不補（過了午夜就不算數）。
        write_cache(&p, Some(at(2, 7, 0)), None);
        let mut m = WeatherModule::new(reopen(&p), &c, at(2, 7, 0));
        assert!(card_keys(&tick(&mut m, &c, at(2, 7, 0))).is_empty());
    }

    #[test]
    fn switching_it_on_in_the_evening_does_not_pop_two_cards() {
        let p = paths();
        let c = config();
        write_cache(&p, Some(at(1, 21, 0)), None);
        let mut m = WeatherModule::new(reopen(&p), &c, at(1, 21, 0));
        assert!(card_keys(&tick(&mut m, &c, at(1, 21, 0))).is_empty());
    }

    #[test]
    fn asking_with_no_network_says_so_but_the_scheduled_one_waits_quietly() {
        let p = paths();
        let c = config();
        let mut m = WeatherModule::new(reopen(&p), &c, at(1, 8, 0));
        assert_eq!(tick(&mut m, &c, at(1, 8, 30)), [Request::FetchWeather]);
        write_cache(&p, None, Some(FetchError::Network));
        let out = event(&mut m, &c, at(1, 8, 30), ModuleEvent::WeatherUpdated);
        assert!(out.is_empty(), "scheduled: no error card, {out:?}");
        assert!(tick(&mut m, &c, at(1, 8, 34)).is_empty());
        assert_eq!(tick(&mut m, &c, at(1, 8, 35)), [Request::FetchWeather]);
        assert!(event(&mut m, &c, at(1, 8, 35), ModuleEvent::WeatherUpdated).is_empty());

        // 使用者叫的不等重試的冷卻，抓不到要回話。
        let out = event(&mut m, &c, at(1, 8, 36), ModuleEvent::Menu(MENU_TOMORROW));
        assert_eq!(out, [Request::FetchWeather]);
        let out = event(&mut m, &c, at(1, 8, 36), ModuleEvent::WeatherUpdated);
        assert!(matches!(
            &out[..],
            [Request::Card { card: Card::Info { title, .. }, .. }] if title == error_line(FetchError::Network)
        ));
    }

    #[test]
    fn snooze_comes_back_even_after_a_restart() {
        let p = paths();
        let c = Config {
            weather_style: Style::Confirm,
            ..config()
        };
        write_cache(&p, Some(at(1, 8, 30)), None);
        let mut m = WeatherModule::new(reopen(&p), &c, at(1, 8, 0));
        assert_eq!(card_keys(&tick(&mut m, &c, at(1, 8, 30))).len(), 1);
        event(
            &mut m,
            &c,
            at(1, 8, 31),
            ModuleEvent::Card {
                key: "today:2026-12-01",
                action: CardAction::Snooze(15),
            },
        );
        let mut m = WeatherModule::new(reopen(&p), &c, at(1, 8, 40));
        assert!(card_keys(&tick(&mut m, &c, at(1, 8, 45))).is_empty());
        assert_eq!(
            card_keys(&tick(&mut m, &c, at(1, 8, 46))),
            ["today:2026-12-01"]
        );
    }

    #[test]
    fn the_line_adds_the_one_tip_that_matters_most() {
        let s = |sky, rain_chance| Summary {
            sky,
            min: 15,
            max: 20,
            rain_chance,
        };
        assert_eq!(
            line(Day::Tomorrow, &s(Sky::Rain, 60), "下午".into(), true, true),
            "明天下午會下雨，記得帶傘喔～"
        );
        assert_eq!(
            line(
                Day::Tomorrow,
                &s(Sky::Cloudy, 10),
                String::new(),
                true,
                true
            ),
            "明天多雲，會變冷，多穿一件喔～"
        );
        assert_eq!(
            line(Day::Tomorrow, &s(Sky::Clear, 0), String::new(), false, true),
            "明天是大晴天，放假可以出去走走耶～"
        );
        assert_eq!(
            line(
                Day::Today,
                &s(Sky::PartlyCloudy, 0),
                String::new(),
                false,
                false
            ),
            "今天晴時多雲耶～"
        );
    }

    #[test]
    fn rain_says_which_part_of_the_day() {
        // 12/2 白天：`rainy` 那幾個鐘頭下雨（降雨 70%），其他多雲。
        let day = |rainy: &[u32]| -> Vec<Hour> {
            (0..24)
                .map(|h| {
                    let (sky, rain_chance) = if rainy.contains(&h) {
                        (Sky::Rain, 70)
                    } else {
                        (Sky::Cloudy, 0)
                    };
                    Hour {
                        at: at(2, h, 0),
                        temp: 15.0,
                        rain_chance,
                        sky,
                    }
                })
                .collect()
        };
        let tomorrow =
            |hours: &[Hour]| wet_when(hours, at(2, 6, 0), at(2, 21, 0), Sky::Rain, Day::Tomorrow);
        assert_eq!(tomorrow(&day(&[14, 15, 16])), "下午 2～5 點");
        assert_eq!(tomorrow(&day(&[16, 17])), "下午 4～6 點");
        assert_eq!(tomorrow(&day(&[11, 12, 13])), "早上 11 點到下午 2 點");
        // 斷斷續續：只講最早那段（其他的看降雨條）。
        assert_eq!(tomorrow(&day(&[9, 19])), "早上 9～10 點");
        assert_eq!(tomorrow(&day(&(6..21).collect::<Vec<_>>())), "一整天都");
        // 下午兩點叫牠講今天：早上已經過了，只講剩下的；剩下的全在下就是「接下來都」。
        assert_eq!(
            wet_when(
                &day(&[9, 19]),
                at(2, 14, 0),
                at(2, 21, 0),
                Sky::Rain,
                Day::Today
            ),
            "晚上 7～8 點"
        );
        assert_eq!(
            wet_when(
                &day(&(14..21).collect::<Vec<_>>()),
                at(2, 14, 0),
                at(2, 21, 0),
                Sky::Rain,
                Day::Today
            ),
            "接下來都"
        );
        // 晚上九點後講今天，看到午夜。
        assert_eq!(
            wet_when(
                &day(&[23]),
                at(2, 21, 30),
                at(3, 0, 0),
                Sky::Rain,
                Day::Today
            ),
            "晚上 11～12 點"
        );
        assert_eq!(
            wet_when(
                &day(&[14]),
                at(2, 6, 0),
                at(2, 21, 0),
                Sky::Cloudy,
                Day::Tomorrow
            ),
            ""
        );

        // 跳出來的框：12/2 整天下雨。
        let p = paths();
        let c = config();
        write_cache(&p, Some(at(1, 20, 0)), None);
        let m = WeatherModule::new(reopen(&p), &c, at(1, 20, 0));
        let shown = |day: Day, now: NaiveDateTime| match m.card(day, &c, now) {
            Some(Card::Notice { title, rain, .. } | Card::Confirm { title, rain, .. }) => {
                (title, rain)
            }
            other => panic!("unexpected card {other:?}"),
        };
        let (title, rain) = shown(Day::Tomorrow, at(1, 20, 0));
        assert_eq!(title, "明天一整天都會下雨，記得帶傘喔～");
        let rain = rain.expect("a rainy day has the rain strip");
        // 降雨條是明天 0～24 點、一格都還沒過；`write_cache` 只到 12/3，12/2 每小時都有。
        assert_eq!(rain.chances, vec![Some(60); HOURS_PER_DAY]);
        assert_eq!(rain.past, 0);
        // 12/1 一整天降雨 0%：不畫降雨條。
        assert_eq!(shown(Day::Today, at(1, 14, 30)).1, None);
        // 隔天講今天：現在這一小時以前的算過去了。
        let (_, rain) = shown(Day::Today, at(2, 14, 30));
        assert_eq!(rain.map(|r| r.past), Some(14));
    }

    #[test]
    fn the_menu_title_opens_the_weather_settings() {
        let c = config();
        let p = paths();
        let mut m = WeatherModule::new(reopen(&p), &c, at(1, 7, 0));
        let id = match m.menu(at(1, 7, 0), &c).pop() {
            Some(MenuRow::Choices { item: (id, ..), .. }) => id,
            _ => panic!("weather menu row missing"),
        };
        assert_eq!(
            event(&mut m, &c, at(1, 7, 0), ModuleEvent::Menu(id)),
            [Request::OpenSettings {
                page: SETTINGS_PAGE
            }]
        );
    }

    #[test]
    fn menu_buttons_show_each_days_weather() {
        let c = config();
        let icons = |m: &WeatherModule| match m.menu(at(1, 7, 0), &c).pop() {
            Some(MenuRow::Choices {
                item: (_, _, icon),
                choices,
            }) => (
                icon,
                choices.into_iter().map(|(_, _, i)| i).collect::<Vec<_>>(),
            ),
            _ => panic!("weather menu row missing"),
        };
        let p = paths();
        let m = WeatherModule::new(reopen(&p), &c, at(1, 7, 0));
        assert_eq!(icons(&m), (WEATHER_ICON, vec![Some(WEATHER_ICON); 2]));

        write_cache(&p, Some(at(1, 6, 0)), None);
        let m = WeatherModule::new(reopen(&p), &c, at(1, 7, 0));
        assert_eq!(
            icons(&m),
            (WEATHER_ICON, vec![Some(Icon::Sun), Some(Icon::CloudRain)])
        );
    }
}
