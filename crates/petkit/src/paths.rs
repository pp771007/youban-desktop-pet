//! 桌寵核心與設定程式共用的檔案位置（兩支程式一定要讀寫同一份）。

use std::env;
use std::path::{Path, PathBuf};

const APP_DIR: &str = "youban-desktop-pet";
/// 以前用過的資料夾名（新的在前）：第一次啟動新版時整個搬過來（`migrate_legacy_dirs`），設定、提醒、陪伴天數不會不見。
const LEGACY_APP_DIRS: [&str; 2] = ["youban", "desktop-pet"];
/// 設定與使用者資料放 `%APPDATA%`（跟著帳號漫遊），log、狀態、下載快取放 `%LOCALAPPDATA%`。
const BASE_VARS: [&str; 2] = ["APPDATA", "LOCALAPPDATA"];
const PETS_DIR: &str = "pets";
/// 開發時執行檔在 `target/debug/`，往上找幾層就能碰到 repo 根目錄的 `pets/`。
const PETS_SEARCH_DEPTH: usize = 5;
/// 執行檔名，跟兩個 crate 的 `[[bin]] name` 一致。
pub const CORE_EXE: &str = "Youban.exe";
pub const SETTINGS_EXE: &str = "YoubanSettings.exe";
/// `cargo build` 的輸出資料夾。
const CARGO_TARGET_DIR: &str = "target";
/// 開發版在設定視窗的標題、右鍵選單的「設定…」後面加的字。
const DEV_BUILD_NOTE: &str = "（開發版）";

/// 測試用：設了就把資料全放在這個資料夾底下（`<資料夾>\APPDATA\…`、`<資料夾>\LOCALAPPDATA\…`），
/// 不碰使用者真正的設定與狀態。設定程式是核心開的，會繼承這個變數。
/// 只隔開檔案：認證管理員（`secrets`）、開機啟動的登錄值還是跟正式的同一份。
pub const HOME_VAR: &str = "YOUBAN_DESKTOP_PET_HOME";

fn base_dir(var: &str) -> PathBuf {
    base_dir_in(env::var_os(HOME_VAR), var)
}

fn base_dir_in(home: Option<std::ffi::OsString>, var: &str) -> PathBuf {
    match home.filter(|h| !h.is_empty()) {
        Some(home) => PathBuf::from(home).join(var),
        None => env::var_os(var)
            .map(PathBuf::from)
            .unwrap_or_else(env::temp_dir),
    }
}

fn env_dir(var: &str) -> PathBuf {
    base_dir(var).join(APP_DIR)
}

/// 新資料夾還沒有、舊的還在 → 把最新的那個舊資料夾整個改名搬過來。兩支程式啟動時（寫任何檔案之前）都要先呼叫。
/// 回傳搬不動的原因（給呼叫端寫 log）；搬不動時新版從空的開始，舊資料夾原封不動留著。
pub fn migrate_legacy_dirs() -> Vec<String> {
    let mut problems = Vec::new();
    for var in BASE_VARS {
        let new = base_dir(var).join(APP_DIR);
        if new.exists() {
            continue;
        }
        let Some(old) = LEGACY_APP_DIRS
            .iter()
            .map(|d| base_dir(var).join(d))
            .find(|d| d.is_dir())
        else {
            continue;
        };
        if let Err(e) = std::fs::rename(&old, &new) {
            problems.push(format!("{} -> {}: {e}", old.display(), new.display()));
        }
    }
    problems
}

/// 使用者設定：`%APPDATA%\youban-desktop-pet\config.json`（跟著帳號漫遊）。
pub fn config_file() -> PathBuf {
    env_dir("APPDATA").join("config.json")
}

/// 提醒清單：設定程式寫、核心讀。
pub fn reminders_file() -> PathBuf {
    env_dir("APPDATA").join("reminders.json")
}

/// 工作區（`workspace::Workspaces`）：設定程式寫、核心讀。
pub fn workspaces_file() -> PathBuf {
    env_dir("APPDATA").join("workspaces.json")
}

/// 陪伴天數：核心寫、設定程式讀。跟設定放一起（是使用者的資料，不是可以重建的快取）。
pub fn companion_file() -> PathBuf {
    env_dir("APPDATA").join("companion.json")
}

/// 本機資料（log、執行狀態、下載的日曆）：`%LOCALAPPDATA%\youban-desktop-pet\`。
pub fn local_dir() -> PathBuf {
    env_dir("LOCALAPPDATA")
}

pub fn holiday_cache_dir() -> PathBuf {
    local_dir().join("holidays")
}

pub fn window_layout_file() -> PathBuf {
    local_dir().join("window-layout.json")
}

/// 工作區每一項綁的視窗與最後那場對話（`workspace::State`）：核心寫、設定程式讀。
pub fn workspace_state_file() -> PathBuf {
    local_dir().join("workspace-state.json")
}

/// 「存下目前的視窗」掃到的結果（`workspace::Capture`）：核心寫、設定程式讀。
pub fn workspace_capture_file() -> PathBuf {
    local_dir().join("workspace-capture.json")
}

/// 自動更新的暫存（下載解好的新版、上次檢查時間）。
pub fn update_dir() -> PathBuf {
    local_dir().join("update")
}

/// 檢查更新的進度（`update_status::UpdateStatus`）。
pub fn update_status_file() -> PathBuf {
    update_dir().join("status.json")
}

/// 快捷鍵註冊得到嗎（`hotkey::Status`）：核心寫、設定程式讀。
pub fn hotkey_status_file() -> PathBuf {
    local_dir().join("hotkeys.json")
}

/// 專注進行到哪（`focus_status::FocusStatus`）。
pub fn focus_status_file() -> PathBuf {
    local_dir().join("focus.json")
}

/// 傳話紀錄（`relay_log::RelayLog`）：核心寫、設定程式讀。
pub fn relay_log_file() -> PathBuf {
    local_dir().join("relay-log.json")
}

/// 天氣的快取（`weather::Cache`）：核心寫、設定程式讀。
pub fn weather_cache_file() -> PathBuf {
    local_dir().join("weather.json")
}

/// 天氣今天、明天各講過了沒（重開柚伴不會再講一次）。
pub fn weather_state_file() -> PathBuf {
    local_dir().join("weather-state.json")
}

/// 設定程式已經開著時，又被叫去某一頁（`--page`）：後開的那個寫下頁名就結束，開著的那個讀到就切過去、刪掉。
pub fn settings_page_request_file() -> PathBuf {
    local_dir().join("settings-page-request")
}

/// `dumpStatus` 指令寫出的目前狀態。
pub fn status_file() -> PathBuf {
    local_dir().join("status.json")
}

/// 桌寵包資料夾：執行檔旁邊的 `pets/`，開發時往上找到 repo 的 `pets/`。
pub fn pets_dir() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    exe.ancestors()
        .skip(1)
        .take(PETS_SEARCH_DEPTH)
        .map(|d| d.join(PETS_DIR))
        .find(|d| d.is_dir())
}

/// 快速存檔沒設資料夾時，存在圖片資料夾底下的這個資料夾。
pub const QUICK_SAVE_DIR: &str = "柚伴截圖";

#[cfg(not(windows))]
pub fn pictures_dir() -> Option<PathBuf> {
    None
}

/// 使用者的圖片資料夾（在檔案總管搬過位置的話是新位置）。
#[cfg(windows)]
pub fn pictures_dir() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Pictures, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None).ok()?;
        let text = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        text.map(PathBuf::from)
    }
}

/// 快速存檔（Ctrl+Shift+S）存到哪：設定裡挑過的（`Config::snip_save_dir`），沒挑過是圖片資料夾底下的 `QUICK_SAVE_DIR`。
pub fn quick_save_dir(chosen: Option<&str>) -> Option<PathBuf> {
    match chosen.map(str::trim) {
        Some(d) if !d.is_empty() => Some(PathBuf::from(d)),
        _ => pictures_dir().map(|p| p.join(QUICK_SAVE_DIR)),
    }
}

/// 放在 `cargo build` 輸出資料夾裡的是開發中的版本：不自動更新，標題與選單上標出來（`mark_dev_build`）。
pub fn is_dev_build(path: &Path) -> bool {
    path.components().any(|c| c.as_os_str() == CARGO_TARGET_DIR)
}

/// 目前這支程式是開發中的版本嗎（`is_dev_build`）。
pub fn running_dev_build() -> bool {
    env::current_exe().is_ok_and(|exe| is_dev_build(&exe))
}

/// 開發版在 `name` 後面標「開發版」，跟裝好的那份分得出來；不是開發版原樣回傳。
pub fn mark_dev_build(name: &str) -> String {
    if running_dev_build() {
        format!("{name}{DEV_BUILD_NOTE}")
    } else {
        name.to_owned()
    }
}

/// 跟目前這支程式放在同一個資料夾的另一支程式（核心找設定程式、設定程式找核心）。
pub fn sibling_exe(name: &str) -> Option<PathBuf> {
    env::current_exe()
        .ok()?
        .parent()
        .map(|d| d.join(name))
        .filter(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_build_in_the_cargo_output_folder_is_a_dev_build() {
        assert!(is_dev_build(Path::new(
            r"D:\src\pet\target\debug\Youban.exe"
        )));
        assert!(is_dev_build(Path::new(r"D:\src\pet\target\release")));
        assert!(!is_dev_build(Path::new(
            r"C:\Program Files\Youban\Youban.exe"
        )));
        assert!(
            !is_dev_build(Path::new(r"D:\targets\Youban\Youban.exe")),
            "a folder that only starts with target is not the cargo output"
        );
    }

    #[test]
    fn a_test_home_keeps_roaming_and_local_data_apart_inside_it() {
        let home = Some(r"D:\pet-home".into());
        assert_eq!(
            base_dir_in(home.clone(), "APPDATA"),
            Path::new(r"D:\pet-home\APPDATA")
        );
        assert_eq!(
            base_dir_in(home, "LOCALAPPDATA"),
            Path::new(r"D:\pet-home\LOCALAPPDATA")
        );
        assert_ne!(
            base_dir_in(Some("".into()), "APPDATA"),
            Path::new("APPDATA"),
            "an empty value means not set"
        );
    }
}
