//! 把桌寵包的圖整理成顯示大小：清掉幾乎看不見的殘影、裁到角色外框、照身高縮放、找出身體重心。
//! 解碼與縮圖本身由呼叫端給（柚伴用 Windows 內建的，`petplay` 用 Rust 的套件）。

use std::collections::HashMap;
use std::ops::Deref;
use std::path::Path;

use petkit::pack::PetPack;
use petkit::states;

use crate::geom::Vec2;

/// 透明度低於這個（約 5%）的像素歸零：AI 圖外圍常有一大片 1～3% 的霧，看不到卻會撐大點擊範圍。
const ALPHA_NOISE: u8 = 12;
/// 透明度高於這個的補成完全不透明（AI 圖的角色本體常是 253、254）。
const ALPHA_SOLID: u8 = 248;
pub const BYTES_PER_PIXEL: u32 = 4;

/// 圖裡的一塊（像素）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// 清好殘影的一張原圖；`image` 是呼叫端自己的格式。
pub struct Trimmed<I> {
    pub image: I,
    pub bounds: Bounds,
    /// 重心離外框左上角多遠（原圖像素）。
    pub center: Vec2,
}

impl<I> Trimmed<I> {
    /// `found` 是 `clean_and_bound` 的結果；整張透明就照整張算。
    pub fn new(image: I, (width, height): (u32, u32), found: Option<(Bounds, Vec2)>) -> Self {
        let whole = Bounds {
            x: 0,
            y: 0,
            width,
            height,
        };
        let middle = Vec2 {
            x: width as f32 / 2.0,
            y: height as f32 / 2.0,
        };
        let (bounds, center) = found.unwrap_or((whole, middle));
        Self {
            image,
            bounds,
            center,
        }
    }
}

/// 一格縮成顯示大小後的尺寸（實體像素）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameSize {
    pub width: f32,
    pub height: f32,
    /// 身體重心離左緣多遠（不透明度加權的平均 x）。對齊腳底時用它不用外框中心：
    /// 舉起來的鈴鐺、伸出去的腳會把外框撐寬，用外框中心對齊的話換格時身體會左右跳。
    pub center_x: f32,
    /// 往上收多少，重心才跟同一組裡最高的那張同高（0 以上）。爬牆用：對齊腳底的話，身體縮起來時是頭往下掉；
    /// 對齊重心，伸長時頭往上、縮起來時腳往上收，手腳才像抓著牆。
    pub tuck: f32,
}

pub struct Frame<B> {
    pub bitmap: B,
    pub size: FrameSize,
}

impl<B> Deref for Frame<B> {
    type Target = FrameSize;

    fn deref(&self) -> &FrameSize {
        &self.size
    }
}

pub struct LoadedVariant<B> {
    pub weight: u32,
    pub procedural: bool,
    pub durations_ms: Vec<u32>,
    pub frames: Vec<Frame<B>>,
}

pub struct LoadedState<B> {
    pub looping: bool,
    pub variants: Vec<LoadedVariant<B>>,
}

pub struct SpriteSet<B> {
    pub states: HashMap<String, LoadedState<B>>,
    pub dpi: u32,
    /// 站姿的身高（實體像素），其他尺寸都以它為基準。
    pub base_height: f32,
    pub max_width: f32,
    pub max_height: f32,
}

impl<B> SpriteSet<B> {
    /// 載入整隻桌寵，縮成 `base_height`（實體像素）為站姿身高的大小。
    /// `trim`：解碼一張、清殘影（`clean_and_bound`）；`scale`：把外框內的部分縮成給的寬高。
    pub fn load<I, E>(
        pack: &PetPack,
        base_height: f32,
        dpi: u32,
        mut trim: impl FnMut(&Path) -> Result<Trimmed<I>, E>,
        mut scale: impl FnMut(&Trimmed<I>, u32, u32) -> Result<B, E>,
    ) -> Result<Self, E> {
        let mut out = Self {
            states: HashMap::new(),
            dpi,
            base_height,
            max_width: 0.0,
            max_height: 0.0,
        };
        for (state, anim) in &pack.states {
            let mut variants = Vec::with_capacity(anim.variants.len());
            for v in &anim.variants {
                let trimmed = v
                    .frames
                    .iter()
                    .map(|p| trim(p))
                    .collect::<Result<Vec<_>, E>>()?;
                // 同一組動作用同一個縮放比例，動作之間的高低差（跳起來、蹲下）才會保留。
                let tallest = trimmed.iter().map(|t| t.bounds.height).max();
                let k = base_height * v.height_ratio / tallest.unwrap_or(1).max(1) as f32;
                let above_feet = |t: &Trimmed<I>| (t.bounds.height as f32 - t.center.y) * k;
                let highest = trimmed.iter().map(above_feet).fold(0.0, f32::max);
                let mut frames = Vec::with_capacity(trimmed.len());
                for t in &trimmed {
                    let w = (t.bounds.width as f32 * k).round() as u32;
                    let h = (t.bounds.height as f32 * k).round() as u32;
                    let size = FrameSize {
                        width: w as f32,
                        height: h as f32,
                        center_x: t.center.x * k,
                        tuck: highest - above_feet(t),
                    };
                    out.max_width = out.max_width.max(size.width);
                    out.max_height = out.max_height.max(size.height);
                    frames.push(Frame {
                        bitmap: scale(t, w, h)?,
                        size,
                    });
                }
                variants.push(LoadedVariant {
                    weight: v.weight,
                    procedural: v.procedural,
                    durations_ms: v.durations_ms.clone(),
                    frames,
                });
            }
            out.states.insert(
                state.clone(),
                LoadedState {
                    looping: anim.looping,
                    variants,
                },
            );
        }
        debug_assert!(out.states.contains_key(states::IDLE));
        Ok(out)
    }
}

/// 就地清掉殘影、補滿近乎不透明的像素（預乘 BGRA），回傳角色外框與重心離外框左上角多遠；整張透明回傳 `None`。
pub fn clean_and_bound(pixels: &mut [u8], w: u32, h: u32, stride: u32) -> Option<(Bounds, Vec2)> {
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (u32::MAX, u32::MAX, 0, 0);
    let (mut mass, mut moment_x, mut moment_y) = (0u64, 0u64, 0u64);
    for y in 0..h {
        let row = &mut pixels[(y * stride) as usize..(y * stride + w * BYTES_PER_PIXEL) as usize];
        for (x, px) in row
            .as_chunks_mut::<{ BYTES_PER_PIXEL as usize }>()
            .0
            .iter_mut()
            .enumerate()
        {
            let a = px[3];
            if a <= ALPHA_NOISE {
                px.fill(0);
                continue;
            }
            if (ALPHA_SOLID..u8::MAX).contains(&a) {
                for c in &mut px[..3] {
                    *c = ((*c as u32 * u8::MAX as u32) / a as u32).min(u8::MAX as u32) as u8;
                }
                px[3] = u8::MAX;
            }
            let x = x as u32;
            mass += px[3] as u64;
            moment_x += px[3] as u64 * x as u64;
            moment_y += px[3] as u64 * y as u64;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    (min_x <= max_x).then(|| {
        let rect = Bounds {
            x: min_x,
            y: min_y,
            width: max_x - min_x + 1,
            height: max_y - min_y + 1,
        };
        // +0.5：像素的中心在格子中間。
        let from = |moment: u64, edge: u32| moment as f32 / mass as f32 + 0.5 - edge as f32;
        let center = Vec2 {
            x: from(moment_x, min_x),
            y: from(moment_y, min_y),
        };
        (rect, center)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_follows_the_body_not_a_prop_sticking_out() {
        // 一列 20 格：0～9 是身體，19 是舉出去的一個小鈴鐺。外框中心在 10，身體中心在 5。
        let (w, h) = (20u32, 1u32);
        let mut px = vec![0u8; (w * BYTES_PER_PIXEL) as usize];
        for x in (0..10).chain([19]) {
            px[x * 4..x * 4 + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
        let (rect, center) = clean_and_bound(&mut px, w, h, w * BYTES_PER_PIXEL).unwrap();
        assert_eq!(rect.width, 20);
        // 重心 = (0+…+9+19)/11 + 半格 ≈ 6.3：被鈴鐺拉過去一點點，遠不到外框中心。
        assert!(
            (center.x - (64.0 / 11.0 + 0.5)).abs() < 0.01,
            "center {center:?}"
        );
    }

    #[test]
    fn haze_is_removed_and_body_becomes_opaque() {
        // 4×2：一顆幾乎透明的霧、一顆 253 的本體、其他全透明。
        let (w, h, stride) = (4u32, 2u32, 16u32);
        let mut px = vec![0u8; (stride * h) as usize];
        px[0..4].copy_from_slice(&[3, 3, 3, 3]);
        let body = (stride + 2 * 4) as usize;
        px[body..body + 4].copy_from_slice(&[100, 100, 100, 253]);
        let (rect, _) = clean_and_bound(&mut px, w, h, stride).unwrap();
        assert_eq!(&px[0..4], &[0, 0, 0, 0]);
        assert_eq!(px[body + 3], 255);
        assert_eq!((rect.x, rect.y, rect.width, rect.height), (2, 1, 1, 1));
    }
}
