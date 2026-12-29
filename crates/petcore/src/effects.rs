//! 把特效的圖貼上去（什麼時候出現、貼在哪在 `petsim::effects`），以及點心、球落地那一陣煙自己的小視窗。

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::UI::WindowsAndMessaging::{
    IsWindowVisible, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow,
};
use windows::core::Result;
use windows_numerics::Matrix3x2;

use petsim::effects::{Anchor, DUST_START_X, Sheet, Stamp, dust_reach, front};
pub use petsim::effects::{Effects, WeatherFx};
use petsim::geom::Vec2;

use crate::behavior::Emote;
use crate::render::{Canvas, Gfx, TRANSPARENT, matrix, rect};
use crate::sprites::Wic;

/// 點心、球落地的那一陣煙：自己一個小視窗（滑鼠點得穿），擺在落地的地方，煙散了就藏起來。
/// 桌寵的特效畫在桌寵的視窗裡、以牠的腳為準，畫不到別的地方。
pub struct GroundPuff {
    canvas: Canvas,
    painter: EffectPainter,
    effects: Effects,
    /// 落地點（螢幕座標，東西的底部中心）。
    at: (f32, f32),
    /// 煙照多高的桌寵來畫：讓煙剛好從東西的兩側冒出來。
    height: f32,
}

impl GroundPuff {
    pub fn new(gfx: &Gfx) -> Result<Self> {
        Ok(Self {
            canvas: Canvas::new(gfx)?,
            painter: EffectPainter::new()?,
            effects: Effects::default(),
            at: (0.0, 0.0),
            height: 0.0,
        })
    }

    /// `width`：落地的東西多寬；`drop`：從多高落下來（都是實體像素）。
    pub fn spawn(&mut self, x: f32, y: f32, width: f32, drop: f32, now: f64) {
        self.height = width / (2.0 * DUST_START_X);
        self.effects = Effects::default();
        self.effects.spawn(
            Emote::Dust {
                drop: drop / self.height,
            },
            now,
        );
        self.at = (x, y);
    }

    pub fn active(&self) -> bool {
        self.effects.active()
    }

    /// 畫進畫布（不貼到視窗）；回傳視窗該擺在螢幕的哪裡。
    fn draw(&mut self, now: f64) -> Result<POINT> {
        let h = self.height;
        let (side, up, down) = dust_reach();
        let (w, ht) = ((2.0 * side * h).ceil(), ((up + down) * h).ceil());
        self.canvas.ensure_size(w as i32, ht as i32)?;
        let feet = Vec2 {
            x: w / 2.0,
            y: up * h,
        };
        let anchor = Anchor {
            head: Vec2 {
                x: feet.x,
                y: feet.y - h,
            },
            feet,
            height: h,
            facing_left: false,
        };
        let rt = self.canvas.target();
        unsafe {
            self.canvas.rt.BeginDraw();
            self.canvas.rt.Clear(Some(&TRANSPARENT));
        }
        let drawn = front(&self.effects, now, anchor)
            .iter()
            .try_for_each(|stamp| self.painter.draw(&rt, stamp, h));
        unsafe { self.canvas.rt.EndDraw(None, None)? };
        drawn?;
        Ok(POINT {
            x: (self.at.0 - feet.x).round() as i32,
            y: (self.at.1 - feet.y).round() as i32,
        })
    }

    /// 畫一格，整體再乘上 `opacity`（0～1）；煙散了就把視窗藏起來。
    pub fn update(&mut self, hwnd: HWND, now: f64, opacity: f32) -> Result<()> {
        if !self.effects.active() {
            return Ok(());
        }
        self.effects.prune(now);
        if !self.effects.active() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            return Ok(());
        }
        let origin = self.draw(now)?;
        self.canvas.present(hwnd, origin, opacity)?;
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        }
        Ok(())
    }
}

struct Sprite {
    bitmap: ID2D1Bitmap,
    width: f32,
    height: f32,
}

/// 解碼好的一組圖。桌寵大小或縮放比例變了才重新解碼；沒用到的那組不解碼。
struct Decoded {
    sheet: Sheet,
    /// 解碼時的長邊像素。
    side: u32,
    sprites: Vec<Sprite>,
}

pub struct EffectPainter {
    wic: Wic,
    decoded: Vec<Decoded>,
}

impl EffectPainter {
    pub fn new() -> Result<Self> {
        Ok(Self {
            wic: Wic::new()?,
            decoded: Vec::new(),
        })
    }

    /// 這張圖所在的那一組，照身高 `height` 解碼好。
    fn sprite(&mut self, rt: &ID2D1RenderTarget, stamp: &Stamp, height: f32) -> Result<&Sprite> {
        let side = stamp.sheet.side(height);
        let found = self
            .decoded
            .iter()
            .position(|d| d.sheet == stamp.sheet && d.side == side);
        let at = match found {
            Some(at) => at,
            None => {
                let sprites = stamp
                    .sheet
                    .files()
                    .iter()
                    .map(|png| {
                        self.wic.load_embedded(png, rt, side as f32).map(
                            |(bitmap, width, height)| Sprite {
                                bitmap,
                                width,
                                height,
                            },
                        )
                    })
                    .collect::<Result<_>>()?;
                self.decoded.retain(|d| d.sheet != stamp.sheet);
                self.decoded.push(Decoded {
                    sheet: stamp.sheet,
                    side,
                    sprites,
                });
                self.decoded.len() - 1
            }
        };
        Ok(&self.decoded[at].sprites[stamp.index])
    }

    pub fn draw(&mut self, rt: &ID2D1RenderTarget, stamp: &Stamp, height: f32) -> Result<()> {
        let s = self.sprite(rt, stamp, height)?;
        let Some((dest, transform)) = stamp.place((s.width, s.height)) else {
            return Ok(());
        };
        unsafe {
            rt.SetTransform(&matrix(transform));
            rt.DrawBitmap(
                &s.bitmap,
                Some(&rect(dest)),
                stamp.alpha.clamp(0.0, 1.0),
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
            rt.SetTransform(&Matrix3x2::identity());
        }
        Ok(())
    }
}
