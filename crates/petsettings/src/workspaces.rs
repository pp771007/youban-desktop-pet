//! 工作區頁的後端：讀寫 `workspaces.json`、叫核心掃目前的視窗、列 Claude 的對話、挑檔案或資料夾。

use std::collections::HashMap;
use std::time::{Duration, SystemTime};

use petkit::config::load_json;
use petkit::ipc;
use petkit::paths;
use petkit::workspace::{self, Capture, ItemKind, SessionInfo, State, Workspaces};
use serde::Serialize;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem,
    SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
use windows::core::{HSTRING, PCWSTR};

type CmdResult<T> = Result<T, String>;

/// 等核心掃完最多多久。平常不到一秒；畫面上一直顯示「正在看」，等久一點也比拿舊清單好。
const CAPTURE_WAIT: Duration = Duration::from_secs(15);
const CAPTURE_POLL: Duration = Duration::from_millis(50);

#[tauri::command]
pub fn load_workspaces() -> Workspaces {
    Workspaces::load(&paths::workspaces_file()).unwrap_or_default()
}

#[tauri::command]
pub fn save_workspaces(list: Workspaces) -> CmdResult<()> {
    list.save(&paths::workspaces_file())
        .map_err(|e| e.to_string())
}

/// 清單上顯示、存檔裡沒有的字：每一項開回來的樣子（Claude 接哪一場、命令列從哪個資料夾開，用項目 id 當鍵），
/// 和每一套哪時候存的（`saved`，用工作區 id 當鍵；跟右鍵選單寫的一樣）。
#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Hints {
    sessions: HashMap<String, SessionHint>,
    folders: HashMap<String, String>,
    saved: HashMap<String, String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionHint {
    id: String,
    title: String,
}

#[tauri::command]
pub fn workspace_hints() -> Hints {
    let list = load_workspaces();
    let state: State = load_json(&paths::workspace_state_file()).unwrap_or_default();
    let now = chrono::Local::now().naive_local();
    let mut hints = Hints {
        saved: list
            .list
            .iter()
            .filter_map(|w| Some((w.id.clone(), w.saved_label(now)?)))
            .collect(),
        ..Hints::default()
    };
    for item in list.list.iter().flat_map(|w| &w.items) {
        match &item.kind {
            ItemKind::Claude { folder, .. } => {
                if let Some(id) = workspace::resume_target(item, &state, workspace::session_saved) {
                    let title = workspace::session_title_of(folder, id).unwrap_or_default();
                    hints.sessions.insert(
                        item.id.clone(),
                        SessionHint {
                            id: id.to_owned(),
                            title,
                        },
                    );
                }
            }
            ItemKind::Shell { .. } => {
                if let Some(folder) = workspace::shell_folder(item, &state) {
                    hints.folders.insert(item.id.clone(), folder.to_owned());
                }
            }
            ItemKind::App { .. } => {}
        }
    }
    hints
}

/// 叫核心掃目前畫面上的視窗，等它寫好這一次的結果再讀。
/// `ipc::send` 等核心最多幾秒就回來，那時還沒寫好的話檔案裡是上一次掃的：看檔案時間認出是不是這一次的。
#[tauri::command]
pub async fn capture_windows() -> CmdResult<Capture> {
    tauri::async_runtime::spawn_blocking(|| {
        let file = paths::workspace_capture_file();
        let asked = SystemTime::now();
        let command = serde_json::json!({ "cmd": ipc::CMD_CAPTURE_WINDOWS }).to_string();
        ipc::send(&command).map_err(|_| "柚伴沒有在執行".to_string())?;
        let written = || {
            std::fs::metadata(&file)
                .and_then(|m| m.modified())
                .is_ok_and(|t| t >= asked)
        };
        while !written() {
            if asked.elapsed().unwrap_or_default() >= CAPTURE_WAIT {
                return Err("柚伴一直沒看完視窗，等一下再按一次".to_string());
            }
            std::thread::sleep(CAPTURE_POLL);
        }
        load_json(&file).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn claude_sessions(folder: String) -> Vec<SessionInfo> {
    workspace::list_sessions(&folder, chrono::Local::now().naive_local())
}

/// 跳出 Windows 的「開啟」對話框挑一個檔案（`folder` 時挑資料夾）；按取消是 `None`。
#[tauri::command]
pub async fn pick_path(folder: bool, start: Option<String>) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || pick_now(folder, start.as_deref()))
        .await
        .ok()
        .flatten()
}

fn pick_now(folder: bool, start: Option<&str>) -> Option<String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let mut options = dialog.GetOptions().ok()? | FOS_FORCEFILESYSTEM;
        if folder {
            options |= FOS_PICKFOLDERS;
        }
        dialog.SetOptions(options).ok()?;
        if let Some(dir) = start.map(str::trim).filter(|s| !s.is_empty())
            && let Ok(item) =
                SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir), None)
        {
            let _ = dialog.SetFolder(&item);
        }
        let owner: Option<HWND> =
            FindWindowW(PCWSTR::null(), &HSTRING::from(ipc::settings_window_title())).ok();
        dialog.Show(owner).ok()?;
        let path = dialog
            .GetResult()
            .ok()?
            .GetDisplayName(SIGDN_FILESYSPATH)
            .ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as _));
        text
    }
}
