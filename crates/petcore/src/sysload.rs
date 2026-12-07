//! 整台電腦的 CPU、記憶體使用率（托盤圖示的提示文字顯示，懶得開工作管理員時看一眼）。
//! CPU 用「忙的時間 ÷ 經過的時間」（`GetSystemTimes`），跟 Windows 11 24H2 起的工作管理員同一個算法。
//! 不要改用 `% Processor Utility` 計數器：那是舊版工作管理員的算法，會把加速頻率算進去，比現在的工作管理員高五六成。
//! 這是「兩次取樣之間」的比例，所以要固定每秒取一次，不能等滑鼠移過去才問（那會算成上次取樣到現在的平均）。

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

#[derive(Debug, Clone, Copy)]
struct CpuTimes {
    idle: u64,
    /// 核心模式的時間（含閒置）＋使用者模式的時間。
    total: u64,
}

fn cpu_times() -> Option<CpuTimes> {
    let (mut idle, mut kernel, mut user) = Default::default();
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Some(CpuTimes {
        idle: ticks(idle),
        total: ticks(kernel) + ticks(user),
    })
}

/// 兩次取樣之間 CPU 忙了幾成（%）。
fn busy_percent(prev: CpuTimes, now: CpuTimes) -> Option<u32> {
    let total = now.total.checked_sub(prev.total)?;
    let idle = now.idle.checked_sub(prev.idle)?;
    if total == 0 {
        return None;
    }
    let busy = total.saturating_sub(idle);
    Some((busy as f64 * 100.0 / total as f64).round() as u32)
}

#[derive(Default)]
pub struct SysLoad {
    prev: Option<CpuTimes>,
}

impl SysLoad {
    /// 上次呼叫到現在的 CPU 使用率（%，第一次呼叫沒有）。每秒呼叫一次。
    pub fn cpu_percent(&mut self) -> Option<u32> {
        let now = cpu_times()?;
        let prev = self.prev.replace(now)?;
        busy_percent(prev, now)
    }

    /// 實體記憶體用掉幾成（%），跟工作管理員「記憶體」那格一樣是（總量－可用）÷ 總量。
    pub fn memory_percent(&self) -> Option<u32> {
        let mut status = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
        if status.ullTotalPhys == 0 {
            return None;
        }
        let used = status.ullTotalPhys - status.ullAvailPhys;
        Some((used as f64 * 100.0 / status.ullTotalPhys as f64).round() as u32)
    }
}
