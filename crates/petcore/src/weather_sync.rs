//! 背景抓天氣：跑完就結束的一次性執行緒，結果寫進快取檔（`weather::Cache`），再通知主執行緒。
//! 抓失敗時保留上次抓到的資料，只記下這次為什麼失敗。

use std::path::PathBuf;
use std::thread;

use petkit::secrets;
use petkit::weather::{self, Cache, Source};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::log;

pub const WM_WEATHER_UPDATED: u32 = WM_APP + 7;

/// 回傳 `false` = 執行緒開不起來（呼叫端當作這次沒抓）。
pub fn spawn(town_code: String, source: Source, cache_path: PathBuf, notify: HWND) -> bool {
    let target = notify.0 as isize;
    thread::Builder::new()
        .name("weather-sync".into())
        .spawn(move || {
            let Some(town) = weather::town(&town_code) else {
                return;
            };
            // 授權碼每次現讀：設定程式剛換過的，下一次抓就用新的。
            let key = (source == Source::Cwa)
                .then(|| secrets::read(secrets::CWA_KEY))
                .flatten();
            let now = chrono::Local::now().naive_local();
            let old = Cache::load(&cache_path).filter(|c| c.matches(&town_code, source));
            let cache = match weather::fetch(source, town, key.as_deref()) {
                Ok(hours) => Cache {
                    town: town_code,
                    source,
                    fetched_at: Some(now),
                    hours,
                    tried_at: now,
                    error: None,
                },
                Err(e) => {
                    log!("weather fetch failed: {e:?}");
                    Cache {
                        town: town_code,
                        source,
                        fetched_at: old.as_ref().and_then(|c| c.fetched_at),
                        hours: old.map(|c| c.hours).unwrap_or_default(),
                        tried_at: now,
                        error: Some(e),
                    }
                }
            };
            if let Err(e) = cache.save(&cache_path) {
                log!("save weather cache failed: {e}");
            }
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(target as _)),
                    WM_WEATHER_UPDATED,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        })
        .inspect_err(|e| log!("spawn weather sync failed: {e}"))
        .is_ok()
}
