//! 偶爾飛來桌寵身邊的小蟲（蝴蝶、蜻蜓、蜜蜂）：從螢幕邊飛進來、在牠頭上前方繞一陣子、被撲就閃開，最後飛走。
//! 飛行是純邏輯（時間由呼叫端餵、可以測），畫在自己的分層視窗（滑鼠點得穿）。

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::*;
use windows::core::Result;
use windows_numerics::Matrix3x2;

use crate::render::{Canvas, Gfx, TRANSPARENT};
use crate::sprites::Wic;

/// 在桌寵身邊繞多久（秒，隨機範圍）才飛走。
const VISIT_SECS: (f32, f32) = (30.0, 45.0);
/// 繞的中心：在桌寵腳底上方幾個身高、左右最多離牠幾個身高（中心會慢慢左右移，牠才會跑來跑去）。
const HOVER_ABOVE_HEIGHTS: f32 = 1.25;
const HOVER_SWAY_HEIGHTS: f32 = 1.6;
const HOVER_SWAY_HZ: f32 = 0.07;
/// 被撲：往上、往旁邊閃多遠（以身高計）、閃多久、閃的時候快幾倍。
const DODGE_UP_HEIGHTS: f32 = 1.1;
const DODGE_SIDE_HEIGHTS: f32 = 1.3;
const DODGE_SECS: f32 = 1.2;
const DODGE_SPEED_MUL: f32 = 2.0;
/// 飛走：往上飛的速度佔水平速度多少。
const LEAVE_RISE: f32 = 0.6;
/// 轉向有多快（越大越跟得上目標點；太大會像瞬移）。
const STEER: f32 = 3.0;
/// 視窗比蟲大多少（翻面、晃動時不會被切掉）。
const WINDOW_PER_SIZE: f32 = 1.3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CritterKind {
    Butterfly,
    Dragonfly,
    Bee,
}

/// 每一種怎麼飛：最快多快（身高／秒）、上下晃多大（身高）多快、翅膀一秒拍幾下、多大（身高）。
struct Flight {
    speed: f32,
    bob: f32,
    bob_hz: f32,
    flap_hz: f32,
    size: f32,
}

impl CritterKind {
    pub const ALL: [CritterKind; 3] = [
        CritterKind::Butterfly,
        CritterKind::Dragonfly,
        CritterKind::Bee,
    ];

    /// `pick` 0～1：隨機挑一種，但不跟 `last` 一樣。
    pub fn pick_other(last: Option<CritterKind>, pick: f32) -> CritterKind {
        let choices: Vec<CritterKind> =
            Self::ALL.into_iter().filter(|k| Some(*k) != last).collect();
        choices[(pick * choices.len() as f32) as usize % choices.len()]
    }

    fn flight(self) -> Flight {
        match self {
            // 蝴蝶慢慢飄、上下晃得大；蜻蜓快、晃得小；蜜蜂小小的、抖得快。
            CritterKind::Butterfly => Flight {
                speed: 1.4,
                bob: 0.22,
                bob_hz: 1.6,
                flap_hz: 5.0,
                size: 0.32,
            },
            CritterKind::Dragonfly => Flight {
                speed: 3.2,
                bob: 0.08,
                bob_hz: 0.8,
                flap_hz: 14.0,
                size: 0.36,
            },
            CritterKind::Bee => Flight {
                speed: 2.2,
                bob: 0.06,
                bob_hz: 6.0,
                flap_hz: 16.0,
                size: 0.26,
            },
        }
    }

    fn art(self, frame: usize) -> &'static [u8] {
        match (self, frame) {
            (CritterKind::Butterfly, 0) => include_bytes!("../assets/life/butterfly_01.png"),
            (CritterKind::Butterfly, _) => include_bytes!("../assets/life/butterfly_02.png"),
            (CritterKind::Dragonfly, 0) => include_bytes!("../assets/life/dragonfly_01.png"),
            (CritterKind::Dragonfly, _) => include_bytes!("../assets/life/dragonfly_02.png"),
            (CritterKind::Bee, 0) => include_bytes!("../assets/life/bee_01.png"),
            (CritterKind::Bee, _) => include_bytes!("../assets/life/bee_02.png"),
        }
    }
}

/// 牠能飛的範圍（桌寵所在螢幕的工作區域，實體像素）。
#[derive(Debug, Clone, Copy)]
pub struct Sky {
    pub left: f32,
    pub right: f32,
    pub top: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Visiting {
        until: f32,
    },
    /// 往 `dir`（-1 左、1 右）飛出螢幕。
    Leaving {
        dir: f32,
    },
}

#[derive(Debug, Clone)]
pub struct Critter {
    pub kind: CritterKind,
    /// 中心點（實體像素）。
    pub x: f32,
    pub y: f32,
    vx: f32,
    vy: f32,
    age: f32,
    phase: Phase,
    /// 閃開中：還剩幾秒、往哪邊。
    dodge: Option<(f32, f32)>,
    /// 繞的中心從哪個相位開始晃（每隻不一樣）。
    sway_phase: f32,
    facing_left: bool,
}

impl Critter {
    /// 從桌寵離得比較遠的那一側螢幕邊飛進來；`picks` 是兩個 0～1 的亂數（停留多久、從哪個相位開始晃）。
    pub fn arrive(
        kind: CritterKind,
        sky: Sky,
        pet: (f32, f32),
        pet_height: f32,
        picks: (f32, f32),
    ) -> Self {
        let from_left = pet.0 - sky.left > sky.right - pet.0;
        let size = kind.flight().size * pet_height;
        let x = if from_left {
            sky.left - size
        } else {
            sky.right + size
        };
        let y = (pet.1 - pet_height * HOVER_ABOVE_HEIGHTS * 1.4).max(sky.top + size);
        Self {
            kind,
            x,
            y,
            vx: 0.0,
            vy: 0.0,
            age: 0.0,
            phase: Phase::Visiting {
                until: VISIT_SECS.0 + (VISIT_SECS.1 - VISIT_SECS.0) * picks.0,
            },
            dodge: None,
            sway_phase: picks.1 * std::f32::consts::TAU,
            facing_left: !from_left,
        }
    }

    /// 直徑（實體像素）。
    pub fn size(&self, pet_height: f32) -> f32 {
        self.kind.flight().size * pet_height
    }

    /// 被桌寵撲了：往上、往離牠遠的那邊閃開。
    pub fn startle(&mut self, pet_x: f32) {
        let away = if self.x >= pet_x { 1.0 } else { -1.0 };
        self.dodge = Some((DODGE_SECS, away));
    }

    /// 還在桌寵身邊繞（還沒開始飛走）。
    pub fn visiting(&self) -> bool {
        matches!(self.phase, Phase::Visiting { .. })
    }

    /// 推進一格；回傳 `true` = 飛出螢幕了，可以收掉。
    pub fn update(&mut self, dt: f32, pet: (f32, f32), pet_height: f32, sky: Sky) -> bool {
        self.age += dt;
        let f = self.kind.flight();
        let h = pet_height;
        if let Phase::Visiting { until } = self.phase
            && self.age >= until
        {
            let dir = if self.x - sky.left < sky.right - self.x {
                -1.0
            } else {
                1.0
            };
            self.phase = Phase::Leaving { dir };
        }
        let mut speed = f.speed * h;
        let (tx, ty) = match self.phase {
            Phase::Leaving { dir } => (self.x + dir * h * 4.0, self.y - h * 4.0 * LEAVE_RISE),
            Phase::Visiting { .. } => {
                let sway =
                    (self.age * HOVER_SWAY_HZ * std::f32::consts::TAU + self.sway_phase).sin();
                let mut tx = pet.0 + sway * HOVER_SWAY_HEIGHTS * h;
                let mut ty = pet.1 - HOVER_ABOVE_HEIGHTS * h;
                if let Some((left, away)) = self.dodge.as_mut() {
                    *left -= dt;
                    tx = pet.0 + *away * DODGE_SIDE_HEIGHTS * h;
                    ty -= DODGE_UP_HEIGHTS * h;
                    speed *= DODGE_SPEED_MUL;
                }
                if self.dodge.is_some_and(|(left, _)| left <= 0.0) {
                    self.dodge = None;
                }
                (tx, ty.max(sky.top + self.size(h)))
            }
        };
        // 朝目標點轉向（速度有上限），再疊上下晃動。
        let (dx, dy) = (tx - self.x, ty - self.y);
        let dist = dx.hypot(dy).max(1.0);
        let want = (dist / h).min(1.0) * speed;
        let k = (STEER * dt).min(1.0);
        self.vx += (dx / dist * want - self.vx) * k;
        self.vy += (dy / dist * want - self.vy) * k;
        let bob = f.bob
            * h
            * f.bob_hz
            * std::f32::consts::TAU
            * (self.age * f.bob_hz * std::f32::consts::TAU).cos();
        self.x += self.vx * dt;
        self.y += (self.vy + bob) * dt;
        if self.vx.abs() > h * 0.05 {
            self.facing_left = self.vx < 0.0;
        }
        let margin = self.size(h);
        matches!(self.phase, Phase::Leaving { .. })
            && (self.x < sky.left - margin
                || self.x > sky.right + margin
                || self.y < sky.top - margin)
    }

    /// 這一格畫哪一張（翅膀拍動）。
    fn frame(&self) -> usize {
        (self.age * self.kind.flight().flap_hz * 2.0) as usize % 2
    }

    /// 視窗大小（正方形）與左上角位置。
    pub fn window(&self, pet_height: f32) -> (i32, POINT) {
        let side = (self.size(pet_height) * WINDOW_PER_SIZE).ceil() as i32;
        (
            side,
            POINT {
                x: (self.x - side as f32 / 2.0).round() as i32,
                y: (self.y - side as f32 / 2.0).round() as i32,
            },
        )
    }
}

/// 縮成顯示大小的一張圖：(點陣圖, 寬, 高)。
type Frame = (ID2D1Bitmap, f32, f32);

/// 一個分層視窗＋畫小蟲。
pub struct CritterPainter {
    pub canvas: Canvas,
    wic: Wic,
    /// 目前這隻的兩張圖：(哪一種, 大小, 兩張)。換一隻或換大小才重新解碼。
    art: Option<(CritterKind, u32, Vec<Frame>)>,
}

impl CritterPainter {
    pub fn new(gfx: &Gfx) -> Result<Self> {
        Ok(Self {
            canvas: Canvas::new(gfx)?,
            wic: Wic::new()?,
            art: None,
        })
    }

    pub fn draw(&mut self, c: &Critter, pet_height: f32) -> Result<()> {
        let (side, _) = c.window(pet_height);
        self.canvas.ensure_size(side, side)?;
        let size = c.size(pet_height);
        let key = size.round() as u32;
        if !self
            .art
            .as_ref()
            .is_some_and(|(k, s, _)| *k == c.kind && *s == key)
        {
            let frames = (0..2)
                .map(|i| {
                    self.wic
                        .load_embedded(c.kind.art(i), &self.canvas.target(), size)
                })
                .collect::<Result<Vec<_>>>()?;
            self.art = Some((c.kind, key, frames));
        }
        let (_, _, frames) = self.art.as_ref().expect("just loaded");
        let (bitmap, w, h) = &frames[c.frame()];
        let mid = side as f32 / 2.0;
        let dest = D2D_RECT_F {
            left: mid - w / 2.0,
            top: mid - h / 2.0,
            right: mid + w / 2.0,
            bottom: mid + h / 2.0,
        };
        let rt = &self.canvas.rt;
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&TRANSPARENT));
            // 圖都是面向右畫的：往左飛就左右翻過來。
            if c.facing_left {
                rt.SetTransform(
                    &(Matrix3x2::translation(-mid, 0.0)
                        * Matrix3x2 {
                            M11: -1.0,
                            M12: 0.0,
                            M21: 0.0,
                            M22: 1.0,
                            M31: 0.0,
                            M32: 0.0,
                        }
                        * Matrix3x2::translation(mid, 0.0)),
                );
            }
            rt.DrawBitmap(
                bitmap,
                Some(&dest),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
            rt.SetTransform(&Matrix3x2::identity());
            rt.EndDraw(None, None)
        }
    }

    pub fn present(&self, hwnd: HWND, origin: POINT, opacity: f32) -> Result<()> {
        self.canvas.present(hwnd, origin, opacity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;
    const H: f32 = 128.0;
    const SKY: Sky = Sky {
        left: 0.0,
        right: 1920.0,
        top: 0.0,
    };

    #[test]
    fn never_picks_the_same_kind_as_last_time() {
        for last in CritterKind::ALL {
            for i in 0..20 {
                assert_ne!(CritterKind::pick_other(Some(last), i as f32 / 20.0), last);
            }
        }
    }

    #[test]
    fn flies_in_hovers_near_the_pet_then_leaves_the_screen() {
        for kind in CritterKind::ALL {
            let pet = (1400.0, 1000.0);
            let mut c = Critter::arrive(kind, SKY, pet, H, (0.0, 0.3));
            assert!(c.x < SKY.left, "{kind:?} enters from the far side (left)");
            let mut near = 0.0;
            let mut gone_at = None;
            for i in 0..(120.0 / DT) as usize {
                if c.update(DT, pet, H, SKY) {
                    gone_at = Some(i as f32 * DT);
                    break;
                }
                if (c.x - pet.0).abs() < 2.5 * H && c.y < pet.1 && c.y > pet.1 - 3.0 * H {
                    near += DT;
                }
            }
            assert!(
                near > 20.0,
                "{kind:?} spends most of its visit around the pet: {near}s"
            );
            assert!(
                gone_at.is_some_and(|t| t > VISIT_SECS.0),
                "{kind:?} leaves after visiting: {gone_at:?}"
            );
        }
    }

    #[test]
    fn dodges_up_and_away_when_pounced() {
        let pet = (900.0, 1000.0);
        let mut c = Critter::arrive(CritterKind::Bee, SKY, pet, H, (0.5, 0.0));
        for _ in 0..(15.0 / DT) as usize {
            c.update(DT, pet, H, SKY);
        }
        let (x0, y0) = (c.x, c.y);
        c.startle(pet.0);
        for _ in 0..(0.8 / DT) as usize {
            c.update(DT, pet, H, SKY);
        }
        assert!(c.y < y0 - 0.3 * H, "went up: {y0} -> {}", c.y);
        assert!(
            (c.x - pet.0).abs() > (x0 - pet.0).abs() || (c.x - pet.0).abs() > H,
            "moved away from the pet"
        );
    }
}
