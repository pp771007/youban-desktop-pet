//! 系統管理員權限：柚伴自己有沒有、某個視窗的程式有沒有，以及用系統管理員身分重開柚伴。
//!
//! Windows 不讓一般權限的程式操作系統管理員權限的視窗（UIPI）：送過去的點擊會被丟掉，
//! 而且送的一方完全收不到失敗（`SendInput` 的回傳值與 `GetLastError` 都不會說）。所以要先自己看。

use std::os::windows::ffi::OsStrExt;

use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, HANDLE, HWND};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, SW_SHOWNORMAL};
use windows::core::{PCWSTR, w};

/// 用系統管理員身分重開時帶的參數：新的核心等舊的結束再接手（跟更新後重開同一條路，但不講「換成新版」）。
pub const RELAUNCH_FLAG: &str = "--relaunch";

/// `ShellExecuteW` 回傳值大於這個才算成功（文件寫的）。
const SHELL_EXECUTE_OK_ABOVE: isize = 32;

/// 柚伴自己是不是用系統管理員身分在跑。
pub fn is_elevated() -> bool {
    process_elevated(unsafe { GetCurrentProcess() }) == Some(true)
}

/// 這個視窗的程式是不是用系統管理員身分在跑。看不出來（程式已經關了之類）就當不是：
/// 只有確定的時候才跟使用者講。
pub fn window_elevated(hwnd: HWND) -> bool {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return false;
    }
    let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
    else {
        return false;
    };
    let elevated = process_elevated(process);
    unsafe {
        let _ = CloseHandle(process);
    }
    elevated == Some(true)
}

/// `None` = 看不出來。一般權限打不開系統管理員程式的權杖（存取被拒），那也算是。
fn process_elevated(process: HANDLE) -> Option<bool> {
    let mut token = HANDLE::default();
    if let Err(e) = unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } {
        return (e.code() == ERROR_ACCESS_DENIED.to_hresult()).then_some(true);
    }
    let mut info = TOKEN_ELEVATION::default();
    let mut len = 0;
    let read = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some(std::ptr::from_mut(&mut info).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
    };
    unsafe {
        let _ = CloseHandle(token);
    }
    read.ok().map(|()| info.TokenIsElevated != 0)
}

/// 用系統管理員身分開一隻新的柚伴（跳出 UAC，會等使用者按完才回來）。成功的話呼叫端要自己結束。
pub fn relaunch() -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (exe, args) = (
        wide(exe.as_os_str()),
        wide(std::ffi::OsStr::new(RELAUNCH_FLAG)),
    );
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            PCWSTR(exe.as_ptr()),
            PCWSTR(args.as_ptr()),
            None,
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize > SHELL_EXECUTE_OK_ABOVE {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::GetShellWindow;

    #[test]
    fn an_ordinary_window_is_not_elevated_when_we_are_not() {
        // 桌面（檔案總管畫的那層）跟一般程式一樣是一般權限；用系統管理員跑測試時這條不成立，跳過。
        if is_elevated() {
            return;
        }
        assert!(!window_elevated(unsafe { GetShellWindow() }));
        assert!(
            !window_elevated(HWND::default()),
            "no window: can't tell, so no"
        );
    }
}
