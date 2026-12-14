//! 吃檔案的背景工作：吃、搶過來、用力咬、排到開機、吐回來。核心丟給背景執行緒跑（`app/eat_glue.rs`）。
//!
//! 用力咬、排到開機要系統管理員權限：柚伴不是系統管理員身分時，開一隻系統管理員身分的小幫手
//! （`Youban.exe --eat-force`／`--eat-reboot`，會跳 Windows 的「是否允許」），做完把結果寫進檔案交回來。
//! 要吃的路徑放在命令列上、不放檔案：放檔案的話，在「是否允許」跟小幫手讀檔之間可以被換掉。

use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{PCWSTR, w};

use crate::eat::{Eaten, Holder, Report, Restored, Stuck};
use crate::eat_locks::{self, enable_privileges};
use crate::eat_ops::{self, Outcome};
use crate::{elevation, log};

pub const FORCE_FLAG: &str = "--eat-force";
pub const REBOOT_FLAG: &str = "--eat-reboot";
/// 防毒軟體、搜尋索引常會剛好讀一下：失敗時先隔一下再試幾次，不打擾使用者。
const RETRIES: usize = 3;
const RETRY_DELAY: Duration = Duration::from_millis(500);
/// 小幫手的命令列不能超過這麼長（Windows 的上限是 32767 字元，留一點給執行檔路徑與其他參數）。
const MAX_HELPER_ARGS: usize = 30_000;
/// 系統管理員身分的小幫手要打開的權限：碰別人的程式、取得擁有權、不管權限設定讀寫。
const HELPER_PRIVILEGES: [&str; 4] = [
    "SeDebugPrivilege",
    "SeTakeOwnershipPrivilege",
    "SeRestorePrivilege",
    "SeBackupPrivilege",
];
const HELPER_OK: u32 = 0;

#[derive(Debug, Clone)]
pub enum Job {
    /// `permanent`：沒有回收筒、路徑太長的也直接刪（使用者看過「吐不回來」了）。
    Eat {
        paths: Vec<PathBuf>,
        permanent: bool,
    },
    /// 搶過來（或請它關掉）再吃。
    Unlock {
        paths: Vec<PathBuf>,
        permanent: bool,
    },
    Force {
        paths: Vec<PathBuf>,
        permanent: bool,
    },
    Reboot {
        paths: Vec<PathBuf>,
    },
    Restore {
        items: Vec<Eaten>,
    },
}

#[derive(Debug, Clone)]
pub enum Finished {
    /// 吃完一輪；`forced`：用系統管理員權限試過了。
    Ate {
        report: Report,
        forced: bool,
    },
    /// 請它關掉，等很久還沒放開。
    NotClosed(Vec<Holder>),
    /// 排進下次開機吃了沒；`paths` 是要吃的那些。
    Rebooted {
        ok: bool,
        paths: Vec<PathBuf>,
    },
    Restored(Restored),
    /// 跳了「是否允許」，使用者按了「否」。
    Declined,
}

/// 跑一件工作。`waiting`：請程式關掉、開始等它放開時呼叫（讓核心先講一聲）。
/// 呼叫的執行緒要先 `CoInitializeEx`（單執行緒模式）。
pub fn run(job: Job, owner: isize, waiting: &dyn Fn(Vec<Holder>)) -> Finished {
    match job {
        Job::Eat { paths, permanent } => Finished::Ate {
            report: eat(&paths, permanent, owner, false),
            forced: false,
        },
        Job::Unlock { paths, permanent } => unlock(&paths, permanent, owner, waiting),
        Job::Force { paths, permanent } => force(&paths, permanent, owner),
        Job::Reboot { paths } => reboot(&paths),
        Job::Restore { items } => Finished::Restored(eat_ops::restore(&items)),
    }
}

fn eat(paths: &[PathBuf], permanent: bool, owner: isize, forced: bool) -> Report {
    let mut report = Report::default();
    let (mut left, gone): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.iter().cloned().partition(|p| eat_locks::exists(p));
    report.gone = gone;
    let mut deep: Vec<PathBuf> = Vec::new();
    for attempt in 0..=RETRIES {
        if left.is_empty() {
            break;
        }
        if attempt > 0 {
            std::thread::sleep(RETRY_DELAY);
        }
        if forced && attempt == RETRIES {
            for p in &left {
                eat_ops::take_ownership(p);
            }
        }
        let outcomes = eat_ops::delete(&left, permanent, owner);
        let mut failed = Vec::new();
        for (p, o) in left.into_iter().zip(outcomes) {
            match o {
                Outcome::Eaten(recycled) => report.eaten.push(Eaten {
                    original: p,
                    recycled,
                }),
                Outcome::TooDeep => deep.push(p),
                // 不再試：再試一次 Windows 會再問一次。
                Outcome::Kept => report.declined = true,
                Outcome::Failed => failed.push(p),
            }
        }
        left = failed;
    }
    report
        .left
        .extend(deep.into_iter().map(|p| (p, Stuck::TooDeep)));
    if !left.is_empty() {
        if forced {
            report
                .left
                .extend(left.into_iter().map(|p| (p, Stuck::Hopeless)));
        } else {
            let scan = eat_locks::scan(&left);
            for (p, holders) in left.into_iter().zip(scan.holders) {
                let stuck = if !holders.is_empty() {
                    Stuck::Held(holders)
                } else if eat_ops::is_remote(&p) {
                    Stuck::Elsewhere
                } else {
                    Stuck::Tight
                };
                report.left.push((p, stuck));
            }
        }
    }
    log!(
        "eat: ate {}, gone {}, left {}",
        report.eaten.len(),
        report.gone.len(),
        report.left.len()
    );
    report
}

fn unlock(
    paths: &[PathBuf],
    permanent: bool,
    owner: isize,
    waiting: &dyn Fn(Vec<Holder>),
) -> Finished {
    let scan = eat_locks::scan(paths);
    if scan.out_of_reach() {
        return force(paths, permanent, owner);
    }
    let asked = scan.release();
    if !asked.is_empty() {
        waiting(asked.clone());
        let left = scan.wait_released(&asked);
        if !left.is_empty() {
            return Finished::NotClosed(left);
        }
    }
    Finished::Ate {
        report: eat(paths, permanent, owner, false),
        forced: false,
    }
}

/// 系統管理員身分做的那一份：搶過來（碰得到每一支程式）、還刪不掉就取得擁有權再刪。
fn force_here(paths: &[PathBuf], permanent: bool, owner: isize) -> Report {
    enable_privileges(&HELPER_PRIVILEGES);
    let scan = eat_locks::scan(paths);
    let asked = scan.release();
    if !asked.is_empty() {
        scan.wait_released(&asked);
    }
    eat(paths, permanent, owner, true)
}

fn force(paths: &[PathBuf], permanent: bool, owner: isize) -> Finished {
    if elevation::is_elevated() {
        return Finished::Ate {
            report: force_here(paths, permanent, owner),
            forced: true,
        };
    }
    let mut args = vec![if permanent { "1" } else { "0" }.to_owned()];
    args.extend(paths.iter().map(|p| p.display().to_string()));
    match helper(FORCE_FLAG, &args) {
        Helper::Declined => Finished::Declined,
        Helper::Failed => Finished::Ate {
            report: Report {
                left: paths.iter().map(|p| (p.clone(), Stuck::Hopeless)).collect(),
                ..Report::default()
            },
            forced: true,
        },
        Helper::Done(out) => match serde_json::from_str::<Report>(&out) {
            Ok(report) => Finished::Ate {
                report,
                forced: true,
            },
            Err(e) => {
                log!("eat: helper's report unreadable: {e}");
                Finished::Ate {
                    report: Report {
                        left: paths.iter().map(|p| (p.clone(), Stuck::Hopeless)).collect(),
                        ..Report::default()
                    },
                    forced: true,
                }
            }
        },
    }
}

fn reboot(paths: &[PathBuf]) -> Finished {
    if elevation::is_elevated() {
        enable_privileges(&HELPER_PRIVILEGES);
        return Finished::Rebooted {
            ok: eat_ops::schedule_reboot(paths),
            paths: paths.to_vec(),
        };
    }
    let args: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
    let ok = match helper(REBOOT_FLAG, &args) {
        Helper::Declined => return Finished::Declined,
        Helper::Failed => false,
        Helper::Done(_) => true,
    };
    Finished::Rebooted {
        ok,
        paths: paths.to_vec(),
    }
}

enum Helper {
    Done(String),
    Failed,
    Declined,
}

static HELPER_RUNS: AtomicU32 = AtomicU32::new(0);

/// 開一隻系統管理員身分的小幫手做 `flag` 那件事，等它做完，讀它寫的結果。
fn helper(flag: &str, args: &[String]) -> Helper {
    let Ok(exe) = std::env::current_exe() else {
        return Helper::Failed;
    };
    let run = HELPER_RUNS.fetch_add(1, Ordering::Relaxed);
    let out = std::env::temp_dir().join(format!("youban-eat-{}-{run}.json", std::process::id()));
    let _ = std::fs::remove_file(&out);
    let mut all = vec![flag.to_owned(), out.display().to_string()];
    all.extend(args.iter().cloned());
    let params = all.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ");
    if params.len() > MAX_HELPER_ARGS {
        log!("eat: too many paths for the helper's command line");
        return Helper::Failed;
    }
    let file: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let params_w: Vec<u16> = params.encode_utf16().chain(Some(0)).collect();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params_w.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
        if e.code() == ERROR_CANCELLED.to_hresult() {
            log!("eat: administrator permission declined");
            return Helper::Declined;
        }
        log!("eat: helper did not start: {e}");
        return Helper::Failed;
    }
    let mut code = u32::MAX;
    unsafe {
        if WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0 {
            let _ = GetExitCodeProcess(info.hProcess, &mut code);
        }
        let _ = CloseHandle(info.hProcess);
    }
    let text = std::fs::read_to_string(&out).unwrap_or_default();
    let _ = std::fs::remove_file(&out);
    if code != HELPER_OK {
        log!("eat: helper exited with {code}");
        return Helper::Failed;
    }
    Helper::Done(text)
}

/// 命令列上的一個參數：有空白、引號才加引號；引號前與結尾的反斜線照 Windows 的規則加倍。
fn quote(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_owned();
    }
    let mut out = String::from('"');
    let mut slashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                out.push('"');
                slashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', slashes));
                out.push(c);
                slashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    out
}

/// 小幫手本身（系統管理員身分那一隻）：`--eat-force <結果檔> <0|1> <路徑>...`、`--eat-reboot <結果檔> <路徑>...`。
/// 回傳結束碼。不能吃的地方照樣不吃：小幫手也可能被別的程式直接叫起來。
pub fn helper_main(args: &[String]) -> i32 {
    let (Some(flag), Some(out)) = (args.first(), args.get(1)) else {
        return 2;
    };
    let fences = eat_ops::fences();
    let allowed = |list: &[String]| -> Vec<PathBuf> {
        list.iter()
            .map(PathBuf::from)
            .filter(|p| {
                let blocked = fences.check(p).is_some() || !p.is_absolute();
                if blocked {
                    log!("eat helper: refused {}", p.display());
                }
                !blocked
            })
            .collect()
    };
    let text = match flag.as_str() {
        FORCE_FLAG => {
            let permanent = args.get(2).map(String::as_str) == Some("1");
            let paths = allowed(args.get(3..).unwrap_or_default());
            let report = force_here(&paths, permanent, 0);
            serde_json::to_string(&report).unwrap_or_default()
        }
        REBOOT_FLAG => {
            enable_privileges(&HELPER_PRIVILEGES);
            let paths = allowed(args.get(2..).unwrap_or_default());
            if !eat_ops::schedule_reboot(&paths) {
                return 1;
            }
            String::new()
        }
        _ => return 2,
    };
    // 只寫新檔：這個路徑在使用者的暫存資料夾裡，如果那裡事先擺了一個指到系統檔的捷徑，
    // 用系統管理員身分照寫就會蓋掉那個系統檔。
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(out)
        .and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()));
    match written {
        Ok(()) => HELPER_OK as i32,
        Err(e) => {
            log!("eat helper: can't write the report: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_follows_the_windows_rules() {
        assert_eq!(quote(r"C:\a"), r"C:\a");
        assert_eq!(quote(r"C:\my docs\a"), r#""C:\my docs\a""#);
        assert_eq!(
            quote(r"C:\my docs\"),
            r#""C:\my docs\\""#,
            "a trailing backslash is doubled"
        );
        assert_eq!(quote(r#"a"b"#), r#""a\"b""#);
        assert_eq!(quote(""), r#""""#);
    }
}
