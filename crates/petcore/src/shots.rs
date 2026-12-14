//! 柚伴「現在」畫面上的樣子（`Youban.exe --shot`）：每個分層視窗最後一次貼上去的點陣圖記在這裡，
//! 截圖時照視窗疊放的順序合成一張。不擷取螢幕：拍不到使用者的其他視窗，也不用把柚伴拉到最上層。
//! 不開視窗、畫假資料的截圖在 `snapshot`；連拍成影片在 `record`。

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

/// 一個視窗這一格的樣子：像素複製了一份，拿去合成不用拿著鎖（錄影在另一條執行緒合成）。
pub struct Layer {
    rect: RECT,
    px: Vec<u8>,
    width: i32,
    height: i32,
    alpha: u8,
}

/// 現在看得到、貼過圖的視窗，由下往上。
pub fn layers() -> Vec<Layer> {
    let posted = POSTED.lock().unwrap();
    shown()
        .into_iter()
        .rev()
        .filter_map(|(hwnd, rect)| {
            let p = posted.get(&(hwnd.0 as isize))?;
            let len = p.width as usize * p.height as usize * BYTES_PER_PIXEL;
            Some(Layer {
                rect,
                px: unsafe { std::slice::from_raw_parts(p.bits as *const u8, len) }.to_vec(),
                width: p.width,
                height: p.height,
                alpha: p.alpha,
            })
        })
        .collect()
}

/// 疊好的一張：左上角在螢幕上的位置（實體像素）、大小、預乘 BGRA。
pub struct Composite {
    pub left: i32,
    pub top: i32,
    pub width: usize,
    pub height: usize,
    pub px: Vec<u8>,
}

/// 由下往上疊成一張，範圍是所有視窗合起來再往外留 `margin`。沒有視窗回傳 `None`。
pub fn compose(layers: &[Layer], margin: i32, background: Option<Rgba>) -> Option<Composite> {
    let left = layers.iter().map(|l| l.rect.left).min()? - margin;
    let top = layers.iter().map(|l| l.rect.top).min()? - margin;
    let right = layers.iter().map(|l| l.rect.right).max()? + margin;
    let bottom = layers.iter().map(|l| l.rect.bottom).max()? + margin;
    let (w, h) = ((right - left) as usize, (bottom - top) as usize);
    let mut px = vec![0u8; w * h * BYTES_PER_PIXEL];
    if let Some(c) = background {
        let ch = |v: f32| (v * u8::MAX as f32).round() as u8;
        let bgra = [ch(c.b), ch(c.g), ch(c.r), u8::MAX];
        px.as_chunks_mut::<BYTES_PER_PIXEL>().0.fill(bgra);
    }
    for l in layers {
        blend(&mut px, w, l, (l.rect.left - left, l.rect.top - top));
    }
    Some(Composite {
        left,
        top,
        width: w,
        height: h,
        px,
    })
}

/// 合成成一張存成 PNG，回傳合成了幾個視窗。`background` 給了就鋪滿這個底色，沒給是透明。
pub fn capture(wic: &Wic, out: &Path, background: Option<Rgba>) -> Result<usize> {
    let layers = layers();
    let c = compose(&layers, MARGIN, background)
        .ok_or_else(|| Error::new(E_FAIL, "nothing of Youban is on screen"))?;
    wic.save_png(out, c.width as u32, c.height as u32, &c.px)?;
    Ok(layers.len())
}

/// 預乘 BGRA 的「疊在上面」：結果 = 上層 + 下層 ×（1 − 上層不透明度）。
fn blend(dst: &mut [u8], dst_width: usize, p: &Layer, (x0, y0): (i32, i32)) {
    let src = &p.px;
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
