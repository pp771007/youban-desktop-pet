//! 柚伴「現在」畫面上的樣子（`Youban.exe --shot`）：每個分層視窗最後一次貼上去的點陣圖記在這裡，
//! 截圖時照視窗疊放的順序合成一張。不擷取螢幕：拍不到使用者的其他視窗，也不用把柚伴拉到最上層。
//! 不開視窗、畫假資料的截圖在 `snapshot`。

use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex};

use windows::Win32::Foundation::{E_FAIL, HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
use windows::core::{Error, Result};

use crate::platforms::class_name;
use crate::snip_io::own_visible_windows;
use crate::sprites::Wic;
use crate::theme::Rgba;

const BYTES_PER_PIXEL: usize = 4;
/// 合成圖四周留白（實體像素），貼著邊的陰影才看得出來。
const MARGIN: i32 = 16;

/// 最後貼上去的那張：預乘 BGRA、由上往下，整個視窗再乘上 `alpha`。
struct Posted {
    bits: usize,
    width: i32,
    height: i32,
    alpha: u8,
}

/// 視窗代號 → 最後貼上去的那張。點陣圖釋放前要先 `forget`：合成時拿著鎖讀像素，釋放的一方會等它讀完。
static POSTED: LazyLock<Mutex<HashMap<isize, Posted>>> = LazyLock::new(Default::default);

/// 分層視窗剛貼上一張圖（`render::present_layered`）。
pub fn posted(hwnd: HWND, bits: *const u8, width: i32, height: i32, alpha: u8) {
    POSTED.lock().unwrap().insert(
        hwnd.0 as isize,
        Posted {
            bits: bits as usize,
            width,
            height,
            alpha,
        },
    );
}

/// 點陣圖要釋放了：貼過它的視窗都不再拿它來合成。
pub fn forget(bits: *const u8) {
    POSTED
        .lock()
        .unwrap()
        .retain(|_, p| p.bits != bits as usize);
}

/// 柚伴現在看得到的視窗，由上往下：類別名稱與螢幕上的範圍（實體像素）。
fn shown() -> Vec<(HWND, RECT)> {
    own_visible_windows()
        .into_iter()
        .filter_map(|hwnd| {
            let mut r = RECT::default();
            unsafe { GetWindowRect(hwnd, &mut r) }.ok()?;
            Some((hwnd, r))
        })
        .collect()
}

/// 給 `dumpStatus`：每個看得到的視窗在哪、疊在誰上面（排在前面的在上面）。
pub fn windows_json() -> serde_json::Value {
    shown()
        .into_iter()
        .map(|(hwnd, r)| {
            serde_json::json!({
                "class": class_name(hwnd),
                "x": r.left,
                "y": r.top,
                "width": r.right - r.left,
                "height": r.bottom - r.top,
            })
        })
        .collect()
}

/// 合成成一張存成 PNG，回傳合成了幾個視窗。`background` 給了就鋪滿這個底色，沒給是透明。
pub fn capture(wic: &Wic, out: &Path, background: Option<Rgba>) -> Result<usize> {
    let posted = POSTED.lock().unwrap();
    // 由下往上疊。
    let layers: Vec<(RECT, &Posted)> = shown()
        .into_iter()
        .rev()
        .filter_map(|(hwnd, r)| posted.get(&(hwnd.0 as isize)).map(|p| (r, p)))
        .collect();
    if layers.is_empty() {
        return Err(Error::new(E_FAIL, "nothing of Youban is on screen"));
    }
    let left = layers.iter().map(|(r, _)| r.left).min().unwrap() - MARGIN;
    let top = layers.iter().map(|(r, _)| r.top).min().unwrap() - MARGIN;
    let right = layers.iter().map(|(r, _)| r.right).max().unwrap() + MARGIN;
    let bottom = layers.iter().map(|(r, _)| r.bottom).max().unwrap() + MARGIN;
    let (w, h) = ((right - left) as usize, (bottom - top) as usize);
    let mut px = vec![0u8; w * h * BYTES_PER_PIXEL];
    if let Some(c) = background {
        let ch = |v: f32| (v * u8::MAX as f32).round() as u8;
        let bgra = [ch(c.b), ch(c.g), ch(c.r), u8::MAX];
        for d in px.chunks_exact_mut(BYTES_PER_PIXEL) {
            d.copy_from_slice(&bgra);
        }
    }
    for (rect, p) in &layers {
        let src = unsafe {
            std::slice::from_raw_parts(
                p.bits as *const u8,
                p.width as usize * p.height as usize * BYTES_PER_PIXEL,
            )
        };
        blend(&mut px, w, src, p, (rect.left - left, rect.top - top));
    }
    wic.save_png(out, w as u32, h as u32, &px)?;
    Ok(layers.len())
}

/// 預乘 BGRA 的「疊在上面」：結果 = 上層 + 下層 ×（1 − 上層不透明度）。
fn blend(dst: &mut [u8], dst_width: usize, src: &[u8], p: &Posted, (x0, y0): (i32, i32)) {
    let k = p.alpha as u32;
    let max = u8::MAX as u32;
    for y in 0..p.height as usize {
        for x in 0..p.width as usize {
            let s = &src[(y * p.width as usize + x) * BYTES_PER_PIXEL..][..BYTES_PER_PIXEL];
            let sa = s[3] as u32 * k / max;
            if sa == 0 {
                continue;
            }
            let at = ((y0 as usize + y) * dst_width + x0 as usize + x) * BYTES_PER_PIXEL;
            let d = &mut dst[at..at + BYTES_PER_PIXEL];
            for c in 0..BYTES_PER_PIXEL {
                d[c] = (s[c] as u32 * k / max + d[c] as u32 * (max - sa) / max) as u8;
            }
        }
    }
}
