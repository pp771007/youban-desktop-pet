//! 畫圖：Direct2D（軟體算圖）畫進記憶體點陣圖，再用 `UpdateLayeredWindow` 貼成逐像素透明的視窗。
//! 用分層視窗而不是 DirectComposition：透明的像素滑鼠會自動穿透到底下的視窗，不用自己切換穿透狀態；
//! 桌寵與提醒卡都只有幾百像素見方，軟體算圖的成本很小。畫布還是會壞（系統記憶體不夠時），
//! 綁在上面的圖和筆刷要一起重做：見 `app::redraw_glue`。

use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};
use windows::core::{Interface, Result};
use windows_numerics::{Matrix3x2, Vector2};

use petsim::compose::{Op, ops};
pub use petsim::compose::{Scene, anchor, mouth_point, window_size};
use petsim::geom::{Affine, Vec2};

use crate::behavior::Rect;
use crate::effects::EffectPainter;

pub const TRANSPARENT: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.0,
};

pub fn vector(p: Vec2) -> Vector2 {
    Vector2 { X: p.x, Y: p.y }
}

pub fn rect(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

pub fn matrix(a: Affine) -> Matrix3x2 {
    Matrix3x2 {
        M11: a.m11,
        M12: a.m12,
        M21: a.m21,
        M22: a.m22,
        M31: a.dx,
        M32: a.dy,
    }
}

/// 全程式共用的繪圖與文字工廠。
#[derive(Clone)]
pub struct Gfx {
    pub d2d: ID2D1Factory,
    pub dwrite: IDWriteFactory,
}

impl Gfx {
    pub fn new() -> Result<Self> {
        unsafe {
            Ok(Self {
                d2d: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                dwrite: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
            })
        }
    }
}

struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    bits: *const u8,
    previous: HGDIOBJ,
    width: i32,
    height: i32,
}

impl Drop for Surface {
    fn drop(&mut self) {
        crate::shots::forget(self.bits);
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// 一個分層視窗的畫布：Direct2D 畫進記憶體點陣圖，再整張貼到螢幕。
pub struct Canvas {
    pub rt: ID2D1DCRenderTarget,
    surface: Option<Surface>,
}

impl Canvas {
    pub fn new(gfx: &Gfx) -> Result<Self> {
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            ..Default::default()
        };
        Ok(Self {
            rt: unsafe { gfx.d2d.CreateDCRenderTarget(&props)? },
            surface: None,
        })
    }

    pub fn target(&self) -> ID2D1RenderTarget {
        self.rt.cast().expect("DC render target is a render target")
    }

    pub fn size(&self) -> (i32, i32) {
        self.surface
            .as_ref()
            .map_or((0, 0), |s| (s.width, s.height))
    }

    /// 大小變了才重建點陣圖。
    pub fn ensure_size(&mut self, width: i32, height: i32) -> Result<()> {
        if self
            .surface
            .as_ref()
            .is_some_and(|s| s.width == width && s.height == height)
        {
            return Ok(());
        }
        self.surface = None;
        unsafe {
            let dc = CreateCompatibleDC(None);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let previous = SelectObject(dc, bitmap.into());
            self.rt.BindDC(
                dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                },
            )?;
            self.surface = Some(Surface {
                dc,
                bitmap,
                bits: bits as *const u8,
                previous,
                width,
                height,
            });
        }
        Ok(())
    }

    /// 把畫好的內容貼到螢幕上；`origin` 是視窗左上角，`opacity` 0～1 整體透明度。
    pub fn present(&self, hwnd: HWND, origin: POINT, opacity: f32) -> Result<()> {
        let s = self.surface.as_ref().expect("ensure_size before present");
        present_layered(hwnd, s.dc, s.bits, (s.width, s.height), origin, opacity)
    }

    /// 目前畫好的內容（預乘 BGRA，由上往下），給截圖工具用。
    pub fn pixels(&self) -> &[u8] {
        let s = self.surface.as_ref().expect("ensure_size before pixels");
        unsafe { std::slice::from_raw_parts(s.bits, (s.width * s.height * 4) as usize) }
    }
}

/// 把 `dc` 裡的點陣圖（`bits` 是它的像素，預乘 BGRA）整張貼成分層視窗，`origin` 是視窗左上角、`opacity` 0～1 整體透明度。
/// 順便記下來給 `--shot` 合成（`shots`）；點陣圖釋放前要呼叫 `shots::forget`。
pub fn present_layered(
    hwnd: HWND,
    dc: HDC,
    bits: *const u8,
    (width, height): (i32, i32),
    origin: POINT,
    opacity: f32,
) -> Result<()> {
    let alpha = (opacity.clamp(0.0, 1.0) * u8::MAX as f32).round() as u8;
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: alpha,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    unsafe {
        UpdateLayeredWindow(
            hwnd,
            None,
            Some(&origin),
            Some(&SIZE {
                cx: width,
                cy: height,
            }),
            Some(dc),
            Some(&POINT { x: 0, y: 0 }),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        )?;
    }
    crate::shots::posted(hwnd, bits, width, height, alpha);
    Ok(())
}

pub struct PetRenderer {
    pub canvas: Canvas,
    target: ID2D1RenderTarget,
    effects: EffectPainter,
}

impl PetRenderer {
    pub fn new(gfx: &Gfx) -> Result<Self> {
        let canvas = Canvas::new(gfx)?;
        Ok(Self {
            target: canvas.target(),
            canvas,
            effects: EffectPainter::new()?,
        })
    }

    /// `anchor` 是腳底在視窗裡的位置。
    pub fn draw(&mut self, anchor: Vec2, bitmap: &ID2D1Bitmap, scene: &Scene) -> Result<()> {
        self.draw_ops(bitmap, &ops(anchor, scene), scene.base_height)
    }

    /// 由後往前貼 `list`；`height` 是站姿身高（特效的圖照它解碼）。
    pub fn draw_ops(&mut self, bitmap: &ID2D1Bitmap, list: &[Op], height: f32) -> Result<()> {
        let rt = &self.canvas.rt;
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&TRANSPARENT));
        }
        let mut drawn = Ok(());
        for op in list {
            let done = match op {
                Op::Stamp(stamp) => self.effects.draw(&self.target, stamp, height),
                Op::Pet {
                    dest,
                    transform,
                    alpha,
                    clip,
                } => {
                    unsafe {
                        if let Some(c) = clip {
                            rt.PushAxisAlignedClip(&rect(*c), D2D1_ANTIALIAS_MODE_ALIASED);
                        }
                        rt.SetTransform(&matrix(*transform));
                        rt.DrawBitmap(
                            bitmap,
                            Some(&rect(*dest)),
                            *alpha,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                        rt.SetTransform(&Matrix3x2::identity());
                        if clip.is_some() {
                            rt.PopAxisAlignedClip();
                        }
                    }
                    Ok(())
                }
            };
            drawn = drawn.and(done);
        }
        drawn.and(unsafe { rt.EndDraw(None, None) })
    }
}
