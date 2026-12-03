//! 工作區清單上每一項的圖示：那支程式自己的圖示。網頁應用程式（Keep 這類）用它捷徑上的圖示，
//! 檔案總管用它開的那個資料夾的圖示，Claude 用 Claude 的，命令列用那種命令列的。拿不到的畫面上用通用的小圖示。

use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use base64::Engine;
use image::{ImageFormat, RgbaImage};
use petkit::workspace::{self, Item, ItemKind};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HGDIOBJ,
};
use windows::Win32::Storage::FileSystem::SearchPathW;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::core::HSTRING;

/// 跟系統要多大的圖（像素）：畫面上顯示 26px，留給高縮放比例的螢幕。
const ICON_PX: i32 = 64;
const EXPLORER_EXE: &str = "explorer.exe";
const MAX_PATH_CHARS: usize = 1024;
/// 只給名字的程式找 `.exe`（名字已經帶副檔名的不受影響）。
const EXE_EXTENSION: &str = ".exe";

/// 同一個來源（同一支程式、同一個捷徑）讀過就記著：清單每次重畫都會問。
static CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();

/// 項目 id → 圖示（PNG 的 data 網址）。拿不到圖示的項目不在裡面。
#[tauri::command]
pub async fn workspace_icons(items: Vec<Item>) -> HashMap<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok();
        }
        let cache = CACHE.get_or_init(Default::default);
        let mut out = HashMap::new();
        for item in &items {
            let Some(source) = icon_source(item) else {
                continue;
            };
            let known = cache.lock().unwrap().get(&source).cloned();
            let url = known.unwrap_or_else(|| {
                let url = icon_png(&source);
                cache.lock().unwrap().insert(source, url.clone());
                url
            });
            if let Some(url) = url {
                out.insert(item.id.clone(), url);
            }
        }
        unsafe { CoUninitialize() };
        out
    })
    .await
    .unwrap_or_default()
}

/// 跟系統要哪個檔案的圖示。
fn icon_source(item: &Item) -> Option<String> {
    match &item.kind {
        ItemKind::App { exe, args, .. } => {
            if let Some(key) = workspace::web_app_from_args(args)
                && let Some(link) = petkit::shortcut::web_app_shortcut(&key)
            {
                return Some(link.path.to_string_lossy().into_owned());
            }
            let folder = args.trim().trim_matches('"');
            if workspace::file_name(exe) == EXPLORER_EXE && Path::new(folder).is_dir() {
                return Some(folder.to_owned());
            }
            if Path::new(exe).is_absolute() {
                Some(exe.clone())
            } else {
                search_path(exe)
            }
        }
        ItemKind::Shell { shell, .. } => search_path(shell),
        ItemKind::Claude { .. } => search_path(workspace::CLAUDE_CMD),
    }
}

/// 只給名字的程式（`cmd.exe`、`claude`）在哪：照 Windows 找程式的順序（系統資料夾、PATH）。
fn search_path(name: &str) -> Option<String> {
    let mut buf = vec![0u16; MAX_PATH_CHARS];
    let n = unsafe {
        SearchPathW(
            None,
            &HSTRING::from(name),
            &HSTRING::from(EXE_EXTENSION),
            Some(&mut buf),
            None,
        )
    } as usize;
    (n > 0 && n < buf.len()).then(|| String::from_utf16_lossy(&buf[..n]))
}

/// 檔案（程式、捷徑、資料夾）在檔案總管裡的圖示，轉成 PNG 的 data 網址。
fn icon_png(path: &str) -> Option<String> {
    let factory: IShellItemImageFactory =
        unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.ok()?;
    let size = SIZE {
        cx: ICON_PX,
        cy: ICON_PX,
    };
    let bitmap = unsafe { factory.GetImage(size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK) }.ok()?;
    let mut info = BITMAP::default();
    let got = unsafe {
        GetObjectW(
            HGDIOBJ(bitmap.0),
            size_of::<BITMAP>() as i32,
            Some((&mut info as *mut BITMAP).cast()),
        )
    };
    let (w, h) = (info.bmWidth, info.bmHeight.abs());
    let mut pixels = vec![0u8; (w.max(0) * h * 4) as usize];
    let mut header = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            // 負的高度：由上往下排。
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let lines = unsafe {
        let dc = CreateCompatibleDC(None);
        let lines = GetDIBits(
            dc,
            bitmap,
            0,
            h as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut header,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        lines
    };
    if got == 0 || lines == 0 || w <= 0 {
        return None;
    }
    to_straight_rgba(&mut pixels);
    let img = RgbaImage::from_raw(w as u32, h as u32, pixels)?;
    let mut png = Vec::new();
    img.write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .ok()?;
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png)
    ))
}

/// 系統給的是 BGRA、顏色乘過透明度；PNG 要 RGBA、沒乘過的。
/// 整張都沒有透明度的（舊式圖示）當成不透明。
fn to_straight_rgba(px: &mut [u8]) {
    let has_alpha = px.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
    for p in px.as_chunks_mut::<4>().0 {
        let a = if has_alpha { p[3] } else { u8::MAX };
        let unmul = |c: u8| {
            if a == 0 {
                0
            } else {
                ((u16::from(c) * 255 + u16::from(a) / 2) / u16::from(a)).min(255) as u8
            }
        };
        let (b, g, r) = (unmul(p[0]), unmul(p[1]), unmul(p[2]));
        p.copy_from_slice(&[r, g, b, a]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_unpremultiplied_and_swapped() {
        let mut px = [50, 100, 128, 128, 0, 0, 0, 0];
        to_straight_rgba(&mut px);
        assert_eq!(px, [255, 199, 100, 128, 0, 0, 0, 0]);
        let mut opaque = [10, 20, 30, 0];
        to_straight_rgba(&mut opaque);
        assert_eq!(opaque, [30, 20, 10, 255], "an icon without alpha is opaque");
    }
}
