//! 工作區：好幾套「要一起開的視窗」，從右鍵選單一鍵開回來；Claude 視窗會接回它的對話。
//!
//! 這裡只放資料格式與純邏輯（組 Windows Terminal 的指令、該接哪一場、已經開著的視窗對給哪一項、
//! 追蹤每一項最後在用的那場對話）；掃視窗、開程式在核心的 `workspace_module`。
//! 設計與取捨見 `docs/PLAN.md` 的「工作區」。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Datelike, Local, NaiveDateTime};
use serde::{Deserialize, Serialize};

/// 右鍵選單每個功能最多 99 個編號（`modules::MENU_STRIDE`），留幾個給「新增工作區…」「管理工作區…」。
pub const MAX_WORKSPACES: usize = 90;
/// 滿幾天就從「N 天前」改寫日期（Atlassian Design System 的 Date and time：滿 7 天換成日期，
/// 位子小的地方用短日期）。
const DATE_AFTER_DAYS: i64 = 7;
/// 設定程式挑「固定接這場」時，一個資料夾最多列幾場（新的在前）。
pub const MAX_LISTED_SESSIONS: usize = 30;
/// 找對話標題時只讀檔尾這麼多：Claude 每一輪都會再寫一次標題，檔尾一定有最新的；整份可能好幾十 MB。
const TITLE_TAIL_BYTES: u64 = 512 * 1024;
/// 沒有改過名字的 Claude 預設在 PowerShell 裡跑（跟從檔案總管「在終端機中開啟」一樣）。
pub const DEFAULT_SHELL: &str = "powershell.exe";
const CMD_SHELL: &str = "cmd.exe";
pub const CLAUDE_CMD: &str = "claude";
const CLAUDE_EXE: &str = "claude.exe";
/// 用 npm 裝的 Claude 是 `node …\@anthropic-ai\claude-code\cli.js`。
const CLAUDE_NPM_SCOPE: &str = "@anthropic-ai";
const RESUME_OPTION: &str = "--resume";
/// 後面接著對話編號的選項。
const SESSION_OPTIONS: &[&str] = &["-r", RESUME_OPTION, "--session-id"];
const FORK_OPTION: &str = "--fork-session";
/// 命令列的啟動參數裡，後面整串是「一開起來就要跑的指令」的選項（小寫）。
const RUN_OPTIONS: &[&str] = &["/k", "/c", "-command", "-c"];
/// 開回來時拿掉的 Claude 選項：跟「接哪一場」打架的（`--resume`、`--continue`…），
/// 和不是在這個視窗裡對話的（`--print`、`--worktree` 另開一個資料夾、`--cloud`…）。
const DROPPED_OPTIONS: &[&str] = &[
    "-r",
    "--resume",
    "-c",
    "--continue",
    "--session-id",
    "--fork-session",
    "--from-pr",
    "--teleport",
    "-p",
    "--print",
    "-w",
    "--worktree",
    "--tmux",
    "--cloud",
    "--desktop",
    "--bg",
    "--background",
    "-h",
    "--help",
    "-v",
    "--version",
];
/// 不帶值的 Claude 選項（照 `claude --help` 整理）：跟在它們後面、不是 `-` 開頭的字是要送給 Claude 的話，
/// 開回來會再送一次，要拿掉。不認得的選項當成帶一個值。
const FLAG_OPTIONS: &[&str] = &[
    "--allow-dangerously-skip-permissions",
    "--ax-screen-reader",
    "--bare",
    "--brief",
    "--chrome",
    "--no-chrome",
    "-c",
    "--continue",
    "--dangerously-skip-permissions",
    "--desktop",
    "--bg",
    "--background",
    "--disable-slash-commands",
    "--exclude-dynamic-system-prompt-sections",
    "--fork-session",
    "--forward-subagent-text",
    "-h",
    "--help",
    "--ide",
    "--include-hook-events",
    "--include-partial-messages",
    "--no-session-persistence",
    "-p",
    "--print",
    "--replay-user-messages",
    "--restricted",
    "--safe-mode",
    "--strict-mcp-config",
    "--verbose",
    "-v",
    "--version",
];
/// 後面可以接好幾個值的 Claude 選項。
const LIST_OPTIONS: &[&str] = &[
    "--add-dir",
    "--allowedTools",
    "--allowed-tools",
    "--disallowedTools",
    "--disallowed-tools",
    "--betas",
    "--file",
    "--mcp-config",
    "--tools",
];
/// 這些字元出現在參數裡就要加引號，不然 shell 會拆開或解讀它。
const NEEDS_QUOTES: &[char] = &[
    ' ', '\t', '"', '\'', '$', '`', ';', '(', ')', '{', '}', '@', ',', '&', '|', '<', '>', '#', '^',
];
const EXPLORER_EXE: &str = "explorer.exe";
const NODE_EXE: &str = "node.exe";
/// Windows Terminal 的執行檔在 WindowsApps 裡，直接開會被擋；要從 `wt.exe` 這個別名開。
const TERMINAL_EXES: [&str; 2] = ["windowsterminal.exe", "wt.exe"];
pub const WT_EXE: &str = "wt.exe";
/// 網頁應用程式（Chrome 的 Google Keep 這類）視窗的 AppUserModelID 裡，app id 前面的那段。
const WEB_APP_AUMID_MARK: &str = "_crx_";
const WEB_APP_ARG: &str = "--app-id=";
/// AppUserModelID 裡的 app id 是縮短過的：前 5 碼加後 10 碼（32 碼的 id 放不下）。
const WEB_APP_ID_HEAD: usize = 5;
const WEB_APP_ID_TAIL: usize = 10;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Workspaces {
    pub list: Vec<Workspace>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Workspace {
    pub id: String,
    pub name: String,
    /// 哪時候存下的（本地時間）；舊版存的沒有記，畫面上就不寫。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_at: Option<NaiveDateTime>,
    pub items: Vec<Item>,
}

impl Workspace {
    /// 寫在名稱後面的「哪時候存的」（右鍵選單、設定頁都用這個）。
    pub fn saved_label(&self, now: NaiveDateTime) -> Option<String> {
        self.saved_at.map(|at| ago_label(at, now))
    }
}

/// 過去的某個時間，寫成離現在多久：「剛剛」「5 分鐘前」「3 小時前」「昨天」「3 天前」，
/// 滿 `DATE_AFTER_DAYS` 天寫「12/20」，不是今年的加上年份。
/// 一天以內看過了多久，再久看差幾個日期：昨晚的，過了半夜還是「2 小時前」。
fn ago_label(at: NaiveDateTime, now: NaiveDateTime) -> String {
    let elapsed = now - at;
    let days = (now.date() - at.date()).num_days();
    match (elapsed.num_minutes(), elapsed.num_hours()) {
        (0, _) => "剛剛".to_owned(),
        (minutes @ 1.., 0) => format!("{minutes} 分鐘前"),
        (_, hours @ 1..=23) => format!("{hours} 小時前"),
        _ if days == 1 => "昨天".to_owned(),
        _ if (2..DATE_AFTER_DAYS).contains(&days) => format!("{days} 天前"),
        _ if at.year() == now.year() => format!("{}/{}", at.month(), at.day()),
        _ => format!("{}/{}/{}", at.year(), at.month(), at.day()),
    }
}

/// 工作區裡的一項：一個視窗（Claude 的分頁也算一項）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", from = "ItemFile")]
pub struct Item {
    pub id: String,
    /// 設定程式清單上顯示的名字。
    pub title: String,
    #[serde(flatten)]
    pub kind: ItemKind,
    /// 一般大小時的位置（縮小、最大化的也是記還原後的位置）。
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub state: WindowState,
}

/// 視窗開好之後的樣子。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowState {
    #[default]
    Normal,
    Maximized,
    /// 縮小到工作列：按下去出現在記下的位置。
    Minimized,
}

/// 讀檔用：舊版的工作區只記「最大化」一個勾，讀進來換成 `state`。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemFile {
    id: String,
    title: String,
    #[serde(flatten)]
    kind: ItemKind,
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    #[serde(default)]
    state: Option<WindowState>,
    #[serde(default)]
    maximized: bool,
}

impl From<ItemFile> for Item {
    fn from(f: ItemFile) -> Self {
        let state = f.state.unwrap_or(if f.maximized {
            WindowState::Maximized
        } else {
            WindowState::Normal
        });
        Self {
            id: f.id,
            title: f.title,
            kind: f.kind,
            left: f.left,
            top: f.top,
            width: f.width,
            height: f.height,
            state,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ItemKind {
    App {
        exe: String,
        #[serde(default)]
        args: String,
        #[serde(default)]
        cwd: String,
        /// 檔案總管：放在哪一項的視窗裡當分頁；`None` = 自己一個視窗。其他程式沒有分頁，一直是 `None`。
        #[serde(default)]
        tab_of: Option<String>,
    },
    Claude {
        folder: String,
        #[serde(default)]
        resume: Resume,
        /// 固定接的那場（`Resume::Pinned`）；其他模式是存下工作區時正在用的那場，
        /// 還沒追蹤到更新的之前拿它來接。最後那場由核心記在 `State`。
        #[serde(default)]
        session: Option<String>,
        /// 接在 `claude` 後面的參數（例如 `--model`）。
        #[serde(default)]
        args: String,
        #[serde(default = "default_shell")]
        shell: String,
        /// 放在哪一項的終端機視窗裡當分頁；`None` = 自己一個視窗。
        #[serde(default)]
        tab_of: Option<String>,
    },
    /// 終端機裡一個沒跑 Claude 的命令列：在某個資料夾裡等著打指令。
    Shell {
        folder: String,
        #[serde(default = "default_shell")]
        shell: String,
        #[serde(default)]
        tab_of: Option<String>,
    },
}

fn default_shell() -> String {
    DEFAULT_SHELL.to_owned()
}

/// Claude 視窗開回來時接哪一場。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Resume {
    /// 這個視窗最後在用的那場（核心一直在追）。
    #[default]
    Latest,
    /// 固定接 `session` 那場。
    Pinned,
    /// 每次開新的對話。
    New,
}

impl Item {
    pub fn rect(&self) -> (i32, i32, i32, i32) {
        (self.left, self.top, self.width, self.height)
    }

    /// Claude 或命令列：開在 Windows Terminal 裡、可以當別項的分頁。
    pub fn is_terminal(&self) -> bool {
        matches!(self.kind, ItemKind::Claude { .. } | ItemKind::Shell { .. })
    }

    pub fn tab_of(&self) -> Option<&str> {
        match &self.kind {
            ItemKind::Claude { tab_of, .. }
            | ItemKind::Shell { tab_of, .. }
            | ItemKind::App { tab_of, .. } => tab_of.as_deref(),
        }
    }

    /// 檔案總管那一項要開的資料夾（參數就是資料夾）；不是檔案總管、或沒給資料夾是 `None`。
    pub fn explorer_folder(&self) -> Option<&str> {
        match &self.kind {
            ItemKind::App { exe, args, .. }
                if file_name(exe) == EXPLORER_EXE && !args.trim().is_empty() =>
            {
                Some(args.trim().trim_matches('"'))
            }
            _ => None,
        }
    }

    /// 開了資料夾的檔案總管：可以當別的檔案總管的分頁。
    pub fn is_folder_window(&self) -> bool {
        self.explorer_folder().is_some()
    }
}

impl Workspaces {
    pub fn load(path: &Path) -> std::io::Result<Self> {
        crate::config::load_json(path)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        crate::config::write_atomic(path, &bytes)
    }

    pub fn item_ids(&self) -> HashSet<&str> {
        self.list
            .iter()
            .flat_map(|w| w.items.iter().map(|i| i.id.as_str()))
            .collect()
    }
}

/// 核心記的：每一項綁著哪個視窗、最後在用哪一場對話。核心寫、設定程式讀（顯示「上次：…」）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct State {
    pub items: BTreeMap<String, Binding>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Binding {
    /// 這一項的 Claude 或命令列所在的終端機視窗（視窗代碼，關掉前都不會變）。
    pub window: Option<i64>,
    pub session: Option<String>,
    /// 這一項的 Claude 在哪個分頁（`RunningClaude::tab`；沒在跑是 `None`）。
    /// 「加入目前的視窗」靠它認出已經在工作區裡的。
    pub claude: Option<Process>,
    /// 命令列綁著的那個行程。
    pub shell: Option<Process>,
    /// 命令列最後在哪個資料夾（cmd 用 `cd` 換過就跟著換）。
    pub folder: Option<String>,
    /// 記 `folder` 時這一項設定的資料夾：使用者在設定裡改了資料夾，追蹤到的就不算數。
    pub folder_from: Option<String>,
}

/// 一個行程。pid 會被重複使用：連建立時間一起比才確定是同一個。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Process {
    pub pid: u32,
    pub started: i64,
}

/// 「存下目前的視窗」掃到的結果：核心寫，設定程式讀出來給使用者勾。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Capture {
    pub items: Vec<Item>,
    /// 掃到的一項 → 工作區裡就是它的那幾項（同一場對話、同一個分頁或命令列行程，`Binding` 認領的）。
    /// 「加入目前的視窗」不讓重複加，新分頁也靠它找到要加進哪個視窗。
    pub same: HashMap<String, Vec<String>>,
}

impl Capture {
    /// 工作區裡綁著這幾個行程的項目。
    pub fn bound_to(state: &State, processes: &[Process]) -> Vec<String> {
        let bound = |p: Option<Process>| p.is_some_and(|p| processes.contains(&p));
        let mut ids: Vec<String> = state
            .items
            .iter()
            .filter(|(_, b)| bound(b.claude) || bound(b.shell))
            .map(|(id, _)| id.clone())
            .collect();
        ids.sort();
        ids
    }
}

/// 這一項開回來時要接哪一場（`None` = 開新的）。
///
/// 「最後那場」只接存過對話檔的（`saved`：資料夾、編號 → 有沒有對話檔，平常給 `session_saved`）：
/// 開著還沒打過字的 Claude 也會登記一個編號，拿它去接會出現「No conversation found」。
/// 追到的那場沒存過，就退回存工作區時的那場，兩個都沒有就開新的。
pub fn resume_target<'a>(
    item: &'a Item,
    state: &'a State,
    saved: impl Fn(&str, &str) -> bool,
) -> Option<&'a str> {
    let ItemKind::Claude {
        resume,
        session,
        folder,
        ..
    } = &item.kind
    else {
        return None;
    };
    match resume {
        Resume::Pinned => session.as_deref(),
        Resume::New => None,
        Resume::Latest => state
            .items
            .get(&item.id)
            .and_then(|b| b.session.as_deref())
            .into_iter()
            .chain(session.as_deref())
            .find(|id| saved(folder, id)),
    }
}

/// 命令列開回來在哪個資料夾：追蹤到的最後那個（設定裡沒改過資料夾的話），不然是設定的。
pub fn shell_folder<'a>(item: &'a Item, state: &'a State) -> Option<&'a str> {
    let ItemKind::Shell { folder, .. } = &item.kind else {
        return None;
    };
    let tracked = state.items.get(&item.id).and_then(|b| {
        let from = b.folder_from.as_deref()?;
        same_folder(from, folder).then_some(b.folder.as_deref()?)
    });
    Some(tracked.unwrap_or(folder))
}

/// 照視窗分組：`family` 是同一種、能互相當分頁的項目（終端機裡的 Claude 與命令列是 `Item::is_terminal`，
/// 檔案總管是 `Item::is_folder_window`）。每組第一項是視窗本身（位置看它），後面是它的分頁，照工作區裡的順序。
/// `tab_of` 指到不存在、不是同一種、或本身也是分頁的項目時，當成自己一個視窗。
pub fn tab_groups(items: &[&Item], family: impl Fn(&Item) -> bool) -> Vec<Vec<usize>> {
    let owner_of = |i: usize| -> usize {
        let Some(owner) = items[i].tab_of() else {
            return i;
        };
        match items.iter().position(|x| x.id == owner) {
            Some(o) if o != i && family(items[o]) && items[o].tab_of().is_none() => o,
            _ => i,
        }
    };
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for i in (0..items.len()).filter(|&i| family(items[i])) {
        let o = owner_of(i);
        match groups.iter_mut().find(|g| g[0] == o) {
            Some(g) => g.push(i),
            None if o == i => groups.push(vec![i]),
            // 分頁排在它的視窗前面：先把視窗那組開起來。
            None => groups.push(vec![o, i]),
        }
    }
    groups
}

/// 一個終端機分頁要跑什麼：在 `folder` 開 `shell`，有 `claude` 的話在裡面跑 Claude。
pub struct Tab<'a> {
    pub folder: &'a str,
    pub shell: &'a str,
    pub claude: Option<ClaudeRun<'a>>,
}

pub struct ClaudeRun<'a> {
    pub args: &'a str,
    pub session: Option<&'a str>,
}

/// 開一個新的 Windows Terminal 視窗、裡面依序是這幾個分頁的 `wt.exe` 參數。
/// 一定要 `-w new`：不然 Windows Terminal 可能照使用者的設定把它併進已經開著的視窗當分頁。
pub fn terminal_args(tabs: &[Tab], pos: (i32, i32)) -> String {
    let parts: Vec<String> = tabs
        .iter()
        .map(|t| {
            format!(
                "new-tab -d {} {}",
                quote(&wt_dir(t.folder)),
                shell_command(t)
            )
        })
        .collect();
    format!(
        "-w new --pos {},{} {} ; focus-tab -t 0",
        pos.0,
        pos.1,
        parts.join(" ; ")
    )
}

fn shell_command(t: &Tab) -> String {
    let (shell, args) = shell_launch(t);
    if args.is_empty() {
        return shell.to_owned();
    }
    // 分號在 wt 的參數裡是「下一個子命令」，要跳脫。
    format!("{shell} {}", args.replace(';', "\\;"))
}

/// 不經過 Windows Terminal、直接開這個分頁的命令列（執行檔, 參數）：沒有 Windows Terminal 的電腦上每個分頁各開一個視窗。
pub fn shell_launch<'a>(t: &Tab<'a>) -> (&'a str, String) {
    let shell = if t.shell.trim().is_empty() {
        DEFAULT_SHELL
    } else {
        t.shell.trim()
    };
    let Some(c) = &t.claude else {
        return (shell, String::new());
    };
    let cmd = file_name(shell) == CMD_SHELL;
    let mut words = vec![CLAUDE_CMD.to_owned()];
    if let Some(id) = c.session {
        words.push(RESUME_OPTION.into());
        words.push(id.into());
    }
    words.extend(
        claude_options(&split_args(c.args))
            .iter()
            .map(|w| shell_quote(w, cmd)),
    );
    let claude = words.join(" ");
    if cmd {
        (shell, format!("/k {claude}"))
    } else {
        (shell, format!("-NoExit -Command {}", quote(&claude)))
    }
}

/// 放進 shell 指令的一個參數。PowerShell 那邊整串已經包在雙引號裡（wt 不會跳脫裡面的雙引號），要用單引號。
fn shell_quote(word: &str, cmd: bool) -> String {
    if !word.is_empty() && !word.contains(NEEDS_QUOTES) {
        word.to_owned()
    } else if cmd {
        format!("\"{word}\"")
    } else {
        format!("'{}'", word.replace('\'', "''"))
    }
}

/// 參數字串拆成一個個參數：空白分開，雙引號、單引號包起來的算一個。
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    for ch in s.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => word.push(ch),
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
                started = true;
            }
            None if ch.is_whitespace() => {
                if started {
                    out.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            None => {
                word.push(ch);
                started = true;
            }
        }
    }
    if started {
        out.push(word);
    }
    out
}

/// `split_args` 的反方向：存進設定、顯示給人看用。
pub fn join_args(words: &[String]) -> String {
    words
        .iter()
        .map(|w| {
            if !w.is_empty() && !w.contains(NEEDS_QUOTES) {
                w.clone()
            } else if w.contains('"') {
                format!("'{w}'")
            } else {
                format!("\"{w}\"")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// 開回來要帶的 Claude 參數：拿掉 `DROPPED_OPTIONS`（連同它的值），和要送給 Claude 的話
/// （`claude "幫我…"`：開回來會再送一次）。
pub fn claude_options(words: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let word = &words[i];
        i += 1;
        if word == "--" {
            break;
        }
        if !word.starts_with('-') {
            continue;
        }
        let (name, inline) = match word.split_once('=') {
            Some((name, _)) => (name, true),
            None => (word.as_str(), false),
        };
        let mut values = Vec::new();
        if !inline && !FLAG_OPTIONS.contains(&name) {
            let many = LIST_OPTIONS.contains(&name);
            while i < words.len() && !words[i].starts_with('-') && (many || values.is_empty()) {
                values.push(words[i].clone());
                i += 1;
            }
        }
        if !DROPPED_OPTIONS.contains(&name) {
            out.push(word.clone());
            out.extend(values);
        }
    }
    out
}

/// 正在跑的 Claude 的命令列參數（第一個是執行檔；用 npm 裝的是 `node cli.js …`，前兩個都要跳過）
/// → 開回來要帶的參數字串。
pub fn claude_args_from_argv(argv: &[String]) -> String {
    join_args(&claude_options(claude_words(argv)))
}

/// 正在跑的 Claude 的命令列參數裡，`claude` 後面的那些。
pub fn claude_words(argv: &[String]) -> &[String] {
    let skip = match argv.first() {
        Some(exe) if file_name(exe) == NODE_EXE => 2,
        _ => 1,
    };
    argv.get(skip..).unwrap_or_default()
}

/// 這個行程是不是一場 Claude 對話。
pub fn is_claude(exe: &str, argv: &[String]) -> bool {
    let program = match file_name(exe).as_str() {
        CLAUDE_EXE => true,
        NODE_EXE => argv.get(1).is_some_and(|s| s.contains(CLAUDE_NPM_SCOPE)),
        _ => false,
    };
    program && !is_subcommand(claude_words(argv))
}

/// `claude mcp serve`、`claude update` 這種，不是對話。不列子指令的名單（會一直增加）：開頭是一個小寫英文單字就算。
/// 只有一個單字的開場白也會中，等它登記了就認得。
fn is_subcommand(words: &[String]) -> bool {
    words.first().is_some_and(|w| {
        w.starts_with(|c: char| c.is_ascii_lowercase())
            && w.chars().all(|c| c.is_ascii_lowercase() || c == '-')
    })
}

/// 這個命令列一開起來就要跑 Claude（`shell_launch` 開的就是）→ `claude` 後面的參數；不是的話 `None`。
pub fn claude_launched_by(argv: &[String]) -> Option<Vec<String>> {
    let at = argv
        .iter()
        .position(|w| RUN_OPTIONS.contains(&w.to_lowercase().as_str()))?;
    // PowerShell 的整串包在一組引號裡，要再拆一次。
    let words = match &argv[at + 1..] {
        [line] => split_args(line),
        words => words.to_vec(),
    };
    let (program, words) = words.split_first()?;
    (file_name(program).split('.').next() == Some(CLAUDE_CMD) && !is_subcommand(words))
        .then(|| words.to_vec())
}

/// Claude 的參數指定接哪一場；沒指定、或接了會另開一場的是 `None`。
pub fn session_in(words: &[String]) -> Option<String> {
    if words.iter().any(|w| w == FORK_OPTION) {
        return None;
    }
    words.iter().enumerate().find_map(|(i, word)| {
        let (name, inline) = match word.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (word.as_str(), None),
        };
        if !SESSION_OPTIONS.contains(&name) {
            return None;
        }
        inline
            .or(words
                .get(i + 1)
                .map(String::as_str)
                .filter(|v| !v.starts_with('-')))
            .map(Into::into)
    })
}

/// `"D:\"` 的反斜線會把結尾的引號跳脫掉：資料夾一律去掉結尾的反斜線，磁碟根目錄改寫成 `D:\.`。
fn wt_dir(folder: &str) -> String {
    let trimmed = folder.trim().trim_end_matches(['\\', '/']);
    if trimmed.ends_with(':') {
        format!("{trimmed}\\.")
    } else {
        trimmed.to_owned()
    }
}

fn quote(s: &str) -> String {
    format!("\"{s}\"")
}

/// 一般程式要怎麼開：Windows Terminal 改從 `wt.exe` 開，其餘照記下的執行檔。
pub fn launch_exe(exe: &str) -> &str {
    if TERMINAL_EXES.contains(&file_name(exe).as_str()) {
        WT_EXE
    } else {
        exe
    }
}

/// 小寫的檔名（比對執行檔只看檔名：程式更新後常換到有版號的資料夾）。
pub fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .to_lowercase()
}

/// 資料夾比對：不分大小寫、斜線方向、結尾的斜線。
pub fn same_folder(a: &str, b: &str) -> bool {
    norm_folder(a) == norm_folder(b)
}

fn norm_folder(s: &str) -> String {
    s.trim()
        .trim_matches('"')
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// 網頁應用程式視窗的代號（從視窗的 AppUserModelID 讀）：同一支 chrome.exe，Keep 跟一般瀏覽器視窗要分開對。
pub fn web_app_from_aumid(aumid: &str) -> Option<String> {
    let rest = &aumid[aumid.find(WEB_APP_AUMID_MARK)? + WEB_APP_AUMID_MARK.len()..];
    let id: String = rest
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    (!id.is_empty()).then(|| id.to_lowercase())
}

/// 啟動參數裡的 `--app-id=`，縮成跟 AppUserModelID 一樣的代號。
pub fn web_app_from_args(args: &str) -> Option<String> {
    let rest = &args[args.find(WEB_APP_ARG)? + WEB_APP_ARG.len()..];
    let id: Vec<char> = rest
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if id.is_empty() {
        return None;
    }
    if id.len() <= WEB_APP_ID_HEAD + WEB_APP_ID_TAIL {
        return Some(id.into_iter().collect());
    }
    Some(
        id[..WEB_APP_ID_HEAD]
            .iter()
            .chain(&id[id.len() - WEB_APP_ID_TAIL..])
            .collect(),
    )
}

/// 一個已經開著的視窗。
#[derive(Debug, Clone, PartialEq)]
pub struct OpenWindow {
    pub hwnd: i64,
    /// 執行檔的完整路徑。
    pub exe: String,
    /// 檔案總管視窗每個分頁的資料夾（不只正在看的那個）。
    pub folders: Vec<String>,
    /// 網頁應用程式的代號（`web_app_from_aumid`）。
    pub web_app: Option<String>,
    pub rect: (i32, i32, i32, i32),
}

/// 一般程式的幾項各對到哪個已經開著的視窗（沒有的就要開）：同一支執行檔才算，
/// 檔案總管要有一個分頁開著那個資料夾、網頁應用程式要是同一個；同一支程式開了好幾個時給位置最近的，一個視窗只給一項
/// （檔案總管的分頁不在這裡對：同一個視窗會有好幾項）。
pub fn assign_open(items: &[&Item], open: &[OpenWindow]) -> Vec<Option<i64>> {
    let mut taken: HashSet<i64> = HashSet::new();
    items
        .iter()
        .map(|item| {
            let ItemKind::App { exe, args, .. } = &item.kind else {
                return None;
            };
            let name = file_name(exe);
            let folder = item.explorer_folder();
            let web_app = web_app_from_args(args);
            let best = open
                .iter()
                .filter(|w| {
                    !taken.contains(&w.hwnd) && file_name(&w.exe) == name && w.web_app == web_app
                })
                .filter(|w| match folder {
                    Some(f) => w.has_folder(f),
                    None => true,
                })
                .min_by_key(|w| distance(w.rect, item.rect()))?;
            taken.insert(best.hwnd);
            Some(best.hwnd)
        })
        .collect()
}

impl OpenWindow {
    /// 有一個分頁開著這個資料夾。
    pub fn has_folder(&self, folder: &str) -> bool {
        self.folders.iter().any(|g| same_folder(folder, g))
    }
}

fn distance(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> i64 {
    let center = |r: (i32, i32, i32, i32)| {
        (
            i64::from(r.0) * 2 + i64::from(r.2),
            i64::from(r.1) * 2 + i64::from(r.3),
        )
    };
    let (ca, cb) = (center(a), center(b));
    (ca.0 - cb.0).pow(2) + (ca.1 - cb.1).pow(2)
}

/// 一個正在跑的 Claude（`~/.claude/sessions/<pid>.json` 加上核心找到的視窗），
/// 或還在啟動、還沒登記的（核心從分頁的啟動指令認出來）。
#[derive(Debug, Clone, PartialEq)]
pub struct RunningClaude {
    pub pid: u32,
    /// 它的分頁：分頁裡的第一支程式（通常是命令列）。從啟動到換對話、拖到別的視窗都不會變；
    /// 不在終端機裡的是它自己。
    pub tab: Process,
    /// 還在啟動、指令裡又沒指定接哪一場的是 `None`。
    pub session: Option<String>,
    /// 這場有對話檔了（`session_saved`）。剛開還沒打字、或沒在存對話的 Claude 沒有，不記成「最後那場」；
    /// 還在啟動的一律當成沒有。
    pub saved: bool,
    pub folder: String,
    /// 啟動時間（毫秒），挑最新的那個用。
    pub started: i64,
    /// 它所在的終端機視窗；VS Code 裡的、背景跑的沒有。
    pub window: Option<i64>,
}

/// 同一場對話開了兩份時，存工作區只列一份（兩份都存，下次就真的開兩份）：這裡是不列的那幾個的 pid。
/// 留已經在工作區裡的那份，都不在就留先開的。
pub fn extra_copies(running: &[RunningClaude], state: &State) -> HashSet<u32> {
    let mut kept: HashSet<&str> = HashSet::new();
    let mut order: Vec<&RunningClaude> = running.iter().filter(|r| r.window.is_some()).collect();
    order.sort_by_key(|r| (Capture::bound_to(state, &[r.tab]).is_empty(), r.started));
    order
        .into_iter()
        .filter(|r| r.session.as_deref().is_some_and(|s| !kept.insert(s)))
        .map(|r| r.pid)
        .collect()
}

/// 一個沒在跑 Claude 的命令列：終端機分頁（或舊式主控台視窗）裡的第一支程式。
#[derive(Debug, Clone, PartialEq)]
pub struct RunningShell {
    pub pid: u32,
    pub started: i64,
    /// 小寫的執行檔名（`cmd.exe`、`powershell.exe`）。
    pub name: String,
    /// 它現在的資料夾。PowerShell 的 `cd` 不會改到這裡，所以 PowerShell 一直是它開起來的那個資料夾。
    pub folder: String,
    pub window: Option<i64>,
}

/// 依正在跑的 Claude 與命令列更新每一項綁的視窗、最後那場、最後的資料夾；有改到才回傳 `true`（要存檔）。
///
/// 同一套工作區裡，一個 Claude 只給一項。順序：
/// 1. 綁著的那場還在跑 → 跟著它（它可能被拖到別的視窗、或變成分頁）。
/// 2. 綁著的分頁裡還在跑 Claude（`/clear` 換了對話，之後又被拖到別的視窗也認得）→ 換成那場。
/// 3. 綁的視窗裡有同資料夾的 Claude（關掉重開）→ 換成那場，有好幾個挑最新的。
/// 4. 都沒有 → 認領同資料夾、還沒被認領的 Claude 裡最新的（例如重開機後自己手動開的）。
///
/// 3、4 是別的分頁，認領了這一項就換成它、原本那場不會再開回來，所以有條件（`LostClaude::may_take`）。
/// 固定接某場的項目只做第 1 步，而且比的是它固定的那場。命令列見 `track_shells`。
/// 不在任何工作區的綁定一併清掉。`saved`：資料夾、編號 → 有沒有對話檔，平常給 `session_saved`。
pub fn track(
    list: &Workspaces,
    state: &mut State,
    running: &[RunningClaude],
    shells: &[RunningShell],
    saved: impl Fn(&str, &str) -> bool,
) -> bool {
    let before = state.clone();
    let ids = list.item_ids();
    state.items.retain(|id, _| ids.contains(id.as_str()));
    let owners: Vec<Owner> = list
        .list
        .iter()
        .flat_map(|ws| &ws.items)
        .map(|item| Owner {
            id: item.id.clone(),
            session: own_session(item, state),
            tab: state.items.get(&item.id).and_then(|b| b.claude),
        })
        .collect();
    for ws in &list.list {
        track_shells(ws, state, shells);
        let mut claimed: HashSet<u32> = HashSet::new();
        let claudes: Vec<(&Item, &str, Resume)> = ws
            .items
            .iter()
            .filter_map(|i| match &i.kind {
                ItemKind::Claude { folder, resume, .. } => Some((i, folder.as_str(), *resume)),
                _ => None,
            })
            .collect();
        let mut lost: Vec<LostClaude> = Vec::new();
        for (item, folder, resume) in claudes {
            let sticky = own_session(item, state);
            let binding = state.items.entry(item.id.clone()).or_default();
            let tab = binding.claude.take();
            let hit = sticky.as_deref().and_then(|s| {
                running
                    .iter()
                    .filter(|r| {
                        r.session.as_deref() == Some(s)
                            && same_folder(&r.folder, folder)
                            && !claimed.contains(&r.pid)
                    })
                    // 同一場開了兩份：各跟各的分頁，還沒有分頁的先挑搬得動的（終端機視窗裡的）。
                    .max_by_key(|r| (tab == Some(r.tab), r.window.is_some()))
            });
            match hit {
                Some(r) => {
                    claimed.insert(r.pid);
                    binding.window = r.window;
                    binding.claude = Some(r.tab);
                    if resume != Resume::Pinned && r.saved {
                        binding.session = r.session.clone();
                    }
                }
                None if resume != Resume::Pinned => lost.push(LostClaude {
                    id: &item.id,
                    folder,
                    tab,
                    window: binding.window,
                    open_elsewhere: sticky.is_some() && running.iter().any(|r| r.session == sticky),
                    has_conversation: resume_target(item, state, &saved).is_some(),
                }),
                None => {}
            }
        }
        // 一種找法全部的項目都找過才換下一種：不然前面的項目會先拿走後面那項的分頁。
        // 只認開在終端機視窗裡的：VS Code 裡的、背景跑的 Claude 不是這一項的視窗，
        // 認領了這一項就被當成已經開著、不會再開。
        let ways: [fn(&LostClaude, &RunningClaude, &[Owner]) -> bool; 3] = [
            |l, r, _| r.window.is_some() && l.tab == Some(r.tab),
            |l, r, owners| r.window.is_some() && l.window == r.window && l.may_take(r, owners),
            |l, r, owners| r.window.is_some() && l.may_take(r, owners),
        ];
        for fits in ways {
            lost.retain(|l| {
                let found = running
                    .iter()
                    .filter(|r| {
                        !claimed.contains(&r.pid)
                            && same_folder(&r.folder, l.folder)
                            && fits(l, r, &owners)
                    })
                    .max_by_key(|r| r.started);
                let Some(r) = found else {
                    return true;
                };
                claimed.insert(r.pid);
                let binding = state.items.entry(l.id.to_owned()).or_default();
                binding.window = r.window;
                binding.claude = Some(r.tab);
                if r.saved {
                    binding.session = r.session.clone();
                }
                false
            });
        }
    }
    state
        .items
        .retain(|_, b| b.window.is_some() || b.session.is_some() || b.folder.is_some());
    *state != before
}

/// 這一項自己的那場。還沒追蹤到的「最後那場」先用存工作區時的那場：同資料夾兩個 Claude 才不會一開始就對調。
fn own_session(item: &Item, state: &State) -> Option<String> {
    let ItemKind::Claude {
        resume, session, ..
    } = &item.kind
    else {
        return None;
    };
    let tracked = state.items.get(&item.id).and_then(|b| b.session.clone());
    match resume {
        Resume::Pinned => session.clone(),
        Resume::Latest => tracked.or_else(|| session.clone()),
        Resume::New => tracked,
    }
}

/// 每一項（全部工作區的）自己的那場與分頁。
struct Owner {
    id: String,
    session: Option<String>,
    tab: Option<Process>,
}

impl Owner {
    fn owns(&self, r: &RunningClaude) -> bool {
        self.tab == Some(r.tab) || (self.session.is_some() && self.session == r.session)
    }
}

/// 綁著的那場沒在跑的一項，和它之前的分頁、視窗。
struct LostClaude<'a> {
    id: &'a str,
    folder: &'a str,
    tab: Option<Process>,
    window: Option<i64>,
    /// 它那場正開在別的地方（同一套裡重複的項目，或 VS Code 裡）。
    open_elsewhere: bool,
    /// 有一場接得回去的對話。
    has_conversation: bool,
}

impl LostClaude<'_> {
    /// 別的分頁裡的 `r` 能不能換成這一項的：它那場還開著就不換；有對話可以接的，不換成還沒打過字的
    /// 或還在啟動的（那是另外開的，不是這一項換了對話）；別的項目的（別套工作區的也算）不拿。
    fn may_take(&self, r: &RunningClaude, owners: &[Owner]) -> bool {
        !self.open_elsewhere
            && (r.saved || !self.has_conversation)
            && !owners.iter().any(|o| o.id != self.id && o.owns(r))
    }
}

/// 命令列的幾項：綁著的那個還在 → 跟著它（記下它現在的資料夾）；不在了 → 認領同一種、在同一個資料夾、
/// 還沒被認領的命令列，綁著的視窗裡的優先，再來挑最新的。最後的資料夾在命令列關掉後還留著，下次從那裡開。
fn track_shells(ws: &Workspace, state: &mut State, shells: &[RunningShell]) {
    let mut claimed: HashSet<u32> = HashSet::new();
    let items: Vec<&Item> = ws
        .items
        .iter()
        .filter(|i| matches!(i.kind, ItemKind::Shell { .. }))
        .collect();
    let mut rest = Vec::new();
    for item in items {
        let bound = state.items.get(&item.id).and_then(|b| b.shell);
        let hit = bound.and_then(|b| {
            shells
                .iter()
                .find(|r| r.pid == b.pid && r.started == b.started && !claimed.contains(&r.pid))
        });
        match hit {
            Some(r) => {
                claimed.insert(r.pid);
                bind_shell(state, item, r);
            }
            None => rest.push(item),
        }
    }
    for item in rest {
        let ItemKind::Shell { shell, .. } = &item.kind else {
            continue;
        };
        let want = shell_folder(item, state).unwrap_or_default().to_owned();
        let window = state.items.get(&item.id).and_then(|b| b.window);
        let name = file_name(shell);
        let pick = shells
            .iter()
            .filter(|r| {
                !claimed.contains(&r.pid) && r.name == name && same_folder(&r.folder, &want)
            })
            .max_by_key(|r| (window.is_some() && r.window == window, r.started));
        match pick {
            Some(r) => {
                claimed.insert(r.pid);
                bind_shell(state, item, r);
            }
            None => {
                if let Some(b) = state.items.get_mut(&item.id) {
                    b.shell = None;
                }
            }
        }
    }
}

fn bind_shell(state: &mut State, item: &Item, r: &RunningShell) {
    let ItemKind::Shell { folder, .. } = &item.kind else {
        return;
    };
    let b = state.items.entry(item.id.clone()).or_default();
    b.shell = Some(Process {
        pid: r.pid,
        started: r.started,
    });
    b.window = r.window;
    b.folder = Some(r.folder.clone());
    b.folder_from = Some(folder.clone());
}

/// 這一項現在是不是已經開著（不用再開，只要搬回原位）。`target` 是開回來會接的那場（`resume_target`）。
///
/// Claude 先看它的分頁還在不在（還沒打過字的空白對話、還在啟動的都算），
/// 再看要接的那場有沒有在別的地方開著：同一場開兩份，兩邊會寫進同一個對話檔。
pub fn is_running(
    item: &Item,
    state: &State,
    running: &[RunningClaude],
    shells: &[RunningShell],
    target: Option<&str>,
) -> bool {
    let binding = state.items.get(&item.id);
    match &item.kind {
        ItemKind::Claude { .. } => {
            let tab = binding.and_then(|b| b.claude);
            running
                .iter()
                .any(|r| tab == Some(r.tab) || (target.is_some() && r.session.as_deref() == target))
        }
        ItemKind::Shell { .. } => binding.and_then(|b| b.shell).is_some_and(|b| {
            shells
                .iter()
                .any(|r| r.pid == b.pid && r.started == b.started)
        }),
        ItemKind::App { .. } => false,
    }
}

/// `~/.claude/sessions/<pid>.json` 裡用得到的欄位。
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionFile {
    pub pid: u32,
    pub session_id: String,
    pub cwd: String,
    #[serde(default)]
    pub started_at: i64,
    /// 行程的建立時間（FILETIME 的數字字串，跟系統記的一字不差）。舊版 Claude 沒有。
    #[serde(default)]
    pub proc_start: Option<String>,
}

/// 沒有 `procStart` 的舊版登記檔：`startedAt` 跟行程真正的建立時間差在這之內，才算同一個行程（pid 會被重用）。
pub const PID_REUSE_SLACK_MS: i64 = 60_000;
/// FILETIME（1601 年起、100 奈秒）→ epoch 毫秒。
const FILETIME_TICKS_PER_MS: u64 = 10_000;
const FILETIME_EPOCH_OFFSET_MS: i64 = 11_644_473_600_000;

pub fn filetime_to_ms(ticks: u64) -> i64 {
    (ticks / FILETIME_TICKS_PER_MS) as i64 - FILETIME_EPOCH_OFFSET_MS
}

impl SessionFile {
    /// 這份登記檔是不是建立時間 `created_ms` 的那個行程寫的（不是用過同一個 pid 的舊行程留下的）。
    /// `startedAt` 是寫檔的時間：Claude 要等「信任這個資料夾」按下去才寫，使用者資料夾每次開都會問，
    /// 停在那個畫面多久，`startedAt` 就比建立時間晚多久，所以有 `procStart` 一定用它比。
    pub fn written_by(&self, created_ms: i64) -> bool {
        match self.proc_start.as_deref().and_then(|t| t.parse().ok()) {
            Some(ticks) => filetime_to_ms(ticks) == created_ms,
            None => (created_ms - self.started_at).abs() <= PID_REUSE_SLACK_MS,
        }
    }
}

/// Claude Code 的資料夾（`CLAUDE_CONFIG_DIR` 可以改）。
pub fn claude_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        return Some(PathBuf::from(dir));
    }
    std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join(".claude"))
}

/// 正在跑的 Claude 各寫一個 `<pid>.json`（程式結束時不一定會刪，要另外確認那個 pid 還活著）。
pub fn session_files() -> Vec<SessionFile> {
    let Some(dir) = claude_dir().map(|d| d.join("sessions")) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| fs::read_to_string(e.path()).ok())
        .filter_map(|t| serde_json::from_str(&t).ok())
        .collect()
}

/// 一個資料夾的對話紀錄放在 `projects/<資料夾名>`：英數字以外的字元都換成 `-`。
pub fn project_dir_name(folder: &str) -> String {
    folder
        .trim()
        .trim_end_matches(['\\', '/'])
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// 一場對話（設定程式挑「固定接這場」時列出來）。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub id: String,
    pub title: String,
    /// 最後一次用是多久以前（`ago_label`）。
    pub when: String,
}

/// 這個資料夾的對話，新的在前，最多 `MAX_LISTED_SESSIONS` 場。
pub fn list_sessions(folder: &str, now: NaiveDateTime) -> Vec<SessionInfo> {
    let Some(dir) = claude_dir().map(|d| d.join("projects").join(project_dir_name(folder))) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<(PathBuf, SystemTime)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|p| Some((p.clone(), fs::metadata(&p).ok()?.modified().ok()?)))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.1));
    files
        .into_iter()
        .take(MAX_LISTED_SESSIONS)
        .filter_map(|(p, at)| {
            let id = p.file_stem()?.to_str()?.to_owned();
            let at = DateTime::<Local>::from(at).naive_local();
            Some(SessionInfo {
                title: session_title(&p).unwrap_or_default(),
                id,
                when: ago_label(at, now),
            })
        })
        .collect()
}

/// 某一場的標題（設定程式顯示「上次：…」用）。
pub fn session_title_of(folder: &str, id: &str) -> Option<String> {
    session_title(&transcript_path(folder, id)?)
}

/// 這場有沒有對話檔（`--resume` 接得起來）。
pub fn session_saved(folder: &str, id: &str) -> bool {
    transcript_path(folder, id).is_some_and(|p| p.is_file())
}

fn transcript_path(folder: &str, id: &str) -> Option<PathBuf> {
    Some(
        claude_dir()?
            .join("projects")
            .join(project_dir_name(folder))
            .join(format!("{id}.jsonl")),
    )
}

fn session_title(path: &Path) -> Option<String> {
    let mut f = fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(TITLE_TAIL_BYTES)))
        .ok()?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes).ok()?;
    title_from_lines(&String::from_utf8_lossy(&bytes))
}

/// 自己取的名字 > Claude 取的標題 > 最後一句話。
fn title_from_lines(text: &str) -> Option<String> {
    const KEYS: [(&str, &str); 3] = [
        ("\"custom-title\"", "customTitle"),
        ("\"ai-title\"", "aiTitle"),
        ("\"last-prompt\"", "lastPrompt"),
    ];
    KEYS.iter().find_map(|(marker, field)| {
        text.lines()
            .rev()
            .filter(|l| l.contains(marker))
            .find_map(|l| {
                let v: serde_json::Value = serde_json::from_str(l).ok()?;
                let s = v[field].as_str()?.trim();
                (!s.is_empty()).then(|| s.to_owned())
            })
    })
}

/// 開出去、還在等視窗的一個程式。等多久都可以，只要它還在開；判準見 `still_opening`。
pub struct Launch {
    /// 開的那一刻（epoch 毫秒）：之後才建立的行程才算它的。
    at_ms: i64,
    /// 視窗會屬於哪一支程式（小寫檔名）。
    exe: String,
    /// 開出去的那支行程，加上它一路開出來的子孫（父行程結束了也還算）。
    family: HashSet<u32>,
    /// 開出去之後至少等這麼久（毫秒），才可能算「不在開了」。
    patience_ms: i64,
}

impl Launch {
    pub fn new(pid: Option<u32>, at_ms: i64, exe: &str) -> Self {
        Self {
            at_ms,
            exe: exe.to_lowercase(),
            family: pid.into_iter().collect(),
            patience_ms: 0,
        }
    }

    /// 視窗由早就開著的那份程式畫、開的那支馬上結束時（交給已經開著的 Windows Terminal 開新視窗），
    /// 看行程看不出它還在開：至少等 `ms` 毫秒。
    pub fn patient(mut self, ms: i64) -> Self {
        self.patience_ms = ms;
        self
    }

    /// 開出去多久了（毫秒）。
    pub fn age_ms(&self, now_ms: i64) -> i64 {
        now_ms - self.at_ms
    }

    /// 把它開出來的子孫算進來（`procs`：pid →（父行程, 執行檔名）；`started`：行程的建立時間）。
    /// 每次看之前，所有在等的都先叫一次，再各自問 `still_opening`。
    pub fn grow(
        &mut self,
        procs: &HashMap<u32, (u32, String)>,
        started: &mut impl FnMut(u32) -> Option<i64>,
    ) {
        loop {
            let joined: Vec<u32> = procs
                .iter()
                .filter(|(pid, (parent, _))| {
                    !self.family.contains(pid) && self.family.contains(parent)
                })
                .map(|(pid, _)| *pid)
                .filter(|pid| self.is_new(*pid, started))
                .collect();
            if joined.is_empty() {
                break;
            }
            self.family.extend(joined);
        }
    }

    pub fn family(&self) -> &HashSet<u32> {
        &self.family
    }

    /// 還在開嗎：開出去的那支行程或它的子孫還在，或之後冒出一份新的同名程式 ——
    /// 從 Store 裝的程式（記事本這類）會由系統另外開，不是我們開的那支的子行程。
    /// 不算新程式的：父行程也是同一支程式的（已經開著的那份開的分頁、子程序，像 Chrome 的分頁），
    /// 和 `everyone`（所有在等的程式的行程）裡別人的 —— 一套裡同一支程式開兩項時，兩個不會互相撐著。
    pub fn still_opening(
        &self,
        procs: &HashMap<u32, (u32, String)>,
        started: &mut impl FnMut(u32) -> Option<i64>,
        everyone: &HashSet<u32>,
        now_ms: i64,
    ) -> bool {
        if self.age_ms(now_ms) < self.patience_ms {
            return true;
        }
        let family_alive = self
            .family
            .iter()
            .any(|pid| procs.contains_key(pid) && self.is_new(*pid, started));
        let same = |name: &str| name.eq_ignore_ascii_case(&self.exe);
        family_alive
            || procs.iter().any(|(pid, (parent, name))| {
                same(name)
                    && !everyone.contains(pid)
                    && procs.get(parent).is_none_or(|(_, p)| !same(p))
                    && self.is_new(*pid, started)
            })
    }

    /// 開了之後才建立的（pid 會被重用：同一個號碼的舊行程不算）。
    fn is_new(&self, pid: u32, started: &mut impl FnMut(u32) -> Option<i64>) -> bool {
        started(pid).is_some_and(|s| s >= self.at_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 每一場都有對話檔的 `track`。
    fn track(
        list: &Workspaces,
        state: &mut State,
        running: &[RunningClaude],
        shells: &[RunningShell],
    ) -> bool {
        super::track(list, state, running, shells, |_, _| true)
    }

    fn procs(list: &[(u32, u32, &str)]) -> HashMap<u32, (u32, String)> {
        list.iter()
            .map(|&(pid, parent, name)| (pid, (parent, name.to_owned())))
            .collect()
    }

    /// pid 100 以上是開了之後才建立的。
    fn started(pid: u32) -> Option<i64> {
        Some(if pid >= 100 { 2_000 } else { 500 })
    }

    /// 開出去之後很久（`patient` 等的時間早就過了）才看。
    const LATER_MS: i64 = 1_000_000;

    /// 一次看全部在等的程式，跟核心一樣：先各自算進子孫，再各自判斷。
    fn opening(launches: &mut [&mut Launch], list: &[(u32, u32, &str)]) -> Vec<bool> {
        opening_at(launches, list, LATER_MS)
    }

    fn opening_at(
        launches: &mut [&mut Launch],
        list: &[(u32, u32, &str)],
        now_ms: i64,
    ) -> Vec<bool> {
        let p = procs(list);
        let mut started = started;
        for l in launches.iter_mut() {
            l.grow(&p, &mut started);
        }
        let everyone: HashSet<u32> = launches.iter().flat_map(|l| l.family().clone()).collect();
        launches
            .iter()
            .map(|l| l.still_opening(&p, &mut started, &everyone, now_ms))
            .collect()
    }

    #[test]
    fn a_window_handed_to_a_running_program_is_waited_for_a_while() {
        // wt.exe 把新視窗交給已經開著的 Windows Terminal 就結束了：視窗晚幾秒才畫出來也要等到。
        let mut handoff = Launch::new(Some(110), 1_000, "windowsterminal.exe").patient(30_000);
        let existing = [(10, 9, "WindowsTerminal.exe")];
        assert_eq!(
            opening_at(&mut [&mut handoff], &existing, 5_000),
            [true],
            "the launcher exited but the window can still come"
        );
        assert_eq!(
            opening_at(&mut [&mut handoff], &existing, 31_000),
            [false],
            "after the wait it counts as not opening"
        );
        let mut plain = Launch::new(Some(111), 1_000, "windowsterminal.exe");
        assert_eq!(opening_at(&mut [&mut plain], &existing, 5_000), [false]);
    }

    #[test]
    fn a_program_is_opening_while_anything_it_started_is_alive() {
        let mut slow = Launch::new(Some(100), 1_000, "docker desktop.exe");
        assert_eq!(
            opening(&mut [&mut slow], &[(100, 9, "Docker Desktop.exe")]),
            [true]
        );

        let mut stub = Launch::new(Some(101), 1_000, "discord.exe");
        let both = [(101, 9, "Update.exe"), (102, 101, "Discord.exe")];
        assert_eq!(opening(&mut [&mut stub], &both), [true]);
        assert_eq!(
            opening(&mut [&mut stub], &[(102, 101, "Discord.exe")]),
            [true],
            "the child counts after the launcher exits"
        );

        let mut store = Launch::new(Some(103), 1_000, "notepad.exe");
        assert_eq!(
            opening(&mut [&mut store], &[(104, 8, "Notepad.exe")]),
            [true],
            "a store app is started by the system, not by the alias we ran"
        );

        let mut dud = Launch::new(Some(105), 1_000, "dud.exe");
        assert_eq!(opening(&mut [&mut dud], &[(1, 0, "dud.exe")]), [false]);
    }

    #[test]
    fn a_running_program_opening_a_tab_is_not_a_new_window_coming() {
        let mut handoff = Launch::new(Some(106), 1_000, "chrome.exe");
        let existing = [(10, 9, "chrome.exe"), (107, 10, "chrome.exe")];
        assert_eq!(
            opening(&mut [&mut handoff], &existing),
            [false],
            "the new renderer belongs to the Chrome that was already open"
        );
        let mut reused = Launch::new(Some(20), 1_000, "x.exe");
        assert_eq!(
            opening(&mut [&mut reused], &[(20, 9, "other.exe")]),
            [false],
            "a pid reused by an older process is not ours"
        );
    }

    #[test]
    fn two_items_of_one_program_do_not_keep_each_other_opening() {
        let mut quick = Launch::new(Some(108), 1_000, "dud.exe");
        let mut long = Launch::new(Some(109), 1_000, "dud.exe");
        assert_eq!(
            opening(&mut [&mut quick, &mut long], &[(109, 9, "dud.exe")]),
            [false, true]
        );
    }

    fn claude(id: &str, folder: &str, resume: Resume, session: Option<&str>) -> Item {
        Item {
            id: id.into(),
            title: id.into(),
            kind: ItemKind::Claude {
                folder: folder.into(),
                resume,
                session: session.map(Into::into),
                args: String::new(),
                shell: DEFAULT_SHELL.into(),
                tab_of: None,
            },
            left: 0,
            top: 0,
            width: 800,
            height: 600,
            state: WindowState::Normal,
        }
    }

    fn app(id: &str, exe: &str, args: &str, left: i32) -> Item {
        Item {
            id: id.into(),
            title: id.into(),
            kind: ItemKind::App {
                exe: exe.into(),
                args: args.into(),
                cwd: String::new(),
                tab_of: None,
            },
            left,
            top: 0,
            width: 800,
            height: 600,
            state: WindowState::Normal,
        }
    }

    #[test]
    fn old_files_with_only_maximized_still_load() {
        let old = |maximized: &str| {
            serde_json::from_str::<Item>(&format!(
                r#"{{"id":"a","title":"a","kind":"app","exe":"x.exe","left":1,"top":2,"width":3,"height":4{maximized}}}"#
            ))
            .unwrap()
            .state
        };
        assert_eq!(old(r#","maximized":true"#), WindowState::Maximized);
        assert_eq!(old(r#","maximized":false"#), WindowState::Normal);
        assert_eq!(old(""), WindowState::Normal);
        // 新的寫法存了再讀回來一樣，不會再寫出 maximized。
        let item = Item {
            state: WindowState::Minimized,
            ..app("m", "x.exe", "", 0)
        };
        let json = serde_json::to_string(&item).unwrap();
        assert!(json.contains(r#""state":"minimized""#) && !json.contains("maximized"));
        assert_eq!(serde_json::from_str::<Item>(&json).unwrap(), item);
    }

    fn tab_of(mut item: Item, owner: &str) -> Item {
        let (ItemKind::Claude { tab_of, .. }
        | ItemKind::Shell { tab_of, .. }
        | ItemKind::App { tab_of, .. }) = &mut item.kind;
        *tab_of = Some(owner.into());
        item
    }

    fn shell(id: &str, folder: &str, exe: &str) -> Item {
        Item {
            kind: ItemKind::Shell {
                folder: folder.into(),
                shell: exe.into(),
                tab_of: None,
            },
            ..claude(id, folder, Resume::Latest, None)
        }
    }

    fn open_shell(pid: u32, exe: &str, folder: &str, started: i64, window: i64) -> RunningShell {
        RunningShell {
            pid,
            started,
            name: exe.into(),
            folder: folder.into(),
            window: Some(window),
        }
    }

    fn words(s: &[&str]) -> Vec<String> {
        s.iter().map(|w| w.to_string()).collect()
    }

    fn running(pid: u32, session: &str, folder: &str, started: i64, window: i64) -> RunningClaude {
        RunningClaude {
            pid,
            tab: Process { pid, started },
            session: Some(session.into()),
            saved: true,
            folder: folder.into(),
            started,
            window: Some(window),
        }
    }

    fn one(items: Vec<Item>) -> Workspaces {
        Workspaces {
            list: vec![Workspace {
                id: "w".into(),
                name: "上班".into(),
                saved_at: None,
                items,
            }],
        }
    }

    #[test]
    fn the_saved_time_counts_up_then_turns_into_a_date_after_a_week() {
        let label = |saved_at: &str, now: &str| {
            let ws: Workspace = serde_json::from_str(&format!(
                r#"{{"id":"w","name":"上班","savedAt":"{saved_at}","items":[]}}"#
            ))
            .unwrap();
            ws.saved_label(now.parse().unwrap()).unwrap()
        };
        let now = "2027-01-02T00:05:00";
        for (saved_at, expected) in [
            ("2027-01-02T00:04:01", "剛剛"),
            ("2027-01-02T00:04:00", "1 分鐘前"),
            // 過了半夜、過了年都還是照過了多久算。
            ("2027-01-01T23:05:01", "59 分鐘前"),
            ("2027-01-01T23:05:00", "1 小時前"),
            ("2027-01-01T00:05:01", "23 小時前"),
            ("2027-01-01T00:05:00", "昨天"),
            ("2026-12-31T23:00:00", "2 天前"),
            ("2026-12-27T00:00:00", "6 天前"),
            ("2026-12-26T23:59:00", "2026/12/26"),
        ] {
            assert_eq!(label(saved_at, now), expected, "{saved_at}");
        }
        assert_eq!(label("2026-12-20T14:30:00", "2026-12-27T09:00:00"), "12/20");
        // 還沒記時間的版本存的：讀得進來，只是沒有時間。
        let old: Workspaces =
            serde_json::from_str(r#"{"list":[{"id":"w","name":"上班","items":[]}]}"#).unwrap();
        assert_eq!(
            old.list[0].saved_label("2027-01-02T00:05:00".parse().unwrap()),
            None
        );
    }

    #[test]
    fn each_tab_resumes_its_own_session_in_a_new_window() {
        let tabs = [
            Tab {
                folder: "D:\\Repos\\shop\\",
                shell: DEFAULT_SHELL,
                claude: Some(ClaudeRun {
                    args: "",
                    session: Some("aaa"),
                }),
            },
            Tab {
                folder: "D:\\Repos\\shop",
                shell: "cmd.exe",
                claude: Some(ClaudeRun {
                    args: "--model opus",
                    session: None,
                }),
            },
            Tab {
                folder: "D:\\Repos",
                shell: "cmd.exe",
                claude: None,
            },
        ];
        assert_eq!(
            terminal_args(&tabs, (646, 0)),
            "-w new --pos 646,0 \
             new-tab -d \"D:\\Repos\\shop\" powershell.exe -NoExit -Command \"claude --resume aaa\" ; \
             new-tab -d \"D:\\Repos\\shop\" cmd.exe /k claude --model opus ; \
             new-tab -d \"D:\\Repos\" cmd.exe ; focus-tab -t 0"
        );
    }

    #[test]
    fn drive_root_and_semicolons_do_not_break_the_wt_command() {
        let tab = Tab {
            folder: "D:\\",
            shell: DEFAULT_SHELL,
            claude: Some(ClaudeRun {
                args: "--append-system-prompt 'a;b c'",
                session: None,
            }),
        };
        let args = terminal_args(&[tab], (0, 0));
        assert!(args.contains("-d \"D:\\.\""), "{args}");
        assert!(args.contains("--append-system-prompt 'a\\;b c'"), "{args}");
    }

    #[test]
    fn without_windows_terminal_a_tab_runs_its_shell_directly() {
        let claude = Tab {
            folder: "D:\\a",
            shell: DEFAULT_SHELL,
            claude: Some(ClaudeRun {
                args: "--append-system-prompt 'a;b c'",
                session: Some("aaa"),
            }),
        };
        assert_eq!(
            shell_launch(&claude),
            (
                "powershell.exe",
                "-NoExit -Command \"claude --resume aaa --append-system-prompt 'a;b c'\""
                    .to_owned()
            ),
            "the semicolon is only escaped for wt"
        );
        let plain = Tab {
            folder: "D:\\a",
            shell: "",
            claude: None,
        };
        assert_eq!(shell_launch(&plain), (DEFAULT_SHELL, String::new()));
    }

    #[test]
    fn options_that_pick_another_conversation_never_reach_the_resumed_one() {
        let tab = Tab {
            folder: "D:\\a",
            shell: "cmd.exe",
            claude: Some(ClaudeRun {
                args: "--continue --model opus -r old --session-id x",
                session: Some("aaa"),
            }),
        };
        let args = terminal_args(&[tab], (0, 0));
        assert!(
            args.contains("cmd.exe /k claude --resume aaa --model opus ;"),
            "{args}"
        );
    }

    #[test]
    fn options_are_kept_but_a_prompt_typed_at_launch_is_not_sent_again() {
        assert_eq!(
            claude_options(&words(&[
                "--model",
                "opus",
                "--dangerously-skip-permissions",
                "幫我看一下",
                "--add-dir",
                "D:\\a",
                "D:\\b",
                "--resume",
                "abc",
                "--permission-mode=plan",
            ])),
            words(&[
                "--model",
                "opus",
                "--dangerously-skip-permissions",
                "--add-dir",
                "D:\\a",
                "D:\\b",
                "--permission-mode=plan",
            ])
        );
        assert!(claude_options(&words(&["只有一句話"])).is_empty());
    }

    #[test]
    fn claude_command_lines_become_editable_args() {
        let argv = words(&[
            "C:\\bin\\claude.exe",
            "--append-system-prompt",
            "be brief",
            "-c",
        ]);
        assert_eq!(
            claude_args_from_argv(&argv),
            "--append-system-prompt \"be brief\""
        );
        let npm = words(&["C:\\node\\node.exe", "C:\\npm\\cli.js", "--verbose"]);
        assert_eq!(claude_args_from_argv(&npm), "--verbose");
        assert_eq!(
            split_args(&claude_args_from_argv(&argv)),
            words(&["--append-system-prompt", "be brief"])
        );
    }

    #[test]
    fn plain_shells_open_as_tabs_of_a_claude_window() {
        let a = claude("a", "D:\\a", Resume::Latest, None);
        let s = tab_of(shell("s", "D:\\a", "cmd.exe"), "a");
        let alone = shell("t", "D:\\b", "cmd.exe");
        let items = [&a, &alone, &s];
        assert_eq!(
            tab_groups(&items, Item::is_terminal),
            vec![vec![0, 2], vec![1]]
        );
    }

    #[test]
    fn a_shell_keeps_the_folder_it_was_last_in() {
        let list = one(vec![shell("s", "D:\\a", "cmd.exe")]);
        let mut state = State::default();
        track(
            &list,
            &mut state,
            &[],
            &[open_shell(5, "cmd.exe", "D:\\a\\", 1, 100)],
        );
        let item = &list.list[0].items[0];
        assert!(is_running(
            item,
            &state,
            &[],
            &[open_shell(5, "cmd.exe", "D:\\a", 1, 100)],
            None
        ));
        // 使用者 cd 到別的資料夾：跟著同一個行程走，記下新的資料夾。
        track(
            &list,
            &mut state,
            &[],
            &[open_shell(5, "cmd.exe", "D:\\a\\sub", 1, 100)],
        );
        assert_eq!(shell_folder(item, &state), Some("D:\\a\\sub"));
        // 關掉了：不算開著，下次從最後的資料夾開；同一個 pid 換成別的行程也不算。
        track(&list, &mut state, &[], &[]);
        assert!(!is_running(
            item,
            &state,
            &[],
            &[open_shell(5, "cmd.exe", "D:\\a\\sub", 9, 1)],
            None
        ));
        assert_eq!(shell_folder(item, &state), Some("D:\\a\\sub"));
        // 設定裡改了資料夾：追蹤到的不算數。
        let moved = shell("s", "D:\\c", "cmd.exe");
        assert_eq!(shell_folder(&moved, &state), Some("D:\\c"));
    }

    #[test]
    fn a_shell_adopts_only_the_same_kind_in_its_folder() {
        let list = one(vec![shell("s", "D:\\a", "cmd.exe")]);
        let mut state = State::default();
        track(
            &list,
            &mut state,
            &[],
            &[
                open_shell(1, "powershell.exe", "D:\\a", 9, 100),
                open_shell(2, "cmd.exe", "D:\\b", 9, 100),
                open_shell(3, "cmd.exe", "D:\\a", 5, 200),
            ],
        );
        assert_eq!(state.items["s"].shell, Some(Process { pid: 3, started: 5 }));
        assert_eq!(state.items["s"].window, Some(200));
    }

    #[test]
    fn latest_prefers_the_tracked_session_over_the_one_saved_with_the_workspace() {
        let all = |_: &str, _: &str| true;
        let item = claude("c", "D:\\a", Resume::Latest, Some("saved"));
        let mut state = State::default();
        assert_eq!(resume_target(&item, &state, all), Some("saved"));
        state.items.insert(
            "c".into(),
            Binding {
                session: Some("newer".into()),
                ..Binding::default()
            },
        );
        assert_eq!(resume_target(&item, &state, all), Some("newer"));
        let pinned = claude("c", "D:\\a", Resume::Pinned, Some("saved"));
        assert_eq!(resume_target(&pinned, &state, all), Some("saved"));
        let fresh = claude("c", "D:\\a", Resume::New, Some("saved"));
        assert_eq!(resume_target(&fresh, &state, all), None);
    }

    #[test]
    fn a_conversation_that_was_never_saved_is_not_resumed() {
        let mut state = State::default();
        let item = claude("c", "D:\\a", Resume::Latest, Some("saved"));
        let list = one(vec![item.clone()]);
        track(
            &list,
            &mut state,
            &[running(1, "saved", "D:\\a", 1, 100)],
            &[],
        );
        track(&list, &mut state, &[blank(1, "D:\\a", 1, 100)], &[]);
        assert_eq!(state.items["c"].window, Some(100));
        assert_eq!(
            resume_target(&item, &state, |_, _| true),
            Some("saved"),
            "a Claude that has not saved anything is not the latest conversation"
        );

        state.items.get_mut("c").unwrap().session = Some("gone".into());
        assert_eq!(
            resume_target(&item, &state, |_, id| id != "gone"),
            Some("saved"),
            "a tracked conversation without a transcript falls back to the saved one"
        );
        assert_eq!(resume_target(&item, &state, |_, _| false), None);
    }

    #[test]
    fn a_running_claude_of_the_workspace_is_known_when_capturing() {
        let list = one(vec![claude("c", "D:\\a", Resume::Latest, Some("s"))]);
        let mut state = State::default();
        let r = running(7, "s", "D:\\a", 3, 100);
        let other = running(8, "t", "D:\\a", 4, 100);
        track(&list, &mut state, &[r.clone(), other.clone()], &[]);
        assert_eq!(Capture::bound_to(&state, &[r.tab]), ["c"]);
        assert!(
            Capture::bound_to(&state, &[other.tab]).is_empty(),
            "another Claude in the same folder and window is not in the workspace"
        );
        track(&list, &mut state, &[], &[]);
        assert!(
            Capture::bound_to(&state, &[r.tab]).is_empty(),
            "a Claude that was closed is not in the workspace any more"
        );
    }

    #[test]
    fn tabs_follow_their_window_and_broken_links_open_on_their_own() {
        let a = claude("a", "D:\\a", Resume::Latest, None);
        let b = tab_of(claude("b", "D:\\b", Resume::Latest, None), "a");
        let c = tab_of(claude("c", "D:\\c", Resume::Latest, None), "gone");
        let d = tab_of(claude("d", "D:\\d", Resume::Latest, None), "b");
        let x = app("x", "notepad.exe", "", 0);
        let items = [&x, &a, &b, &c, &d];
        assert_eq!(
            tab_groups(&items, Item::is_terminal),
            vec![vec![1, 2], vec![3], vec![4]]
        );
    }

    #[test]
    fn folder_tabs_stay_in_their_explorer_window() {
        let repos = app("r", "C:\\Windows\\explorer.exe", "\"D:\\Repos\"", 0);
        let docs = tab_of(app("d", "C:\\Windows\\explorer.exe", "D:\\Docs", 0), "r");
        let note = app("n", "notepad.exe", "", 0);
        // 不是檔案總管的不能裝分頁：自己一個視窗。
        let stray = tab_of(app("s", "C:\\Windows\\explorer.exe", "D:\\S", 0), "n");
        let items = [&repos, &note, &docs, &stray];
        assert_eq!(
            tab_groups(&items, Item::is_folder_window),
            vec![vec![0, 2], vec![3]]
        );
    }

    #[test]
    fn open_windows_go_to_the_nearest_item_of_the_same_program() {
        let left = app("l", "C:\\Chrome\\chrome.exe", "", 0);
        let right = app("r", "C:\\Chrome\\chrome.exe", "", 2000);
        let extra = app("e", "C:\\Chrome\\chrome.exe", "", 1000);
        let open = [
            OpenWindow {
                hwnd: 1,
                exe: "C:\\Other\\Chrome.exe".into(),
                folders: Vec::new(),
                web_app: None,
                rect: (1900, 0, 800, 600),
            },
            OpenWindow {
                hwnd: 2,
                exe: "C:\\Chrome\\chrome.exe".into(),
                folders: Vec::new(),
                web_app: None,
                rect: (10, 0, 800, 600),
            },
            OpenWindow {
                hwnd: 3,
                exe: "C:\\Chrome\\chrome.exe".into(),
                folders: Vec::new(),
                web_app: web_app_from_aumid("Chrome._crx_eilemenohkicgjd.UserData.Profile1"),
                rect: (1000, 0, 800, 600),
            },
        ];
        assert_eq!(
            assign_open(&[&left, &right, &extra], &open),
            vec![Some(2), Some(1), None]
        );
        let keep = app(
            "k",
            "C:\\Chrome\\chrome.exe",
            "--profile-directory=\"Profile 1\" --app-id=eilembjdkfgodjkcjnpgpaenohkicgjd",
            0,
        );
        assert_eq!(assign_open(&[&keep], &open), vec![Some(3)]);
    }

    #[test]
    fn explorer_windows_must_show_the_same_folder() {
        let repos = app("r", "C:\\Windows\\explorer.exe", "\"D:\\Repos\"", 0);
        // 開在背景分頁裡也算開著。
        let open = [OpenWindow {
            hwnd: 7,
            exe: "C:\\Windows\\explorer.exe".into(),
            folders: vec!["D:\\Projects".into(), "d:\\repos\\".into()],
            web_app: None,
            rect: (5000, 0, 800, 600),
        }];
        assert_eq!(assign_open(&[&repos], &open), vec![Some(7)]);
        let other = app("o", "C:\\Windows\\explorer.exe", "D:\\Other", 0);
        assert_eq!(assign_open(&[&other], &open), vec![None]);
    }

    #[test]
    fn a_new_conversation_in_the_same_window_becomes_the_latest() {
        let list = one(vec![claude("c", "D:\\a", Resume::Latest, Some("old"))]);
        let mut state = State::default();
        assert!(track(
            &list,
            &mut state,
            &[running(1, "old", "D:\\a", 1, 100)],
            &[]
        ));
        assert_eq!(state.items["c"].window, Some(100));
        // 關掉重開（或 /clear）：同一個視窗、同資料夾，換了一場。
        assert!(track(
            &list,
            &mut state,
            &[running(2, "new", "d:\\A\\", 2, 100)],
            &[]
        ));
        assert_eq!(state.items["c"].session.as_deref(), Some("new"));
        assert!(!track(
            &list,
            &mut state,
            &[running(2, "new", "D:\\a", 2, 100)],
            &[]
        ));
    }

    #[test]
    fn two_claudes_in_one_folder_stay_two_items() {
        let list = one(vec![
            claude("x", "D:\\a", Resume::Latest, Some("s1")),
            claude("y", "D:\\a", Resume::Latest, Some("s2")),
        ]);
        let mut state = State::default();
        let r = [
            running(1, "s1", "D:\\a", 1, 100),
            running(2, "s2", "D:\\a", 2, 200),
        ];
        track(&list, &mut state, &r, &[]);
        assert_eq!(state.items["x"].session.as_deref(), Some("s1"));
        assert_eq!(state.items["y"].session.as_deref(), Some("s2"));
        assert_eq!(state.items["y"].window, Some(200));
    }

    #[test]
    fn after_a_reboot_an_unbound_item_adopts_the_newest_claude_in_its_folder() {
        let list = one(vec![claude("c", "D:\\a", Resume::Latest, Some("old"))]);
        let mut state = State::default();
        let r = [
            running(1, "older", "D:\\a", 1, 100),
            running(2, "newest", "D:\\a", 5, 200),
            running(3, "elsewhere", "D:\\b", 9, 300),
        ];
        track(&list, &mut state, &r, &[]);
        assert_eq!(state.items["c"].session.as_deref(), Some("newest"));
        assert_eq!(state.items["c"].window, Some(200));
    }

    #[test]
    fn an_item_does_not_adopt_a_claude_outside_a_terminal_window() {
        // VS Code 裡的、背景跑的 Claude：認領了這一項會被當成已經開著，開工作區時就不開它。
        let list = one(vec![claude("c", "D:\\a", Resume::Latest, Some("old"))]);
        let mut state = State::default();
        let headless = RunningClaude {
            window: None,
            ..running(1, "headless", "D:\\a", 9, 0)
        };
        track(&list, &mut state, &[headless.clone()], &[]);
        assert!(
            !state.items.contains_key("c"),
            "the item stays unbound: {:?}",
            state.items.get("c")
        );
        assert_eq!(
            resume_target(&list.list[0].items[0], &state, |_, _| true),
            Some("old"),
            "it still resumes its own conversation"
        );
        assert!(!is_running(
            &list.list[0].items[0],
            &state,
            &[headless],
            &[],
            Some("old")
        ));
    }

    #[test]
    fn pinned_items_keep_their_session_and_only_follow_its_window() {
        let list = one(vec![claude("p", "D:\\a", Resume::Pinned, Some("fixed"))]);
        let mut state = State::default();
        track(
            &list,
            &mut state,
            &[running(1, "other", "D:\\a", 1, 100)],
            &[],
        );
        assert!(!state.items.contains_key("p"));
        track(
            &list,
            &mut state,
            &[running(2, "fixed", "D:\\a", 1, 300)],
            &[],
        );
        assert_eq!(state.items["p"].window, Some(300));
        assert_eq!(state.items["p"].session, None);
    }

    #[test]
    fn bindings_of_deleted_items_are_dropped() {
        let mut state = State::default();
        state.items.insert(
            "gone".into(),
            Binding {
                window: Some(1),
                session: Some("s".into()),
                ..Binding::default()
            },
        );
        assert!(track(&Workspaces::default(), &mut state, &[], &[]));
        assert!(state.items.is_empty());
    }

    #[test]
    fn tracked_sessions_survive_a_restart() {
        // 柚伴重開：從檔案讀回來的狀態要接得上同一場。
        let list = one(vec![claude("c", "D:\\a", Resume::Latest, Some("old"))]);
        let mut state = State::default();
        track(
            &list,
            &mut state,
            &[running(1, "new", "D:\\a", 1, 100)],
            &[],
        );
        let reloaded: State =
            serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        assert_eq!(
            resume_target(&list.list[0].items[0], &reloaded, |_, _| true),
            Some("new")
        );
    }

    #[test]
    fn running_check_uses_the_session_the_item_would_resume() {
        let item = claude("c", "D:\\a", Resume::Pinned, Some("fixed"));
        let state = State::default();
        assert!(!is_running(
            &item,
            &state,
            &[running(1, "x", "D:\\a", 1, 1)],
            &[],
            Some("fixed")
        ));
        assert!(is_running(
            &item,
            &state,
            &[running(1, "fixed", "D:\\a", 1, 1)],
            &[],
            Some("fixed")
        ));
    }

    /// 開著、還沒打過字的 Claude：登記了一個編號，沒有對話檔。
    fn blank(pid: u32, folder: &str, started: i64, window: i64) -> RunningClaude {
        RunningClaude {
            saved: false,
            ..running(pid, "typed-nothing", folder, started, window)
        }
    }

    #[test]
    fn a_tab_that_is_still_starting_its_claude_counts_as_open() {
        let item = claude("c", "D:\\a", Resume::Latest, Some("s"));
        for exe in [DEFAULT_SHELL, "cmd.exe"] {
            let (shell, args) = shell_launch(&Tab {
                folder: "D:\\a",
                shell: exe,
                claude: Some(ClaudeRun {
                    args: "--append-system-prompt 'a b'",
                    session: Some("s"),
                }),
            });
            let words = claude_launched_by(&split_args(&format!("{shell} {args}")))
                .expect("the shell was opened to run Claude");
            let starting = RunningClaude {
                session: session_in(&words),
                ..blank(1, "D:\\a", 1, 100)
            };
            let mut state = State::default();
            let running = [starting];
            track(&one(vec![item.clone()]), &mut state, &running, &[]);
            assert!(is_running(&item, &state, &running, &[], Some("s")), "{exe}");
            assert_eq!(state.items["c"].window, Some(100));
        }
        for plain in ["cmd.exe", "powershell.exe -NoExit -Command cls"] {
            assert_eq!(claude_launched_by(&split_args(plain)), None, "{plain}");
        }
    }

    #[test]
    fn a_blank_claude_stays_with_its_item_when_its_tab_moves_to_another_window() {
        let item = claude("c", "D:\\a", Resume::Latest, Some("s"));
        let list = one(vec![item.clone()]);
        let mut state = State::default();
        track(&list, &mut state, &[running(1, "s", "D:\\a", 1, 100)], &[]);
        // 同一個分頁 /clear 之後還沒打字，再被拖出去變成自己一個視窗。
        let moved = [blank(1, "D:\\a", 1, 200)];
        track(&list, &mut state, &moved, &[]);
        assert!(is_running(&item, &state, &moved, &[], Some("s")));
        assert_eq!(state.items["c"].window, Some(200));
    }

    #[test]
    fn a_blank_claude_opened_elsewhere_does_not_replace_a_conversation() {
        let item = claude("c", "D:\\a", Resume::Latest, Some("s"));
        let mut state = State::default();
        let stray = [blank(1, "D:\\a", 1, 100)];
        track(&one(vec![item.clone()]), &mut state, &stray, &[]);
        assert!(
            !is_running(&item, &state, &stray, &[], Some("s")),
            "the conversation of the item still has to be opened"
        );
    }

    #[test]
    fn a_closed_conversation_is_not_replaced_by_a_blank_claude_in_the_same_window() {
        let item = claude("c", "D:\\a", Resume::Latest, Some("s"));
        let list = one(vec![item.clone()]);
        let mut state = State::default();
        track(&list, &mut state, &[running(1, "s", "D:\\a", 1, 100)], &[]);
        let left = [blank(2, "D:\\a", 2, 100)];
        track(&list, &mut state, &left, &[]);
        assert!(!is_running(&item, &state, &left, &[], Some("s")));
        // 空白時存下的項目帶著一個接不回來的編號：它的視窗裡那個空白的就是它，不要每次都再開一個。
        let never_saved = |_: &str, _: &str| false;
        super::track(&list, &mut state, &left, &[], never_saved);
        assert!(is_running(&item, &state, &left, &[], None));
    }

    #[test]
    fn a_conversation_that_moved_to_vs_code_comes_back_after_it_is_cleared_there() {
        let item = claude("c", "D:\\a", Resume::Latest, Some("s"));
        let list = one(vec![item.clone()]);
        let mut state = State::default();
        let in_code = |r: RunningClaude| [RunningClaude { window: None, ..r }];
        let open = in_code(running(1, "s", "D:\\a", 1, 0));
        track(&list, &mut state, &open, &[]);
        assert!(is_running(&item, &state, &open, &[], Some("s")));
        let cleared = in_code(running(1, "t", "D:\\a", 1, 0));
        track(&list, &mut state, &cleared, &[]);
        assert!(!is_running(&item, &state, &cleared, &[], Some("s")));
        assert_eq!(state.items["c"].session.as_deref(), Some("s"));
    }

    #[test]
    fn a_claude_subcommand_is_not_a_conversation() {
        let argv = |line: &str| split_args(line);
        for line in ["claude mcp serve", "claude update", "claude setup-token"] {
            assert!(!is_claude("claude.exe", &argv(line)), "{line}");
            assert_eq!(
                claude_launched_by(&argv(&format!("cmd.exe /k {line}"))),
                None
            );
        }
        for line in ["claude", "claude --model opus", "claude \"fix the build\""] {
            assert!(is_claude("claude.exe", &argv(line)), "{line}");
            assert!(claude_launched_by(&argv(&format!("cmd.exe /k {line}"))).is_some());
        }
    }

    #[test]
    fn a_conversation_of_another_workspace_is_not_taken_over() {
        let mut list = one(vec![claude("a", "D:\\a", Resume::Latest, Some("s"))]);
        list.list
            .extend(one(vec![claude("b", "D:\\a", Resume::Latest, Some("t"))]).list);
        let mut state = State::default();
        // 只開了第二套；之後在那個分頁 /clear 換了一場，也還是第二套的。
        for session in ["t", "u"] {
            let r = [running(1, session, "D:\\a", 1, 100)];
            track(&list, &mut state, &r, &[]);
            let target = |ws: usize| {
                resume_target(&list.list[ws].items[0], &state, |_, _| true).map(String::from)
            };
            assert_eq!(target(0).as_deref(), Some("s"));
            assert_eq!(target(1).as_deref(), Some(session));
        }
    }

    #[test]
    fn a_repeated_item_does_not_turn_into_another_conversation() {
        let list = one(vec![
            claude("a", "D:\\a", Resume::Latest, Some("s")),
            claude("b", "D:\\a", Resume::Latest, Some("s")),
        ]);
        let mut state = State::default();
        let r = [
            running(1, "s", "D:\\a", 1, 100),
            running(2, "mine", "D:\\a", 2, 200),
        ];
        track(&list, &mut state, &r, &[]);
        assert_eq!(
            resume_target(&list.list[0].items[1], &state, |_, _| true),
            Some("s")
        );
    }

    #[test]
    fn a_conversation_open_as_another_item_is_not_opened_again() {
        let items = vec![
            claude("a", "D:\\a", Resume::Latest, Some("s")),
            claude("b", "D:\\a", Resume::Latest, Some("s")),
        ];
        let mut state = State::default();
        let running = [running(1, "s", "D:\\a", 1, 100)];
        track(&one(items.clone()), &mut state, &running, &[]);
        assert!(is_running(&items[1], &state, &running, &[], Some("s")));
    }

    #[test]
    fn a_conversation_open_twice_is_saved_once() {
        let list = one(vec![claude("c", "D:\\a", Resume::Latest, Some("s"))]);
        let first = running(1, "s", "D:\\a", 1, 100);
        let second = running(2, "s", "D:\\a", 2, 200);
        let other = running(3, "t", "D:\\a", 3, 200);
        let all = [first.clone(), second.clone(), other];
        assert_eq!(extra_copies(&all, &State::default()), HashSet::from([2]));
        // 後開的那份才是工作區裡的那一項：留它。
        let mut state = State::default();
        track(&list, &mut state, &[second], &[]);
        assert_eq!(extra_copies(&all, &state), HashSet::from([1]));
    }

    #[test]
    fn project_folder_names_match_claude_code() {
        assert_eq!(
            project_dir_name("D:\\Projects\\desk-pet"),
            "D--Projects-desk-pet"
        );
    }

    #[test]
    fn title_prefers_the_custom_name_then_the_ai_title_then_the_last_prompt() {
        let lines = [
            r#"{"type":"last-prompt","lastPrompt":"幫我看一下"}"#,
            r#"{"type":"ai-title","aiTitle":"舊標題"}"#,
            r#"{"type":"ai-title","aiTitle":"新標題"}"#,
        ]
        .join("\n");
        assert_eq!(title_from_lines(&lines).as_deref(), Some("新標題"));
        let named = format!(
            "{lines}\n{}",
            r#"{"type":"custom-title","customTitle":"youban"}"#
        );
        assert_eq!(title_from_lines(&named).as_deref(), Some("youban"));
        assert_eq!(
            title_from_lines(r#"{"type":"last-prompt","lastPrompt":"幫我看一下"}"#).as_deref(),
            Some("幫我看一下")
        );
    }

    #[test]
    fn items_round_trip_through_json() {
        let list = one(vec![
            tab_of(claude("c", "D:\\a", Resume::Pinned, Some("s")), "x"),
            app("a", "C:\\x.exe", "-n", 3),
        ]);
        let text = serde_json::to_string(&list).unwrap();
        assert!(text.contains("\"kind\":\"claude\""), "{text}");
        assert!(text.contains("\"tabOf\":\"x\""), "{text}");
        assert_eq!(serde_json::from_str::<Workspaces>(&text).unwrap(), list);
    }

    #[test]
    fn a_claude_that_waited_on_the_trust_prompt_is_still_its_own_process() {
        // 實際的登記檔：在使用者資料夾開，停在「信任這個資料夾」的畫面 10 分鐘才按 Yes。
        let file = |proc_start: Option<&str>| -> SessionFile {
            let extra = proc_start.map_or(String::new(), |t| format!(",\"procStart\":\"{t}\""));
            serde_json::from_str(&format!(
                "{{\"pid\":13592,\"sessionId\":\"s\",\"cwd\":\"C:\\\\Users\\\\me\",\"startedAt\":1796609033840{extra},\"kind\":\"interactive\"}}"
            ))
            .unwrap()
        };
        let created = 1_796_608_433_840;
        assert!(file(Some("134410820338400646")).written_by(created));
        assert!(
            !file(Some("134410820338400646")).written_by(created + 1),
            "another process that reused the pid"
        );
        assert!(
            !file(None).written_by(created),
            "an old Claude without procStart still goes by startedAt"
        );
        assert!(file(None).written_by(1_796_609_000_000));
    }
}
