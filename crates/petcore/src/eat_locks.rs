//! 找出誰咬住要吃的東西，再把它搶過來。
//!
//! 找：每個東西（資料夾連裡面每一層）問 Windows「哪些程式開著它」（`FileProcessIdsUsingFileInformation`）。
//! 一般權限就問得到，系統管理員開的程式也會列出來；終端機「站在」資料夾裡、正在執行的程式本身也算。
//! 再看那幾支程式手上的檔案，分出只是開著看、開著要寫、還是程式本身在跑（`eat::Grip`）。
//!
//! 搶：只是開著看的，把它手上那個檔案直接拿走（`DUPLICATE_CLOSE_SOURCE`），程式照樣開著；
//! 開著要寫的、程式本身在跑的，有視窗就幫它按 ✕（它會先問要不要存檔），沒視窗就結束它。
//!
//! 看程式手上的檔案時，有些（同步模式的管線）一問就卡住不回來，所以放在另一條執行緒問、逾時就放掉（`Asker`）。

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, DUPLICATE_CLOSE_SOURCE, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, HWND,
    LPARAM, LUID, MAX_PATH, WPARAM,
};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES,
    TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FILE_TYPE_DISK, GetFileInformationByHandle, GetFileType,
    GetFileVersionInfoSizeW, GetFileVersionInfoW, GetFinalPathNameByHandleW, OPEN_EXISTING,
    VerQueryValueW,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken, PROCESS_DUP_HANDLE,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetWindow, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    PostMessageW, WM_CLOSE,
};
use windows::core::{BOOL, PCWSTR, PWSTR, w};

use crate::eat::{Grip, Holder, comparable, inside_or_same};
use crate::log;

/// 一次最多看幾個東西（資料夾裡的每一層都算）：大到這樣的資料夾，看完要好幾秒。
/// 超過的就不看了：真的有東西被咬住，吃的時候會失敗，再走「用力咬」。
pub const WALK_LIMIT: usize = 50_000;
/// `NtQueryInformationFile` 的 `FileProcessIdsUsingFileInformation`。
const FILE_PROCESS_IDS_USING_FILE: u32 = 47;
/// `NtQuerySystemInformation` 的 `SystemExtendedHandleInformation`。
const SYSTEM_EXTENDED_HANDLE_INFORMATION: u32 = 64;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;
/// 開著要寫：`FILE_WRITE_DATA`、`FILE_APPEND_DATA`（資料夾的同一個位元是「新增檔案」，資料夾不看這個）。
const WRITE_ACCESS: u32 = 0x2 | 0x4;
/// 問一個檔案叫什麼最多等多久：正常是微秒級，卡住的會一直不回來。
const ASK_TIMEOUT: Duration = Duration::from_millis(300);
/// 請程式關掉後等它放開最多多久（它可能在問使用者要不要存檔）、多久看一次。
const CLOSE_WAIT: Duration = Duration::from_secs(90);
const CLOSE_POLL: Duration = Duration::from_millis(500);
/// 結束程式後等它真的結束多久（毫秒）。
const TERMINATE_WAIT_MS: u32 = 3000;
/// 沒辦法讀到程式名字時（`System` 這種）給人看的名字。
const SYSTEM_NAME: &str = "Windows 系統";
/// Windows 自己的核心程式：關掉或拿走它的檔案，電腦會出事。
const CRITICAL: [&str; 10] = [
    "system",
    "registry",
    "memory compression",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "svchost.exe",
];
/// 系統程序的編號：0 是閒置、4 是 System。
const SYSTEM_PIDS: [u32; 2] = [0, 4];

/// 給 Windows API 的路徑：加上 `\\?\`，太長的路徑、結尾有空白或點的怪檔名也開得到。
pub fn long_path(path: &Path) -> Vec<u16> {
    let s = path.as_os_str().to_string_lossy();
    let full = if s.starts_with(r"\\?\") {
        s.into_owned()
    } else if let Some(unc) = s.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{unc}")
    } else {
        format!(r"\\?\{s}")
    };
    std::ffi::OsStr::new(&full)
        .encode_wide()
        .chain(Some(0))
        .collect()
}

/// 同 `long_path`，給 `std::fs` 用：不加 `\\?\` 的話，Windows 會把結尾的點與空白去掉，
/// `trail.` 這種檔會被當成不存在。
pub fn long(path: &Path) -> PathBuf {
    PathBuf::from(String::from_utf16_lossy(&long_path(path)).trim_end_matches('\0'))
}

/// 這個東西還在不在（捷徑資料夾看它本身，不看它指到的地方）。
pub fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(long(path)).is_ok()
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// 用完自己關掉的 handle。
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// 這個東西本身加上資料夾裡的每一層，上層在前，最多 `limit` 個。不跟著捷徑資料夾（junction、symlink）
/// 跑出去：跟著跑的話會搶到、刪到不相干的地方。回傳的路徑都帶 `\\?\`。
pub fn walk(target: &Path, limit: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![long(target)];
    while let Some(p) = stack.pop() {
        if out.len() >= limit {
            log!("eat: stopped looking after {limit} items");
            break;
        }
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        let attrs = meta.file_attributes();
        let is_dir = attrs & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
        let is_link = attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0;
        if is_dir && !is_link {
            if let Ok(entries) = std::fs::read_dir(&p) {
                stack.extend(entries.flatten().map(|e| e.path()));
            }
        }
        out.push(p);
    }
    out
}

#[repr(C)]
struct IoStatus {
    status: isize,
    info: usize,
}

/// 只為了問它的事打開（不讀不寫、不擋別人；資料夾、捷徑資料夾本身也打得開）。
fn open_to_ask(path: &Path) -> Option<Owned> {
    let name = long_path(path);
    unsafe {
        CreateFileW(
            PCWSTR(name.as_ptr()),
            FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
    }
    .ok()
    .map(Owned)
}

/// 開著的東西在磁碟上的真正路徑：短檔名（`RUNNER~1`）展開成長的、`subst` 的磁碟代號換成真的那顆。
fn final_name(h: HANDLE) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let mut n = unsafe { GetFinalPathNameByHandleW(h, &mut buf, FILE_NAME_NORMALIZED) } as usize;
    if n >= buf.len() {
        buf.resize(n + 1, 0);
        n = unsafe { GetFinalPathNameByHandleW(h, &mut buf, FILE_NAME_NORMALIZED) } as usize;
    }
    (n != 0 && n < buf.len()).then(|| String::from_utf16_lossy(&buf[..n]))
}

/// 拿來跟程式手上的檔案比的寫法：兩邊都要走 `final_name`，同一個東西的寫法不只一種。
fn real_path(path: &Path) -> String {
    let real = open_to_ask(path).and_then(|h| final_name(h.0));
    comparable(real.as_deref().map_or(path, Path::new))
}

/// 哪些程式開著這個東西（不含柚伴自己：問的時候自己也開著它）。
fn pids_using(path: &Path) -> Vec<u32> {
    windows::core::link!("ntdll.dll" "system" fn NtQueryInformationFile(file : HANDLE, io : *mut IoStatus, buf : *mut c_void, len : u32, class : u32) -> i32);
    let Some(h) = open_to_ask(path) else {
        return Vec::new();
    };
    let me = unsafe { GetCurrentProcessId() };
    let mut buf = vec![0usize; 512];
    loop {
        let mut io = IoStatus { status: 0, info: 0 };
        let status = unsafe {
            NtQueryInformationFile(
                h.0,
                &mut io,
                buf.as_mut_ptr().cast(),
                (buf.len() * size_of::<usize>()) as u32,
                FILE_PROCESS_IDS_USING_FILE,
            )
        };
        if status == STATUS_INFO_LENGTH_MISMATCH && buf.len() < 1 << 16 {
            buf.resize(buf.len() * 4, 0);
            continue;
        }
        if status != 0 {
            return Vec::new();
        }
        // 第一格的低 32 位是幾個，接著每格一個程序編號。
        let n = (buf[0] as u32) as usize;
        return buf
            .iter()
            .skip(1)
            .take(n.min(buf.len() - 1))
            .map(|&pid| pid as u32)
            .filter(|&pid| pid != me)
            .collect();
    }
}

/// 系統裡一個 handle（`SYSTEM_HANDLE_TABLE_ENTRY_INFO_EX`）。
#[repr(C)]
#[derive(Clone, Copy)]
struct RawEntry {
    object: usize,
    pid: usize,
    handle: usize,
    access: u32,
    creator: u16,
    type_index: u16,
    attributes: u32,
    reserved: u32,
}

#[derive(Clone, Copy)]
struct Entry {
    pid: u32,
    handle: usize,
    access: u32,
}

/// 這幾支程式手上所有的檔案類 handle。認「檔案」這一型：自己開一個檔案，看它在表裡是第幾型。
fn file_handles(pids: &BTreeSet<u32>) -> Vec<Entry> {
    windows::core::link!("ntdll.dll" "system" fn NtQuerySystemInformation(class : u32, buf : *mut c_void, len : u32, ret : *mut u32) -> i32);
    let Ok(exe) = std::env::current_exe() else {
        return Vec::new();
    };
    let Ok(probe) = std::fs::File::open(&exe) else {
        return Vec::new();
    };
    let probe_handle = std::os::windows::io::AsRawHandle::as_raw_handle(&probe) as usize;
    let me = unsafe { GetCurrentProcessId() } as usize;
    let mut buf: Vec<usize> = vec![0; 1 << 17];
    loop {
        let mut needed = 0u32;
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_EXTENDED_HANDLE_INFORMATION,
                buf.as_mut_ptr().cast(),
                (buf.len() * size_of::<usize>()) as u32,
                &mut needed,
            )
        };
        if status == STATUS_INFO_LENGTH_MISMATCH && buf.len() < 1 << 26 {
            let want = (needed as usize / size_of::<usize>()).max(buf.len() * 2);
            buf.resize(want + (1 << 12), 0);
            continue;
        }
        if status != 0 {
            log!("eat: handle table not readable ({status:#x})");
            return Vec::new();
        }
        break;
    }
    // 開頭兩格：幾個、保留；後面一個接一個 `RawEntry`。
    let count = buf[0];
    let entries = unsafe {
        let first = buf.as_ptr().add(2).cast::<RawEntry>();
        let room = (buf.len() - 2) * size_of::<usize>() / size_of::<RawEntry>();
        std::slice::from_raw_parts(first, count.min(room))
    };
    let Some(file_type) = entries
        .iter()
        .find(|e| e.pid == me && e.handle == probe_handle)
        .map(|e| e.type_index)
    else {
        log!("eat: could not tell which handles are files");
        return Vec::new();
    };
    drop(probe);
    entries
        .iter()
        .filter(|e| e.type_index == file_type && pids.contains(&(e.pid as u32)))
        .map(|e| Entry {
            pid: e.pid as u32,
            handle: e.handle,
            access: e.access,
        })
        .collect()
}

/// 問一個 handle 是哪個檔案。在另一條執行緒問：同步模式的管線一問就卡住，逾時就放掉那條執行緒、換一條新的。
struct Asker {
    jobs: mpsc::Sender<usize>,
    answers: mpsc::Receiver<Option<(String, bool)>>,
}

/// 問的結果。`Stuck`：那條執行緒卡住了，handle 還在它手上，不能關。
enum Answer {
    File(String, bool),
    NotAFile,
    Stuck,
}

impl Asker {
    fn new() -> Self {
        let (jobs, inbox) = mpsc::channel::<usize>();
        let (outbox, answers) = mpsc::channel();
        std::thread::spawn(move || {
            for h in inbox {
                if outbox.send(describe(HANDLE(h as *mut c_void))).is_err() {
                    return;
                }
            }
        });
        Self { jobs, answers }
    }

    fn ask(&mut self, h: HANDLE) -> Answer {
        if self.jobs.send(h.0 as usize).is_err() {
            *self = Asker::new();
            return Answer::NotAFile;
        }
        match self.answers.recv_timeout(ASK_TIMEOUT) {
            Ok(Some((path, dir))) => Answer::File(path, dir),
            Ok(None) => Answer::NotAFile,
            Err(_) => {
                *self = Asker::new();
                Answer::Stuck
            }
        }
    }
}

/// 磁碟上的檔案才回答（路徑、是不是資料夾）；管線、主控台這些不算。
fn describe(h: HANDLE) -> Option<(String, bool)> {
    unsafe {
        if GetFileType(h) != FILE_TYPE_DISK {
            return None;
        }
        let name = final_name(h)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        let dir = GetFileInformationByHandle(h, &mut info).is_ok()
            && info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
        Some((name, dir))
    }
}

/// 一支程式的樣子。
struct Process {
    name: String,
    /// 執行檔的完整路徑（看不到就沒有）。
    image: Option<PathBuf>,
    /// 一般權限碰得到：拿得走它的檔案、結束得了它。
    handle: Option<Owned>,
    critical: bool,
    has_window: bool,
}

/// 程序編號 → 執行檔名（連系統管理員、系統的程式都看得到名字）。
fn exe_names() -> BTreeMap<u32, String> {
    let mut names = BTreeMap::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return names;
        };
        let snap = Owned(snap);
        let mut e = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap.0, &mut e).is_ok();
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            names.insert(
                e.th32ProcessID,
                String::from_utf16_lossy(&e.szExeFile[..len]),
            );
            ok = Process32NextW(snap.0, &mut e).is_ok();
        }
    }
    names
}

/// 有自己視窗的程式（看得到、不是別的視窗的附屬）：程序編號 → 視窗與標題。
fn top_windows() -> BTreeMap<u32, Vec<(isize, String)>> {
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            let found = &mut *(lparam.0 as *mut BTreeMap<u32, Vec<(isize, String)>>);
            let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
            if IsWindowVisible(hwnd).as_bool() && !owned {
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                let mut buf = [0u16; 512];
                let n = GetWindowTextW(hwnd, &mut buf) as usize;
                found
                    .entry(pid)
                    .or_default()
                    .push((hwnd.0 as isize, String::from_utf16_lossy(&buf[..n])));
            }
        }
        BOOL(1)
    }
    let mut found: BTreeMap<u32, Vec<(isize, String)>> = BTreeMap::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut found as *mut _ as isize));
    }
    found
}

fn process(
    pid: u32,
    exe: Option<&String>,
    windows: &BTreeMap<u32, Vec<(isize, String)>>,
) -> Process {
    let exe_name = exe.cloned().unwrap_or_default();
    let critical =
        SYSTEM_PIDS.contains(&pid) || CRITICAL.contains(&exe_name.to_lowercase().as_str());
    let image = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .ok()
        .map(Owned)
        .and_then(|h| image_path(h.0));
    let handle = unsafe {
        OpenProcess(
            PROCESS_DUP_HANDLE
                | PROCESS_TERMINATE
                | PROCESS_SYNCHRONIZE
                | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        )
    }
    .ok()
    .map(Owned);
    let name = image
        .as_deref()
        .and_then(description)
        .or_else(|| {
            Path::new(&exe_name)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| SYSTEM_NAME.to_owned());
    Process {
        name,
        image,
        handle,
        critical,
        has_window: windows.contains_key(&pid),
    }
}

fn image_path(h: HANDLE) -> Option<PathBuf> {
    let mut buf = vec![0u16; 32768];
    let mut len = buf.len() as u32;
    unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }
        .ok()?;
    Some(PathBuf::from(String::from_utf16_lossy(
        &buf[..len as usize],
    )))
}

/// 執行檔的「檔案描述」（工作管理員顯示的那個名字，例如「Microsoft Word」）。
fn description(image: &Path) -> Option<String> {
    let name: Vec<u16> = image.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(name.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(PCWSTR(name.as_ptr()), None, size, data.as_mut_ptr().cast()).ok()?;
        let mut ptr: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        if !VerQueryValueW(
            data.as_ptr().cast(),
            w!("\\VarFileInfo\\Translation"),
            &mut ptr,
            &mut len,
        )
        .as_bool()
            || len < 4
        {
            return None;
        }
        let lang = *(ptr as *const u16);
        let codepage = *(ptr as *const u16).add(1);
        let key = wide(&format!(
            "\\StringFileInfo\\{lang:04x}{codepage:04x}\\FileDescription"
        ));
        if !VerQueryValueW(
            data.as_ptr().cast(),
            PCWSTR(key.as_ptr()),
            &mut ptr,
            &mut len,
        )
        .as_bool()
            || len == 0
        {
            return None;
        }
        let text = std::slice::from_raw_parts(ptr as *const u16, len as usize);
        let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
        Some(String::from_utf16_lossy(&text[..end]).trim().to_owned()).filter(|s| !s.is_empty())
    }
}

/// 一支程式手上、在要吃的東西裡面的一個 handle。
struct Grabbed {
    target: usize,
    handle: usize,
    writing: bool,
}

/// 掃完的結果：每個要吃的東西被誰咬住，以及搶的時候要用的東西。
pub struct Scan {
    /// 跟掃的那些東西一一對應。
    pub holders: Vec<Vec<Holder>>,
    processes: BTreeMap<u32, Process>,
    grabbed: BTreeMap<u32, Vec<Grabbed>>,
    /// 程式 → 它咬住的那幾個東西（等它放開時只看這幾個）。
    held: BTreeMap<u32, Vec<PathBuf>>,
    windows: BTreeMap<u32, Vec<(isize, String)>>,
}

/// 看看這些東西被誰咬住。
pub fn scan(targets: &[PathBuf]) -> Scan {
    let started = Instant::now();
    let mut by_target: Vec<BTreeSet<u32>> = Vec::new();
    let mut held: BTreeMap<u32, Vec<PathBuf>> = BTreeMap::new();
    for t in targets {
        let items = walk(t, WALK_LIMIT);
        let mut pids = BTreeSet::new();
        for item in items {
            for pid in pids_using(&item) {
                pids.insert(pid);
                held.entry(pid).or_default().push(item.clone());
            }
        }
        by_target.push(pids);
    }
    let all: BTreeSet<u32> = by_target.iter().flatten().copied().collect();
    let names = exe_names();
    let windows = top_windows();
    let processes: BTreeMap<u32, Process> = all
        .iter()
        .map(|&pid| (pid, process(pid, names.get(&pid), &windows)))
        .collect();
    let wanted: Vec<String> = targets.iter().map(|t| real_path(t)).collect();
    let mut grabbed: BTreeMap<u32, Vec<Grabbed>> = BTreeMap::new();
    let mut asker = Asker::new();
    let reachable: BTreeSet<u32> = processes
        .iter()
        .filter(|(_, p)| p.handle.is_some())
        .map(|(&pid, _)| pid)
        .collect();
    for e in file_handles(&reachable) {
        let Some(owner) = processes.get(&e.pid).and_then(|p| p.handle.as_ref()) else {
            continue;
        };
        let mut copy = HANDLE::default();
        let copied = unsafe {
            DuplicateHandle(
                owner.0,
                HANDLE(e.handle as *mut c_void),
                GetCurrentProcess(),
                &mut copy,
                0,
                false,
                DUPLICATE_SAME_ACCESS,
            )
        };
        if copied.is_err() {
            continue;
        }
        let (path, dir) = match asker.ask(copy) {
            Answer::File(path, dir) => (path, dir),
            Answer::NotAFile => {
                drop(Owned(copy));
                continue;
            }
            // 卡住的那條執行緒還拿著它，不關。
            Answer::Stuck => continue,
        };
        drop(Owned(copy));
        let path = comparable(Path::new(&path));
        if let Some(target) = wanted.iter().position(|t| inside_or_same(&path, t)) {
            grabbed.entry(e.pid).or_default().push(Grabbed {
                target,
                handle: e.handle,
                writing: !dir && e.access & WRITE_ACCESS != 0,
            });
        }
    }
    let holders = by_target
        .iter()
        .enumerate()
        .map(|(i, pids)| {
            pids.iter()
                .map(|&pid| {
                    let p = &processes[&pid];
                    let mine: Vec<&Grabbed> = grabbed
                        .get(&pid)
                        .map(|g| g.iter().filter(|g| g.target == i).collect())
                        .unwrap_or_default();
                    let runs_from_here = p
                        .image
                        .as_deref()
                        .is_some_and(|img| inside_or_same(&real_path(img), &wanted[i]));
                    // 看得到手上的檔案卻一個都不在這裡面 = 咬住的是載入的元件（程式在跑）。
                    // 碰不到的程式看不到手上有什麼，照最常見的「開著看」講，反正要跳「是否允許」才搶。
                    let grip = if runs_from_here {
                        Grip::Running
                    } else if mine.iter().any(|g| g.writing) {
                        Grip::Writing
                    } else if !mine.is_empty() || p.handle.is_none() {
                        Grip::Reading
                    } else {
                        Grip::Running
                    };
                    Holder {
                        pid,
                        name: p.name.clone(),
                        grip,
                        out_of_reach: p.handle.is_none(),
                        has_window: p.has_window,
                        critical: p.critical,
                    }
                })
                .collect()
        })
        .collect();
    log!(
        "eat: scanned {} item(s) in {:.1}s, {} holder(s)",
        targets.len(),
        started.elapsed().as_secs_f32(),
        all.len()
    );
    Scan {
        holders,
        processes,
        grabbed,
        held,
        windows,
    }
}

impl Scan {
    /// 這次搶不搶得動：有碰不到的程式要跳「是否允許」，有 Windows 核心程式就怎樣都不行。
    pub fn out_of_reach(&self) -> bool {
        self.holders.iter().flatten().any(|h| h.out_of_reach)
    }

    /// 搶過來：開著看的拿走它手上的檔案；其他的請它關掉（有視窗）或結束它（沒視窗）。
    /// Windows 核心程式不碰。回傳請它關掉、要等它放開的程式。
    pub fn release(&self) -> Vec<Holder> {
        let mut waiting: Vec<Holder> = Vec::new();
        let mut done: BTreeSet<u32> = BTreeSet::new();
        for h in self.holders.iter().flatten() {
            if h.critical || h.out_of_reach || !done.insert(h.pid) {
                continue;
            }
            let Some(p) = self.processes.get(&h.pid) else {
                continue;
            };
            let Some(owner) = p.handle.as_ref() else {
                continue;
            };
            let must_close = self
                .holders
                .iter()
                .flatten()
                .any(|o| o.pid == h.pid && o.must_close());
            if !must_close {
                for g in self.grabbed.get(&h.pid).into_iter().flatten() {
                    let closed = unsafe {
                        DuplicateHandle(
                            owner.0,
                            HANDLE(g.handle as *mut c_void),
                            HANDLE::default(),
                            std::ptr::null_mut(),
                            0,
                            false,
                            DUPLICATE_CLOSE_SOURCE,
                        )
                    };
                    log!(
                        "eat: took a file away from {} (pid {}): {}",
                        h.name,
                        h.pid,
                        if closed.is_ok() { "ok" } else { "failed" }
                    );
                }
            } else if h.has_window {
                self.ask_to_close(h.pid);
                log!("eat: asked {} (pid {}) to close", h.name, h.pid);
                waiting.push(h.clone());
            } else {
                let ended = unsafe { TerminateProcess(owner.0, 1) }.is_ok();
                unsafe {
                    WaitForSingleObject(owner.0, TERMINATE_WAIT_MS);
                }
                log!(
                    "eat: ended {} (pid {}): {}",
                    h.name,
                    h.pid,
                    if ended { "ok" } else { "failed" }
                );
            }
        }
        waiting
    }

    /// 幫它按 ✕：標題寫著要吃的那個檔案的視窗（同一支程式開著好幾份文件時只關那一份），
    /// 都沒有寫的話就是它全部的視窗。
    fn ask_to_close(&self, pid: u32) {
        let Some(list) = self.windows.get(&pid) else {
            return;
        };
        let stems: Vec<String> = self
            .held
            .get(&pid)
            .into_iter()
            .flatten()
            .filter_map(|p| p.file_stem())
            .map(|s| s.to_string_lossy().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let named: Vec<isize> = list
            .iter()
            .filter(|(_, title)| {
                let title = title.to_lowercase();
                stems.iter().any(|s| title.contains(s))
            })
            .map(|(h, _)| *h)
            .collect();
        let targets = if named.is_empty() {
            list.iter().map(|(h, _)| *h).collect()
        } else {
            named
        };
        for hwnd in targets {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd as *mut c_void)),
                    WM_CLOSE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    /// 等請它關掉的程式放開（它可能在問要不要存檔）。回傳還沒放開的。
    pub fn wait_released(&self, waiting: &[Holder]) -> Vec<Holder> {
        let deadline = Instant::now() + CLOSE_WAIT;
        let mut left: Vec<Holder> = waiting.to_vec();
        while !left.is_empty() && Instant::now() < deadline {
            std::thread::sleep(CLOSE_POLL);
            left.retain(|h| {
                self.held
                    .get(&h.pid)
                    .into_iter()
                    .flatten()
                    .any(|p| pids_using(p).contains(&h.pid))
            });
        }
        left
    }
}

/// 系統管理員身分的小幫手用：打開「偵錯程式」「取得擁有權」這些權限，才碰得到別人的程式與檔案。
pub fn enable_privileges(names: &[&str]) {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .is_err()
        {
            return;
        }
        let token = Owned(token);
        for name in names {
            let mut luid = LUID::default();
            let wname = wide(name);
            if LookupPrivilegeValueW(None, PCWSTR(wname.as_ptr()), &mut luid).is_err() {
                continue;
            }
            let mut tp = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                ..Default::default()
            };
            tp.Privileges[0].Luid = luid;
            tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
            let _ = AdjustTokenPrivileges(token.0, false, Some(&tp), 0, None, None);
        }
    }
}

/// 路徑長度（字元數）到這裡以上，資源回收筒與檔案總管就處理不了。
pub const SHELL_PATH_LIMIT: usize = MAX_PATH as usize - 1;

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Command, Stdio};

    struct Kill(Child);
    impl Drop for Kill {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("youban-eat-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 叫 PowerShell 開著這個檔案要寫（不跟別人共用），等它真的開了才回來。
    fn hold_for_writing(file: &Path) -> Kill {
        /// 平常三秒內就開了；忙碌的 CI 機器上光是 PowerShell 啟動就可能超過十秒。
        const HOLD_TIMEOUT: Duration = Duration::from_secs(60);
        let script = format!(
            "$s=[IO.File]::Open('{}','Open','ReadWrite','None'); Start-Sleep 300",
            file.display()
        );
        let mut ps = Kill(
            Command::new("powershell.exe")
                .args(["-NoProfile", "-Command", &script])
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let started = Instant::now();
        while !pids_using(file).contains(&ps.0.id()) {
            if let Some(status) = ps.0.try_wait().unwrap() {
                panic!("PowerShell ended without holding the file: {status}");
            }
            assert!(
                started.elapsed() < HOLD_TIMEOUT,
                "PowerShell did not open the file within {HOLD_TIMEOUT:?}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        ps
    }

    /// 終端機站在資料夾裡：找得到它、看得出只是開著看、搶過來之後資料夾刪得掉、終端機還活著。
    #[test]
    fn a_terminal_standing_in_a_folder_is_found_and_let_go() {
        let dir = scratch("cwd");
        let inside = dir.join("inside");
        std::fs::create_dir(&inside).unwrap();
        let mut cmd = Kill(
            Command::new("cmd.exe")
                .arg("/k")
                .current_dir(&inside)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        );
        std::thread::sleep(Duration::from_millis(500));
        assert!(
            std::fs::remove_dir(&inside).is_err(),
            "held by the terminal"
        );
        let scan = scan(&[inside.clone()]);
        let holders = &scan.holders[0];
        assert_eq!(
            holders.len(),
            1,
            "{:?}",
            holders.iter().map(|h| &h.name).collect::<Vec<_>>()
        );
        assert_eq!(holders[0].pid, cmd.0.id());
        assert_eq!(holders[0].grip, Grip::Reading);
        assert!(!holders[0].out_of_reach);
        assert!(scan.release().is_empty(), "nothing to wait for");
        std::fs::remove_dir(&inside).expect("let go");
        assert!(
            cmd.0.try_wait().unwrap().is_none(),
            "the terminal keeps running"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_dropped_through_another_spelling_of_its_folder_is_still_recognized() {
        // 程式手上的檔案路徑是磁碟上的真正路徑；拖過來的可能是捷徑資料夾、短檔名、subst 的磁碟代號。
        let dir = scratch("alias");
        let real = dir.join("real");
        std::fs::create_dir_all(&real).unwrap();
        let file = real.join("doc.txt");
        std::fs::write(&file, "x").unwrap();
        let alias = dir.join("alias");
        let made = Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&alias)
            .arg(&real)
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(made.success());
        let ps = hold_for_writing(&file);
        let through = alias.join("doc.txt");
        let scan = scan(&[through]);
        let grips: Vec<Grip> = scan.holders[0].iter().map(|h| h.grip).collect();
        drop(ps);
        std::thread::sleep(Duration::from_millis(300));
        let _ = std::fs::remove_dir(&alias);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(grips, [Grip::Writing]);
    }

    /// 開著要寫的檔案：看得出是寫，不會被當成可以直接搶的。
    #[test]
    fn a_file_open_for_writing_is_marked_writing() {
        let dir = scratch("write");
        let file = dir.join("doc.txt");
        std::fs::write(&file, "x").unwrap();
        let ps = hold_for_writing(&file);
        let scan = scan(&[dir.clone()]);
        let holders = &scan.holders[0];
        assert_eq!(holders.len(), 1);
        assert_eq!(holders[0].grip, Grip::Writing);
        assert!(holders[0].must_close());
        drop(ps);
        std::thread::sleep(Duration::from_millis(300));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn long_paths_get_the_prefix_once() {
        let s = |p: &str| {
            String::from_utf16_lossy(&long_path(Path::new(p)))
                .trim_end_matches('\0')
                .to_owned()
        };
        assert_eq!(s(r"C:\a"), r"\\?\C:\a");
        assert_eq!(s(r"\\?\C:\a"), r"\\?\C:\a");
        assert_eq!(s(r"\\srv\share\a"), r"\\?\UNC\srv\share\a");
    }
}
