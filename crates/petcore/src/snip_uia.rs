//! 視窗裡的小區塊（側欄、按鈕、圖片）：向 UI Automation 要每個元件的範圍，框選時滑鼠移過去就框起來。
//!
//! 在背景執行緒問：有些程式回得慢（網頁很大的瀏覽器要幾百毫秒），框選畫面先開著能用，
//! 從最上層的視窗開始，問到一個補一個（`WM_SNIP_FOUND` 叫框選畫面來拿）。
//!
//! 瀏覽器（和用同一套做的程式）第一次被問時只回一整塊內容區，被問過才開始提供網頁裡的元件：
//! 這次打開柚伴期間第一次問到的這類視窗，問完一輪之後再問一次。

use std::collections::HashSet;
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;
use std::time::Instant;

use petkit::config::Area;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationCacheRequest, IUIAutomationCondition,
    TreeScope_Descendants, UIA_BoundingRectanglePropertyId, UIA_IsOffscreenPropertyId,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::Result;

use crate::{log, platforms};

/// 瀏覽器這類視窗的類別名稱開頭。
const CHROMIUM_CLASS: &str = "Chrome_WidgetWin_";

/// 這次打開柚伴期間已經問過的瀏覽器視窗（已經叫醒了，不用再問第二次）。
static WOKEN: LazyLock<Mutex<HashSet<isize>>> = LazyLock::new(Default::default);

/// 背景問到一個視窗的元件了：框選畫面收到就去 `Found` 拿。
pub const WM_SNIP_FOUND: u32 = WM_APP + 8;

/// 問到的元件：（第幾個視窗，那個視窗裡的元件範圍，虛擬桌面座標）。
pub type Found = Arc<Mutex<Vec<(usize, Vec<Area>)>>>;

/// `windows` 跟框選畫面拿到的視窗清單同順序（上層的在前面）。框選畫面收掉之後就不再往下問。
pub fn spawn(windows: Vec<isize>, overlay: HWND, found: Found) {
    let overlay = overlay.0 as isize;
    thread::spawn(move || {
        let started = Instant::now();
        unsafe {
            if let Err(e) = CoInitializeEx(None, COINIT_MULTITHREADED).ok() {
                log!("snip elements: COM init failed: {e}");
                return;
            }
        }
        match ask_all(&windows, overlay, &found) {
            Ok((asked, count)) => log!(
                "snip elements: {count} in {asked} window(s), {} ms",
                started.elapsed().as_millis()
            ),
            Err(e) => log!("snip elements failed: {e}"),
        }
        unsafe { CoUninitialize() };
    });
}

fn ask_all(windows: &[isize], overlay: isize, found: &Found) -> Result<(usize, usize)> {
    let uia: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)? };
    let request = unsafe { uia.CreateCacheRequest()? };
    unsafe {
        request.AddProperty(UIA_BoundingRectanglePropertyId)?;
        request.AddProperty(UIA_IsOffscreenPropertyId)?;
    }
    let condition = unsafe { uia.ControlViewCondition()? };
    let sleepy: Vec<usize> = match WOKEN.lock() {
        Ok(mut woken) => windows
            .iter()
            .enumerate()
            .filter(|&(_, &h)| {
                platforms::class_name(HWND(h as _)).starts_with(CHROMIUM_CLASS) && woken.insert(h)
            })
            .map(|(i, _)| i)
            .collect(),
        Err(_) => Vec::new(),
    };
    let order = (0..windows.len()).chain(sleepy);
    let (mut asked, mut count) = (0, 0);
    for i in order {
        let hwnd = windows[i];
        // 只剩這裡拿著：框選畫面已經收掉了。
        if Arc::strong_count(found) == 1 {
            break;
        }
        // 某個程式回不出來（沒支援、正在忙）就跳過它，其他視窗照問。
        let Ok(areas) = ask(&uia, &request, &condition, HWND(hwnd as _)) else {
            continue;
        };
        asked += 1;
        count += areas.len();
        if let Ok(mut f) = found.lock() {
            f.push((i, areas));
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(overlay as _)),
                WM_SNIP_FOUND,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
    Ok((asked, count))
}

/// 一個視窗裡看得到的元件範圍（一次問完，範圍跟著帶回來，不用一個一個再問）。
fn ask(
    uia: &IUIAutomation,
    request: &IUIAutomationCacheRequest,
    condition: &IUIAutomationCondition,
    hwnd: HWND,
) -> Result<Vec<Area>> {
    unsafe {
        let root = uia.ElementFromHandle(hwnd)?;
        let all = root.FindAllBuildCache(TreeScope_Descendants, condition, request)?;
        let n = all.Length()?;
        let mut out = Vec::with_capacity(n.max(0) as usize);
        for i in 0..n {
            let e = all.GetElement(i)?;
            if e.CachedIsOffscreen()?.as_bool() {
                continue;
            }
            let r = e.CachedBoundingRectangle()?;
            out.push(Area {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            });
        }
        Ok(out)
    }
}
