//! Chrome 網頁應用程式（Keep 這類）的捷徑：Chrome 裝網頁應用程式時會在「開始」選單（或桌面）放一個，
//! 參數裡有完整的 app id 與設定檔，圖示也是那個網頁應用程式自己的。
//! 核心用它的參數把網頁應用程式開回來，設定程式用它的圖示。
//!
//! 呼叫的執行緒要先初始化 COM。

use std::path::{Path, PathBuf};

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{HSTRING, Interface};

use crate::workspace;

const START_MENU_PROGRAMS: &str = "Microsoft\\Windows\\Start Menu\\Programs";
/// 「開始」選單裡 Chrome 的捷徑放在「Chrome 應用程式」資料夾，往下找兩層就夠。
const SEARCH_DEPTH: usize = 2;
const ARGS_MAX: usize = 2048;

pub struct WebAppShortcut {
    pub path: PathBuf,
    pub args: String,
}

/// 找某個網頁應用程式（`workspace::web_app_from_args` 的鍵）的捷徑。
pub fn web_app_shortcut(key: &str) -> Option<WebAppShortcut> {
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from)?;
    let mut dirs = vec![appdata.join(START_MENU_PROGRAMS)];
    if let Some(home) = std::env::var_os("USERPROFILE") {
        dirs.push(PathBuf::from(home).join("Desktop"));
    }
    let mut stack: Vec<(PathBuf, usize)> = dirs.into_iter().map(|d| (d, 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth < SEARCH_DEPTH {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            if !path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
            {
                continue;
            }
            if let Some(args) = shortcut_args(&path)
                && workspace::web_app_from_args(&args).as_deref() == Some(key)
            {
                return Some(WebAppShortcut {
                    path,
                    args: args.trim().to_owned(),
                });
            }
        }
    }
    None
}

fn shortcut_args(path: &Path) -> Option<String> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>()
            .ok()?
            .Load(&HSTRING::from(path), STGM_READ)
            .ok()?;
        let mut buf = [0u16; ARGS_MAX];
        link.GetArguments(&mut buf).ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}
