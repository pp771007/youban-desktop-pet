//! 工作區：一鍵把一整套視窗開回來（資料格式與純邏輯在 `petkit::workspace`，設計在 `docs/PLAN.md`）。
//!
//! 一項一項開，中間隔 `LAUNCH_GAP`（一起開會把 CPU 塞滿），每開一個桌寵講一句在開哪個；
//! 開出去之後不等它好，每一項各自等自己的視窗出現再搬過去，慢的程式自己慢慢開。
//! Windows Terminal 還要等上一個視窗出現了才開下一個 —— 它所有的視窗都屬於同一個行程，
//! 要等上一個視窗出現了，才認得出新冒出來的是哪一套分頁的。

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::mem::ManuallyDrop;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use petkit::config::write_atomic;
use petkit::ipc::{CMD_CAPTURE_WINDOWS, CMD_OPEN_WORKSPACE};
use petkit::workspace::{
    self, Binding, Capture, ClaudeRun, Item, ItemKind, Launch, OpenWindow, Process, Resume,
    RunningClaude, RunningShell, State, Tab, WindowState, Workspace, Workspaces,
};
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
use windows::Win32::Foundation::{
    CloseHandle, FILETIME, HANDLE, HLOCAL, HWND, LPARAM, LocalFree, PROPERTYKEY, WPARAM,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToBSTR};
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    IDispatch,
};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::Threading::{
    GetProcessId, GetProcessTimes, OpenProcess, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};
use windows::Win32::System::Variant::{VARIANT, VT_BSTR, VT_I4, VariantClear};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{
    CommandLineToArgvW, IShellWindows, IWebBrowser2, PathCreateFromUrlW, SEE_MASK_FLAG_NO_UI,
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW, ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GA_ROOTOWNER, GW_OWNER, GetAncestor, GetWindow,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed, PostMessageW,
    SW_SHOWNORMAL, WM_COMMAND,
};
use windows::core::{BOOL, BSTR, HSTRING, IUnknown, Interface, PCWSTR, PWSTR, w};

use crate::bubble::Card;
use crate::icons::Icon;
use crate::log;
use crate::modules::{Ctx, MenuRow, Module, ModuleEvent, Request, SubItem};
use crate::platforms::class_name;
use crate::window_guard::{self, Target};
use crate::window_restore::{self, Entry, Placed};

pub const ID: &str = "workspaces";
/// 設定程式的工作區頁。
pub const SETTINGS_PAGE: &str = "workspaces";
/// 工作區頁，並打開「存下目前的視窗」（`ui/app.js` 的 `ADD_WORKSPACE_PAGE`）。
const SETTINGS_PAGE_ADD: &str = "add-workspace";
/// 右鍵選單：第 n 套工作區是 `n + 1`，「新增工作區…」「管理工作區…」排最後。
const MENU_PARENT: u32 = 0;
const MENU_ADD: u32 = 98;
const MENU_MANAGE: u32 = 99;
/// 多久看一次每個 Claude 現在在用哪一場（讀幾個小檔、掃一次視窗，很便宜）。
const TRACK_EVERY: Duration = Duration::from_secs(10);
/// 下一個終端機最多等上一個的視窗多久（毫秒）。平常一兩秒就出來；剛開機、電腦很忙時會慢到好幾秒。
const TERMINAL_HOLD_MS: i64 = 10_000;
/// 終端機視窗至少等多久（毫秒）才算沒開起來：Windows Terminal 已經開著時，`wt.exe` 把新視窗交給它就結束了，
/// 看行程看不出還在開，視窗又可能晚好幾秒才畫出來。
const TERMINAL_PATIENCE_MS: i64 = 30_000;
/// 掃視窗花超過這麼久就在 log 記下每一步各花多久（平常 0.2～0.5 秒；設定程式那邊在等，慢了要查得出卡在哪）。
const SLOW_CAPTURE: Duration = Duration::from_secs(1);
/// 開了多久先跳結果框（還沒好的講「還在開」，照樣等）。只管什麼時候講，不管等多久。
const REPORT_AFTER: Duration = Duration::from_secs(15);
/// 分頁開了、裡面要跑的 Claude 還沒看到，最多等多久還算「正在啟動」。平常一兩秒，剛開機時量到十秒；
/// 過了還沒有就是沒跑起來（或已經結束了），再開一次工作區要重開它。
const STARTING: Duration = Duration::from_secs(60);
/// 程式連續幾次（每秒看一次）都不在開了，才算它結束了：
/// 交給已經開著的那份（Windows Terminal、檔案總管）時，視窗會在交出去的那支結束之後一下子才出來。
const GONE_CHECKS: u32 = 3;
const CARD_REPORT: &str = "info";
const CARD_LATE: &str = "workspace-late";
/// 結果框最多念幾個名字，其餘講「等 N 個」。
const NAMES_IN_REPORT: usize = 3;
/// 開完一個隔多久開下一個：程式剛啟動那幾秒最吃 CPU，全部擠在同一刻會把整台電腦卡住。
const LAUNCH_GAP: Duration = Duration::from_secs(2);
/// 每開一個講一句（輪流用，`{}` 換成名字）。
const LAUNCH_LINES: [&str; 3] = ["我來開「{}」囉～", "換「{}」囉～", "接著開「{}」喔～"];
const TERMINAL_EXE: &str = "windowsterminal.exe";
/// 認得的命令列：Claude 在哪一種裡面跑（開回來用同一種），沒跑 Claude 的分頁也只記這幾種。
const SHELLS: [&str; 3] = ["powershell.exe", "pwsh.exe", "cmd.exe"];
const CONSOLE_CLASSES: [&str; 2] = ["PseudoConsoleWindow", CLASSIC_CONSOLE_CLASS];
const CLASSIC_CONSOLE_CLASS: &str = "ConsoleWindowClass";
/// Windows Terminal 的視窗。VS Code 這類程式裡的終端機也有 `PseudoConsoleWindow`，但不算終端機視窗。
const TERMINAL_CLASS: &str = "CASCADIA_HOSTING_WINDOW_CLASS";
/// 往上找幾層父行程去找主控台（claude ← shell ← 終端機，多留兩層給 npx、cmd /c 之類的包裝）。
const PARENT_DEPTH: usize = 4;
/// 讀別的行程的資料夾與命令列：64 位元行程的 PEB 裡 `ProcessParameters` 的位置，
/// 以及它裡面 `CurrentDirectory`、`CommandLine` 這兩個 UNICODE_STRING 的位置（Windows 沒有公開的 API 可讀資料夾）。
const PEB_PARAMETERS: usize = 0x20;
const PARAMETERS_CURRENT_DIRECTORY: usize = 0x38;
const PARAMETERS_COMMAND_LINE: usize = 0x70;
/// 不合理地長就不讀（讀壞了不要配一大塊記憶體）。
const PROCESS_STRING_MAX_BYTES: usize = 64 * 1024;
const EXPLORER_EXE: &str = "explorer.exe";
/// 檔案總管視窗裡每個分頁的視窗類別；「新增索引標籤」指令送給它。
const EXPLORER_TAB_CLASS: &str = "ShellTabWindowClass";
/// 檔案總管自己的「新增索引標籤」選單指令代號。
const EXPLORER_NEW_TAB: usize = 0xA21B;
/// 檔案總管有分頁的第一個 Windows 版本（Windows 11 22H2）。比它舊的直接開成視窗。
const EXPLORER_TABS_BUILD: u32 = 22621;
/// 有分頁的 Windows 上等新分頁出現多久。平常 0.1～0.2 秒，剛開機一次開一整套工作區時會慢到好幾秒；
/// 不能用「等不到就改開視窗」來猜這台有沒有分頁：等太短的話分頁其實會晚到、空白地留在那裡，
/// 資料夾又另外開成一個視窗。所以有沒有分頁看版本，這裡只防檔案總管卡住永遠不回應。
const TAB_WAIT: Duration = Duration::from_secs(120);
const TAB_POLL: Duration = Duration::from_millis(50);

pub struct WorkspaceModule {
    paths: Paths,
    list: Workspaces,
    list_stamp: Option<SystemTime>,
    state: State,
    /// 「存下目前的視窗」掃到的 Claude 綁定：使用者勾完存進工作區之後才併進 `state`。
    captured: BTreeMap<String, Binding>,
    last_track: Option<Instant>,
    job: Option<Job>,
    /// 視窗出現了、分頁裡的程式還沒看到的項目（分頁比視窗晚接上去，剛開機時晚好幾秒）。
    settling: HashMap<String, Settling>,
}

/// 剛開好視窗的一個終端機分頁。
struct Settling {
    window: i64,
    session: Option<String>,
    since: Instant,
}

pub struct Paths {
    pub list: PathBuf,
    pub state: PathBuf,
    pub capture: PathBuf,
}

impl WorkspaceModule {
    pub fn new(paths: Paths) -> Self {
        let state = petkit::config::load_json(&paths.state).unwrap_or_default();
        let mut m = Self {
            paths,
            list: Workspaces::default(),
            list_stamp: None,
            state,
            captured: BTreeMap::new(),
            last_track: None,
            job: None,
            settling: HashMap::new(),
        };
        m.reload_if_changed();
        m
    }

    fn reload_if_changed(&mut self) {
        let stamp = std::fs::metadata(&self.paths.list)
            .and_then(|m| m.modified())
            .ok();
        if stamp == self.list_stamp && stamp.is_some() {
            return;
        }
        self.list_stamp = stamp;
        match Workspaces::load(&self.paths.list) {
            Ok(list) => self.list = list,
            Err(e) => log!("load workspaces failed: {e}"),
        }
        let ids: HashSet<String> = self.list.item_ids().into_iter().map(String::from).collect();
        let adopted: Vec<String> = self
            .captured
            .keys()
            .filter(|id| ids.contains(*id))
            .cloned()
            .collect();
        for id in adopted {
            if let Some(b) = self.captured.remove(&id) {
                self.state.items.insert(id, b);
            }
        }
        self.track();
    }

    fn track(&mut self) {
        self.last_track = Some(Instant::now());
        let scan = Scan::now();
        if workspace::track(
            &self.list,
            &mut self.state,
            &scan.running(),
            &scan.shells,
            workspace::session_saved,
        ) {
            self.persist_state();
        }
        let items = &self.state.items;
        self.settling.retain(|id, s| {
            let seen = items
                .get(id)
                .is_some_and(|b| b.claude.is_some() || b.shell.is_some());
            !seen && s.since.elapsed() < STARTING && is_window(s.window)
        });
    }

    fn persist_state(&self) {
        match serde_json::to_vec_pretty(&self.state) {
            Ok(bytes) => {
                if let Err(e) = write_atomic(&self.paths.state, &bytes) {
                    log!("save workspace state failed: {e}");
                }
            }
            Err(e) => log!("serialize workspace state failed: {e}"),
        }
    }

    /// 掃目前畫面上的視窗，寫給設定程式讓使用者勾。
    /// 終端機視窗（含舊式的命令提示字元視窗）拆成每個分頁一項：跑 Claude 的、沒跑的命令列，照開的先後排；
    /// 檔案總管也是每個分頁一項。同一場對話開了兩份的只列一份。
    fn capture(&mut self) {
        let started = Instant::now();
        // 先認領一次：工作區裡的每一項綁著哪個 Claude、哪個命令列要是現在的，才認得出掃到的哪些已經在裡面。
        self.track();
        let t_track = started.elapsed();
        let scan = Scan::now();
        let t_scan = started.elapsed();
        // 縮小的也存：位置記還原後的那個，開回來也縮著。
        let windows = window_restore::list_windows(true);
        let t_windows = started.elapsed();
        let folders = explorer_folders();
        let t_explorer = started.elapsed();
        let mut web_apps = Duration::ZERO;
        let mut items = Vec::new();
        let mut same = HashMap::new();
        self.captured.clear();
        let running = scan.running();
        let extra = workspace::extra_copies(&running, &self.state);
        for (hwnd, e) in &windows {
            let state = window_state(*hwnd);
            let mut tabs: Vec<(i64, String, ItemKind, Binding, Vec<Process>)> = Vec::new();
            let mut skipped = false;
            let terminal = is_terminal_window(*hwnd);
            for c in scan
                .claudes
                .iter()
                .filter(|c| terminal && c.running.window == Some(*hwnd))
            {
                let r = &c.running;
                if extra.contains(&r.pid) {
                    skipped = true;
                    continue;
                }
                let copies = running
                    .iter()
                    .filter(|o| o.tab == r.tab || (r.session.is_some() && o.session == r.session))
                    .map(|o| o.tab)
                    .collect();
                tabs.push((
                    r.started,
                    folder_label(&r.folder),
                    ItemKind::Claude {
                        folder: r.folder.clone(),
                        resume: Resume::Latest,
                        session: r.session.clone(),
                        args: c.args.clone(),
                        shell: c.shell.clone(),
                        tab_of: None,
                    },
                    Binding {
                        window: Some(*hwnd),
                        session: r.session.clone(),
                        claude: Some(r.tab),
                        ..Binding::default()
                    },
                    copies,
                ));
            }
            for s in scan.shells.iter().filter(|s| s.window == Some(*hwnd)) {
                let process = Process {
                    pid: s.pid,
                    started: s.started,
                };
                tabs.push((
                    s.started,
                    folder_label(&s.folder),
                    ItemKind::Shell {
                        folder: s.folder.clone(),
                        shell: s.name.clone(),
                        tab_of: None,
                    },
                    Binding {
                        window: Some(*hwnd),
                        shell: Some(process),
                        folder: Some(s.folder.clone()),
                        folder_from: Some(s.folder.clone()),
                        ..Binding::default()
                    },
                    vec![process],
                ));
            }
            // 整個視窗都是重複的：不要往下當成一般程式列出來。
            if tabs.is_empty() && skipped {
                continue;
            }
            if !tabs.is_empty() {
                tabs.sort_by_key(|t| t.0);
                let owner = new_id();
                for (i, (_, title, mut kind, binding, copies)) in tabs.into_iter().enumerate() {
                    let id = if i == 0 { owner.clone() } else { new_id() };
                    if let ItemKind::Claude { tab_of, .. } | ItemKind::Shell { tab_of, .. } =
                        &mut kind
                    {
                        *tab_of = (i > 0).then(|| owner.clone());
                    }
                    let ids = Capture::bound_to(&self.state, &copies);
                    if !ids.is_empty() {
                        same.insert(id.clone(), ids);
                    }
                    self.captured.insert(id.clone(), binding);
                    items.push(item_at(id, title, kind, e, state));
                }
                continue;
            }
            // 檔案總管：每個分頁一項，第一個分頁當視窗，其他是它的分頁。
            if let Some(tabs) = folders.get(hwnd) {
                let owner = new_id();
                for (i, folder) in tabs.iter().enumerate() {
                    let id = if i == 0 { owner.clone() } else { new_id() };
                    let kind = ItemKind::App {
                        exe: e.exe.clone(),
                        args: format!("\"{folder}\""),
                        cwd: String::new(),
                        tab_of: (i > 0).then(|| owner.clone()),
                    };
                    items.push(item_at(id, folder_label(folder), kind, e, state));
                }
                continue;
            }
            let web_app_started = Instant::now();
            let args = window_web_app(*hwnd)
                .and_then(|key| petkit::shortcut::web_app_shortcut(&key))
                .map(|s| s.args)
                .unwrap_or_default();
            web_apps += web_app_started.elapsed();
            items.push(item_at(
                new_id(),
                e.title.clone(),
                ItemKind::App {
                    exe: e.exe.clone(),
                    args,
                    cwd: String::new(),
                    tab_of: None,
                },
                e,
                state,
            ));
        }
        let bytes =
            serde_json::to_vec_pretty(&Capture { items, same }).expect("capture serializes");
        if let Err(e) = write_atomic(&self.paths.capture, &bytes) {
            log!("save window capture failed: {e}");
        }
        let total = started.elapsed();
        if total >= SLOW_CAPTURE {
            log!(
                "workspace: slow capture {total:?} ({} windows): track {t_track:?}, scan {:?}, list windows {:?}, explorer {:?}, web apps {web_apps:?}",
                windows.len(),
                t_scan - t_track,
                t_windows - t_scan,
                t_explorer - t_windows,
            );
        }
    }

    /// 開一套工作區（`only` 有給就只開那幾項）。
    fn open(&mut self, ws: Workspace, only: Option<HashSet<String>>, ctx: &mut Ctx) {
        if self.job.as_ref().is_some_and(|j| !j.reported) {
            ctx.info("上一套還在開，等我一下喔～", None).reply();
            return;
        }
        // 上一次開了還在開的不再開一份。
        let pending = self.job.as_ref().map(Job::pending).unwrap_or_default();
        let wanted: Vec<Item> = ws
            .items
            .into_iter()
            .filter(|i| only.as_ref().is_none_or(|o| o.contains(&i.id)))
            .collect();
        let asked = wanted.len();
        let items: Vec<Item> = wanted
            .into_iter()
            .filter(|i| !pending.iter().any(|p| p.id == i.id))
            .collect();
        let mut job = Job::new(ws.name);
        job.waiting = asked - items.len();
        self.track();
        // 同一場對話只開一個：上一次開了還在等的、視窗剛出來的、這一次要開的都算。
        let opening: HashSet<String> = pending.into_iter().filter_map(|p| p.session).collect();
        let mut conversations: HashSet<String> = self
            .settling
            .values()
            .filter_map(|s| s.session.clone())
            .collect();
        let scan = Scan::now();
        let running = scan.running();
        // 要開的照工作區裡的順序排隊。
        let mut queue: Vec<Queued> = Vec::new();

        let apps: Vec<&Item> = items.iter().filter(|i| !i.is_terminal()).collect();
        let open = open_windows();
        // 檔案總管的分頁跟著它的視窗：視窗那一項照一般程式對、開，分頁沒開著的加進那個視窗。
        let mut tabs_of: HashMap<usize, Vec<usize>> = HashMap::new();
        for group in workspace::tab_groups(&apps, Item::is_folder_window) {
            tabs_of.insert(group[0], group[1..].to_vec());
        }
        let is_tab: HashSet<usize> = tabs_of.values().flatten().copied().collect();
        let windows: Vec<usize> = (0..apps.len()).filter(|i| !is_tab.contains(i)).collect();
        let owners: Vec<&Item> = windows.iter().map(|&i| apps[i]).collect();
        for (&i, hwnd) in windows.iter().zip(workspace::assign_open(&owners, &open)) {
            let item = apps[i];
            let mut new_tabs = Vec::new();
            for &t in tabs_of.get(&i).into_iter().flatten() {
                let folder = apps[t].explorer_folder().unwrap_or_default();
                if open.iter().any(|w| w.has_folder(folder)) {
                    job.moved += 1;
                } else {
                    new_tabs.push(folder.to_owned());
                }
            }
            match hwnd {
                Some(h) => {
                    job.claimed.insert(h);
                    job.put(h, item);
                    job.moved += 1;
                    job.opened += new_tabs.len();
                    add_explorer_tabs(h, new_tabs);
                }
                None => queue.push(Queued::App {
                    item: item.clone(),
                    tabs: new_tabs,
                    late: false,
                }),
            }
        }

        let terminals: Vec<&Item> = items.iter().filter(|i| i.is_terminal()).collect();
        for group in workspace::tab_groups(&terminals, Item::is_terminal) {
            let owner = terminals[group[0]];
            let mut tabs = Vec::new();
            for &i in &group {
                let item = terminals[i];
                let session = workspace::resume_target(item, &self.state, workspace::session_saved)
                    .map(String::from);
                if self.settling.contains_key(&item.id)
                    || workspace::is_running(
                        item,
                        &self.state,
                        &running,
                        &scan.shells,
                        session.as_deref(),
                    )
                {
                    if i == group[0]
                        && let Some(h) = self.state.items.get(&item.id).and_then(|b| b.window)
                        && is_window(h)
                    {
                        job.claimed.insert(h);
                        job.put(h, owner);
                    }
                    job.moved += 1;
                    continue;
                }
                if let Some(s) = &session {
                    if opening.contains(s) {
                        job.waiting += 1;
                        continue;
                    }
                    if !conversations.insert(s.clone()) {
                        job.moved += 1;
                        continue;
                    }
                }
                let folder = match &item.kind {
                    ItemKind::Claude { folder, .. } => folder.clone(),
                    _ => workspace::shell_folder(item, &self.state)
                        .unwrap_or_default()
                        .to_owned(),
                };
                if let ItemKind::Claude {
                    resume: Resume::New,
                    ..
                } = item.kind
                {
                    // 開新的：舊的那場不要再黏回這一項。
                    self.state.items.remove(&item.id);
                }
                tabs.push(PlannedTab {
                    item: item.clone(),
                    folder,
                    session,
                });
            }
            if !tabs.is_empty() {
                queue.push(Queued::Terminal(TerminalLaunch {
                    owner: owner.clone(),
                    tabs,
                    late: false,
                }));
            }
        }
        let order: HashMap<&str, usize> = items
            .iter()
            .enumerate()
            .map(|(n, i)| (i.id.as_str(), n))
            .collect();
        queue.sort_by_key(|q| order.get(q.owner().id.as_str()).copied());
        job.queue.extend(queue);
        if let Some(old) = self.job.take() {
            job.adopt(old);
        }
        self.job = Some(job);
        self.advance(ctx);
    }

    fn advance(&mut self, ctx: &mut Ctx) {
        let Some(job) = self.job.as_mut() else {
            return;
        };
        let windows = window_restore::list_windows(true);
        let (bound, launched) = job.step(&windows, &process_table());
        if let Some(name) = launched {
            let line = LAUNCH_LINES[(job.launches - 1) % LAUNCH_LINES.len()];
            ctx.say(line.replace("{}", &name));
        }
        if !job.reported && (job.opening().is_empty() || job.started.elapsed() >= REPORT_AFTER) {
            job.report(ctx);
        }
        if !job.late_missing.is_empty() {
            let names = name_list(&std::mem::take(&mut job.late_missing));
            ctx.card(
                CARD_LATE,
                Card::warning(
                    format!("「{names}」沒開起來耶"),
                    Some("再從工作區開一次看看～".into()),
                ),
            );
        }
        let done = job.done();
        if !bound.is_empty() {
            for (tab, hwnd) in bound {
                let binding = self.state.items.entry(tab.id.clone()).or_default();
                binding.window = Some(hwnd);
                // 等視窗的這段時間可能先認領了同資料夾裡別的分頁：這個視窗才是它的。
                binding.claude = None;
                binding.shell = None;
                self.settling.insert(
                    tab.id,
                    Settling {
                        window: hwnd,
                        session: tab.session,
                        since: Instant::now(),
                    },
                );
            }
            self.persist_state();
        }
        if done {
            self.job = None;
            self.track();
        }
    }

    fn open_command(&mut self, v: &serde_json::Value, ctx: &mut Ctx) {
        self.reload_if_changed();
        let Some(ws) = v["id"]
            .as_str()
            .and_then(|id| self.list.list.iter().find(|w| w.id == id))
            .cloned()
        else {
            return;
        };
        let only = v["items"].as_array().map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        });
        self.open(ws, only, ctx);
    }
}

impl Drop for WorkspaceModule {
    fn drop(&mut self) {
        window_guard::clear();
    }
}

impl Module for WorkspaceModule {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        "工作區"
    }

    fn tick(&mut self, ctx: &mut Ctx) {
        self.reload_if_changed();
        if self.last_track.is_none_or(|t| t.elapsed() >= TRACK_EVERY) {
            self.track();
        }
        self.advance(ctx);
        window_guard::tick();
    }

    fn on_event(&mut self, event: &ModuleEvent, ctx: &mut Ctx) {
        match event {
            ModuleEvent::Menu(MENU_ADD) => ctx.out.push(Request::OpenSettings {
                page: SETTINGS_PAGE_ADD,
            }),
            ModuleEvent::Menu(MENU_MANAGE) => ctx.out.push(Request::OpenSettings {
                page: SETTINGS_PAGE,
            }),
            ModuleEvent::Menu(n) if *n > MENU_PARENT => {
                self.reload_if_changed();
                if let Some(ws) = self.list.list.get(*n as usize - 1).cloned() {
                    self.open(ws, None, ctx);
                }
            }
            ModuleEvent::Command(v) => match v["cmd"].as_str() {
                Some(CMD_OPEN_WORKSPACE) => self.open_command(v, ctx),
                Some(CMD_CAPTURE_WINDOWS) => self.capture(),
                _ => {}
            },
            _ => {}
        }
    }

    fn menu(&self, now: chrono::NaiveDateTime, _config: &petkit::config::Config) -> Vec<MenuRow> {
        let mut children: Vec<Option<SubItem>> = self
            .list
            .list
            .iter()
            .take(workspace::MAX_WORKSPACES)
            .enumerate()
            .map(|(i, w)| {
                Some(SubItem {
                    item: (i as u32 + 1, w.name.clone(), Icon::LayoutGrid),
                    note: w.saved_label(now),
                })
            })
            .collect();
        if !children.is_empty() {
            children.push(None);
        }
        children.extend(
            [
                (MENU_ADD, "新增工作區…".into(), Icon::Plus),
                (MENU_MANAGE, "管理工作區…".into(), Icon::Settings),
            ]
            .map(|item| Some(SubItem { item, note: None })),
        );
        vec![MenuRow::Sub {
            item: (MENU_PARENT, "工作區".into(), Icon::LayoutGrid),
            children,
        }]
    }

    /// 只丟會自己消失的結果框，沒有要按完成的框。
    fn restore_card(
        &mut self,
        _key: &str,
        _card: Card,
        _now: chrono::NaiveDateTime,
    ) -> Option<Card> {
        None
    }
}

fn item_at(id: String, title: String, kind: ItemKind, e: &Entry, state: WindowState) -> Item {
    Item {
        id,
        title,
        kind,
        left: e.left,
        top: e.top,
        width: e.width,
        height: e.height,
        state,
    }
}

/// 存工作區時視窗的樣子（縮小的位置 `list_windows` 已經給還原後的那個）。
fn window_state(hwnd: i64) -> WindowState {
    let h = HWND(hwnd as _);
    unsafe {
        if IsIconic(h).as_bool() {
            WindowState::Minimized
        } else if IsZoomed(h).as_bool() {
            WindowState::Maximized
        } else {
            WindowState::Normal
        }
    }
}

fn folder_label(folder: &str) -> String {
    folder
        .trim_end_matches(['\\', '/'])
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(folder)
        .to_owned()
}

fn new_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{nanos:x}{:x}", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// 一次「開工作區」：還在等的程式、還沒開的終端機、開好了幾個。
///
/// 沒有等待上限：程式還在開（`Launch::still_opening`）就一直等，視窗出來就搬。
/// 結果框在全部好了、或開了 `REPORT_AFTER` 之後就跳，還沒好的講「還在開」；
/// 跳過之後可以開下一套，新的那次接手這些還在開的（`adopt`）。
struct Job {
    name: String,
    started: Instant,
    reported: bool,
    apps: Vec<Waiting>,
    /// 還沒開的，一次開一個（`LAUNCH_GAP`）。
    queue: VecDeque<Queued>,
    last_launch: Option<Instant>,
    /// 開出去幾個了（輪流挑 `LAUNCH_LINES`）。
    launches: usize,
    terminal: Option<Waiting>,
    /// 已經給了某一項的視窗（同一支程式開好幾個時不會搶到同一個）。
    claimed: HashSet<i64>,
    opened: usize,
    moved: usize,
    /// 這次要開的裡面，上一次就開了、還沒好的。
    waiting: usize,
    failed: Vec<String>,
    /// 程式結束了，視窗一直沒出來。
    missing: Vec<String>,
    /// 結果框跳過之後才確定沒開起來的，另外講。
    late_missing: Vec<String>,
}

struct TerminalLaunch {
    owner: Item,
    tabs: Vec<PlannedTab>,
    late: bool,
}

/// 排隊等著開的一項：一般程式（`tabs` 是檔案總管視窗出來後要加的分頁），或一整個終端機視窗連分頁。
enum Queued {
    App {
        item: Item,
        tabs: Vec<String>,
        late: bool,
    },
    Terminal(TerminalLaunch),
}

impl Queued {
    fn owner(&self) -> &Item {
        match self {
            Queued::App { item, .. } => item,
            Queued::Terminal(t) => &t.owner,
        }
    }

    fn late(&self) -> bool {
        match self {
            Queued::App { late, .. } | Queued::Terminal(TerminalLaunch { late, .. }) => *late,
        }
    }

    fn set_late(&mut self) {
        match self {
            Queued::App { late, .. } | Queued::Terminal(TerminalLaunch { late, .. }) => {
                *late = true
            }
        }
    }

    fn tabs(&self) -> Vec<TabRef> {
        match self {
            Queued::App { item, .. } => vec![TabRef {
                id: item.id.clone(),
                session: None,
            }],
            Queued::Terminal(t) => t.tabs.iter().map(PlannedTab::tab_ref).collect(),
        }
    }
}

/// 一個分頁是哪一項的、接哪一場。
#[derive(Clone)]
struct TabRef {
    id: String,
    session: Option<String>,
}

/// 要開的一個分頁：在哪個資料夾（命令列是它最後的資料夾）、Claude 接哪一場。
struct PlannedTab {
    item: Item,
    folder: String,
    session: Option<String>,
}

impl PlannedTab {
    fn tab_ref(&self) -> TabRef {
        TabRef {
            id: self.item.id.clone(),
            session: self.session.clone(),
        }
    }
}

/// 開了、在等視窗出現的一個程式（或一個終端機視窗）。
struct Waiting {
    item: Item,
    /// 開之前那支程式已經有的視窗：新出現的才是它。
    before: HashSet<i64>,
    exe: String,
    /// 網頁應用程式（Keep 這類）要等它自己的視窗，不是隨便一個新的 Chrome 視窗。
    web_app: Option<String>,
    launch: Launch,
    /// 連續幾次看到它已經不在開了（`GONE_CHECKS` 次才算數）。
    gone: u32,
    /// 這個視窗是哪幾項的（終端機的分頁），出現時記進綁定。
    bind: Vec<TabRef>,
    /// 檔案總管：視窗出現之後要加成分頁的資料夾。
    tabs: Vec<String>,
    count: usize,
    /// 它那一次的結果框已經跳過了。
    late: bool,
    /// 直接開的命令列（沒有 Windows Terminal 時）：它的 pid。視窗看主控台掛在誰名下認，
    /// 不看執行檔：同一種命令列一次開好幾個，新出現的視窗分不出是誰的。
    console: Option<u32>,
}

impl Job {
    fn new(name: String) -> Self {
        Self {
            name,
            started: Instant::now(),
            reported: false,
            apps: Vec::new(),
            queue: VecDeque::new(),
            last_launch: None,
            launches: 0,
            terminal: None,
            claimed: HashSet::new(),
            opened: 0,
            moved: 0,
            waiting: 0,
            failed: Vec::new(),
            missing: Vec::new(),
            late_missing: Vec::new(),
        }
    }

    /// 接手上一次還在開的（它的結果框已經跳過了），排在這一次前面。這一次開任何東西前先叫它。
    fn adopt(&mut self, old: Job) {
        self.apps.extend(old.apps);
        let mut queue = old.queue;
        queue.append(&mut self.queue);
        self.queue = queue;
        self.last_launch = old.last_launch;
        self.terminal = old.terminal;
        self.claimed.extend(old.claimed);
    }

    /// 搬過去；權限不夠搬不動的記下來。
    fn put(&mut self, hwnd: i64, item: &Item) -> Option<Target> {
        let target = target_of(item);
        match window_guard::place(HWND(hwnd as _), &target) {
            Placed::Denied => {
                self.failed.push(item.title.clone());
                None
            }
            _ => Some(target),
        }
    }

    /// 開一個程式；`tabs` 是檔案總管視窗出現後要加的分頁。回傳有沒有開出去。
    fn launch_app(&mut self, item: Item, tabs: Vec<String>, late: bool) -> bool {
        let ItemKind::App { exe, args, cwd, .. } = &item.kind else {
            return false;
        };
        let web_app = workspace::web_app_from_args(args);
        let name = workspace::file_name(workspace::launch_exe(exe));
        let watch = workspace::file_name(exe);
        let before = windows_of(&watch);
        let at = now_ms();
        match shell_execute(workspace::launch_exe(exe), args, cwd) {
            Ok(pid) => {
                log!("workspace: launched {name}");
                self.apps.push(Waiting {
                    item,
                    before,
                    launch: Launch::new(pid, at, &watch),
                    exe: watch,
                    web_app,
                    gone: 0,
                    bind: Vec::new(),
                    count: 1 + tabs.len(),
                    tabs,
                    late,
                    console: None,
                });
                true
            }
            Err(e) => {
                log!("workspace: launch {exe} failed: {e}");
                if late {
                    self.late_missing.push(item.title);
                } else {
                    self.failed.push(item.title);
                }
                false
            }
        }
    }

    /// 回傳有沒有開出去。
    fn launch_terminal(&mut self, t: TerminalLaunch) -> bool {
        let tabs: Vec<Tab> = t
            .tabs
            .iter()
            .filter_map(|p| match &p.item.kind {
                ItemKind::Claude { args, shell, .. } => Some(Tab {
                    folder: &p.folder,
                    shell,
                    claude: Some(ClaudeRun {
                        args,
                        session: p.session.as_deref(),
                    }),
                }),
                ItemKind::Shell { shell, .. } => Some(Tab {
                    folder: &p.folder,
                    shell,
                    claude: None,
                }),
                ItemKind::App { .. } => None,
            })
            .collect();
        let args = workspace::terminal_args(&tabs, (t.owner.left, t.owner.top));
        let before = windows_of(TERMINAL_EXE);
        let at = now_ms();
        match shell_execute(workspace::WT_EXE, &args, "") {
            Ok(pid) => {
                log!("workspace: launched terminal with {} tab(s)", tabs.len());
                // 上一個終端機視窗等太久還沒認出來（`step` 不再擋著下一個）：改成跟一般程式一起等，不要丟掉。
                if let Some(old) = self.terminal.take() {
                    log!("workspace: still waiting for the previous terminal window");
                    self.apps.push(old);
                }
                self.terminal = Some(Waiting {
                    item: t.owner,
                    before,
                    exe: TERMINAL_EXE.into(),
                    web_app: None,
                    launch: Launch::new(pid, at, TERMINAL_EXE).patient(TERMINAL_PATIENCE_MS),
                    gone: 0,
                    bind: t.tabs.iter().map(PlannedTab::tab_ref).collect(),
                    tabs: Vec::new(),
                    count: t.tabs.len(),
                    late: t.late,
                    console: None,
                });
                true
            }
            Err(e) => {
                // 沒裝 Windows Terminal（Windows 10 常見）：每個分頁各開一個命令列視窗。
                log!("workspace: launch wt failed ({e}), opening each tab in its own console");
                let mut any = false;
                for (p, tab) in t.tabs.iter().zip(&tabs) {
                    any |= self.launch_console(&t.owner, p, tab, t.late);
                }
                any
            }
        }
    }

    /// 不經過 Windows Terminal，直接開一個分頁的命令列（放在它那個視窗的位置）。回傳有沒有開出去。
    fn launch_console(&mut self, owner: &Item, p: &PlannedTab, tab: &Tab, late: bool) -> bool {
        let (shell, args) = workspace::shell_launch(tab);
        let at = now_ms();
        let item = Item {
            left: owner.left,
            top: owner.top,
            width: owner.width,
            height: owner.height,
            state: owner.state,
            ..p.item.clone()
        };
        match shell_execute(shell, &args, &p.folder) {
            Ok(Some(pid)) => {
                log!("workspace: launched {shell} in its own console");
                let exe = workspace::file_name(shell);
                self.apps.push(Waiting {
                    item,
                    before: HashSet::new(),
                    launch: Launch::new(Some(pid), at, &exe),
                    exe,
                    web_app: None,
                    gone: 0,
                    bind: vec![p.tab_ref()],
                    tabs: Vec::new(),
                    count: 1,
                    late,
                    console: Some(pid),
                });
                true
            }
            result => {
                match result {
                    Err(e) => log!("workspace: launch {shell} failed: {e}"),
                    _ => log!("workspace: launched {shell} but got no process"),
                }
                if late {
                    self.late_missing.push(p.item.title.clone());
                } else {
                    self.failed.push(p.item.title.clone());
                }
                false
            }
        }
    }

    /// 往前推一步：找新出現的視窗搬過去、隔夠久了就開排隊的下一個。
    /// 回傳這一步綁到視窗的項目，和這一步開出去的那個的名字。
    fn step(
        &mut self,
        windows: &[(i64, Entry)],
        procs: &HashMap<u32, (u32, String)>,
    ) -> (Vec<(TabRef, i64)>, Option<String>) {
        let mut bound = Vec::new();
        let mut times: HashMap<u32, Option<i64>> = HashMap::new();
        let mut started = |pid: u32| *times.entry(pid).or_insert_with(|| process_started_ms(pid));
        for w in self.apps.iter_mut().chain(self.terminal.iter_mut()) {
            w.launch.grow(procs, &mut started);
        }
        let everyone: HashSet<u32> = self
            .apps
            .iter()
            .chain(self.terminal.iter())
            .flat_map(|w| w.launch.family().iter().copied())
            .collect();
        let consoles = if self
            .apps
            .iter()
            .chain(self.terminal.iter())
            .any(|w| w.console.is_some())
        {
            console_windows()
        } else {
            HashMap::new()
        };
        let mut look = Look {
            windows,
            procs,
            consoles: &consoles,
            everyone: &everyone,
            started: &mut started,
            bound: &mut bound,
            now_ms: now_ms(),
        };
        let mut apps = std::mem::take(&mut self.apps);
        apps.retain_mut(|w| self.watch(w, &mut look));
        self.apps = apps;
        if let Some(mut t) = self.terminal.take()
            && self.watch(&mut t, &mut look)
        {
            self.terminal = Some(t);
        }
        let gap_passed = self.last_launch.is_none_or(|t| t.elapsed() >= LAUNCH_GAP);
        // 下一個終端機等上一個的視窗出現再開（同一支程式的新視窗才分得出是誰的），但最多等 `TERMINAL_HOLD_MS`：
        // 認不出來的話，後面的終端機永遠不會開。
        let terminal_busy = self
            .terminal
            .as_ref()
            .is_some_and(|t| t.launch.age_ms(look.now_ms) < TERMINAL_HOLD_MS)
            && matches!(self.queue.front(), Some(Queued::Terminal(_)));
        let mut launched = None;
        if gap_passed
            && !terminal_busy
            && let Some(next) = self.queue.pop_front()
        {
            self.last_launch = Some(Instant::now());
            let name = next.owner().title.clone();
            let ok = match next {
                Queued::App { item, tabs, late } => self.launch_app(item, tabs, late),
                Queued::Terminal(t) => self.launch_terminal(t),
            };
            if ok {
                self.launches += 1;
                launched = Some(name);
            }
        }
        (bound, launched)
    }

    /// 看一個在等的程式；回傳 `false` = 不用再等了（視窗出來搬好了，或程式結束了都沒有視窗）。
    fn watch<F: FnMut(u32) -> Option<i64>>(&mut self, w: &mut Waiting, look: &mut Look<F>) -> bool {
        let found = match w.console {
            Some(pid) => look.consoles.get(&pid).and_then(|hwnd| {
                look.windows
                    .iter()
                    .find(|(h, _)| h == hwnd && !self.claimed.contains(h))
            }),
            None => look.windows.iter().find(|(h, e)| {
                workspace::file_name(&e.exe) == w.exe
                    && !w.before.contains(h)
                    && !self.claimed.contains(h)
                    && window_web_app(*h) == w.web_app
            }),
        };
        if let Some((h, _)) = found {
            self.claimed.insert(*h);
            if let Some(target) = self.put(*h, &w.item) {
                // 有的程式出現之後會自己跳回它上次的位置：看著它，跳走就搬回來。
                window_guard::watch(HWND(*h as _), target);
            }
            add_explorer_tabs(*h, std::mem::take(&mut w.tabs));
            if !w.late {
                self.opened += w.count;
            }
            look.bound
                .extend(w.bind.iter().map(|tab| (tab.clone(), *h)));
            return false;
        }
        if w.launch
            .still_opening(look.procs, look.started, look.everyone, look.now_ms)
        {
            w.gone = 0;
            return true;
        }
        w.gone += 1;
        if w.gone < GONE_CHECKS {
            return true;
        }
        log!("workspace: {} ended without a window", w.exe);
        if w.late {
            self.late_missing.push(w.item.title.clone());
        } else {
            self.missing.push(w.item.title.clone());
        }
        false
    }

    /// 還在開的項目（終端機是每個分頁各一個）。
    fn pending(&self) -> Vec<TabRef> {
        self.apps
            .iter()
            .chain(self.terminal.iter())
            .flat_map(|w| {
                let app = w.bind.is_empty().then(|| TabRef {
                    id: w.item.id.clone(),
                    session: None,
                });
                app.into_iter().chain(w.bind.iter().cloned())
            })
            .chain(self.queue.iter().flat_map(Queued::tabs))
            .collect()
    }

    /// 這一次的項目裡還在開的。
    fn opening(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .apps
            .iter()
            .chain(self.terminal.iter())
            .filter(|w| !w.late)
            .map(|w| w.item.title.clone())
            .collect();
        names.extend(
            self.queue
                .iter()
                .filter(|q| !q.late())
                .map(|q| q.owner().title.clone()),
        );
        names
    }

    fn done(&self) -> bool {
        self.apps.is_empty() && self.terminal.is_none() && self.queue.is_empty()
    }

    /// 跳結果框；之後還在開的都算「結果框跳過了」。
    fn report(&mut self, ctx: &mut Ctx) {
        let opening = self.opening();
        let mut problems = Vec::new();
        if !self.failed.is_empty() {
            problems.push(format!(
                "「{}」打不開，去設定看一下路徑對不對",
                name_list(&self.failed)
            ));
        }
        if !self.missing.is_empty() {
            problems.push(format!(
                "「{}」沒開起來，再開一次看看",
                name_list(&self.missing)
            ));
        }
        let title = match (self.opened, self.moved) {
            (0, 0) if !opening.is_empty() => format!("「{}」開始開囉，有的比較慢～", self.name),
            _ if !opening.is_empty() => format!("「{}」快好囉～", self.name),
            (0, 0) if self.waiting > 0 => format!("「{}」還在開，再等我一下喔～", self.name),
            (0, 0) if problems.is_empty() => format!("「{}」裡面沒有東西可以開耶", self.name),
            (0, 0) => format!("「{}」沒開成功…", self.name),
            (0, _) => format!("「{}」本來就開著，幫你排好位置囉～", self.name),
            _ => format!("「{}」開好囉～", self.name),
        };
        let warn = !problems.is_empty();
        if !opening.is_empty() {
            problems.push(format!(
                "「{}」還在開，開好我再幫它排好位置喔",
                name_list(&opening)
            ));
        }
        let detail = (!problems.is_empty()).then(|| problems.join("；"));
        let card = if warn {
            Card::warning(title, detail)
        } else {
            Card::success(title, detail)
        };
        // 開工作區一定是使用者按的（選單或設定），開完的回報插隊；後來才發現沒開起來的（`CARD_LATE`）不插隊。
        ctx.card(CARD_REPORT, card).reply();
        self.reported = true;
        for w in self.apps.iter_mut().chain(self.terminal.iter_mut()) {
            w.late = true;
        }
        for q in &mut self.queue {
            q.set_late();
        }
    }
}

/// `Job::step` 這一次看到的：視窗、行程、所有在等的程式的行程；看到視窗的項目記進 `bound`。
struct Look<'a, F: FnMut(u32) -> Option<i64>> {
    windows: &'a [(i64, Entry)],
    procs: &'a HashMap<u32, (u32, String)>,
    /// 主控台所屬的行程 → 它的視窗（`console_windows`）；沒有在等直接開的命令列時是空的。
    consoles: &'a HashMap<u32, i64>,
    everyone: &'a HashSet<u32>,
    started: &'a mut F,
    bound: &'a mut Vec<(TabRef, i64)>,
    now_ms: i64,
}

/// 最多念 `NAMES_IN_REPORT` 個名字，其餘講「等 N 個」。
fn name_list(list: &[String]) -> String {
    let shown: Vec<&str> = list
        .iter()
        .take(NAMES_IN_REPORT)
        .map(String::as_str)
        .collect();
    if list.len() > NAMES_IN_REPORT {
        format!("{} 等 {} 個", shown.join("、"), list.len())
    } else {
        shown.join("、")
    }
}

/// 這一項記下的位置。
fn target_of(item: &Item) -> Target {
    Target {
        entry: Entry {
            title: item.title.clone(),
            exe: String::new(),
            left: item.left,
            top: item.top,
            width: item.width,
            height: item.height,
        },
        state: item.state,
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn windows_of(exe_name: &str) -> HashSet<i64> {
    window_restore::list_windows(true)
        .into_iter()
        .filter(|(_, e)| workspace::file_name(&e.exe) == exe_name)
        .map(|(h, _)| h)
        .collect()
}

/// 已經開著的視窗（含縮小的：縮小的 LINE 也算開著，不要再開一個）。
fn open_windows() -> Vec<OpenWindow> {
    let folders = explorer_folders();
    window_restore::list_windows(true)
        .into_iter()
        .map(|(hwnd, e)| OpenWindow {
            hwnd,
            folders: folders.get(&hwnd).cloned().unwrap_or_default(),
            web_app: window_web_app(hwnd),
            rect: (e.left, e.top, e.width, e.height),
            exe: e.exe,
        })
        .collect()
}

/// 開一個程式；拿得到行程的話回傳它的 pid（交給系統另外開的，例如從 Store 裝的程式，拿不到）。
fn shell_execute(file: &str, args: &str, dir: &str) -> windows::core::Result<Option<u32>> {
    let file = HSTRING::from(file);
    let args = HSTRING::from(args);
    let dir = HSTRING::from(dir.trim());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: if args.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(args.as_ptr())
        },
        lpDirectory: if dir.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(dir.as_ptr())
        },
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info)? };
    if info.hProcess.is_invalid() {
        return Ok(None);
    }
    let pid = unsafe { GetProcessId(info.hProcess) };
    unsafe {
        let _ = CloseHandle(info.hProcess);
    }
    Ok((pid != 0).then_some(pid))
}

/// 檔案總管每個視窗各分頁的資料夾（虛擬資料夾如「本機」沒有路徑，不列）。
fn explorer_folders() -> HashMap<i64, Vec<String>> {
    let mut out = HashMap::new();
    let Ok(shell) =
        (unsafe { CoCreateInstance::<_, IShellWindows>(&ShellWindows, None, CLSCTX_LOCAL_SERVER) })
    else {
        return out;
    };
    let count = unsafe { shell.Count() }.unwrap_or(0);
    for i in 0..count {
        let mut index = VARIANT::default();
        unsafe {
            (*index.Anonymous.Anonymous).vt = VT_I4;
            (*index.Anonymous.Anonymous).Anonymous.lVal = i;
        }
        let Some(browser) = unsafe { shell.Item(&index) }
            .ok()
            .and_then(|d: IDispatch| d.cast::<IWebBrowser2>().ok())
        else {
            continue;
        };
        let (Ok(hwnd), Ok(url)) = (unsafe { browser.HWND() }, unsafe { browser.LocationURL() })
        else {
            continue;
        };
        if let Some(path) = path_from_url(&url.to_string()) {
            out.entry(hwnd.0 as i64).or_default().push(path);
        }
    }
    out
}

/// 把資料夾加成檔案總管視窗 `hwnd` 的分頁。在背景做（每一個要等新分頁出現），不卡住桌寵；
/// 沒有分頁的舊版 Windows 各開一個視窗。
fn add_explorer_tabs(hwnd: i64, folders: Vec<String>) {
    if folders.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let has_tabs = explorer_has_tabs();
        for folder in &folders {
            let added = if has_tabs {
                add_explorer_tab(hwnd, folder)
            } else {
                Err(TabError::Failed("no tabs on this Windows".into()))
            };
            match added {
                Ok(()) => {}
                Err(TabError::WindowClosed) => {
                    log!("workspace: explorer window closed, not adding the rest of its tabs");
                    break;
                }
                Err(TabError::Failed(e)) => {
                    log!("workspace: explorer tab failed ({e}), opening a window instead");
                    if let Err(e) = shell_execute(EXPLORER_EXE, &format!("\"{folder}\""), "") {
                        log!("workspace: launch explorer failed: {e}");
                    }
                }
            }
        }
        unsafe { CoUninitialize() };
    });
}

/// 這台的檔案總管有沒有分頁：看 Windows 版本。
fn explorer_has_tabs() -> bool {
    let mut buf = [0u16; 16];
    let mut size = size_of_val(&buf) as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .is_ok();
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    ok && String::from_utf16_lossy(&buf[..len])
        .parse::<u32>()
        .is_ok_and(|build| build >= EXPLORER_TABS_BUILD)
}

enum TabError {
    /// 等的時候那個檔案總管視窗被關掉了：使用者不要它了，不另外開。
    WindowClosed,
    Failed(String),
}

impl From<windows::core::Error> for TabError {
    fn from(e: windows::core::Error) -> Self {
        Self::Failed(e.to_string())
    }
}

/// Windows 沒有公開的「開分頁」API：對視窗裡的分頁送檔案總管自己的「新增索引標籤」指令，
/// 等多出來的那個分頁出現在 `ShellWindows` 裡，再叫它開資料夾。
fn add_explorer_tab(hwnd: i64, folder: &str) -> Result<(), TabError> {
    let shell: IShellWindows =
        unsafe { CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER) }?;
    // 剛開好的視窗，分頁可能還沒登記好：等它至少有一個分頁。
    let (before, tab_window) = wait_for(hwnd, "window has no tab", || {
        let tabs = explorer_tabs(&shell, hwnd);
        let tab_window = find_child(hwnd, EXPLORER_TAB_CLASS)?;
        (!tabs.is_empty()).then_some((tabs, tab_window))
    })?;
    unsafe {
        PostMessageW(
            Some(tab_window),
            WM_COMMAND,
            WPARAM(EXPLORER_NEW_TAB),
            LPARAM(1),
        )
    }?;
    let added = wait_for(hwnd, "no new tab", || {
        explorer_tabs(&shell, hwnd)
            .into_iter()
            .find(|(id, _)| !before.iter().any(|(old, _)| old.as_raw() == id.as_raw()))
    })?;
    let mut url = VARIANT::default();
    // 檔案總管在別的行程：沒用到的參數也要給一個空的 VARIANT，給空指標會被擋下（0x800706F4）。
    let empty = VARIANT::default();
    unsafe {
        (*url.Anonymous.Anonymous).vt = VT_BSTR;
        (*url.Anonymous.Anonymous).Anonymous.bstrVal = ManuallyDrop::new(BSTR::from(folder));
        let navigated =
            added
                .1
                .Navigate2(&url, Some(&empty), Some(&empty), Some(&empty), Some(&empty));
        let _ = VariantClear(&mut url);
        Ok(navigated?)
    }
}

/// 每 `TAB_POLL` 試一次，`TAB_WAIT` 內拿到就回傳；視窗 `hwnd` 不在了就不等了。
fn wait_for<T>(
    hwnd: i64,
    timeout: &str,
    mut probe: impl FnMut() -> Option<T>,
) -> Result<T, TabError> {
    let deadline = Instant::now() + TAB_WAIT;
    loop {
        if let Some(v) = probe() {
            return Ok(v);
        }
        if !unsafe { IsWindow(Some(HWND(hwnd as _))) }.as_bool() {
            return Err(TabError::WindowClosed);
        }
        if Instant::now() >= deadline {
            return Err(TabError::Failed(timeout.into()));
        }
        std::thread::sleep(TAB_POLL);
    }
}

/// 檔案總管視窗的每個分頁，連同認得出是哪一個的 `IUnknown`（同一個分頁拿幾次都是同一個指標）。
fn explorer_tabs(shell: &IShellWindows, hwnd: i64) -> Vec<(IUnknown, IWebBrowser2)> {
    let count = unsafe { shell.Count() }.unwrap_or(0);
    (0..count)
        .filter_map(|i| {
            let mut index = VARIANT::default();
            unsafe {
                (*index.Anonymous.Anonymous).vt = VT_I4;
                (*index.Anonymous.Anonymous).Anonymous.lVal = i;
            }
            let browser = unsafe { shell.Item(&index) }
                .ok()?
                .cast::<IWebBrowser2>()
                .ok()?;
            if unsafe { browser.HWND() }.ok()?.0 as i64 != hwnd {
                return None;
            }
            Some((browser.cast::<IUnknown>().ok()?, browser))
        })
        .collect()
}

fn find_child(parent: i64, class: &str) -> Option<HWND> {
    struct Search<'a> {
        class: &'a str,
        found: Option<HWND>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        if class_name(hwnd) == search.class {
            search.found = Some(hwnd);
            return false.into();
        }
        true.into()
    }
    let mut search = Search { class, found: None };
    unsafe {
        let _ = EnumChildWindows(
            Some(HWND(parent as _)),
            Some(visit),
            LPARAM(&mut search as *mut Search as isize),
        );
    }
    search.found
}

/// 網頁應用程式視窗的代號（一般視窗是 `None`）。
fn window_web_app(hwnd: i64) -> Option<String> {
    const PKEY_APP_USER_MODEL_ID: PROPERTYKEY = PROPERTYKEY {
        fmtid: windows::core::GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    };
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(HWND(hwnd as _)).ok()?;
        let mut value = store.GetValue(&PKEY_APP_USER_MODEL_ID).ok()?;
        let text = PropVariantToBSTR(&value).ok().map(|b| b.to_string());
        let _ = PropVariantClear(&mut value);
        workspace::web_app_from_aumid(&text?)
    }
}

fn path_from_url(url: &str) -> Option<String> {
    if !url.starts_with("file:") {
        return None;
    }
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    unsafe { PathCreateFromUrlW(&HSTRING::from(url), PWSTR(buf.as_mut_ptr()), &mut len, 0) }
        .ok()?;
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

fn is_window(hwnd: i64) -> bool {
    unsafe { IsWindow(Some(HWND(hwnd as _))) }.as_bool()
}

/// 正在跑的 Claude（含還在啟動的）和沒在跑 Claude 的命令列。
struct Scan {
    claudes: Vec<FoundClaude>,
    shells: Vec<RunningShell>,
}

/// 一個正在跑的 Claude，連同它在哪一種命令列裡跑、帶了哪些參數（存工作區時記下，開回來照用）。
struct FoundClaude {
    running: RunningClaude,
    shell: String,
    args: String,
}

impl Scan {
    fn now() -> Self {
        let processes = process_table();
        let consoles = console_windows();
        // 跑著 Claude 的分頁：它的命令列不另外算一項。
        let mut hosts: HashSet<u32> = HashSet::new();
        let mut claudes: Vec<FoundClaude> = workspace::session_files()
            .into_iter()
            .filter_map(|s| {
                let created = process_started_ms(s.pid).filter(|&t| s.written_by(t))?;
                let mut tab = Process {
                    pid: s.pid,
                    started: created,
                };
                let mut pid = s.pid;
                let mut window = None;
                for _ in 0..PARENT_DEPTH {
                    if let Some(&w) = consoles.get(&pid) {
                        // VS Code 裡的終端機也有主控台，但不是終端機視窗：當成沒有視窗。
                        window = is_terminal_window(w).then_some(w);
                        hosts.insert(pid);
                        if let Some(started) = process_started_ms(pid) {
                            tab = Process { pid, started };
                        }
                        break;
                    }
                    match processes.get(&pid) {
                        Some((parent, _)) => pid = *parent,
                        None => break,
                    }
                }
                let shell = processes
                    .get(&s.pid)
                    .and_then(|(parent, _)| processes.get(parent))
                    .map(|(_, name)| name.to_lowercase())
                    .filter(|n| SHELLS.contains(&n.as_str()))
                    .unwrap_or_else(|| workspace::DEFAULT_SHELL.into());
                let args = process_strings(s.pid)
                    .map(|p| workspace::claude_args_from_argv(&split_command_line(&p.command_line)))
                    .unwrap_or_default();
                Some(FoundClaude {
                    running: RunningClaude {
                        pid: s.pid,
                        tab,
                        saved: workspace::session_saved(&s.cwd, &s.session_id),
                        session: Some(s.session_id),
                        folder: s.cwd,
                        started: s.started_at,
                        window,
                    },
                    shell,
                    args,
                })
            })
            .collect();
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        for (&pid, (parent, _)) in &processes {
            children.entry(*parent).or_default().push(pid);
        }
        let mut shells = Vec::new();
        // 背景程式也有藏起來的主控台視窗：看得到的終端機視窗裡的才算。
        for (&pid, &window) in &consoles {
            if hosts.contains(&pid) || !is_terminal_window(window) {
                continue;
            }
            let Some(name) = processes
                .get(&pid)
                .map(|(_, name)| name.to_lowercase())
                .filter(|n| SHELLS.contains(&n.as_str()))
            else {
                continue;
            };
            let (Some(started), Some(strings)) = (process_started_ms(pid), process_strings(pid))
            else {
                continue;
            };
            let tab = Process { pid, started };
            let inside = children.get(&pid).map(Vec::as_slice).unwrap_or_default();
            match starting_claude(tab, &strings, inside, &processes) {
                Some((process, folder, words)) => claudes.push(FoundClaude {
                    running: RunningClaude {
                        pid: process.pid,
                        tab,
                        session: workspace::session_in(&words),
                        saved: false,
                        folder: tidy_folder(&folder),
                        started: process.started,
                        window: Some(window),
                    },
                    shell: name,
                    args: workspace::join_args(&workspace::claude_options(&words)),
                }),
                None => shells.push(RunningShell {
                    pid,
                    started,
                    folder: tidy_folder(&strings.folder),
                    name,
                    window: Some(window),
                }),
            }
        }
        Self { claudes, shells }
    }

    fn running(&self) -> Vec<RunningClaude> {
        self.claudes.iter().map(|c| c.running.clone()).collect()
    }
}

/// 分頁 `tab` 裡還沒登記的 Claude（行程、資料夾、`claude` 後面的參數）：行程已經在了（剛跑起來、
/// 停在「信任這個資料夾」等人按），或這個命令列是為了跑它才開的、還沒輪到。`inside` 是命令列直接開的行程。
fn starting_claude(
    tab: Process,
    shell: &ProcessStrings,
    inside: &[u32],
    processes: &HashMap<u32, (u32, String)>,
) -> Option<(Process, String, Vec<String>)> {
    let running = inside.iter().find_map(|&pid| {
        let strings = process_strings(pid)?;
        let argv = split_command_line(&strings.command_line);
        let started = process_started_ms(pid)?;
        // 比命令列還早開的：父行程的 pid 被重用了，不是它開的。
        (started >= tab.started && workspace::is_claude(&processes.get(&pid)?.1, &argv)).then(
            || {
                let words = workspace::claude_words(&argv).to_vec();
                (Process { pid, started }, strings.folder, words)
            },
        )
    });
    running.or_else(|| {
        let young = now_ms() - tab.started < STARTING.as_millis() as i64;
        let words = young
            .then(|| workspace::claude_launched_by(&split_command_line(&shell.command_line)))??;
        Some((tab, shell.folder.clone(), words))
    })
}

/// 行程的資料夾結尾一定帶反斜線（`C:\Windows\`）：拿掉，磁碟根目錄留著（`C:\`）。
fn tidy_folder(folder: &str) -> String {
    let trimmed = folder.trim_end_matches('\\');
    if trimmed.ends_with(':') {
        format!("{trimmed}\\")
    } else {
        trimmed.to_owned()
    }
}

/// 從別的行程讀出來的：它現在的資料夾、啟動它的命令列。
struct ProcessStrings {
    folder: String,
    command_line: String,
}

/// 讀別的行程的 PEB（只讀，同一個使用者的行程才開得起來；讀不到就是 `None`）。
fn process_strings(pid: u32) -> Option<ProcessStrings> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid).ok()?;
        let out = read_process_strings(h);
        let _ = CloseHandle(h);
        out
    }
}

unsafe fn read_process_strings(h: HANDLE) -> Option<ProcessStrings> {
    // PROCESS_BASIC_INFORMATION：第二個欄位是 PEB 的位址。
    let mut basic = [0usize; 6];
    let status = unsafe {
        NtQueryInformationProcess(
            h,
            ProcessBasicInformation,
            basic.as_mut_ptr().cast(),
            size_of_val(&basic) as u32,
            std::ptr::null_mut(),
        )
    };
    if status.is_err() {
        return None;
    }
    let params = read_usize(h, basic[1] + PEB_PARAMETERS)?;
    Some(ProcessStrings {
        folder: read_unicode_string(h, params + PARAMETERS_CURRENT_DIRECTORY)?,
        command_line: read_unicode_string(h, params + PARAMETERS_COMMAND_LINE)?,
    })
}

fn read_usize(h: HANDLE, at: usize) -> Option<usize> {
    let mut v = 0usize;
    unsafe {
        ReadProcessMemory(
            h,
            at as *const _,
            (&mut v as *mut usize).cast(),
            size_of::<usize>(),
            None,
        )
    }
    .ok()?;
    Some(v)
}

/// UNICODE_STRING：開頭兩個位元組是長度（位元組數），第 8 個位元組起是字串的位址。
fn read_unicode_string(h: HANDLE, at: usize) -> Option<String> {
    let len = read_usize(h, at)? & 0xFFFF;
    let buffer = read_usize(h, at + size_of::<usize>())?;
    if len == 0 || len > PROCESS_STRING_MAX_BYTES || buffer == 0 {
        return None;
    }
    let mut units = vec![0u16; len / 2];
    unsafe {
        ReadProcessMemory(
            h,
            buffer as *const _,
            units.as_mut_ptr().cast(),
            units.len() * 2,
            None,
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(&units))
}

/// 命令列照 Windows 的規則拆成一個個參數（引號、反斜線）。
fn split_command_line(line: &str) -> Vec<String> {
    let wide = HSTRING::from(line);
    let mut count = 0;
    let argv = unsafe { CommandLineToArgvW(PCWSTR(wide.as_ptr()), &mut count) };
    if argv.is_null() {
        return Vec::new();
    }
    let out = (0..count.max(0) as usize)
        .filter_map(|i| unsafe { (*argv.add(i)).to_string().ok() })
        .collect();
    unsafe {
        let _ = LocalFree(Some(HLOCAL(argv.cast())));
    }
    out
}

/// pid → （父行程, 執行檔名）。
fn process_table() -> HashMap<u32, (u32, String)> {
    let mut out = HashMap::new();
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return out;
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut ok = unsafe { Process32FirstW(snap, &mut entry) }.is_ok();
    while ok {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        out.insert(
            entry.th32ProcessID,
            (
                entry.th32ParentProcessID,
                String::from_utf16_lossy(&entry.szExeFile[..len]),
            ),
        );
        ok = unsafe { Process32NextW(snap, &mut entry) }.is_ok();
    }
    unsafe {
        let _ = CloseHandle(snap);
    }
    out
}

/// 行程的建立時間（epoch 毫秒）；行程不在了就是 `None`。
fn process_started_ms(pid: u32) -> Option<i64> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut created, mut exit, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        let ok = GetProcessTimes(h, &mut created, &mut exit, &mut kernel, &mut user).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return None;
        }
        let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
        Some(workspace::filetime_to_ms(ticks))
    }
}

/// 看得到的 Windows Terminal 視窗，或舊式的命令提示字元視窗。
fn is_terminal_window(hwnd: i64) -> bool {
    let hwnd = HWND(hwnd as _);
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return false;
    }
    let class = class_name(hwnd);
    class == TERMINAL_CLASS || class == CLASSIC_CONSOLE_CLASS
}

/// 主控台所屬的行程 → 它所在的終端機視窗。
///
/// Windows Terminal 每個分頁背後有一個隱藏的主控台視窗（`PseudoConsoleWindow`），
/// 它掛在分頁裡第一支程式（通常是 shell）名下，擁有者是那個分頁所在的終端機視窗；
/// 舊式主控台（`ConsoleWindowClass`）本身就是看得到的那個視窗。
fn console_windows() -> HashMap<u32, i64> {
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
        out.push(hwnd);
        true.into()
    }
    let mut hwnds: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut hwnds as *mut _ as isize));
    }
    let mut out = HashMap::new();
    for hwnd in hwnds {
        if !CONSOLE_CLASSES.contains(&class_name(hwnd).as_str()) {
            continue;
        }
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let mut root = unsafe { GetAncestor(hwnd, GA_ROOTOWNER) };
        if root == hwnd
            && let Ok(owner) = unsafe { GetWindow(hwnd, GW_OWNER) }
        {
            root = owner;
        }
        out.insert(pid, root.0 as i64);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_shows_when_each_was_saved_and_adding_opens_the_save_page() {
        let now = "2026-12-22T18:00:00".parse().unwrap();
        let config = petkit::config::Config::default();
        let workspace = |name: &str, saved_at: Option<&str>| Workspace {
            name: name.into(),
            saved_at: saved_at.map(|t| t.parse().unwrap()),
            ..Workspace::default()
        };
        // 不走 `new`：它會去掃這台電腦上正在跑的 Claude。
        let mut m = WorkspaceModule {
            paths: Paths {
                list: PathBuf::new(),
                state: PathBuf::new(),
                capture: PathBuf::new(),
            },
            list: Workspaces {
                list: vec![
                    workspace("上班", Some("2026-12-22T17:40:00")),
                    workspace("舊的", None),
                ],
            },
            list_stamp: None,
            state: State::default(),
            captured: BTreeMap::new(),
            last_track: None,
            job: None,
            settling: HashMap::new(),
        };
        let Some(MenuRow::Sub { children, .. }) = m.menu(now, &config).pop() else {
            panic!("workspace menu row missing");
        };
        let shown: Vec<_> = children
            .iter()
            .flatten()
            .map(|c| (c.item.1.as_str(), c.note.as_deref()))
            .collect();
        assert_eq!(
            shown,
            [
                ("上班", Some("今天 17:40")),
                ("舊的", None),
                ("新增工作區…", None),
                ("管理工作區…", None),
            ]
        );
        let add = children[3].as_ref().unwrap().item.0;
        let mut out = Vec::new();
        let mut ctx = Ctx {
            now,
            config: &config,
            out: &mut out,
        };
        m.on_event(&ModuleEvent::Menu(add), &mut ctx);
        assert_eq!(
            out,
            [Request::OpenSettings {
                page: SETTINGS_PAGE_ADD
            }]
        );
    }
}
