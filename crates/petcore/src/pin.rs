//! 釘在螢幕上的圖：一張圖一個最上層的小視窗，照原來的位置、一比一的大小擺著，拿來對照或照著打字。
//! 拖曳移動、滾輪縮放、Ctrl＋滾輪調透明度（正中間浮出比例）；雙擊或 Esc 收掉。
//! 鍵盤也行：方向鍵移 1 像素（Shift 一次 10）、＋／－縮放、Ctrl＋／－調透明度。中鍵回到原尺寸、完全不透明。
//! Shift＋雙擊縮成小縮圖（再雙擊放回來）；釘圖可以一次全部藏起來（快捷鍵在 `App`）。
//! 滑鼠移上去，圖下緣出現一排按鈕（比例／還原、複製、存檔、收掉）；右鍵選單也有。
//! 外圍一圈陰影，作用中的那張是強調色（畫法在 `pin_paint`）。
//!
//! 不跨重開保留：釘圖是看完就丟的參考。有釘圖時自動更新不會挑這時候換版（`quiet_for_update`），
//! 不會用著用著被收掉。
//!
//! 縮放、透明度的規則（`Frame::zoomed`、`opacity`）不碰視窗，可以直接測。

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, D2DERR_RECREATE_TARGET, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::IDWriteFactory;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
    HGDIOBJ, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::Ime::{HIMC, ImmAssociateContextEx};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCWSTR, Result, w};

use crate::pin_paint::{Bar, PinButton, PinPainter, PinScene, SHADOW_DIP, bar_layout};
use crate::snip_io::{Image, Turn};
use crate::theme::Rgba;

/// 滾輪一格放大／縮小幾倍；縮放記成「從原尺寸算起第幾格」，滾回來剛好是一比一。
const ZOOM_STEP: f32 = 1.1;
/// 最小約 0.1 倍、最大約 8 倍。
const ZOOM_STEPS: RangeInclusive<i32> = -24..=21;
/// Ctrl＋滾輪一格變透明多少；最淡留 20%，再淡就找不到了。
const OPACITY_STEP: f32 = 0.1;
const OPACITY_STEPS: RangeInclusive<i32> = 0..=8;
/// 一格滾輪的量（`WHEEL_DELTA`）：觸控板一次送的量比較小，累積滿一格才算。
const WHEEL_NOTCH: i32 = 120;
const BASE_DPI: f32 = 96.0;
/// 小縮圖的長邊（DIP）。
const THUMB_DIP: f32 = 96.0;
/// Shift＋方向鍵一次移幾像素。
const NUDGE_FAR_PX: i32 = 10;
/// 正中間浮出的比例：停多久、淡多久、多久重畫一次。
const CHIP_SHOW: Duration = Duration::from_millis(900);
const CHIP_FADE: Duration = Duration::from_millis(300);
const CHIP_TICK_MS: u32 = 30;
const CHIP_TIMER: usize = 1;

/// 釘圖視窗收到的輸入（拖曳在視窗程序裡自己處理，不排進佇列：跟手才順）。座標是視窗內的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinInput {
    Paint,
    Hover(i32, i32),
    Leave,
    /// 在按鈕列上按下又放開。
    Click(i32, i32),
    Focus(bool),
    /// 浮出的比例要更新（淡出）。
    Tick,
    /// 滾輪：一格 120；`x`、`y` 是螢幕座標。
    Wheel {
        delta: i32,
        ctrl: bool,
        x: i32,
        y: i32,
    },
    Close,
    /// Shift＋雙擊：縮成小縮圖／放回來。
    Thumb,
    /// 中鍵：回到原尺寸、完全不透明。
    Reset,
    Menu,
    Key {
        vk: u16,
        ctrl: bool,
        shift: bool,
    },
}

/// 視窗的位置與大小（螢幕像素）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Frame {
    /// 換成新的大小：`(px, py)` 那一點（游標）留在原地。
    pub fn zoomed(self, w: i32, h: i32, px: i32, py: i32) -> Frame {
        let keep = |at: i32, start: i32, old: i32, new: i32| {
            let fraction = (at - start) as f32 / old.max(1) as f32;
            at - (fraction * new as f32).round() as i32
        };
        Frame {
            x: keep(px, self.x, self.w, w),
            y: keep(py, self.y, self.h, h),
            w,
            h,
        }
    }
}

/// 縮放第幾格 → 倍數。
pub fn scale(steps: i32) -> f32 {
    ZOOM_STEP.powi(steps)
}

/// 小縮圖要縮成幾倍：長邊變成 `THUMB_DIP`；本來就比這小的不放大。
fn thumb_scale(width: i32, height: i32, dpi_scale: f32) -> f32 {
    let long = width.max(height).max(1) as f32;
    (THUMB_DIP * dpi_scale / long).min(1.0)
}

/// 透明度第幾格 → 不透明度（0 格 = 完全不透明）。
pub fn opacity(steps: i32) -> f32 {
    1.0 - OPACITY_STEP * steps as f32
}

/// 滾輪的量加上上次剩下的，滿一格的往外報（往上滾 = 正）。
fn notches(rest: &mut i32, delta: i32) -> i32 {
    *rest += delta;
    let n = *rest / WHEEL_NOTCH;
    *rest -= n * WHEEL_NOTCH;
    n
}

/// 畫好的一整張（含陰影）放在記憶體裡，交給 `UpdateLayeredWindow` 貼上去：視窗外圍才能是半透明的陰影。
struct Surface {
    rt: ID2D1DCRenderTarget,
    dc: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    w: i32,
    h: i32,
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.dib.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

thread_local! {
    /// 每張釘圖按鈕列的範圍（視窗內座標）：視窗程序拿來分辨「按按鈕」還是「拖圖」。
    static BARS: RefCell<HashMap<isize, D2D_RECT_F>> = RefCell::new(HashMap::new());
}

/// `(x, y)`（視窗內座標）在這張釘圖的按鈕列上。
pub fn in_bar(hwnd: HWND, x: i32, y: i32) -> bool {
    let (x, y) = (x as f32, y as f32);
    BARS.with_borrow(|bars| {
        bars.get(&(hwnd.0 as isize))
            .is_some_and(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
    })
}

pub struct Pin {
    hwnd: HWND,
    image: Image,
    zoom: i32,
    fade: i32,
    wheel_rest: i32,
    accent: Rgba,
    scale: f32,
    /// 圖外面畫陰影的寬度（像素）：視窗比圖大這麼多一圈。
    margin: i32,
    painter: PinPainter,
    surface: Option<Surface>,
    /// 每張自己一個：收掉時連顯示卡上的記憶體一起放掉（同截圖畫面）。
    factory: ID2D1Factory,
    focused: bool,
    /// 滑鼠在圖上（按鈕列才出現）、滑過哪顆按鈕。
    hovered: bool,
    hover: Option<PinButton>,
    bar: Option<Bar>,
    /// 正中間浮出的比例，什麼時候開始浮的。
    chip: Option<(String, Instant)>,
    /// 縮成小縮圖了（縮放的格數留著，放回來還是原本的大小）。
    thumb: bool,
    /// 滑鼠穿過去：點、滾輪都落到後面的視窗。
    through: bool,
    /// 被「全部藏起來」藏著。
    hidden: bool,
}

impl Drop for Pin {
    fn drop(&mut self) {
        BARS.with_borrow_mut(|bars| bars.remove(&(self.hwnd.0 as isize)));
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

impl Pin {
    /// 在 `at`（螢幕座標，圖的左上角）開一張釘圖，拿到焦點（Esc、Ctrl+C 馬上能用）。
    /// `scale` 是那個螢幕的縮放比例（陰影、按鈕的大小）。
    pub fn open(
        class: PCWSTR,
        image: Image,
        at: POINT,
        accent: Rgba,
        dwrite: &IDWriteFactory,
        scale: f32,
    ) -> Result<Self> {
        let factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let margin = (SHADOW_DIP * scale).ceil() as i32;
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                class,
                w!("釘圖"),
                WS_POPUP,
                at.x - margin,
                at.y - margin,
                image.width + 2 * margin,
                image.height + 2 * margin,
                None,
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?
        };
        let mut pin = Self {
            hwnd,
            image,
            zoom: 0,
            fade: 0,
            wheel_rest: 0,
            accent,
            scale,
            margin,
            painter: PinPainter::new(dwrite),
            surface: None,
            factory,
            focused: true,
            hovered: false,
            hover: None,
            bar: None,
            chip: None,
            thumb: false,
            through: false,
            hidden: false,
        };
        pin.draw()?;
        unsafe {
            // 釘圖沒有要打字的地方：中文輸入法開著的話，＋、－會被拿去組字，按了沒反應。
            let _ = ImmAssociateContextEx(hwnd, HIMC::default(), 0);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        Ok(pin)
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn image(&self) -> &Image {
        &self.image
    }

    /// 滾輪：縮放（游標指著的那一點不動），按著 Ctrl 是調透明度。正中間浮出現在的比例。
    pub fn wheel(&mut self, delta: i32, ctrl: bool, x: i32, y: i32) -> Result<()> {
        let n = notches(&mut self.wheel_rest, delta);
        self.change(n, ctrl, x, y)
    }

    /// ＋／－（按著 Ctrl 是透明度）：以圖的正中間縮放。
    pub fn step(&mut self, n: i32, ctrl: bool) -> Result<()> {
        let f = self.frame();
        self.change(n, ctrl, f.x + f.w / 2, f.y + f.h / 2)
    }

    /// 放大 `n` 格（負的是縮小），或 `ctrl` 時清楚 `n` 格。小縮圖只調透明度。
    fn change(&mut self, n: i32, ctrl: bool, x: i32, y: i32) -> Result<()> {
        if n == 0 || (self.thumb && !ctrl) {
            return Ok(());
        }
        if ctrl {
            // 往上滾 = 更清楚。
            self.fade = (self.fade - n).clamp(*OPACITY_STEPS.start(), *OPACITY_STEPS.end());
            let percent = (opacity(self.fade) * 100.0).round() as i32;
            self.show_chip(format!("不透明 {percent}%"));
            return self.draw();
        }
        let zoom = (self.zoom + n).clamp(*ZOOM_STEPS.start(), *ZOOM_STEPS.end());
        self.show_chip(format!("{}%", zoom_percent(zoom)));
        if zoom == self.zoom {
            return self.draw();
        }
        self.zoom_to(zoom, x, y)
    }

    /// 換到第 `zoom` 格：螢幕上 `(x, y)` 那一點不動。
    fn zoom_to(&mut self, zoom: i32, x: i32, y: i32) -> Result<()> {
        self.zoom = zoom;
        let (w, h) = self.size();
        let f = self.frame().zoomed(w, h, x, y);
        self.present(f)
    }

    /// 圖現在該多大：小縮圖是長邊固定的縮小版，不然照縮放的格數。
    fn size(&self) -> (i32, i32) {
        let s = if self.thumb {
            thumb_scale(self.image.width, self.image.height, self.scale)
        } else {
            scale(self.zoom)
        };
        let px = |v: i32| ((v as f32 * s).round() as i32).max(1);
        (px(self.image.width), px(self.image.height))
    }

    /// 回到原尺寸、完全不透明（小縮圖也放回來）；螢幕上 `(x, y)` 那一點不動。
    pub fn reset(&mut self, x: i32, y: i32) -> Result<()> {
        self.fade = 0;
        self.thumb = false;
        self.show_chip(format!("{}%", zoom_percent(0)));
        self.zoom_to(0, x, y)
    }

    /// 縮成小縮圖或放回來；螢幕上 `(x, y)`（游標）那一點不動，放回來時游標還在圖上。
    pub fn toggle_thumb(&mut self, x: i32, y: i32) -> Result<()> {
        self.thumb = !self.thumb;
        self.chip = None;
        self.zoom_to(self.zoom, x, y)
    }

    /// 圖的左上角在螢幕上的哪裡。
    pub fn origin(&self) -> POINT {
        let f = self.frame();
        POINT { x: f.x, y: f.y }
    }

    /// 畫完重點：換成新的圖，左上角放在 `at`，回到原尺寸、叫出來。
    pub fn replace(&mut self, image: Image, at: POINT) -> Result<()> {
        self.image = image;
        self.painter.reset();
        self.zoom = 0;
        self.thumb = false;
        self.chip = None;
        let (w, h) = self.size();
        self.present(Frame {
            x: at.x,
            y: at.y,
            w,
            h,
        })?;
        self.set_hidden(false);
        Ok(())
    }

    /// 轉 90 度或翻面：圖的正中間不動。
    pub fn turn(&mut self, turn: Turn) -> Result<()> {
        self.image = self.image.turned(turn);
        self.painter.reset();
        let f = self.frame();
        let (w, h) = self.size();
        self.present(Frame {
            x: f.x + (f.w - w) / 2,
            y: f.y + (f.h - h) / 2,
            w,
            h,
        })
    }

    /// 讓滑鼠穿過去，或接得住滑鼠。
    pub fn set_through(&mut self, through: bool) -> Result<()> {
        self.through = through;
        unsafe {
            let style = GetWindowLongW(self.hwnd, GWL_EXSTYLE);
            let bit = WS_EX_TRANSPARENT.0 as i32;
            SetWindowLongW(
                self.hwnd,
                GWL_EXSTYLE,
                if through { style | bit } else { style & !bit },
            );
        }
        // 滑鼠穿過去之後收不到「移開了」：按鈕列、焦點框現在就收掉。
        self.hovered = false;
        self.hover = None;
        self.focused = false;
        self.draw()
    }

    pub fn is_through(&self) -> bool {
        self.through
    }

    pub fn is_thumb(&self) -> bool {
        self.thumb
    }

    /// 方向鍵：移一格（`far` = Shift，一次 `NUDGE_FAR_PX`）。
    pub fn nudge(&mut self, dx: i32, dy: i32, far: bool) -> Result<()> {
        let n = if far { NUDGE_FAR_PX } else { 1 };
        let f = self.frame();
        self.present(Frame {
            x: f.x + dx * n,
            y: f.y + dy * n,
            ..f
        })
    }

    /// 全部藏起來／叫回來（叫回來不搶焦點）。
    pub fn set_hidden(&mut self, hidden: bool) {
        self.hidden = hidden;
        unsafe {
            let _ = ShowWindow(self.hwnd, if hidden { SW_HIDE } else { SW_SHOWNOACTIVATE });
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    fn show_chip(&mut self, text: String) {
        // 小縮圖上放不下，浮出來比縮圖還大。
        if self.thumb {
            return;
        }
        self.chip = Some((text, Instant::now()));
        unsafe {
            SetTimer(Some(self.hwnd), CHIP_TIMER, CHIP_TICK_MS, None);
        }
    }

    /// 浮出的比例：先停一下再淡掉，淡完就收。
    pub fn tick(&mut self) -> Result<()> {
        if let Some((_, since)) = &self.chip
            && since.elapsed() >= CHIP_SHOW + CHIP_FADE
        {
            self.chip = None;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), CHIP_TIMER);
            }
        }
        self.draw()
    }

    /// 滑鼠在圖上移動（視窗內座標）：按鈕列出現，滑過的按鈕亮起來。
    pub fn hover(&mut self, x: i32, y: i32) -> Result<()> {
        let was = (self.hovered, self.hover);
        self.hovered = true;
        // 第一次移進來還沒有按鈕列：先排好才知道滑在哪顆上。
        if self.bar.is_none() {
            self.bar = self.layout(self.frame());
        }
        self.hover = self
            .bar
            .as_ref()
            .and_then(|b| b.button_at(x as f32, y as f32));
        if was == (self.hovered, self.hover) {
            return Ok(());
        }
        self.draw()
    }

    pub fn leave(&mut self) -> Result<()> {
        self.hovered = false;
        self.hover = None;
        self.draw()
    }

    pub fn focus(&mut self, focused: bool) -> Result<()> {
        self.focused = focused;
        self.draw()
    }

    /// 在按鈕列上點了（視窗內座標）：比例那顆在這裡就回原尺寸，其他的交給外面。
    pub fn click(&mut self, x: i32, y: i32) -> Result<Option<PinButton>> {
        let Some(button) = self
            .bar
            .as_ref()
            .and_then(|b| b.button_at(x as f32, y as f32))
        else {
            return Ok(None);
        };
        if button != PinButton::Zoom {
            return Ok(Some(button));
        }
        let f = self.frame();
        self.reset(f.x + f.w / 2, f.y + f.h / 2)?;
        Ok(None)
    }

    /// 圖在螢幕上的位置與大小（視窗扣掉外面那圈陰影）。
    fn frame(&self) -> Frame {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut r);
        }
        let m = self.margin;
        Frame {
            x: r.left + m,
            y: r.top + m,
            w: r.right - r.left - 2 * m,
            h: r.bottom - r.top - 2 * m,
        }
    }

    /// 圖在視窗裡的範圍。
    fn image_rect(&self, f: Frame) -> D2D_RECT_F {
        let m = self.margin as f32;
        D2D_RECT_F {
            left: m,
            top: m,
            right: m + f.w as f32,
            bottom: m + f.h as f32,
        }
    }

    fn layout(&self, f: Frame) -> Option<Bar> {
        if !self.hovered || self.thumb {
            return None;
        }
        bar_layout(&self.image_rect(f), self.scale)
    }

    pub fn draw(&mut self) -> Result<()> {
        let f = self.frame();
        self.present(f)
    }

    /// 照 `f`（圖在螢幕上的位置與大小）畫好整張，一次貼上去（位置、大小、透明度一起換，不會閃）。
    fn present(&mut self, f: Frame) -> Result<()> {
        let m = self.margin;
        let (w, h) = ((f.w + 2 * m).max(1), (f.h + 2 * m).max(1));
        self.bar = self.layout(f);
        BARS.with_borrow_mut(|bars| match &self.bar {
            Some(bar) => {
                bars.insert(self.hwnd.0 as isize, bar.panel);
            }
            None => {
                bars.remove(&(self.hwnd.0 as isize));
            }
        });
        if self.hover.is_some() && self.bar.is_none() {
            self.hover = None;
        }
        if self.surface.as_ref().is_none_or(|s| (s.w, s.h) != (w, h)) {
            self.surface = Some(self.surface(w, h)?);
        }
        let chip_alpha = self.chip.as_ref().map(|(_, since)| {
            let e = since.elapsed();
            if e <= CHIP_SHOW {
                1.0
            } else {
                1.0 - ((e - CHIP_SHOW).as_secs_f32() / CHIP_FADE.as_secs_f32()).min(1.0)
            }
        });
        let scene = PinScene {
            image: &self.image,
            frame: self.image_rect(f),
            smooth: self.zoom != 0 || self.thumb,
            focused: self.focused,
            bar: self.bar.as_ref(),
            hover: self.hover,
            zoom_percent: zoom_percent(self.zoom),
            chip: self
                .chip
                .as_ref()
                .zip(chip_alpha)
                .map(|((t, _), a)| (t.as_str(), a)),
            accent: self.accent,
            scale: self.scale,
        };
        let surface = self.surface.as_ref().expect("made above");
        let drawn = unsafe {
            surface.rt.BindDC(
                surface.dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                },
            )?;
            surface.rt.BeginDraw();
            surface.rt.Clear(Some(&D2D1_COLOR_F::default()));
            let painted = self.painter.paint(&surface.rt.cast()?, &scene);
            painted.and(surface.rt.EndDraw(None, None))
        };
        // 顯示卡被重設（換驅動、從睡眠醒來）：重做畫布，下一次再畫。
        if let Err(e) = &drawn
            && e.code() == D2DERR_RECREATE_TARGET
        {
            self.surface = None;
            self.painter.reset();
            return Ok(());
        }
        drawn?;
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (opacity(self.fade) * 255.0).round() as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&POINT {
                    x: f.x - m,
                    y: f.y - m,
                }),
                Some(&SIZE { cx: w, cy: h }),
                Some(surface.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }

    fn surface(&mut self, w: i32, h: i32) -> Result<Surface> {
        // 換了大小就整組重做（畫布、記憶體裡的圖都綁著大小）。
        self.surface = None;
        self.painter.reset();
        unsafe {
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    // 負的 = 由上往下排。
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let dib = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let old = SelectObject(dc, dib.into());
            let rt = self
                .factory
                .CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    // 一個單位 = 一個實體像素。
                    dpiX: BASE_DPI,
                    dpiY: BASE_DPI,
                    ..Default::default()
                })?;
            Ok(Surface {
                rt,
                dc,
                dib,
                old,
                w,
                h,
            })
        }
    }
}

fn zoom_percent(zoom: i32) -> i32 {
    (scale(zoom) * 100.0).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thumbnail_shrinks_the_long_side_but_never_enlarges() {
        assert_eq!(thumb_scale(960, 480, 1.0), 0.1);
        assert_eq!(thumb_scale(480, 960, 1.5), 0.15);
        assert_eq!(thumb_scale(40, 30, 1.0), 1.0);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_cursor() {
        let f = Frame {
            x: 100,
            y: 100,
            w: 200,
            h: 100,
        };
        // 游標在右下角四分之三的地方：放大兩倍後那一點還在原地。
        let z = f.zoomed(400, 200, 250, 175);
        assert_eq!((z.x, z.y, z.w, z.h), (-50, 25, 400, 200));
        assert_eq!(z.zoomed(200, 100, 250, 175), f);
    }

    #[test]
    fn zoom_steps_come_back_to_exactly_one_to_one() {
        assert_eq!(scale(0), 1.0);
        assert!((scale(*ZOOM_STEPS.start()) - 0.1).abs() < 0.01);
        assert!((scale(*ZOOM_STEPS.end()) - 7.4).abs() < 0.1);
    }

    #[test]
    fn the_faintest_pin_is_still_visible() {
        assert_eq!(opacity(0), 1.0);
        assert!((opacity(*OPACITY_STEPS.end()) - 0.2).abs() < 1e-6);
    }

    #[test]
    fn small_touchpad_scrolls_add_up_to_a_notch() {
        let mut rest = 0;
        assert_eq!(notches(&mut rest, 40), 0);
        assert_eq!(notches(&mut rest, 40), 0);
        assert_eq!(notches(&mut rest, 40), 1);
        assert_eq!(notches(&mut rest, -240), -2);
        assert_eq!(rest, 0);
    }
}
