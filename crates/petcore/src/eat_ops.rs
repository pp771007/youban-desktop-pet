//! 吃檔案碰到檔案的那幾步：丟進資源回收筒（跟檔案總管同一套，Ctrl+Z 也還得回來）、
//! 沒有回收筒時直接刪掉、吐回來、排到下次開機刪、系統管理員身分時取得擁有權。

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::HashSet;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use windows::Win32::Foundation::{ERROR_SUCCESS, HLOCAL, HWND, LocalFree};
use windows::Win32::Security::Authorization::{
    EXPLICIT_ACCESS_W, SE_FILE_OBJECT, SET_ACCESS, SetEntriesInAclW, SetNamedSecurityInfoW,
    TRUSTEE_IS_GROUP, TRUSTEE_IS_SID, TRUSTEE_W,
};
use windows::Win32::Security::{
    ACL, CreateWellKnownSid, DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, PSID, SUB_CONTAINERS_AND_OBJECTS_INHERIT,
    WinBuiltinAdministratorsSid,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ALL_ACCESS, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW,
    MOVE_FILE_FLAGS, MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::{
    COPYENGINE_E_USER_CANCELLED, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOCONFIRMMKDIR,
    FOF_NOERRORUI, FOF_WANTNUKEWARNING, FOFX_ADDUNDORECORD, FOFX_RECYCLEONDELETE, FileOperation,
    IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem,
    SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::core::{HRESULT, PCWSTR, Ref, implement};

use crate::eat::{Eaten, Fences, Forbidden, Restored, comparable};
use crate::eat_locks::{SHELL_PATH_LIMIT, WALK_LIMIT, exists, long, long_path, walk};
use crate::log;

/// Windows 不讓檔案總管處理的檔名（`CON`、`nul.txt`、結尾是點或空白）：Linux 工具、WSL 常做出這種檔。
const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];
/// 回收筒裡一個東西是一對檔案：`$R` 開頭的是東西本身，同一串號碼的 `$I` 記著它是從哪裡丟進來的。
const BIN_ITEM_PREFIX: &str = "$R";
const BIN_INFO_PREFIX: &str = "$I";
/// `GetDriveTypeW` 的回傳值（這版 `windows` 沒有提供常數）：本機硬碟、網路磁碟。
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;

fn is_weird_name(path: &Path) -> bool {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return false;
    };
    if name.ends_with('.') || name.ends_with(' ') {
        return true;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_lowercase();
    RESERVED.contains(&stem.as_str())
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.as_bytes()[3].is_ascii_digit())
}

fn move_file(from: &Path, to: &Path) -> windows::core::Result<()> {
    let (from, to) = (long_path(from), long_path(to));
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVE_FILE_FLAGS::default(),
        )
    }
}

/// 怪檔名換成檔案總管處理得了的名字（同一個資料夾、前面加底線、去掉結尾的點與空白），回傳新路徑。
fn plain_name(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let base = format!("_{}", name.trim_end_matches(['.', ' ']));
    let parent = path.parent()?;
    let mut candidate = parent.join(&base);
    let mut n = 1;
    while exists(&candidate) {
        candidate = parent.join(format!("{base}_{n}"));
        n += 1;
    }
    move_file(path, &candidate).ok()?;
    log!(
        "eat: renamed a name Windows can't handle: {}",
        candidate.display()
    );
    Some(candidate)
}

fn drive_type(path: &Path) -> Option<u32> {
    let s = comparable(path);
    let drive = s.get(..2).filter(|d| d.ends_with(':'))?;
    let root: Vec<u16> = format!("{drive}\\").encode_utf16().chain(Some(0)).collect();
    Some(unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) })
}

/// 這個東西所在的磁碟有沒有資源回收筒：本機硬碟有；網路磁碟、隨身碟沒有（刪了就沒了）。
pub fn has_bin(path: &Path) -> bool {
    drive_type(path) == Some(DRIVE_FIXED)
}

/// 網路上的東西（別台電腦開著的話，這台搶不到）。
pub fn is_remote(path: &Path) -> bool {
    comparable(path).starts_with(r"\\") || drive_type(path) == Some(DRIVE_REMOTE)
}

/// 每個東西刪的結果。
pub enum Outcome {
    /// 吃掉了；在回收筒裡的位置（`None` = 直接刪掉了）。
    Eaten(Option<PathBuf>),
    /// 路徑太長，回收筒裝不下，又還沒問過可以直接刪。
    TooDeep,
    /// Windows 自己問「要永久刪除嗎」，使用者按了不要。
    Kept,
    Failed,
}

/// 這個東西或它裡面有沒有路徑長到檔案總管（回收筒）處理不了的。資料夾大到看不完的，交給 Windows 自己問。
fn too_deep(path: &Path) -> bool {
    walk(path, WALK_LIMIT).iter().any(|p| {
        let s = p.as_os_str().to_string_lossy();
        let plain = match s.strip_prefix(r"\\?\UNC\") {
            Some(unc) => unc.len() + 2,
            None => s.strip_prefix(r"\\?\").map_or(s.len(), str::len),
        };
        plain >= SHELL_PATH_LIMIT
    })
}

/// 刪掉這些東西，跟 `paths` 一一對應。有回收筒的丟回收筒；沒有回收筒的、路徑太長的，
/// `permanent`（問過「吐不回來」）才直接刪。
/// `owner`：Windows 自己跳的框（太大裝不進回收筒、進度）掛在這個視窗上。
pub fn delete(paths: &[PathBuf], permanent: bool, owner: isize) -> Vec<Outcome> {
    let mut decided: Vec<Option<Outcome>> = Vec::new();
    let mut recycle: Vec<PathBuf> = Vec::new();
    let mut destroy: Vec<PathBuf> = Vec::new();
    let mut shell_order: Vec<PathBuf> = Vec::new();
    for p in paths {
        let p = if is_weird_name(p) {
            plain_name(p).unwrap_or_else(|| p.clone())
        } else {
            p.clone()
        };
        if too_deep(&p) {
            decided.push(Some(if !permanent {
                Outcome::TooDeep
            } else if remove_for_good(&p) {
                Outcome::Eaten(None)
            } else {
                Outcome::Failed
            }));
        } else if has_bin(&p) {
            decided.push(None);
            recycle.push(p.clone());
            shell_order.push(p);
        } else if permanent {
            decided.push(None);
            destroy.push(p.clone());
            shell_order.push(p);
        } else {
            decided.push(Some(Outcome::Failed));
        }
    }
    let mut seen = Seen::default();
    for (group, to_bin) in [(&recycle, true), (&destroy, false)] {
        if group.is_empty() {
            continue;
        }
        match run_file_operation(group, to_bin, owner) {
            Ok(s) => seen.merge(s),
            Err(e) => log!("eat: file operation failed to start: {e}"),
        }
    }
    let mut shell = shell_order.into_iter();
    decided
        .into_iter()
        .map(|d| {
            d.unwrap_or_else(|| {
                let Some(p) = shell.next() else {
                    return Outcome::Failed;
                };
                // 以「還在不在」為準：Windows 的回報在整批有一個失敗時不可靠。
                let key = comparable(&p);
                if !exists(&p) {
                    Outcome::Eaten(seen.recycled.get(&key).cloned().flatten())
                } else if seen.cancelled.contains(&key) || seen.user_stopped() {
                    Outcome::Kept
                } else {
                    Outcome::Failed
                }
            })
        })
        .collect()
}

/// Windows 一路回報的：刪掉的東西在回收筒裡的位置、使用者在 Windows 的框裡按了不要的、整批停下來了沒有。
/// 路徑都是 `comparable` 的寫法。
#[derive(Default)]
struct Seen {
    recycled: HashMap<String, Option<PathBuf>>,
    cancelled: HashSet<String>,
    /// 整批停下來了：使用者在框裡按了取消，或是出錯（沒跳錯誤框時出錯也算）。
    aborted: bool,
}

impl Seen {
    /// 使用者在 Windows 的框裡按了取消，後面還沒輪到的也不做了（它們沒有各自的回報）。
    /// 只看 `aborted` 不夠：被拒絕存取之類的錯誤也會讓它成立。
    fn user_stopped(&self) -> bool {
        self.aborted && !self.cancelled.is_empty()
    }

    fn merge(&mut self, other: Seen) {
        self.recycled.extend(other.recycled);
        self.cancelled.extend(other.cancelled);
        self.aborted |= other.aborted;
    }
}

#[implement(IFileOperationProgressSink)]
struct Sink {
    seen: Rc<RefCell<Seen>>,
}

fn fs_path(item: &IShellItem) -> Option<PathBuf> {
    unsafe {
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

type Done = windows::core::Result<()>;

impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> Done {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Done {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Done {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Done {
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Done {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Done {
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Done {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Done {
        Ok(())
    }
    fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> Done {
        Ok(())
    }
    fn PostDeleteItem(
        &self,
        _: u32,
        item: Ref<IShellItem>,
        hr: HRESULT,
        created: Ref<IShellItem>,
    ) -> Done {
        if let Some(path) = item.as_ref().and_then(fs_path) {
            let mut seen = self.seen.borrow_mut();
            if hr == COPYENGINE_E_USER_CANCELLED {
                log!("eat: {} kept, the user said no", path.display());
                seen.cancelled.insert(comparable(&path));
            } else if hr.is_err() {
                log!("eat: {} not deleted ({hr})", path.display());
            } else {
                let recycled = created.as_ref().and_then(fs_path);
                seen.recycled.insert(comparable(&path), recycled);
            }
        }
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Done {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Done {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Done {
        Ok(())
    }
    fn ResetTimer(&self) -> Done {
        Ok(())
    }
    fn PauseTimer(&self) -> Done {
        Ok(())
    }
    fn ResumeTimer(&self) -> Done {
        Ok(())
    }
}

/// 檔案總管那一套刪法。呼叫的執行緒要先 `CoInitializeEx`（單執行緒模式：Windows 的框要在這條執行緒上跳）。
fn run_file_operation(
    paths: &[PathBuf],
    recycle: bool,
    owner: isize,
) -> windows::core::Result<Seen> {
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        // 不再問一次（柚伴問過了）、出錯不跳框（柚伴自己講）；太大裝不進回收筒時讓 Windows 問一聲，
        // 不會一聲不響就直接刪掉。丟回收筒的記進檔案總管的「復原」（在檔案總管按 Ctrl+Z 也還得回來）。
        let flags = if recycle {
            FOF_NOCONFIRMATION
                | FOF_NOERRORUI
                | FOF_NOCONFIRMMKDIR
                | FOF_ALLOWUNDO
                | FOF_WANTNUKEWARNING
                | FOFX_RECYCLEONDELETE
                | FOFX_ADDUNDORECORD
        } else {
            FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_NOCONFIRMMKDIR
        };
        op.SetOperationFlags(flags)?;
        if owner != 0 {
            let _ = op.SetOwnerWindow(HWND(owner as *mut _));
        }
        let seen = Rc::new(RefCell::new(Seen::default()));
        let sink: IFileOperationProgressSink = Sink { seen: seen.clone() }.into();
        let cookie = op.Advise(&sink)?;
        let mut queued = 0;
        for p in paths {
            let name: Vec<u16> = p
                .as_os_str()
                .to_string_lossy()
                .encode_utf16()
                .chain(Some(0))
                .collect();
            match SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(name.as_ptr()), None) {
                Ok(item) => {
                    op.DeleteItem(&item, None)?;
                    queued += 1;
                }
                Err(e) => log!("eat: can't hand {} to Windows: {e}", p.display()),
            }
        }
        if queued > 0 {
            if let Err(e) = op.PerformOperations() {
                log!("eat: file operation finished with {e}");
            }
        }
        let aborted = op.GetAnyOperationsAborted().is_ok_and(|b| b.as_bool());
        let _ = op.Unadvise(cookie);
        drop(sink);
        let mut seen = seen.take();
        seen.aborted = aborted;
        Ok(seen)
    }
}

/// 直接刪掉（回收筒處理不了的）：唯讀的先拿掉唯讀，不跟著捷徑資料夾跑出去。
fn remove_for_good(path: &Path) -> bool {
    let long = long(path);
    for p in &walk(path, usize::MAX) {
        let Ok(meta) = std::fs::symlink_metadata(p) else {
            continue;
        };
        if meta.file_attributes() & FILE_ATTRIBUTE_READONLY.0 != 0 {
            let mut perms = meta.permissions();
            #[allow(
                clippy::permissions_set_readonly_false,
                reason = "Windows 上只是拿掉唯讀屬性"
            )]
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(p, perms);
        }
    }
    let result = match std::fs::symlink_metadata(&long) {
        Ok(m) if m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 => {
            std::fs::remove_dir_all(&long)
        }
        Ok(m) if m.is_dir() => std::fs::remove_dir(&long),
        Ok(_) => std::fs::remove_file(&long),
        Err(e) => Err(e),
    };
    if let Err(e) = &result {
        log!("eat: could not delete {} for good: {e}", path.display());
    }
    result.is_ok()
}

/// 吐回來：從回收筒搬回被吃掉之前的位置，順手清掉回收筒裡跟它成對的那個小檔。
pub fn restore(items: &[Eaten]) -> Restored {
    let mut r = Restored::default();
    for e in items {
        let Some(recycled) = &e.recycled else {
            continue;
        };
        if !exists(recycled) {
            r.lost += 1;
            continue;
        }
        if exists(&e.original) {
            r.taken += 1;
            continue;
        }
        if let Some(parent) = e.original.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match move_file(recycled, &e.original) {
            Ok(()) => {
                if let Some(info) = bin_info(recycled) {
                    let _ = std::fs::remove_file(info);
                }
                log!("eat: spat back {}", e.original.display());
                r.returned.push(e.original.clone());
            }
            Err(err) => {
                log!("eat: could not spit back {}: {err}", e.original.display());
                r.lost += 1;
            }
        }
    }
    r
}

/// `$R123.txt` 旁邊跟它成對的 `$I123.txt`。
fn bin_info(recycled: &Path) -> Option<PathBuf> {
    let name = recycled.file_name()?.to_string_lossy().into_owned();
    let rest = name.strip_prefix(BIN_ITEM_PREFIX)?;
    Some(recycled.with_file_name(format!("{BIN_INFO_PREFIX}{rest}")))
}

/// 排到下次開機時刪（要系統管理員權限）。資料夾要裡面先空：裡面的先排、上層後排。
pub fn schedule_reboot(paths: &[PathBuf]) -> bool {
    let mut ok = true;
    for p in paths {
        for item in walk(p, usize::MAX).iter().rev() {
            let name = long_path(item);
            if let Err(e) = unsafe {
                MoveFileExW(
                    PCWSTR(name.as_ptr()),
                    PCWSTR::null(),
                    MOVEFILE_DELAY_UNTIL_REBOOT,
                )
            } {
                log!("eat: could not schedule {} for reboot: {e}", item.display());
                ok = false;
            }
        }
    }
    ok
}

/// 系統管理員身分時用：把擁有者換成「系統管理員」並給完整權限（Windows.old 這種連系統管理員都刪不了的）。
/// 要先打開 `SeTakeOwnershipPrivilege`、`SeRestorePrivilege`。
pub fn take_ownership(path: &Path) {
    const MAX_SID_BYTES: usize = 68;
    let mut sid = [0u8; MAX_SID_BYTES];
    let mut size = sid.len() as u32;
    let psid = PSID(sid.as_mut_ptr().cast());
    if unsafe { CreateWellKnownSid(WinBuiltinAdministratorsSid, None, Some(psid), &mut size) }
        .is_err()
    {
        return;
    }
    let access = EXPLICIT_ACCESS_W {
        grfAccessPermissions: FILE_ALL_ACCESS.0,
        grfAccessMode: SET_ACCESS,
        grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        Trustee: TRUSTEE_W {
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_GROUP,
            ptstrName: windows::core::PWSTR(psid.0.cast()),
            ..Default::default()
        },
    };
    let mut acl: *mut ACL = std::ptr::null_mut();
    if unsafe { SetEntriesInAclW(Some(&[access]), None, &mut acl) } != ERROR_SUCCESS {
        return;
    }
    let items = walk(path, usize::MAX);
    let mut failed = 0;
    for item in &items {
        let name = long_path(item);
        let owner = unsafe {
            SetNamedSecurityInfoW(
                PCWSTR(name.as_ptr()),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION,
                Some(psid),
                None,
                None,
                None,
            )
        };
        // 擁有者換不過去（沒有系統管理員權限）就不動權限：換成「只有系統管理員能碰」之後又刪不掉的話，
        // 使用者自己也打不開它了。
        if owner != ERROR_SUCCESS {
            failed += 1;
            continue;
        }
        let dacl = unsafe {
            SetNamedSecurityInfoW(
                PCWSTR(name.as_ptr()),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(acl),
                None,
            )
        };
        if dacl != ERROR_SUCCESS {
            failed += 1;
        }
    }
    unsafe {
        let _ = LocalFree(Some(HLOCAL(acl.cast())));
    }
    log!(
        "eat: took ownership of {} item(s), {failed} failed",
        items.len()
    );
}

/// 不能吃的地方：Windows、程式安裝的地方、使用者資料夾本身與桌面這些、柚伴自己的資料夾。
pub fn fences() -> Fences {
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_LocalAppData,
        FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_RoamingAppData,
        FOLDERID_SkyDrive, FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
    };
    let known = |id: &windows::core::GUID| -> Option<PathBuf> {
        unsafe {
            let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            s.map(PathBuf::from)
        }
    };
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let mut exact: Vec<PathBuf> = [
        &FOLDERID_Profile,
        &FOLDERID_Desktop,
        &FOLDERID_Documents,
        &FOLDERID_Downloads,
        &FOLDERID_Pictures,
        &FOLDERID_Music,
        &FOLDERID_Videos,
        &FOLDERID_RoamingAppData,
        &FOLDERID_LocalAppData,
        &FOLDERID_SkyDrive,
    ]
    .into_iter()
    .filter_map(known)
    .collect();
    exact.extend(
        [
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
            "ProgramData",
            "PUBLIC",
        ]
        .into_iter()
        .filter_map(env),
    );
    let mut trees: Vec<(PathBuf, Forbidden)> = env("SystemRoot")
        .into_iter()
        .map(|p| (p, Forbidden::System))
        .collect();
    trees.push((crate::paths::local_dir(), Forbidden::Mine));
    if let Some(app) = crate::paths::config_file().parent() {
        trees.push((app.to_owned(), Forbidden::Mine));
    }
    if let Some(install) = crate::paths::install_dir() {
        trees.push((install, Forbidden::Mine));
    }
    Fences { exact, trees }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spitting_back_skips_what_was_deleted_for_good() {
        let root = std::env::temp_dir().join(format!("youban-eat-restore-{}", std::process::id()));
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("$RABC123.txt"), "x").unwrap();
        std::fs::write(bin.join("$IABC123.txt"), "info").unwrap();
        let items = [
            Eaten {
                original: root.join("kept").join("a.txt"),
                recycled: Some(bin.join("$RABC123.txt")),
            },
            Eaten {
                original: root.join("deep"),
                recycled: None,
            },
        ];

        let r = restore(&items);
        let back = root.join("kept").join("a.txt").exists();
        let info_left = bin.join("$IABC123.txt").exists();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(
            r,
            Restored {
                returned: vec![root.join("kept").join("a.txt")],
                taken: 0,
                lost: 0
            }
        );
        assert!(back && !info_left);
    }

    #[test]
    fn a_short_folder_with_long_paths_inside_is_too_deep() {
        let root = std::env::temp_dir().join(format!("youban-eat-deep-{}", std::process::id()));
        let deep = (0..5).fold(root.join("short"), |p, i| {
            p.join(format!("{i}{}", "d".repeat(60)))
        });
        std::fs::create_dir_all(long(&deep)).unwrap();
        std::fs::write(long(&deep.join("x.txt")), "x").unwrap();
        std::fs::create_dir_all(root.join("shallow").join("a")).unwrap();

        let result = (
            too_deep(&root.join("short")),
            too_deep(&root.join("shallow")),
        );
        std::fs::remove_dir_all(long(&root)).unwrap();
        assert_eq!(result, (true, false));
    }

    #[test]
    fn weird_names_are_the_ones_explorer_cannot_delete() {
        for name in [
            "nul",
            "NUL.txt",
            "con",
            "com1.log",
            "LPT9",
            "trailing.",
            "space ",
        ] {
            assert!(is_weird_name(Path::new(name)), "{name}");
        }
        for name in ["null.txt", "console", "com.txt", "compute", "a.b"] {
            assert!(!is_weird_name(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn bin_info_sits_next_to_the_item() {
        assert_eq!(
            bin_info(Path::new(r"C:\$Recycle.Bin\S-1\$RAB12CD.txt")),
            Some(PathBuf::from(r"C:\$Recycle.Bin\S-1\$IAB12CD.txt"))
        );
        assert_eq!(bin_info(Path::new(r"C:\x\a.txt")), None);
    }
}
