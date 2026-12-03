//! 工作區：一鍵把一整套視窗開回來（資料格式與純邏輯在 `petkit::workspace`，設計在 `docs/PLAN.md`）。
//!
//! 全部同時開，不排順序：每一項各自等自己的視窗出現再搬過去，慢的程式自己慢慢開。
//! 只有 Windows Terminal 一次開一個 —— 它所有的視窗都屬於同一個行程，
//! 要等上一個視窗出現了，才認得出新冒出來的是哪一套分頁的。

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use petkit::config::write_atomic;
use petkit::ipc::{CMD_CAPTURE_WINDOWS, CMD_OPEN_WORKSPACE};
use petkit::workspace::{
    self, Binding, Capture, Item, ItemKind, OpenWindow, Resume, RunningClaude, State, Tab,
    Workspace, Workspaces,
};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HWND, LPARAM, PROPERTYKEY};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToBSTR};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, CoCreateInstance, IDispatch, IPersistFile, STGM_READ,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{
    IShellLinkW, IShellWindows, IWebBrowser2, PathCreateFromUrlW, SEE_MASK_FLAG_NO_UI,
    SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW, ShellLink, ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GA_ROOTOWNER, GW_OWNER, GetAncestor, GetClassNameW, GetWindow,
    GetWindowThreadProcessId, IsWindow, IsZoomed, SW_MAXIMIZE, SW_SHOWNORMAL, ShowWindow,
};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, w};

use crate::bubble::Card;
use crate::icons::Icon;
use crate::log;
use crate::modules::{Ctx, MenuRow, Module, ModuleEvent, Request};
use crate::window_restore::{self, Entry, Placed};

pub const ID: &str = "workspaces";
/// 設定程式的工作區頁。
pub const SETTINGS_PAGE: &str = "workspaces";
/// 右鍵選單：第 n 套工作區是 `n + 1`，「管理工作區…」排最後。
const MENU_PARENT: u32 = 0;
const MENU_MANAGE: u32 = 99;
/// 多久看一次每個 Claude 現在在用哪一場（讀幾個小檔、掃一次視窗，很便宜）。
const TRACK_EVERY: Duration = Duration::from_secs(10);
/// 程式開了之後最多等多久等它的視窗（Docker 這類開很慢）。
const APP_WAIT: Duration = Duration::from_secs(90);
/// Windows Terminal 開一個視窗最多等多久，超過就換下一套，免得後面的全部卡住。
const TERMINAL_WAIT: Duration = Duration::from_secs(20);
/// 有些程式出現之後會自己搬回它上次的位置：過一下再搬一次。
const REPLACE_AFTER: Duration = Duration::from_secs(3);
/// 結果框最多念幾個名字，其餘講「等 N 個」。
const NAMES_IN_REPORT: usize = 3;
const TERMINAL_EXE: &str = "windowsterminal.exe";
const CLAUDE_SHELLS: [&str; 3] = ["powershell.exe", "pwsh.exe", "cmd.exe"];
const CONSOLE_CLASSES: [&str; 2] = ["PseudoConsoleWindow", "ConsoleWindowClass"];
const START_MENU_PROGRAMS: &str = "Microsoft\\Windows\\Start Menu\\Programs";
/// 「開始」選單裡 Chrome 的捷徑放在「Chrome 應用程式」資料夾，往下找兩層就夠。
const SHORTCUT_SEARCH_DEPTH: usize = 2;
const SHORTCUT_ARGS_MAX: usize = 2048;
/// 往上找幾層父行程去找主控台（claude ← shell ← 終端機，多留兩層給 npx、cmd /c 之類的包裝）。
const PARENT_DEPTH: usize = 4;
/// `~/.claude/sessions` 裡的啟動時間跟行程真正的建立時間差在這之內，才算同一個行程（pid 會被重用）。
const PID_REUSE_SLACK_MS: i64 = 60_000;
/// FILETIME（1601 年起、100 奈秒）→ epoch 毫秒。
const FILETIME_TICKS_PER_MS: u64 = 10_000;
const FILETIME_EPOCH_OFFSET_MS: i64 = 11_644_473_600_000;

pub struct WorkspaceModule {
    paths: Paths,
    list: Workspaces,
    list_stamp: Option<SystemTime>,
    state: State,
    /// 「存下目前的視窗」掃到的 Claude 綁定：使用者勾完存進工作區之後才併進 `state`。
    captured: BTreeMap<String, Binding>,
    last_track: Option<Instant>,
    job: Option<Job>,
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
        let running = running_claudes_only();
        if workspace::track(&self.list, &mut self.state, &running) {
            self.persist_state();
        }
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
    fn capture(&mut self) {
        let running = running_claudes();
        let windows = window_restore::list_windows(false);
        let folders = explorer_folders();
        let mut items = Vec::new();
        self.captured.clear();
        for (hwnd, e) in &windows {
            let maximized = unsafe { IsZoomed(HWND(*hwnd as _)) }.as_bool();
            if workspace::file_name(&e.exe) == TERMINAL_EXE {
                let mut here: Vec<&(RunningClaude, String)> = running
                    .iter()
                    .filter(|(r, _)| r.window == Some(*hwnd))
                    .collect();
                if !here.is_empty() {
                    here.sort_by_key(|(r, _)| r.started);
                    let owner = new_id();
                    for (i, (r, shell)) in here.into_iter().enumerate() {
                        let id = if i == 0 { owner.clone() } else { new_id() };
                        self.captured.insert(
                            id.clone(),
                            Binding {
                                window: Some(*hwnd),
                                session: Some(r.session.clone()),
                            },
                        );
                        items.push(item_at(
                            id,
                            folder_label(&r.folder),
                            ItemKind::Claude {
                                folder: r.folder.clone(),
                                resume: Resume::Latest,
                                session: Some(r.session.clone()),
                                args: String::new(),
                                shell: shell.clone(),
                                tab_of: (i > 0).then(|| owner.clone()),
                            },
                            e,
                            maximized,
                        ));
                    }
                    continue;
                }
            }
            let folder = folders
                .get(hwnd)
                .and_then(|f| workspace::active_tab_folder(f, &e.title));
            let args = match folder {
                Some(f) => format!("\"{f}\""),
                None => window_web_app(*hwnd)
                    .and_then(|key| web_app_shortcut_args(&key))
                    .unwrap_or_default(),
            };
            items.push(item_at(
                new_id(),
                e.title.clone(),
                ItemKind::App {
                    exe: e.exe.clone(),
                    args,
                    cwd: String::new(),
                },
                e,
                maximized,
            ));
        }
        let bytes = serde_json::to_vec_pretty(&Capture { items }).expect("capture serializes");
        if let Err(e) = write_atomic(&self.paths.capture, &bytes) {
            log!("save window capture failed: {e}");
        }
    }

    /// 開一套工作區（`only` 有給就只開那幾項）。
    fn open(&mut self, ws: Workspace, only: Option<HashSet<String>>, ctx: &mut Ctx) {
        if self.job.is_some() {
            ctx.info("上一套還在開，等我一下喔～", None);
            return;
        }
        let items: Vec<Item> = ws
            .items
            .into_iter()
            .filter(|i| only.as_ref().is_none_or(|o| o.contains(&i.id)))
            .collect();
        let mut job = Job::new(ws.name);
        self.track();
        let running = running_claudes_only();

        let apps: Vec<&Item> = items.iter().filter(|i| !i.is_claude()).collect();
        let open = open_windows();
        for (item, hwnd) in apps.iter().zip(workspace::assign_open(&apps, &open)) {
            match hwnd {
                Some(h) => {
                    job.claimed.insert(h);
                    job.put(h, item);
                    job.moved += 1;
                }
                None => job.launch_app(item),
            }
        }

        let claudes: Vec<&Item> = items.iter().filter(|i| i.is_claude()).collect();
        for group in workspace::terminal_groups(&claudes) {
            let owner = claudes[group[0]];
            let mut tabs = Vec::new();
            for &i in &group {
                let item = claudes[i];
                if workspace::is_running(item, &self.state, &running) {
                    if i == group[0]
                        && let Some(h) = self.state.items.get(&item.id).and_then(|b| b.window)
                        && unsafe { IsWindow(Some(HWND(h as _))) }.as_bool()
                    {
                        job.claimed.insert(h);
                        job.put(h, owner);
                    }
                    job.moved += 1;
                    continue;
                }
                let session = workspace::resume_target(item, &self.state).map(String::from);
                if let ItemKind::Claude {
                    resume: Resume::New,
                    ..
                } = item.kind
                {
                    // 開新的：舊的那場不要再黏回這一項。
                    self.state.items.remove(&item.id);
                }
                tabs.push((item.clone(), session));
            }
            if !tabs.is_empty() {
                job.terminals.push_back(TerminalLaunch {
                    owner: owner.clone(),
                    tabs,
                });
            }
        }
        self.job = Some(job);
        self.advance(ctx);
    }

    fn advance(&mut self, ctx: &mut Ctx) {
        let Some(job) = self.job.as_mut() else {
            return;
        };
        let windows = window_restore::list_windows(true);
        let bound = job.step(&windows);
        let done = job.done();
        if !bound.is_empty() {
            for (id, hwnd) in bound {
                self.state.items.entry(id).or_default().window = Some(hwnd);
            }
            self.persist_state();
        }
        if done && let Some(job) = self.job.take() {
            job.report(ctx);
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
    }

    fn on_event(&mut self, event: &ModuleEvent, ctx: &mut Ctx) {
        match event {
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

    fn menu(&self, _now: chrono::NaiveDateTime, _config: &petkit::config::Config) -> Vec<MenuRow> {
        let mut children: Vec<Option<(u32, String, Icon)>> = self
            .list
            .list
            .iter()
            .take(workspace::MAX_WORKSPACES)
            .enumerate()
            .map(|(i, w)| Some((i as u32 + 1, w.name.clone(), Icon::LayoutGrid)))
            .collect();
        if !children.is_empty() {
            children.push(None);
        }
        children.push(Some((MENU_MANAGE, "管理工作區…".into(), Icon::Settings)));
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

fn item_at(id: String, title: String, kind: ItemKind, e: &Entry, maximized: bool) -> Item {
    Item {
        id,
        title,
        kind,
        left: e.left,
        top: e.top,
        width: e.width,
        height: e.height,
        maximized,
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
struct Job {
    name: String,
    apps: Vec<Waiting>,
    terminals: VecDeque<TerminalLaunch>,
    terminal: Option<Waiting>,
    /// 已經給了某一項的視窗（同一支程式開好幾個時不會搶到同一個）。
    claimed: HashSet<i64>,
    opened: usize,
    moved: usize,
    failed: Vec<String>,
    missing: Vec<String>,
}

struct TerminalLaunch {
    owner: Item,
    tabs: Vec<(Item, Option<String>)>,
}

/// 開了、在等視窗出現的一個程式（或一個終端機視窗）。
struct Waiting {
    item: Item,
    /// 開之前那支程式已經有的視窗：新出現的才是它。
    before: HashSet<i64>,
    exe: String,
    /// 網頁應用程式（Keep 這類）要等它自己的視窗，不是隨便一個新的 Chrome 視窗。
    web_app: Option<String>,
    since: Instant,
    placed: Option<(i64, Instant)>,
    /// 這個視窗是哪幾項的（終端機的分頁），出現時記進綁定。
    bind: Vec<String>,
    count: usize,
}

impl Job {
    fn new(name: String) -> Self {
        Self {
            name,
            apps: Vec::new(),
            terminals: VecDeque::new(),
            terminal: None,
            claimed: HashSet::new(),
            opened: 0,
            moved: 0,
            failed: Vec::new(),
            missing: Vec::new(),
        }
    }

    fn put(&mut self, hwnd: i64, item: &Item) {
        if let Placed::Denied = put_window(hwnd, item) {
            self.failed.push(item.title.clone());
        }
    }

    fn launch_app(&mut self, item: &Item) {
        let ItemKind::App { exe, args, cwd } = &item.kind else {
            return;
        };
        let web_app = workspace::web_app_from_args(args);
        let name = workspace::file_name(workspace::launch_exe(exe));
        let watch = workspace::file_name(exe);
        let before = windows_of(&watch);
        match shell_execute(workspace::launch_exe(exe), args, cwd) {
            Ok(()) => {
                log!("workspace: launched {name}");
                self.apps.push(Waiting {
                    item: item.clone(),
                    before,
                    exe: watch,
                    web_app,
                    since: Instant::now(),
                    placed: None,
                    bind: Vec::new(),
                    count: 1,
                });
            }
            Err(e) => {
                log!("workspace: launch {exe} failed: {e}");
                self.failed.push(item.title.clone());
            }
        }
    }

    fn launch_terminal(&mut self, t: TerminalLaunch) {
        let tabs: Vec<Tab> = t
            .tabs
            .iter()
            .filter_map(|(item, session)| match &item.kind {
                ItemKind::Claude {
                    folder,
                    args,
                    shell,
                    ..
                } => Some(Tab {
                    folder,
                    shell,
                    args,
                    session: session.as_deref(),
                }),
                ItemKind::App { .. } => None,
            })
            .collect();
        let args = workspace::terminal_args(&tabs, (t.owner.left, t.owner.top));
        let before = windows_of(TERMINAL_EXE);
        match shell_execute(workspace::WT_EXE, &args, "") {
            Ok(()) => {
                log!("workspace: launched terminal with {} tab(s)", tabs.len());
                self.terminal = Some(Waiting {
                    item: t.owner,
                    before,
                    exe: TERMINAL_EXE.into(),
                    web_app: None,
                    since: Instant::now(),
                    placed: None,
                    bind: t.tabs.iter().map(|(i, _)| i.id.clone()).collect(),
                    count: t.tabs.len(),
                });
            }
            Err(e) => {
                log!("workspace: launch wt failed: {e}");
                self.failed.extend(t.tabs.into_iter().map(|(i, _)| i.title));
            }
        }
    }

    /// 往前推一步：找新出現的視窗搬過去、開下一個終端機。回傳這一步綁到視窗的項目。
    fn step(&mut self, windows: &[(i64, Entry)]) -> Vec<(String, i64)> {
        let mut bound = Vec::new();
        let mut apps = std::mem::take(&mut self.apps);
        apps.retain_mut(|w| self.watch(w, windows, &mut bound));
        self.apps = apps;
        if let Some(mut t) = self.terminal.take()
            && self.watch(&mut t, windows, &mut bound)
        {
            self.terminal = Some(t);
        }
        // 終端機的視窗搬好就能開下一個，不用等它的第二次搬動。
        let free = self.terminal.as_ref().is_none_or(|t| t.placed.is_some());
        if free && let Some(next) = self.terminals.pop_front() {
            if let Some(t) = self.terminal.take() {
                self.apps.push(t);
            }
            self.launch_terminal(next);
        }
        bound
    }

    /// 看一個在等的程式；回傳 `false` = 它結束了（搬好兩次，或等太久）。
    fn watch(
        &mut self,
        w: &mut Waiting,
        windows: &[(i64, Entry)],
        bound: &mut Vec<(String, i64)>,
    ) -> bool {
        match w.placed {
            None => {
                let found = windows.iter().find(|(h, e)| {
                    workspace::file_name(&e.exe) == w.exe
                        && !w.before.contains(h)
                        && !self.claimed.contains(h)
                        && window_web_app(*h) == w.web_app
                });
                match found {
                    Some((h, _)) => {
                        self.claimed.insert(*h);
                        self.put(*h, &w.item);
                        self.opened += w.count;
                        bound.extend(w.bind.iter().map(|id| (id.clone(), *h)));
                        w.placed = Some((*h, Instant::now()));
                        true
                    }
                    None if w.since.elapsed() >= self.wait_for(w) => {
                        self.missing.push(w.item.title.clone());
                        false
                    }
                    None => true,
                }
            }
            Some((h, at)) if at.elapsed() >= REPLACE_AFTER => {
                put_window(h, &w.item);
                false
            }
            Some(_) => true,
        }
    }

    fn wait_for(&self, w: &Waiting) -> Duration {
        if w.exe == TERMINAL_EXE && !w.bind.is_empty() {
            TERMINAL_WAIT
        } else {
            APP_WAIT
        }
    }

    fn done(&self) -> bool {
        self.apps.is_empty() && self.terminal.is_none() && self.terminals.is_empty()
    }

    fn report(self, ctx: &mut Ctx) {
        let names = |list: &[String]| {
            let shown: Vec<&str> = list
                .iter()
                .take(NAMES_IN_REPORT)
                .map(String::as_str)
                .collect();
            let more = list.len().saturating_sub(NAMES_IN_REPORT);
            if more > 0 {
                format!("{} 等 {} 個", shown.join("、"), list.len())
            } else {
                shown.join("、")
            }
        };
        let mut problems = Vec::new();
        if !self.failed.is_empty() {
            problems.push(format!(
                "「{}」打不開，去設定看一下路徑對不對",
                names(&self.failed)
            ));
        }
        if !self.missing.is_empty() {
            problems.push(format!(
                "「{}」一直沒出現，可能還在開",
                names(&self.missing)
            ));
        }
        let title = match (self.opened, self.moved) {
            (0, 0) if problems.is_empty() => format!("「{}」裡面沒有東西可以開耶", self.name),
            (0, 0) => format!("「{}」沒開成功…", self.name),
            (0, _) => format!("「{}」本來就開著，幫你排好位置囉～", self.name),
            _ => format!("「{}」開好囉～", self.name),
        };
        let detail = (!problems.is_empty()).then(|| problems.join("；"));
        let card = if problems.is_empty() {
            Card::success(title, None)
        } else {
            Card::warning(title, detail)
        };
        ctx.card("info", card);
    }
}

/// 搬到這一項記下的位置，要最大化的再放大。
fn put_window(hwnd: i64, item: &Item) -> Placed {
    let entry = Entry {
        title: item.title.clone(),
        exe: String::new(),
        left: item.left,
        top: item.top,
        width: item.width,
        height: item.height,
    };
    let placed = window_restore::place(HWND(hwnd as _), &entry);
    if item.maximized && !matches!(placed, Placed::Denied) {
        unsafe {
            let _ = ShowWindow(HWND(hwnd as _), SW_MAXIMIZE);
        }
    }
    placed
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
            folder: folders
                .get(&hwnd)
                .and_then(|f| workspace::active_tab_folder(f, &e.title)),
            web_app: window_web_app(hwnd),
            rect: (e.left, e.top, e.width, e.height),
            exe: e.exe,
        })
        .collect()
}

fn shell_execute(file: &str, args: &str, dir: &str) -> windows::core::Result<()> {
    let file = HSTRING::from(file);
    let args = HSTRING::from(args);
    let dir = HSTRING::from(dir.trim());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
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
    unsafe { ShellExecuteExW(&mut info) }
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

/// 網頁應用程式的完整啟動參數：Chrome 裝網頁應用程式時會在「開始」選單（或桌面）放一個捷徑，參數裡有完整的 app id 與設定檔。
fn web_app_shortcut_args(key: &str) -> Option<String> {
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
                if depth < SHORTCUT_SEARCH_DEPTH {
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
                return Some(args.trim().to_owned());
            }
        }
    }
    None
}

fn shortcut_args(path: &std::path::Path) -> Option<String> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>()
            .ok()?
            .Load(&HSTRING::from(path), STGM_READ)
            .ok()?;
        let mut buf = [0u16; SHORTCUT_ARGS_MAX];
        link.GetArguments(&mut buf).ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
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

/// 正在跑的 Claude，連同它的 shell（存工作區時記下，開回來用同一種）。
fn running_claudes() -> Vec<(RunningClaude, String)> {
    let processes = process_table();
    let consoles = console_windows();
    workspace::session_files()
        .into_iter()
        .filter(|s| {
            process_started_ms(s.pid)
                .is_some_and(|t| (t - s.started_at).abs() <= PID_REUSE_SLACK_MS)
        })
        .map(|s| {
            let mut pid = s.pid;
            let mut window = None;
            for _ in 0..PARENT_DEPTH {
                if let Some(&w) = consoles.get(&pid) {
                    window = Some(w);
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
                .filter(|n| CLAUDE_SHELLS.contains(&n.as_str()))
                .unwrap_or_else(|| workspace::DEFAULT_SHELL.into());
            (
                RunningClaude {
                    pid: s.pid,
                    session: s.session_id,
                    folder: s.cwd,
                    started: s.started_at,
                    window,
                },
                shell,
            )
        })
        .collect()
}

fn running_claudes_only() -> Vec<RunningClaude> {
    running_claudes().into_iter().map(|(r, _)| r).collect()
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
        Some((ticks / FILETIME_TICKS_PER_MS) as i64 - FILETIME_EPOCH_OFFSET_MS)
    }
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
        let mut class = [0u16; 64];
        let n = unsafe { GetClassNameW(hwnd, &mut class) };
        let class = String::from_utf16_lossy(&class[..n.max(0) as usize]);
        if !CONSOLE_CLASSES.contains(&class.as_str()) {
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
