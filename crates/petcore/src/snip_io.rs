//! 截圖要跟系統打交道的部分：拍下整個桌面、列出畫面上的視窗、放進剪貼簿、問要存在哪裡。

use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use petkit::config::Area;
use windows::Win32::Foundation::{GlobalFree, HGLOBAL, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{CF_BITMAP, CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    DragQueryFileW, FOLDERID_Pictures, FileSaveDialog, HDROP, IFileSaveDialog, IShellItem,
    KF_FLAG_DEFAULT, SHCreateItemFromParsingName, SHGetKnownFolderPath, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Error, HSTRING, Result, w};

use crate::platforms;

const BYTES_PER_PIXEL: usize = 4;
/// 等系統把剛藏起來（或剛收掉的選單）的視窗從畫面上拿掉：一次合成可能還在路上，等兩次。
const COMPOSE_WAITS: usize = 2;

/// 釘圖轉 90 度或翻面。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Left,
    Right,
    Mirror,
    Upside,
}

/// 一張 32 位元 BGRA、由上往下、完全不透明的圖。
#[derive(Clone)]
pub struct Image {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u8>,
}

impl Image {
    /// 預乘透明度的 BGRA（讀進來的圖檔）：透明的地方鋪成白底。
    pub fn from_premultiplied(width: i32, height: i32, mut pixels: Vec<u8>) -> Image {
        for px in pixels.chunks_exact_mut(BYTES_PER_PIXEL) {
            let clear = u8::MAX - px[3];
            for c in &mut px[..3] {
                *c = c.saturating_add(clear);
            }
            px[3] = u8::MAX;
        }
        Image {
            width,
            height,
            pixels,
        }
    }

    pub fn turned(&self, turn: Turn) -> Image {
        let (w, h) = (self.width as usize, self.height as usize);
        let (nw, nh) = match turn {
            Turn::Left | Turn::Right => (h, w),
            Turn::Mirror | Turn::Upside => (w, h),
        };
        let mut pixels = vec![0u8; self.pixels.len()];
        for y in 0..nh {
            for x in 0..nw {
                // 新圖的 (x, y) 是舊圖的哪一點。
                let (sx, sy) = match turn {
                    Turn::Right => (y, h - 1 - x),
                    Turn::Left => (w - 1 - y, x),
                    Turn::Mirror => (w - 1 - x, y),
                    Turn::Upside => (x, h - 1 - y),
                };
                let from = (sy * w + sx) * BYTES_PER_PIXEL;
                let to = (y * nw + x) * BYTES_PER_PIXEL;
                pixels[to..to + BYTES_PER_PIXEL]
                    .copy_from_slice(&self.pixels[from..from + BYTES_PER_PIXEL]);
            }
        }
        Image {
            width: nw as i32,
            height: nh as i32,
            pixels,
        }
    }

    /// 把 `src` 貼在 (`x`, `y`)（超出的部分切掉）。
    pub fn paste(&mut self, src: &Image, x: i32, y: i32) {
        let (left, right) = (x.max(0), (x + src.width).min(self.width));
        if left >= right {
            return;
        }
        let row = (right - left) as usize * BYTES_PER_PIXEL;
        for dy in y.max(0)..(y + src.height).min(self.height) {
            let from =
                ((dy - y) as usize * src.width as usize + (left - x) as usize) * BYTES_PER_PIXEL;
            let to = (dy as usize * self.width as usize + left as usize) * BYTES_PER_PIXEL;
            self.pixels[to..to + row].copy_from_slice(&src.pixels[from..from + row]);
        }
    }

    /// 某一點的顏色 (r, g, b)；超出範圍回 `None`。
    pub fn rgb(&self, x: i32, y: i32) -> Option<(u8, u8, u8)> {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return None;
        }
        let i = (y as usize * self.width as usize + x as usize) * BYTES_PER_PIXEL;
        let p = &self.pixels[i..i + 3];
        Some((p[2], p[1], p[0]))
    }

    /// 切出一塊（`area` 是圖裡的座標，超出的部分切掉）。
    pub fn crop(&self, area: &Area) -> Image {
        let left = area.left.clamp(0, self.width);
        let top = area.top.clamp(0, self.height);
        let right = area.right.clamp(left, self.width);
        let bottom = area.bottom.clamp(top, self.height);
        let (w, h) = (right - left, bottom - top);
        let row = w as usize * BYTES_PER_PIXEL;
        let mut pixels = Vec::with_capacity(row * h as usize);
        for y in top..bottom {
            let start = (y as usize * self.width as usize + left as usize) * BYTES_PER_PIXEL;
            pixels.extend_from_slice(&self.pixels[start..start + row]);
        }
        Image {
            width: w,
            height: h,
            pixels,
        }
    }
}

/// 拍下來的整個桌面，與它在虛擬桌面上的左上角。
pub struct Shot {
    pub image: Image,
    pub origin: POINT,
}

/// 整個虛擬桌面（所有螢幕合起來）的範圍。
pub fn virtual_screen() -> RECT {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        RECT {
            left: x,
            top: y,
            right: x + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            bottom: y + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    }
}

/// 等畫面上剛藏起來、剛關掉的視窗真的不見。
pub fn wait_for_compose() {
    for _ in 0..COMPOSE_WAITS {
        unsafe {
            let _ = DwmFlush();
        }
    }
}

/// 拍下整個虛擬桌面；`cursor` = 把滑鼠游標也畫上去。
pub fn capture(cursor: bool) -> Result<Shot> {
    let screen = virtual_screen();
    let (w, h) = (screen.right - screen.left, screen.bottom - screen.top);
    unsafe {
        let screen_dc = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen_dc));
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let result = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0);
        let shot = result.and_then(|bitmap| {
            let previous = SelectObject(dc, bitmap.into());
            // CAPTUREBLT：分層視窗（很多程式的浮動視窗、柚伴自己）也拍得到。
            let blit = BitBlt(
                dc,
                0,
                0,
                w,
                h,
                Some(screen_dc),
                screen.left,
                screen.top,
                SRCCOPY | CAPTUREBLT,
            );
            if blit.is_ok() && cursor {
                draw_cursor(dc, screen.left, screen.top);
            }
            let _ = GdiFlush();
            let mut pixels = std::slice::from_raw_parts(
                bits as *const u8,
                w as usize * h as usize * BYTES_PER_PIXEL,
            )
            .to_vec();
            SelectObject(dc, previous);
            let _ = DeleteObject(bitmap.into());
            blit?;
            // 拍下來的透明度欄位沒有意義（多半是 0）：一律當成完全不透明。
            for px in pixels.chunks_exact_mut(BYTES_PER_PIXEL) {
                px[3] = u8::MAX;
            }
            Ok(Shot {
                image: Image {
                    width: w,
                    height: h,
                    pixels,
                },
                origin: POINT {
                    x: screen.left,
                    y: screen.top,
                },
            })
        });
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen_dc);
        shot
    }
}

fn draw_cursor(dc: HDC, left: i32, top: i32) {
    unsafe {
        let mut info = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        if GetCursorInfo(&mut info).is_err() || info.flags != CURSOR_SHOWING {
            return;
        }
        let icon = HICON(info.hCursor.0);
        let mut ii = ICONINFO::default();
        if GetIconInfo(icon, &mut ii).is_err() {
            return;
        }
        let _ = DrawIconEx(
            dc,
            info.ptScreenPos.x - left - ii.xHotspot as i32,
            info.ptScreenPos.y - top - ii.yHotspot as i32,
            icon,
            0,
            0,
            0,
            None,
            DI_NORMAL,
        );
        for bitmap in [ii.hbmMask, ii.hbmColor] {
            if !bitmap.is_invalid() {
                let _ = DeleteObject(bitmap.into());
            }
        }
    }
}

/// 柚伴自己現在看得到的視窗（桌寵、泡泡、點心…）：截圖不要拍到牠時先藏起來，拍完再放回來。
pub fn own_visible_windows() -> Vec<HWND> {
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == GetCurrentProcessId() && IsWindowVisible(hwnd).as_bool() {
                out.push(hwnd);
            }
        }
        true.into()
    }
    let mut out: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

/// 滑鼠移過去會自動框起來的視窗（視窗代號、範圍），最上層的排前面。
/// 座標是虛擬桌面的實體像素。柚伴自己的視窗不算（點到桌寵不該框出牠那塊透明的方框）。
pub fn targets() -> Vec<(isize, Area)> {
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
        out.push(hwnd);
        true.into()
    }
    let mut hwnds: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut hwnds as *mut _ as isize));
    }
    let own = unsafe { GetCurrentProcessId() };
    hwnds
        .into_iter()
        .filter(|&hwnd| unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            pid != own
                && IsWindowVisible(hwnd).as_bool()
                && !IsIconic(hwnd).as_bool()
                && !platforms::is_cloaked(hwnd)
                && !platforms::is_click_through(hwnd)
                // 桌面本身（圖示那層）蓋滿所有螢幕：交給後面的「每個螢幕整塊」。
                && !matches!(platforms::class_name(hwnd).as_str(), "Progman" | "WorkerW")
        })
        .filter_map(|hwnd| Some((hwnd.0 as isize, platforms::frame_bounds(hwnd)?)))
        .filter(|(_, r)| r.right > r.left && r.bottom > r.top)
        .map(|(hwnd, r)| {
            (
                hwnd,
                Area {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                },
            )
        })
        .collect()
}

/// 每個螢幕的範圍（虛擬桌面的實體像素）。
/// 把 `a` 整塊挪進它中心所在的螢幕（中心不在任何螢幕上就挪進最近的那個）；比螢幕大的靠左上。
pub fn pull_onto_screen(a: Area, monitors: &[Area]) -> Area {
    let (cx, cy) = ((a.left + a.right) / 2, (a.top + a.bottom) / 2);
    let gap = |m: &Area| {
        let dx = (m.left - cx).max(cx - m.right).max(0);
        let dy = (m.top - cy).max(cy - m.bottom).max(0);
        dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
    };
    let Some(m) = monitors.iter().min_by_key(|m| gap(m)) else {
        return a;
    };
    let (w, h) = (a.right - a.left, a.bottom - a.top);
    let left = a.left.min(m.right - w).max(m.left);
    let top = a.top.min(m.bottom - h).max(m.top);
    Area {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

pub fn monitors() -> Vec<Area> {
    screens().into_iter().map(|(m, _)| m).collect()
}

/// 每個螢幕的範圍與扣掉工作列的範圍（虛擬桌面的實體像素）。
pub fn screens() -> Vec<(Area, Area)> {
    unsafe extern "system" fn collect(h: HMONITOR, _: HDC, r: *mut RECT, data: LPARAM) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<(Area, Area)>) };
        let area = |r: RECT| Area {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        };
        let whole = unsafe { *r };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if unsafe { GetMonitorInfoW(h, &mut info) }.as_bool() {
            info.rcWork
        } else {
            whole
        };
        out.push((area(whole), area(work)));
        true.into()
    }
    let mut out: Vec<(Area, Area)> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut out as *mut _ as isize),
        );
    }
    out
}

/// 把一段資料放進新配置的全域記憶體（剪貼簿要的格式）。
fn global_copy(bytes: &[u8]) -> Result<HGLOBAL> {
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let p = GlobalLock(mem) as *mut u8;
        if p.is_null() {
            let _ = GlobalFree(Some(mem));
            return Err(windows::core::Error::from_thread());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        let _ = GlobalUnlock(mem);
        Ok(mem)
    }
}

/// 打開剪貼簿、清空、放進每一種格式；任何一種放不進去就整個算失敗。
fn set_clipboard(owner: HWND, items: &[(u32, Vec<u8>)]) -> Result<()> {
    unsafe {
        OpenClipboard(Some(owner))?;
        let result = (|| {
            EmptyClipboard()?;
            for (format, bytes) in items {
                let mem = global_copy(bytes)?;
                // 放進去之後記憶體歸剪貼簿管；放失敗才要自己收。
                if let Err(e) =
                    SetClipboardData(*format, Some(windows::Win32::Foundation::HANDLE(mem.0)))
                {
                    let _ = GlobalFree(Some(mem));
                    return Err(e);
                }
            }
            Ok(())
        })();
        let _ = CloseClipboard();
        result
    }
}

/// 圖放進剪貼簿：PNG（瀏覽器、Office、聊天軟體優先拿這個）與傳統點陣圖（其他程式；系統會自己轉出更舊的格式）。
pub fn copy_image(owner: HWND, image: &Image, png: Vec<u8>) -> Result<()> {
    let png_format = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    set_clipboard(
        owner,
        &[(png_format, png), (u32::from(CF_DIB.0), dib(image))],
    )
}

pub fn copy_text(owner: HWND, text: &str) -> Result<()> {
    let bytes: Vec<u8> = text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    set_clipboard(owner, &[(u32::from(CF_UNICODETEXT.0), bytes)])
}

/// 剪貼簿裡的圖（剛截的、從別的程式複製的）；沒有圖回 `None`。
/// 跟系統要點陣圖（它會從各種圖片格式轉出來）再讀成由上往下的 32 位元；透明的地方一律當成不透明。
pub fn paste_image(owner: HWND) -> Result<Option<Image>> {
    let format = u32::from(CF_BITMAP.0);
    unsafe {
        if IsClipboardFormatAvailable(format).is_err() {
            return Ok(None);
        }
        OpenClipboard(Some(owner))?;
        let result = (|| {
            let bitmap = HBITMAP(GetClipboardData(format)?.0);
            let mut info = BITMAP::default();
            if GetObjectW(
                bitmap.into(),
                size_of::<BITMAP>() as i32,
                Some(&mut info as *mut _ as *mut _),
            ) == 0
            {
                return Err(Error::from_thread());
            }
            let (w, h) = (info.bmWidth, info.bmHeight);
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    // 負的 = 由上往下。
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut pixels = vec![0u8; w as usize * h as usize * BYTES_PER_PIXEL];
            let dc = GetDC(None);
            let lines = GetDIBits(
                dc,
                bitmap,
                0,
                h as u32,
                Some(pixels.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, dc);
            if lines == 0 {
                return Err(Error::from_thread());
            }
            for px in pixels.chunks_exact_mut(BYTES_PER_PIXEL) {
                px[3] = u8::MAX;
            }
            Ok(Some(Image {
                width: w,
                height: h,
                pixels,
            }))
        })();
        let _ = CloseClipboard();
        result
    }
}

/// 剪貼簿裡的檔案（在檔案總管按了複製）；沒有回空的。
pub fn copied_files(owner: HWND) -> Result<Vec<PathBuf>> {
    let format = u32::from(CF_HDROP.0);
    unsafe {
        if IsClipboardFormatAvailable(format).is_err() {
            return Ok(Vec::new());
        }
        OpenClipboard(Some(owner))?;
        let result = (|| {
            let drop = HDROP(GetClipboardData(format)?.0);
            let count = DragQueryFileW(drop, u32::MAX, None);
            Ok((0..count)
                .map(|i| {
                    let len = DragQueryFileW(drop, i, None) as usize;
                    let mut buf = vec![0u16; len + 1];
                    DragQueryFileW(drop, i, Some(&mut buf));
                    PathBuf::from(std::ffi::OsString::from_wide(&buf[..len]))
                })
                .collect())
        })();
        let _ = CloseClipboard();
        result
    }
}

/// 傳統點陣圖格式：檔頭接著由下往上的像素。
fn dib(image: &Image) -> Vec<u8> {
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: image.width,
        biHeight: image.height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let header_bytes = unsafe {
        std::slice::from_raw_parts(
            &header as *const _ as *const u8,
            size_of::<BITMAPINFOHEADER>(),
        )
    };
    let row = image.width as usize * BYTES_PER_PIXEL;
    let mut out = Vec::with_capacity(header_bytes.len() + row * image.height as usize);
    out.extend_from_slice(header_bytes);
    for y in (0..image.height as usize).rev() {
        out.extend_from_slice(&image.pixels[y * row..(y + 1) * row]);
    }
    out
}

/// 問使用者要存在哪裡（預設「圖片」資料夾、檔名帶時間）；按取消回 `None`。
/// 挑顏色的視窗離滑鼠多遠（放在滑鼠上面，不蓋住工具列）。
const PICKER_GAP_PX: i32 = 24;

/// 跳出 Windows 挑顏色的視窗（擋在 `owner` 前面、放在滑鼠旁邊），從 `initial` 開始挑；按取消是 `None`。
pub fn pick_color(owner: HWND, initial: [u8; 3]) -> Option<[u8; 3]> {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::Controls::Dialogs::{
        CC_ENABLEHOOK, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW,
    };
    let [r, g, b] = initial;
    let start = COLORREF(u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16);
    // 視窗右邊那 16 格「自訂色彩」：第一格放上次挑的，其他留白。
    let mut slots = [COLORREF(0x00FF_FFFF); 16];
    slots[0] = start;
    let mut cc = CHOOSECOLORW {
        lStructSize: size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: start,
        lpCustColors: slots.as_mut_ptr(),
        Flags: CC_FULLOPEN | CC_RGBINIT | CC_ENABLEHOOK,
        lpfnHook: Some(place_near_cursor),
        ..Default::default()
    };
    unsafe { ChooseColorW(&mut cc) }.as_bool().then(|| {
        let v = cc.rgbResult.0;
        [v as u8, (v >> 8) as u8, (v >> 16) as u8]
    })
}

/// 挑顏色的視窗本來擺在擁有者（蓋滿桌面的框選畫面）的左上角，離剛點的色塊很遠：搬到滑鼠上面。
unsafe extern "system" fn place_near_cursor(dlg: HWND, msg: u32, _: WPARAM, _: LPARAM) -> usize {
    if msg != WM_INITDIALOG {
        return 0;
    }
    unsafe {
        let mut p = POINT::default();
        let mut r = RECT::default();
        if GetCursorPos(&mut p).is_err() || GetWindowRect(dlg, &mut r).is_err() {
            return 0;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() {
            return 0;
        }
        let work = info.rcWork;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let x = (p.x - w / 2).clamp(work.left, (work.right - w).max(work.left));
        let above = p.y - PICKER_GAP_PX - h;
        let y = if above >= work.top {
            above
        } else {
            (p.y + PICKER_GAP_PX).min((work.bottom - h).max(work.top))
        };
        let _ = SetWindowPos(dlg, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
    }
    0
}

/// 使用者的圖片資料夾（在檔案總管搬過位置的話是新位置）。
pub fn pictures_dir() -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None).ok()?;
        let text = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        text.map(PathBuf::from)
    }
}

/// `dir` 裡還沒被用掉的檔名：`stem.png`，有了就 `stem_2.png`、`stem_3.png`…（同一秒存兩張不會蓋掉）。
pub fn free_path(dir: &std::path::Path, stem: &str) -> PathBuf {
    (1..)
        .map(|n| match n {
            1 => dir.join(format!("{stem}.png")),
            n => dir.join(format!("{stem}_{n}.png")),
        })
        .find(|p| !p.exists())
        .expect("some name is free")
}

pub fn ask_save_path(owner: Option<HWND>, file_name: &str) -> Result<Option<PathBuf>> {
    unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        let filter = [COMDLG_FILTERSPEC {
            pszName: w!("PNG 圖片"),
            pszSpec: w!("*.png"),
        }];
        dialog.SetFileTypes(&filter)?;
        dialog.SetDefaultExtension(w!("png"))?;
        dialog.SetFileName(&HSTRING::from(file_name))?;
        if let Ok(pictures) = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None) {
            let folder: Result<IShellItem> = SHCreateItemFromParsingName(pictures, None);
            CoTaskMemFree(Some(pictures.0 as _));
            if let Ok(folder) = folder {
                let _ = dialog.SetFolder(&folder);
            }
        }
        // 使用者按取消也是走錯誤這條（ERROR_CANCELLED）。
        if dialog.Show(owner).is_err() {
            return Ok(None);
        }
        let item = dialog.GetResult()?;
        let path = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let text = path.to_string().unwrap_or_default();
        CoTaskMemFree(Some(path.0 as _));
        Ok(Some(PathBuf::from(text)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_hanging_off_the_screen_is_pulled_back_onto_its_monitor() {
        let left = Area {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let right = Area {
            left: 1920,
            top: 0,
            right: 3840,
            bottom: 1080,
        };
        let pic = |l: i32, t: i32| Area {
            left: l,
            top: t,
            right: l + 400,
            bottom: t + 300,
        };
        assert_eq!(
            pull_onto_screen(pic(3700, 900), &[left, right]),
            pic(3440, 780)
        );
        assert_eq!(
            pull_onto_screen(pic(-200, 100), &[left, right]),
            pic(0, 100)
        );
        assert_eq!(
            pull_onto_screen(pic(100, 100), &[left, right]),
            pic(100, 100)
        );
    }

    #[test]
    fn pasting_past_the_edge_keeps_only_what_fits() {
        let mut dest = Image {
            width: 3,
            height: 2,
            pixels: vec![0; 3 * 2 * 4],
        };
        let src = Image {
            width: 2,
            height: 2,
            pixels: vec![9; 2 * 2 * 4],
        };
        dest.paste(&src, 2, -1);
        let painted: Vec<_> = (0..2)
            .flat_map(|y| (0..3).map(move |x| (x, y)))
            .filter(|&(x, y)| dest.rgb(x, y) == Some((9, 9, 9)))
            .collect();
        assert_eq!(painted, [(2, 0)]);
    }

    #[test]
    fn turning_moves_each_corner_where_it_belongs() {
        // 2×1：只有 (0, 0) 是黑的。
        let black = |im: &Image| {
            (0..im.height)
                .flat_map(|y| (0..im.width).map(move |x| (x, y)))
                .find(|&(x, y)| im.rgb(x, y) == Some((0, 0, 0)))
        };
        let im = image(2, 1);
        let right = im.turned(Turn::Right);
        assert_eq!((right.width, right.height), (1, 2));
        assert_eq!(black(&right), Some((0, 0)));
        assert_eq!(black(&im.turned(Turn::Left)), Some((0, 1)));
        assert_eq!(black(&im.turned(Turn::Mirror)), Some((1, 0)));
        assert_eq!(black(&im.turned(Turn::Upside)), Some((0, 0)));
        let around = (0..4).fold(im.clone(), |im, _| im.turned(Turn::Right));
        assert_eq!(around.pixels, im.pixels);
    }

    #[test]
    fn a_transparent_picture_file_is_laid_on_white() {
        // 半透明的紅（預乘）、完全透明、不透明的藍。
        let px = vec![0, 0, 128, 128, 0, 0, 0, 0, 255, 0, 0, 255];
        let image = Image::from_premultiplied(3, 1, px);
        assert_eq!(image.rgb(0, 0), Some((255, 127, 127)));
        assert_eq!(image.rgb(1, 0), Some((255, 255, 255)));
        assert_eq!(image.rgb(2, 0), Some((0, 0, 255)));
        assert!(image.pixels.chunks(4).all(|p| p[3] == u8::MAX));
    }

    fn image(w: i32, h: i32) -> Image {
        let pixels = (0..w * h).flat_map(|i| [i as u8, 0, 0, u8::MAX]).collect();
        Image {
            width: w,
            height: h,
            pixels,
        }
    }

    #[test]
    fn crop_keeps_the_right_pixels_and_clips_to_the_image() {
        let img = image(4, 3);
        let part = img.crop(&Area {
            left: 2,
            top: 1,
            right: 9,
            bottom: 9,
        });
        assert_eq!((part.width, part.height), (2, 2));
        // 第 1 列第 2 個像素是第 6 個。
        assert_eq!(part.rgb(0, 0), Some((0, 0, 6)));
        assert_eq!(part.rgb(1, 1), Some((0, 0, 11)));
    }

    #[test]
    fn the_clipboard_bitmap_runs_bottom_up() {
        let img = image(2, 2);
        let bytes = dib(&img);
        let pixels = &bytes[size_of::<BITMAPINFOHEADER>()..];
        // 第一列是圖的最後一列（像素 2）。
        assert_eq!(pixels[0], 2);
    }
}
