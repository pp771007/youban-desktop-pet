//! 整台電腦的 CPU、記憶體使用率（托盤圖示的提示文字顯示，懶得開工作管理員時看一眼）。
//! CPU 用工作管理員同一個計數器 `% Processor Utility`：`GetSystemTimes` 算出來的不含加速頻率，
//! 會比工作管理員低三四成，兩邊對不上。這種計數器是「兩次取樣之間」的比例，所以要固定每秒取一次，
//! 不能等滑鼠移過去才問（那會算成上次取樣到現在的平均）。

use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW,
    PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue, PdhOpenQueryW,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::w;

const ERROR_SUCCESS: u32 = 0;

pub struct SysLoad {
    /// 開不起來（計數器被系統關掉之類）就只顯示記憶體。
    cpu: Option<(PDH_HQUERY, PDH_HCOUNTER)>,
}

impl SysLoad {
    pub fn new() -> Self {
        let cpu = unsafe {
            let mut query = PDH_HQUERY::default();
            let mut counter = PDH_HCOUNTER::default();
            if PdhOpenQueryW(None, 0, &mut query) != ERROR_SUCCESS {
                None
            } else if PdhAddEnglishCounterW(
                query,
                w!("\\Processor Information(_Total)\\% Processor Utility"),
                0,
                &mut counter,
            ) != ERROR_SUCCESS
            {
                PdhCloseQuery(query);
                None
            } else {
                // 先取一次當基準，下一秒起才算得出比例。
                PdhCollectQueryData(query);
                Some((query, counter))
            }
        };
        Self { cpu }
    }

    /// 這一秒的 CPU 使用率（%，剛開始的第一秒沒有）。每秒呼叫一次。
    pub fn cpu_percent(&mut self) -> Option<u32> {
        let (query, counter) = self.cpu?;
        unsafe {
            if PdhCollectQueryData(query) != ERROR_SUCCESS {
                return None;
            }
            let mut value = PDH_FMT_COUNTERVALUE::default();
            if PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, None, &mut value)
                != ERROR_SUCCESS
            {
                return None;
            }
            // 加速時會超過 100（工作管理員也是封頂在 100）。
            Some(value.Anonymous.doubleValue.clamp(0.0, 100.0).round() as u32)
        }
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

impl Drop for SysLoad {
    fn drop(&mut self) {
        if let Some((query, _)) = self.cpu {
            unsafe {
                PdhCloseQuery(query);
            }
        }
    }
}
