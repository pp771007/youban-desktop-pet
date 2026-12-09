//! 天氣：內建的鄉鎮清單、兩個資料來源（Open-Meteo、中央氣象署）、快取檔。
//! 核心在背景執行緒呼叫 `fetch` 並寫快取；設定程式讀快取顯示上次更新的狀態。
//!
//! 兩個來源都整理成同一種「逐小時」資料（`Hour`），要講今天、明天、現在都從這份算，
//! 換來源時講出來的話不會跟著變樣子。
//!
//! 鄉鎮清單（`data/weather_towns.csv`：代碼、縣市、鄉鎮、緯度、經度、氣象署資料集）取自氣象署各縣市的
//! 鄉鎮三天預報。座標在鄉鎮公所一帶、人住的地方：**不要換成行政區的幾何中心** —— 山地鄉的中心點在
//! 一兩千公尺的山上，Open-Meteo 照那個海拔算氣溫，會比住的地方低十度以上（秀林鄉中心點 2353 公尺、
//! 氣象署的點 336 公尺）。

use std::fs;
use std::io;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use chrono::{NaiveDate, NaiveDateTime, TimeDelta};
use serde::{Deserialize, Serialize};

use crate::config::write_atomic;

const TOWNS_CSV: &str = include_str!("../data/weather_towns.csv");
const OPEN_METEO_URL: &str = "https://api.open-meteo.com/v1/forecast";
/// Open-Meteo 抓幾天（今天、明天，再多一天給晚上講明天時跨過午夜用）。
const OPEN_METEO_DAYS: &str = "3";
const CWA_URL: &str = "https://opendata.cwa.gov.tw/api/v1/rest/datastore/";
const TIMEZONE: &str = "Asia/Taipei";
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
/// 氣象署的「天氣現象」與「降雨機率」每格涵蓋幾小時（三天預報）。
const CWA_SLOT_HOURS: i64 = 3;
/// 一個時段的降雨機率到這裡以上，「有雨」的天氣現象才算數（不然一整天被某一格的短暫陣雨說成「會下雨」）。
/// 跟帶傘的門檻用同一個數字：會叫人帶傘的雨才值得講。
pub const RAIN_LIKELY: u8 = 30;
/// 現在的氣溫到這裡以上算很熱、以下算很冷（中央氣象署的大陸冷氣團是臺北低溫 14 度以下）。閒聊與頭上的特效共用。
pub const HOT_FROM: f32 = 32.0;
pub const COLD_UNTIL: f32 = 14.0;
/// 白天：這段時間才講太陽、冒太陽（晴天的晚上講「太陽好大」很怪）。
pub const SUNNY_HOURS: std::ops::Range<u32> = 8..17;
/// 「一天」看幾點到幾點：半夜的預報跟出門要不要帶傘無關。
pub const DAY_FROM: u32 = 6;
pub const DAY_UNTIL: u32 = 21;

/// 天氣分這幾類：卡片的圖示、桌寵講的話、頭上的特效都照它。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sky {
    Clear,
    PartlyCloudy,
    Cloudy,
    Fog,
    Rain,
    Thunder,
    Snow,
}

impl Sky {
    /// 會下東西（雨、雷雨、雪）。
    pub fn wet(self) -> bool {
        matches!(self, Sky::Rain | Sky::Thunder | Sky::Snow)
    }

    /// 跟那一小時的降雨機率對齊：機率到 `RAIN_LIKELY` 就算雨，不到的雨算多雲；雷、雪照來源的。
    /// Open-Meteo 的天氣代碼是解析度最高的模型跑一次的結果，降雨機率是另外 30 次系集模擬裡幾次會下，
    /// 兩個各算各的，原樣畫出來會有「晴時多雲、降雨 57%」這種圖示跟機率對不上的鐘點。
    /// 氣象署的天氣現象與降雨機率本來就一致，套了不會變。
    pub fn settled(self, rain_chance: u8) -> Sky {
        match self {
            Sky::Thunder | Sky::Snow => self,
            _ if rain_chance >= RAIN_LIKELY => Sky::Rain,
            Sky::Rain => Sky::Cloudy,
            _ => self,
        }
    }

    /// Open-Meteo 的天氣代碼（WMO 4677）。
    fn from_wmo(code: i64) -> Sky {
        match code {
            0 | 1 => Sky::Clear,
            2 => Sky::PartlyCloudy,
            45 | 48 => Sky::Fog,
            51..=67 | 80..=82 => Sky::Rain,
            71..=77 | 85 | 86 => Sky::Snow,
            95..=99 => Sky::Thunder,
            _ => Sky::Cloudy,
        }
    }

    /// 氣象署的天氣現象文字（「晴時多雲」「多雲短暫陣雨或雷雨」……）。
    /// 看文字不看代碼：代碼表有四十幾種組合，文字裡的關鍵字就是分類本身。
    fn from_cwa(text: &str) -> Sky {
        if text.contains('雷') {
            Sky::Thunder
        } else if text.contains('雪') {
            Sky::Snow
        } else if text.contains('雨') {
            Sky::Rain
        } else if text.contains('霧') {
            Sky::Fog
        } else if text == "晴" {
            Sky::Clear
        } else if text.contains('晴') {
            Sky::PartlyCloudy
        } else {
            Sky::Cloudy
        }
    }
}

/// 一個鄉鎮。座標保留原本的文字，原樣放進網址。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Town {
    pub code: &'static str,
    pub county: &'static str,
    pub name: &'static str,
    #[serde(skip)]
    lat: &'static str,
    #[serde(skip)]
    lon: &'static str,
    /// 這個縣市在氣象署的三天鄉鎮預報資料集（`F-D0047-0xx`）。
    #[serde(skip)]
    cwa_dataset: &'static str,
}

/// 全部 368 個鄉鎮，照北到南、外島最後的縣市順序。
pub fn towns() -> &'static [Town] {
    static TOWNS: OnceLock<Vec<Town>> = OnceLock::new();
    TOWNS.get_or_init(|| {
        TOWNS_CSV
            .lines()
            .filter(|l| !l.is_empty())
            .map(|line| {
                let f: Vec<&'static str> = line.split(',').collect();
                Town {
                    code: f[0],
                    county: f[1],
                    name: f[2],
                    lat: f[3],
                    lon: f[4],
                    cwa_dataset: f[5],
                }
            })
            .collect()
    })
}

pub fn town(code: &str) -> Option<&'static Town> {
    towns().iter().find(|t| t.code == code)
}

/// 離最近的鄉鎮超過這麼遠，就當成不在台灣（澎湖、蘭嶼、金馬都有自己的鄉鎮，
/// 本島山區離鄉鎮公所最遠也在這以內）。
const NEAREST_TOWN_MAX_KM: f64 = 50.0;

/// 離這個座標最近的鄉鎮（比的是鄉鎮公所一帶的座標）；不在台灣附近是 `None`。
pub fn nearest_town(lat: f64, lon: f64) -> Option<&'static Town> {
    // 台灣這麼小的範圍，把經緯度攤平成公里來比就夠準。
    const KM_PER_DEG_LAT: f64 = 110.57;
    const KM_PER_DEG_LON_AT_EQUATOR: f64 = 111.32;
    let km_per_deg_lon = KM_PER_DEG_LON_AT_EQUATOR * lat.to_radians().cos();
    let distance_km = |t: &Town| {
        let (Ok(t_lat), Ok(t_lon)) = (t.lat.parse::<f64>(), t.lon.parse::<f64>()) else {
            return f64::INFINITY;
        };
        ((t_lat - lat) * KM_PER_DEG_LAT).hypot((t_lon - lon) * km_per_deg_lon)
    };
    towns()
        .iter()
        .map(|t| (t, distance_km(t)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .filter(|(_, km)| *km <= NEAREST_TOWN_MAX_KM)
        .map(|(t, _)| t)
}

/// 資料來源。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    /// 不用金鑰。非商業免費，資料 CC BY 4.0（設定頁要標出處）。
    #[default]
    OpenMeteo,
    /// 中央氣象署開放資料：要玩家自己註冊的授權碼（存在 `secrets`，不放設定檔）。
    Cwa,
}

/// 一小時的天氣。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hour {
    pub at: NaiveDateTime,
    pub temp: f32,
    /// 降雨機率（%）。
    pub rain_chance: u8,
    pub sky: Sky,
}

/// 一段時間（例如今天白天）的天氣。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub sky: Sky,
    pub min: i32,
    pub max: i32,
    pub rain_chance: u8,
}

/// `[from, until)` 這段時間的天氣；資料沒涵蓋到就是 `None`。
/// 雷、雪、雨只要出現就算（雨已經照降雨機率對齊過，`Sky::settled`），其他照出現最多的那種。
pub fn summarize(hours: &[Hour], from: NaiveDateTime, until: NaiveDateTime) -> Option<Summary> {
    let span: Vec<&Hour> = hours
        .iter()
        .filter(|h| h.at >= from && h.at < until)
        .collect();
    if span.is_empty() {
        return None;
    }
    let max_temp = span.iter().map(|h| h.temp).fold(f32::MIN, f32::max);
    let min_temp = span.iter().map(|h| h.temp).fold(f32::MAX, f32::min);
    let rain_chance = span.iter().map(|h| h.rain_chance).max().unwrap_or(0);
    let skies: Vec<Sky> = span.iter().map(|h| h.sky).collect();
    let sky = [Sky::Thunder, Sky::Snow, Sky::Rain]
        .into_iter()
        .find(|s| skies.contains(s))
        .unwrap_or_else(|| {
            [Sky::Clear, Sky::PartlyCloudy, Sky::Cloudy, Sky::Fog]
                .into_iter()
                .max_by_key(|s| skies.iter().filter(|x| *x == s).count())
                .expect("non-empty list")
        });
    Some(Summary {
        sky,
        min: min_temp.round() as i32,
        max: max_temp.round() as i32,
        rain_chance,
    })
}

/// 某一天的白天（`DAY_FROM`～`DAY_UNTIL`），回傳那段的天氣與起訖。桌寵講明天、選單上的小圖示、設定頁都照這段算。
pub fn summarize_day(
    hours: &[Hour],
    date: NaiveDate,
) -> Option<(Summary, NaiveDateTime, NaiveDateTime)> {
    let from = date.and_hms_opt(DAY_FROM, 0, 0)?;
    let until = date.and_hms_opt(DAY_UNTIL, 0, 0)?;
    summarize(hours, from, until).map(|s| (s, from, until))
}

/// 今天「接下來」：早上看整個白天，下午只看剩下的；晚上 `DAY_UNTIL` 點以後看到午夜。
/// 桌寵講今天、設定頁的今天都照這段算，兩邊的數字才對得上。
pub fn summarize_rest_of_today(
    hours: &[Hour],
    now: NaiveDateTime,
) -> Option<(Summary, NaiveDateTime, NaiveDateTime)> {
    let today = now.date();
    let day_start = today.and_hms_opt(DAY_FROM, 0, 0)?;
    let day_end = today.and_hms_opt(DAY_UNTIL, 0, 0)?;
    let midnight = (today + TimeDelta::days(1)).and_hms_opt(0, 0, 0)?;
    let span = |from: NaiveDateTime, until: NaiveDateTime| {
        summarize(hours, from, until).map(|s| (s, from, until))
    };
    span(now.max(day_start), day_end).or_else(|| span(now, midnight))
}

/// 現在這一小時的天氣（資料沒涵蓋到現在就是 `None`）。
pub fn current(hours: &[Hour], now: NaiveDateTime) -> Option<Hour> {
    hours
        .iter()
        .find(|h| h.at <= now && now < h.at + TimeDelta::hours(1))
        .copied()
}

/// 抓不到的原因：講話時要說接下來怎麼辦，所以要分清楚是哪一種。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FetchError {
    /// 連不上（沒網路、逾時）：等一下再試就好。
    Network,
    /// 選了氣象署但還沒填授權碼。
    NoKey,
    /// 授權碼不對（氣象署回 401）。
    BadKey,
    /// 回來的資料看不懂或是空的。
    BadData,
}

/// 快取檔（`%LOCALAPPDATA%\youban-desktop-pet\weather.json`）。核心寫、設定程式讀。
/// 抓失敗時保留上次抓到的 `hours`，只更新 `tried_at` 與 `error`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cache {
    /// 這份資料是哪個鄉鎮、哪個來源的（換了設定就不能用）。
    pub town: String,
    pub source: Source,
    /// 上次抓成功的時間（沒成功過是 `None`）。
    pub fetched_at: Option<NaiveDateTime>,
    pub hours: Vec<Hour>,
    pub tried_at: NaiveDateTime,
    pub error: Option<FetchError>,
}

impl Cache {
    /// 沒有或壞掉都當成沒有（再抓一次就好）。檔案裡是來源給的原樣，讀出來的天氣已經跟降雨機率對齊（`Sky::settled`）：
    /// 讀天氣的都從這裡拿，講的話、框上的圖示、頭上的雨傘、設定頁的逐小時才會照同一條規則。
    pub fn load(path: &Path) -> Option<Cache> {
        let mut cache: Cache = serde_json::from_str(&fs::read_to_string(path).ok()?).ok()?;
        for h in &mut cache.hours {
            h.sky = h.sky.settled(h.rain_chance);
        }
        Some(cache)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        write_atomic(path, &serde_json::to_vec(self).map_err(io::Error::other)?)
    }

    /// 這份資料是不是現在這個設定的。
    pub fn matches(&self, town: &str, source: Source) -> bool {
        self.town == town && self.source == source
    }
}

/// 抓一次（會等到網路回來，在背景執行緒呼叫）。
pub fn fetch(source: Source, town: &Town, cwa_key: Option<&str>) -> Result<Vec<Hour>, FetchError> {
    let agent = agent();
    let hours = match source {
        Source::OpenMeteo => {
            let body = get(
                &agent,
                OPEN_METEO_URL,
                &[
                    ("latitude", town.lat),
                    ("longitude", town.lon),
                    (
                        "hourly",
                        "temperature_2m,precipitation_probability,weather_code",
                    ),
                    ("timezone", TIMEZONE),
                    ("forecast_days", OPEN_METEO_DAYS),
                ],
            )?;
            parse_open_meteo(&body)
        }
        Source::Cwa => {
            let key = cwa_key
                .map(str::trim)
                .filter(|k| !k.is_empty())
                .ok_or(FetchError::NoKey)?;
            let url = format!("{CWA_URL}{}", town.cwa_dataset);
            let body = get(
                &agent,
                &url,
                &[("Authorization", key), ("LocationName", town.name)],
            )?;
            parse_cwa(&body)
        }
    };
    hours.filter(|h| !h.is_empty()).ok_or(FetchError::BadData)
}

/// 401／403 要自己看（授權碼不對），不讓它變成跟連不上一樣的錯誤。
fn agent() -> ureq::Agent {
    crate::http::config(HTTP_TIMEOUT)
        .user_agent("youban-desktop-pet")
        .http_status_as_error(false)
        .build()
        .into()
}

fn get(agent: &ureq::Agent, url: &str, query: &[(&str, &str)]) -> Result<String, FetchError> {
    let mut req = agent.get(url);
    for (k, v) in query {
        req = req.query(*k, *v);
    }
    let mut resp = req.call().map_err(|_| FetchError::Network)?;
    match resp.status().as_u16() {
        200 => resp
            .body_mut()
            .read_to_string()
            .map_err(|_| FetchError::Network),
        401 | 403 => Err(FetchError::BadKey),
        _ => Err(FetchError::Network),
    }
}

fn parse_open_meteo(body: &str) -> Option<Vec<Hour>> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let h = &v["hourly"];
    let times = h["time"].as_array()?;
    let temps = h["temperature_2m"].as_array()?;
    let chances = h["precipitation_probability"].as_array()?;
    let codes = h["weather_code"].as_array()?;
    let mut out = Vec::with_capacity(times.len());
    for i in 0..times.len() {
        let at = NaiveDateTime::parse_from_str(times[i].as_str()?, "%Y-%m-%dT%H:%M").ok()?;
        // 最後幾小時偶爾是 null（模型還沒算到）：那幾格跳過。
        let (Some(temp), Some(code)) = (temps.get(i)?.as_f64(), codes.get(i)?.as_i64()) else {
            continue;
        };
        out.push(Hour {
            at,
            temp: temp as f32,
            rain_chance: chances.get(i)?.as_u64().unwrap_or(0).min(100) as u8,
            sky: Sky::from_wmo(code),
        });
    }
    Some(out)
}

/// 氣象署的三天鄉鎮預報：溫度逐小時，天氣現象與降雨機率每三小時一格，攤成逐小時。
fn parse_cwa(body: &str) -> Option<Vec<Hour>> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let location = &v["records"]["Locations"][0]["Location"][0];
    let element = |name: &str| -> Option<&Vec<serde_json::Value>> {
        location["WeatherElement"]
            .as_array()?
            .iter()
            .find(|e| e["ElementName"] == name)?["Time"]
            .as_array()
    };
    let time = |t: &serde_json::Value, field: &str| -> Option<NaiveDateTime> {
        // 「2026-12-01T06:00:00+08:00」：都是臺灣時間，去掉時區直接當本地時間。
        NaiveDateTime::parse_from_str(t[field].as_str()?.get(..19)?, "%Y-%m-%dT%H:%M:%S").ok()
    };
    let slots = |name: &str, value: &str| -> Option<Vec<(NaiveDateTime, String)>> {
        element(name)?
            .iter()
            .map(|t| {
                let v = &t["ElementValue"][0][value];
                Some((time(t, "StartTime")?, v.as_str()?.to_owned()))
            })
            .collect()
    };
    let chances = slots("3小時降雨機率", "ProbabilityOfPrecipitation")?;
    let skies = slots("天氣現象", "Weather")?;
    let covering = |list: &[(NaiveDateTime, String)], at: NaiveDateTime| -> Option<String> {
        list.iter()
            .find(|(start, _)| *start <= at && at < *start + TimeDelta::hours(CWA_SLOT_HOURS))
            .map(|(_, v)| v.clone())
    };
    let mut out = Vec::new();
    for t in element("溫度")? {
        let at = time(t, "DataTime")?;
        let temp: f32 = t["ElementValue"][0]["Temperature"].as_str()?.parse().ok()?;
        let Some(sky) = covering(&skies, at) else {
            continue;
        };
        out.push(Hour {
            at,
            temp,
            // 降雨機率可能是「-」（沒有預報）：當成 0。
            rain_chance: covering(&chances, at)
                .and_then(|p| p.parse::<u8>().ok())
                .unwrap_or(0)
                .min(100),
            sky: Sky::from_cwa(&sky),
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn at(d: u32, h: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, d)
            .unwrap()
            .and_hms_opt(h, 0, 0)
            .unwrap()
    }

    fn hour(d: u32, h: u32, temp: f32, rain_chance: u8, sky: Sky) -> Hour {
        Hour {
            at: at(d, h),
            temp,
            rain_chance,
            sky,
        }
    }

    #[test]
    fn every_town_has_a_unique_code_and_a_dataset() {
        let all = towns();
        assert_eq!(all.len(), 368);
        let mut codes: Vec<&str> = all.iter().map(|t| t.code).collect();
        codes.sort();
        codes.dedup();
        assert_eq!(codes.len(), 368);
        assert!(all.iter().all(|t| t.cwa_dataset.starts_with("F-D0047-")));
        assert_eq!(town("10017010").map(|t| t.name), Some("中正區"));
    }

    #[test]
    fn nearest_town_picks_the_closest_and_refuses_far_away() {
        // 台北 101、金門機場、東京。
        assert_eq!(
            nearest_town(25.0340, 121.5645).map(|t| t.code),
            Some("63000020")
        );
        assert_eq!(
            nearest_town(24.4279, 118.3592).map(|t| t.county),
            Some("金門縣")
        );
        assert_eq!(nearest_town(35.6812, 139.7671), None);
    }

    #[test]
    fn cwa_weather_text_maps_to_sky() {
        assert_eq!(Sky::from_cwa("晴"), Sky::Clear);
        assert_eq!(Sky::from_cwa("晴時多雲"), Sky::PartlyCloudy);
        assert_eq!(Sky::from_cwa("多雲時晴"), Sky::PartlyCloudy);
        assert_eq!(Sky::from_cwa("多雲時陰"), Sky::Cloudy);
        assert_eq!(Sky::from_cwa("陰短暫雨"), Sky::Rain);
        assert_eq!(Sky::from_cwa("多雲短暫陣雨或雷雨"), Sky::Thunder);
        assert_eq!(Sky::from_cwa("晴有霧"), Sky::Fog);
    }

    #[test]
    fn the_sky_read_from_the_cache_follows_the_rain_chance() {
        let path = std::env::temp_dir().join(format!("petkit-weather-{}.json", std::process::id()));
        let raw = [
            hour(1, 9, 20.0, 20, Sky::Rain),
            hour(1, 10, 20.0, 57, Sky::PartlyCloudy),
            hour(1, 11, 20.0, 30, Sky::Clear),
            hour(1, 12, 20.0, 29, Sky::Cloudy),
            hour(1, 13, 20.0, 10, Sky::Thunder),
            hour(1, 14, 20.0, 5, Sky::Snow),
            hour(1, 15, 20.0, 80, Sky::Rain),
        ];
        Cache {
            town: "66000050".into(),
            source: Source::OpenMeteo,
            fetched_at: Some(at(1, 8)),
            hours: raw.to_vec(),
            tried_at: at(1, 8),
            error: None,
        }
        .save(&path)
        .unwrap();
        let skies: Vec<Sky> = Cache::load(&path)
            .unwrap()
            .hours
            .iter()
            .map(|h| h.sky)
            .collect();
        let _ = fs::remove_file(&path);
        assert_eq!(
            skies,
            [
                Sky::Cloudy,
                Sky::Rain,
                Sky::Rain,
                Sky::Cloudy,
                Sky::Thunder,
                Sky::Snow,
                Sky::Rain
            ]
        );
    }

    #[test]
    fn likely_rain_or_any_thunder_wins_the_day() {
        let rainy = [
            hour(1, 9, 20.0, 10, Sky::Clear),
            hour(1, 12, 22.0, 60, Sky::Rain),
            hour(1, 15, 21.0, 10, Sky::Clear),
        ];
        assert_eq!(
            summarize(&rainy, at(1, 6), at(1, 21)).unwrap().sky,
            Sky::Rain
        );
        let stormy = [
            hour(1, 9, 20.0, 60, Sky::Rain),
            hour(1, 12, 22.0, 20, Sky::Thunder),
        ];
        assert_eq!(
            summarize(&stormy, at(1, 6), at(1, 21)).unwrap().sky,
            Sky::Thunder
        );
    }

    #[test]
    fn summary_only_looks_inside_the_window() {
        let hours = [
            hour(1, 3, 10.0, 0, Sky::Clear),
            hour(1, 9, 20.0, 0, Sky::Clear),
        ];
        assert_eq!(summarize(&hours, at(1, 6), at(1, 21)).unwrap().min, 20);
        assert_eq!(summarize(&hours, at(2, 6), at(2, 21)), None);
    }

    #[test]
    fn parses_open_meteo_hourly() {
        let body = r#"{"hourly":{"time":["2026-12-01T00:00","2026-12-01T01:00"],
            "temperature_2m":[18.4,null],"precipitation_probability":[5,0],"weather_code":[61,3]}}"#;
        let hours = parse_open_meteo(body).unwrap();
        assert_eq!(hours, vec![hour(1, 0, 18.4, 5, Sky::Rain)]);
    }

    #[test]
    fn parses_cwa_three_day_forecast() {
        let body = r#"{"records":{"Locations":[{"Location":[{"LocationName":"北區","WeatherElement":[
            {"ElementName":"溫度","Time":[
                {"DataTime":"2026-12-01T06:00:00+08:00","ElementValue":[{"Temperature":"17"}]},
                {"DataTime":"2026-12-01T07:00:00+08:00","ElementValue":[{"Temperature":"18"}]},
                {"DataTime":"2026-12-01T09:00:00+08:00","ElementValue":[{"Temperature":"21"}]}]},
            {"ElementName":"3小時降雨機率","Time":[
                {"StartTime":"2026-12-01T06:00:00+08:00","EndTime":"2026-12-01T09:00:00+08:00","ElementValue":[{"ProbabilityOfPrecipitation":"0"}]},
                {"StartTime":"2026-12-01T09:00:00+08:00","EndTime":"2026-12-01T12:00:00+08:00","ElementValue":[{"ProbabilityOfPrecipitation":"40"}]}]},
            {"ElementName":"天氣現象","Time":[
                {"StartTime":"2026-12-01T06:00:00+08:00","EndTime":"2026-12-01T09:00:00+08:00","ElementValue":[{"Weather":"晴","WeatherCode":"01"}]},
                {"StartTime":"2026-12-01T09:00:00+08:00","EndTime":"2026-12-01T12:00:00+08:00","ElementValue":[{"Weather":"多雲短暫雨","WeatherCode":"08"}]}]}
        ]}]}]}}"#;
        let hours = parse_cwa(body).unwrap();
        assert_eq!(
            hours,
            vec![
                hour(1, 6, 17.0, 0, Sky::Clear),
                hour(1, 7, 18.0, 0, Sky::Clear),
                hour(1, 9, 21.0, 40, Sky::Rain),
            ]
        );
    }
}
