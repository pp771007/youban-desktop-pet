//! 釘在螢幕上的圖：一張圖一個最上層的小視窗，照原來的位置、一比一的大小擺著，拿來對照或照著打字。
//! 拖曳移動、滾輪縮放、Ctrl＋滾輪調透明度；雙擊或 Esc 收掉，右鍵選單有複製、存檔、收掉。
//!
//! 不跨重開保留：釘圖是看完就丟的參考。有釘圖時自動更新不會挑這時候換版（`quiet_for_update`），
//! 不會用著用著被收掉。
//!
//! 縮放、透明度的規則（`Frame::zoomed`、`opacity`）不碰視窗，可以直接測。

use std::ops::RangeInclusive;

use windows::Win32::Foundation::{COLORREF, D2DERR_RECREATE_TARGET, HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

use crate::snip_io::Image;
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
/// 外框的透明度：跟底下長得很像的畫面（釘的就是從那裡截的）分得出來，又不搶圖的戲。
const BORDER_ALPHA: f32 = 0.85;

/// 釘圖視窗收到的輸入（拖曳在視窗程序裡自己處理，不排進佇列：跟手才順）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinInput {
    Paint,
    /// 滾輪：一格 120；`x`、`y` 是螢幕座標。
    Wheel {
        delta: i32,
        ctrl: bool,
        x: i32,
        y: i32,
    },
    Close,
    Menu,
    Key {
        vk: u16,
        ctrl: bool,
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

struct Bound {
    target: ID2D1HwndRenderTarget,
    bitmap: ID2D1Bitmap,
    border: ID2D1SolidColorBrush,
}

pub struct Pin {
    hwnd: HWND,
    image: Image,
    zoom: i32,
    fade: i32,
    wheel_rest: i32,
    accent: Rgba,
    bound: Option<Bound>,
    /// 每張自己一個：收掉時連顯示卡上的記憶體一起放掉（同截圖畫面）。
    factory: ID2D1Factory,
}

impl Drop for Pin {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

impl Pin {
    /// 在 `at`（螢幕座標，圖的左上角）開一張釘圖，拿到焦點（Esc、Ctrl+C 馬上能用）。
    pub fn open(class: PCWSTR, image: Image, at: POINT, accent: Rgba) -> Result<Self> {
        let factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                class,
                w!("釘圖"),
                WS_POPUP,
                at.x,
                at.y,
                image.width,
                image.height,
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
            bound: None,
            factory,
        };
        pin.apply_opacity()?;
        pin.draw()?;
        unsafe {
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

    /// 滾輪：縮放（游標指著的那一點不動），按著 Ctrl 是調透明度。
    pub fn wheel(&mut self, delta: i32, ctrl: bool, x: i32, y: i32) -> Result<()> {
        let n = notches(&mut self.wheel_rest, delta);
        if n == 0 {
            return Ok(());
        }
        if ctrl {
            // 往上滾 = 更清楚。
            self.fade = (self.fade - n).clamp(*OPACITY_STEPS.start(), *OPACITY_STEPS.end());
            return self.apply_opacity();
        }
        let zoom = (self.zoom + n).clamp(*ZOOM_STEPS.start(), *ZOOM_STEPS.end());
        if zoom == self.zoom {
            return Ok(());
        }
        self.zoom = zoom;
        let s = scale(zoom);
        let w = ((self.image.width as f32 * s).round() as i32).max(1);
        let h = ((self.image.height as f32 * s).round() as i32).max(1);
        let f = self.frame().zoomed(w, h, x, y);
        unsafe {
            SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                f.x,
                f.y,
                f.w,
                f.h,
                SWP_NOACTIVATE,
            )?;
        }
        self.draw()
    }

    fn frame(&self) -> Frame {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut r);
        }
        Frame {
            x: r.left,
            y: r.top,
            w: r.right - r.left,
            h: r.bottom - r.top,
        }
    }

    fn apply_opacity(&self) -> Result<()> {
        let alpha = (opacity(self.fade) * 255.0).round() as u8;
        unsafe { SetLayeredWindowAttributes(self.hwnd, COLORREF(0), alpha, LWA_ALPHA) }
    }

    pub fn draw(&mut self) -> Result<()> {
        let f = self.frame();
        let size = D2D_SIZE_U {
            width: f.w.max(1) as u32,
            height: f.h.max(1) as u32,
        };
        if self.bound.is_none() {
            self.bound = Some(self.bind(size)?);
        }
        let b = self.bound.as_ref().expect("bound above");
        let rect = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: size.width as f32,
            bottom: size.height as f32,
        };
        // 一比一照原樣；縮放過才平滑（放大看清楚字、縮小不鋸齒）。
        let mode = if self.zoom == 0 {
            D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR
        } else {
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR
        };
        let result = unsafe {
            b.target.Resize(&size)?;
            b.target.BeginDraw();
            b.target.DrawBitmap(&b.bitmap, Some(&rect), 1.0, mode, None);
            let inset = D2D_RECT_F {
                left: 0.5,
                top: 0.5,
                right: rect.right - 0.5,
                bottom: rect.bottom - 0.5,
            };
            b.target.DrawRectangle(&inset, &b.border, 1.0, None);
            b.target.EndDraw(None, None)
        };
        // 顯示卡被重設（換驅動、從睡眠醒來）：重做畫布再畫一次。
        if let Err(e) = &result
            && e.code() == D2DERR_RECREATE_TARGET
        {
            self.bound = None;
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
            return Ok(());
        }
        result
    }

    fn bind(&self, size: D2D_SIZE_U) -> Result<Bound> {
        let format = D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        };
        unsafe {
            let target = self.factory.CreateHwndRenderTarget(
                &D2D1_RENDER_TARGET_PROPERTIES {
                    pixelFormat: format,
                    // 一個單位 = 一個實體像素。
                    dpiX: BASE_DPI,
                    dpiY: BASE_DPI,
                    ..Default::default()
                },
                &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd: self.hwnd,
                    pixelSize: size,
                    presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                },
            )?;
            let img = &self.image;
            let bitmap = target.CreateBitmap(
                D2D_SIZE_U {
                    width: img.width as u32,
                    height: img.height as u32,
                },
                Some(img.pixels.as_ptr() as *const _),
                img.width as u32 * 4,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: format,
                    dpiX: BASE_DPI,
                    dpiY: BASE_DPI,
                },
            )?;
            let border =
                target.CreateSolidColorBrush(&self.accent.with_alpha(BORDER_ALPHA), None)?;
            Ok(Bound {
                target,
                bitmap,
                border,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
