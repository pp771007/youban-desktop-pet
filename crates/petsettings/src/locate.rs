//! 天氣地點的「目前位置」：問 Windows 的定位（跟「地圖」同一套，多半靠 Wi-Fi），再挑最近的鄉鎮。
//! 只在玩家按按鈕時問一次，座標不存下來。

use std::time::Duration;

use petkit::weather;
use serde::Serialize;
use windows::Devices::Geolocation::{GeolocationAccessStatus, Geolocator};

/// 最近問過的位置在這麼久以內就直接用（不用等 Wi-Fi 重掃）。
const MAX_AGE: Duration = Duration::from_secs(10 * 60);
const TIMEOUT: Duration = Duration::from_secs(15);
const LOCATION_SETTINGS: &str = "ms-settings:privacy-location";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LocateError {
    /// Windows 的定位、或「讓桌面應用程式存取位置」沒開。
    Denied,
    /// 開著但定位不出來（逾時、沒有 Wi-Fi）。
    NotFound,
    /// 定位到了，但附近沒有清單裡的鄉鎮。
    OutsideTaiwan,
}

/// 目前位置最近的鄉鎮代碼。會等定位回來，在背景執行緒呼叫。
pub fn nearest_town_code() -> Result<&'static str, LocateError> {
    let (lat, lon) = position()?;
    weather::nearest_town(lat, lon)
        .map(|t| t.code)
        .ok_or(LocateError::OutsideTaiwan)
}

fn position() -> Result<(f64, f64), LocateError> {
    let access = Geolocator::RequestAccessAsync()
        .and_then(|op| op.join())
        .map_err(|_| LocateError::NotFound)?;
    if access == GeolocationAccessStatus::Denied {
        return Err(LocateError::Denied);
    }
    let pos = Geolocator::new()
        .and_then(|g| g.GetGeopositionAsyncWithAgeAndTimeout(MAX_AGE.into(), TIMEOUT.into()))
        .and_then(|op| op.join())
        .and_then(|p| p.Coordinate())
        .and_then(|c| c.Point())
        .and_then(|p| p.Position())
        .map_err(|e| {
            if e.code() == windows::Win32::Foundation::E_ACCESSDENIED {
                LocateError::Denied
            } else {
                LocateError::NotFound
            }
        })?;
    Ok((pos.Latitude, pos.Longitude))
}

pub fn open_settings() -> std::io::Result<()> {
    std::process::Command::new("explorer")
        .arg(LOCATION_SETTINGS)
        .spawn()
        .map(|_| ())
}
