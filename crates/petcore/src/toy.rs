//! 畫點心與球（種類、物理、怎麼擺在 `petsim::toy`）。

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::core::Result;
use windows_numerics::Matrix3x2;

pub use petsim::toy::*;

use crate::render::{Canvas, Gfx, TRANSPARENT, matrix, rect, vector};
use crate::sprites::Wic;

/// 一個分層視窗＋畫點心／球。
pub struct ToyPainter {
    pub canvas: Canvas,
    wic: Wic,
    brush: ID2D1SolidColorBrush,
    /// 目前這一個的圖（縮成顯示大小）：(哪一種, 直徑, 點陣圖, 寬, 高)。換一個或換大小才重新解碼，只留一張。
    art: Option<(ToyKind, u32, ID2D1Bitmap, f32, f32)>,
}

impl ToyPainter {
    pub fn new(gfx: &Gfx) -> Result<Self> {
        let canvas = Canvas::new(gfx)?;
        let brush = unsafe { canvas.rt.CreateSolidColorBrush(&TRANSPARENT, None)? };
        Ok(Self {
            canvas,
            wic: Wic::new()?,
            brush,
            art: None,
        })
    }

    pub fn draw(&mut self, toy: &Toy) -> Result<()> {
        let (side, _) = toy.window();
        self.canvas.ensure_size(side, side)?;
        let size_key = toy.size.round() as u32;
        if !self
            .art
            .as_ref()
            .is_some_and(|(k, s, ..)| *k == toy.kind && *s == size_key)
        {
            let (bitmap, w, h) =
                self.wic
                    .load_embedded(toy.kind.art(), &self.canvas.target(), toy.size)?;
            self.art = Some((toy.kind, size_key, bitmap, w, h));
        }
        let (_, _, bitmap, w, h) = self.art.as_ref().expect("just loaded");
        let rt = &self.canvas.rt;
        let b = &self.brush;
        let layout = toy.layout((*w, *h));
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&TRANSPARENT));
            if let Some(shadow) = &layout.shadow {
                b.SetColor(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: SHADOW_ALPHA,
                });
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: vector(shadow.center),
                        radiusX: shadow.radius_x,
                        radiusY: shadow.radius_y,
                    },
                    b,
                );
            }
            rt.SetTransform(&matrix(layout.transform));
            rt.DrawBitmap(
                bitmap,
                Some(&rect(layout.dest)),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
            rt.SetTransform(&Matrix3x2::identity());
            rt.EndDraw(None, None)
        }
    }

    /// `origin` 是視窗左上角（`Toy::window`）。
    pub fn present(&self, hwnd: HWND, (x, y): (i32, i32), opacity: f32) -> Result<()> {
        self.canvas.present(hwnd, POINT { x, y }, opacity)
    }
}
