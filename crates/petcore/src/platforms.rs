//! 找出桌寵可以站的地方：每個視窗「頂端露出來的那一段」，以及有沒有全螢幕程式在前面。

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::{
    QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

use crate::behavior::Platform;

/// 比桌寵身高的這麼多倍還細的視窗不算擋住別的視窗頂端：有些程式（LINE 這類 Qt 程式）在主視窗四周
/// 另外放一圈只有十來像素寬的視窗畫陰影，貼在頂端上面那條會把整個頂端扣光，桌寵就站不上去。
/// 這麼細的東西本來也遮不住牠的腳。
const OCCLUDER_MIN_THICKNESS_HEIGHTS: f32 = 0.1;

/// 由上往下的一個視窗（`scan` 從系統讀出來的；拆出來是為了不碰 Windows 也能測）。
struct Shown {
    id: isize,
    rect: RECT,
    /// 有標題、不是工具視窗、沒有最大化：可以站上去。
    standable: bool,
    /// `is_click_through`：不能站，也不算擋住底下的視窗（當成擋住的話，蓋滿螢幕的那種會讓所有視窗頂端都站不了）。
    see_through: bool,
}

/// Windows 自己判斷「現在不該打擾使用者」：全螢幕程式、D3D 全螢幕遊戲、簡報模式。
/// 跟 Windows 通知在這些情況下暫停的規則一致。
pub fn user_is_busy() -> bool {
    match unsafe { SHQueryUserNotificationState() } {
        Ok(state) => matches!(
            state,
            QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE
        ),
        Err(_) => false,
    }
}

/// 滑鼠點得穿的透明圖層（`WS_EX_LAYERED | WS_EX_TRANSPARENT`）：不是使用者在用的視窗，也不會擋住底下的東西。
/// 觸控鍵盤（TabTip）的手寫圖層就是一個蓋滿整個螢幕的這種視窗。視窗歸位也用這條排除。
pub fn is_click_through(hwnd: HWND) -> bool {
    let click_through = WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
    unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & click_through == click_through }
}

pub fn class_name(hwnd: HWND) -> String {
    let mut class = [0u16; 256];
    let n = unsafe { GetClassNameW(hwnd, &mut class) };
    String::from_utf16_lossy(&class[..n.max(0) as usize])
}

pub fn frame_bounds(hwnd: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    // 用 DWM 的實際外框：GetWindowRect 會多算一圈看不見的調整大小邊框（約 7 像素），桌寵會浮在半空中。
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut _ as *mut _,
            size_of::<RECT>() as u32,
        )
    }
    .is_ok();
    if ok || unsafe { GetWindowRect(hwnd, &mut r) }.is_ok() {
        Some(r)
    } else {
        None
    }
}

pub fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut _,
            size_of::<u32>() as u32,
        )
    }
    .is_ok()
        && cloaked != 0
}

/// 這個螢幕工作區域裡、可以站的視窗頂端（實體像素）。
/// `min_width` 以下的窄段不算；頂端上方留不下一個桌寵高度的也不算（會被螢幕上緣切掉）。
pub fn scan(work: RECT, min_width: f32, pet_height: f32) -> Vec<Platform> {
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
        out.push(hwnd);
        true.into()
    }
    let mut hwnds: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut hwnds as *mut _ as isize));
    }
    let me = unsafe { GetCurrentProcessId() };
    let mut shown = Vec::new();
    for hwnd in hwnds {
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() || is_cloaked(hwnd) {
                continue;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == me {
                continue;
            }
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let Some(rect) = frame_bounds(hwnd) else {
                continue;
            };
            let standable = !IsZoomed(hwnd).as_bool()
                && ex & WS_EX_TOOLWINDOW.0 == 0
                && GetWindowTextLengthW(hwnd) > 0;
            shown.push(Shown {
                id: hwnd.0 as isize,
                rect,
                standable,
                see_through: is_click_through(hwnd),
            });
        }
    }
    platforms_of(&shown, work, min_width, pet_height)
}

/// `shown` 由上往下排（EnumWindows 的順序）：上面的視窗會蓋住下面視窗的頂端。
fn platforms_of(shown: &[Shown], work: RECT, min_width: f32, pet_height: f32) -> Vec<Platform> {
    let min_thickness = (pet_height * OCCLUDER_MIN_THICKNESS_HEIGHTS) as i32;
    let mut above: Vec<RECT> = Vec::new();
    let mut out = Vec::new();
    for w in shown.iter().filter(|w| !w.see_through) {
        let r = w.rect;
        if w.standable && r.top as f32 > work.top as f32 + pet_height && r.top < work.bottom {
            let mut segments = vec![(r.left.max(work.left) as f32, r.right.min(work.right) as f32)];
            for o in above.iter().filter(|o| o.top <= r.top && o.bottom >= r.top) {
                segments = subtract(segments, o.left as f32, o.right as f32);
            }
            // 側邊從頂端往下露到哪：前面的視窗蓋住這條邊的最高處以下都看不到，桌寵不該沿著那截爬。
            let reach = |x: f32| {
                above
                    .iter()
                    .filter(|o| {
                        (o.left as f32) < x
                            && x < o.right as f32
                            && o.top < r.bottom
                            && o.bottom > r.top
                    })
                    .map(|o| o.top as f32)
                    .fold(r.bottom as f32, f32::min)
            };
            out.extend(
                segments
                    .into_iter()
                    .filter(|(l, rr)| rr - l >= min_width)
                    .map(|(left, right)| {
                        // 段的端點就是視窗真正的邊（不是被別的視窗、螢幕邊切出來的）才爬得上來。
                        let sides = (
                            (left == r.left as f32).then(|| reach(left)),
                            (right == r.right as f32).then(|| reach(right)),
                        );
                        Platform {
                            left,
                            right,
                            y: r.top as f32,
                            window: w.id,
                            window_left: r.left as f32,
                            sides,
                            bottom: r.bottom as f32,
                        }
                    }),
            );
        }
        if (r.right - r.left).min(r.bottom - r.top) >= min_thickness {
            above.push(r);
        }
    }
    out
}

/// 單獨看一個視窗現在的框（桌寵站在它上面、爬它的時候每一格都看，拖動時才跟得緊）；
/// 視窗關掉、縮小、藏起來了回傳 `None`。
pub fn window_rect(window: isize) -> Option<RECT> {
    let hwnd = HWND(window as *mut _);
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool()
            || !IsWindowVisible(hwnd).as_bool()
            || IsIconic(hwnd).as_bool()
            || is_cloaked(hwnd)
        {
            return None;
        }
    }
    frame_bounds(hwnd)
}

/// 視窗 `window` 的框變成 `r`：把它的那幾段改過去（擋住它的視窗當作沒動，下一次 `scan` 再算準）。回傳有沒有變。
pub fn move_window(platforms: &mut [Platform], window: isize, r: RECT) -> bool {
    let (left, top, right, bottom) = (r.left as f32, r.top as f32, r.right as f32, r.bottom as f32);
    let mut changed = false;
    for p in platforms.iter_mut().filter(|p| p.window == window) {
        let dx = left - p.window_left;
        // 露到底邊的跟著底邊走，被別的視窗蓋住的停在原來的高度。
        let reach = |y: f32| if y == p.bottom { bottom } else { y.min(bottom) };
        let moved = Platform {
            left: p.left + dx,
            // 右端是視窗真正的邊就照新的右緣（只改寬度時左緣沒動）。
            right: p.sides.1.map_or(p.right + dx, |_| right),
            y: top,
            window_left: left,
            sides: (p.sides.0.map(reach), p.sides.1.map(reach)),
            bottom,
            ..*p
        };
        changed |= moved != *p;
        *p = moved;
    }
    changed
}

/// 從一組區段裡挖掉 `[lo, hi]`。
fn subtract(segments: Vec<(f32, f32)>, lo: f32, hi: f32) -> Vec<(f32, f32)> {
    let mut out = Vec::with_capacity(segments.len() + 1);
    for (l, r) in segments {
        if hi <= l || lo >= r {
            out.push((l, r));
            continue;
        }
        if lo > l {
            out.push((l, lo));
        }
        if hi < r {
            out.push((hi, r));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thin_shadow_window_hugging_the_top_does_not_hide_it() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let work = rect(0, 0, 3840, 2112);
        // LINE：主視窗上面貼一條 11 像素的陰影視窗（排在主視窗前面）。
        let shown = [
            Shown {
                id: 1,
                rect: rect(2793, 1050, 3789, 1061),
                standable: false,
                see_through: false,
            },
            Shown {
                id: 2,
                rect: rect(2793, 1061, 3789, 1951),
                standable: true,
                see_through: false,
            },
        ];
        let p = platforms_of(&shown, work, 100.0, 256.0);
        assert_eq!(p.len(), 1, "{p:?}");
        assert_eq!(
            (p[0].left, p[0].right, p[0].y, p[0].sides),
            (2793.0, 3789.0, 1061.0, (Some(1951.0), Some(1951.0)))
        );
        // 真的蓋在上面的視窗照樣擋住那一段。
        let shown = [
            Shown {
                id: 3,
                rect: rect(3000, 900, 3400, 1500),
                standable: true,
                see_through: false,
            },
            Shown {
                id: 2,
                rect: rect(2793, 1061, 3789, 1951),
                standable: true,
                see_through: false,
            },
        ];
        let p: Vec<_> = platforms_of(&shown, work, 100.0, 256.0)
            .into_iter()
            .filter(|p| p.window == 2)
            .map(|p| (p.left, p.right))
            .collect();
        assert_eq!(p, vec![(2793.0, 3000.0), (3400.0, 3789.0)]);
    }

    #[test]
    fn a_side_covered_by_a_window_in_front_is_only_climbable_above_it() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let work = rect(0, 0, 3840, 2112);
        // 前面的視窗頂端比後面的低一點，蓋住後面視窗左邊那條邊的下半截；右邊那條沒被蓋到。
        let shown = [
            Shown {
                id: 1,
                rect: rect(500, 1100, 1300, 1900),
                standable: true,
                see_through: false,
            },
            Shown {
                id: 2,
                rect: rect(1000, 1000, 2000, 1900),
                standable: true,
                see_through: false,
            },
        ];
        let p: Vec<_> = platforms_of(&shown, work, 100.0, 256.0)
            .into_iter()
            .filter(|p| p.window == 2)
            .map(|p| p.sides)
            .collect();
        assert_eq!(p, vec![(Some(1100.0), Some(1900.0))]);
    }

    #[test]
    fn between_scans_a_window_keeps_its_real_edges_when_moved_or_resized() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        // 左邊那條露到底，右邊那條下半截被蓋住。
        let mut p = [Platform {
            left: 1000.0,
            right: 2000.0,
            y: 1000.0,
            window: 2,
            window_left: 1000.0,
            sides: (Some(1900.0), Some(1500.0)),
            bottom: 1900.0,
        }];
        assert!(!move_window(&mut p, 2, rect(1000, 1000, 2000, 1900)));
        // 往左上拖。
        assert!(move_window(&mut p, 2, rect(900, 950, 1900, 1850)));
        assert_eq!((p[0].left, p[0].right, p[0].y), (900.0, 1900.0, 950.0));
        assert_eq!(p[0].sides, (Some(1850.0), Some(1500.0)));
        // 只拉右緣。
        assert!(move_window(&mut p, 2, rect(900, 950, 1700, 1850)));
        assert_eq!((p[0].left, p[0].right), (900.0, 1700.0));
    }

    #[test]
    fn click_through_overlay_covering_the_screen_does_not_hide_window_tops() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let work = rect(0, 0, 3840, 2112);
        // 觸控鍵盤的手寫圖層：最上層、蓋滿整個螢幕、滑鼠點得穿。
        let shown = [
            Shown {
                id: 1,
                rect: rect(0, 0, 3840, 2160),
                standable: false,
                see_through: true,
            },
            Shown {
                id: 2,
                rect: rect(2793, 1061, 3789, 1951),
                standable: true,
                see_through: false,
            },
        ];
        let p = platforms_of(&shown, work, 100.0, 256.0);
        assert_eq!(
            p.iter()
                .map(|p| (p.window, p.left, p.right))
                .collect::<Vec<_>>(),
            vec![(2, 2793.0, 3789.0)]
        );
    }

    #[test]
    fn covered_part_of_a_window_top_is_removed() {
        assert_eq!(
            subtract(vec![(0.0, 100.0)], 30.0, 60.0),
            vec![(0.0, 30.0), (60.0, 100.0)]
        );
        assert_eq!(
            subtract(vec![(0.0, 100.0)], -10.0, 40.0),
            vec![(40.0, 100.0)]
        );
        assert_eq!(subtract(vec![(0.0, 100.0)], -10.0, 140.0), vec![]);
        assert_eq!(
            subtract(vec![(0.0, 100.0)], 200.0, 300.0),
            vec![(0.0, 100.0)]
        );
    }
}
