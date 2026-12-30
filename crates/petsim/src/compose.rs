//! 一格桌寵怎麼疊出來：從後面到前面要貼哪些圖、各自的位置與變形。
//! 柚伴的 `PetRenderer` 與 `petplay` 都照 `ops` 的結果一張一張貼。

use crate::behavior::{Pivot, Pose, Rect};
use crate::effects::{self, Anchor, Effects, Stamp, box_mask};
use crate::geom::{Affine, Vec2};
use crate::sheet::{FrameSize, SpriteSet};

/// 腳底離視窗底邊留幾個像素，避免最底下一排像素被裁掉。
const FOOT_PAD: f32 = 2.0;
/// 視窗要比桌寵大一圈：被拎起來會左右擺、開心會跳起來、睡覺有 Zzz。
const WINDOW_WIDTH_PER_HEIGHT: f32 = 1.35;
const WINDOW_HEIGHT_PER_HEIGHT: f32 = 1.9;
const CLIMB_MIN_WIDTH_PER_HEIGHT: f32 = 2.2;

/// 桌寵的視窗多大（實體像素）。
pub fn window_size<B>(s: &SpriteSet<B>) -> (i32, i32) {
    // 爬牆時桌寵橫躺在牆線的一側，視窗半寬至少要一個身高多一點。
    let w = (s.max_width + s.max_height * WINDOW_WIDTH_PER_HEIGHT)
        .max(s.max_height * CLIMB_MIN_WIDTH_PER_HEIGHT)
        .ceil() as i32;
    let h = (s.max_height * WINDOW_HEIGHT_PER_HEIGHT + FOOT_PAD).ceil() as i32;
    (w, h)
}

/// 腳底在視窗裡的位置。
pub fn anchor((w, h): (i32, i32)) -> Vec2 {
    Vec2 {
        x: w as f32 / 2.0,
        y: h as f32 - FOOT_PAD,
    }
}

/// 這一格桌寵要畫什麼。
pub struct Scene<'a> {
    pub frame: FrameSize,
    pub pose: Pose,
    /// `false` = 這組圖已經夠順，關掉引擎墊底效果（只保留左右翻轉）。
    pub procedural: bool,
    /// 站姿身高（實體像素），墊底效果的位移以它為單位。
    pub base_height: f32,
    /// 換桌寵的過場：0 = 縮成一點、1 = 正常大小。
    pub appear: f32,
    pub effects: &'a Effects,
    pub now: f64,
    /// 用的是這個狀態自己的圖（不是替代來的）。爬牆時有攀爬圖就照原樣畫，沒有就把走路圖轉 90 度。
    pub own_frames: bool,
}

/// 要貼的一樣東西。
#[derive(Debug, Clone, Copy)]
pub enum Op {
    /// 桌寵這一格的圖：畫進 `dest`、再套 `transform`；`clip` 是變形之後只留哪個框（紙箱用）。
    Pet {
        dest: Rect,
        transform: Affine,
        alpha: f32,
        clip: Option<Rect>,
    },
    Stamp(Stamp),
}

/// 由後往前列出這一格要貼的東西。`anchor` 是腳底在視窗裡的位置。
pub fn ops(anchor: Vec2, scene: &Scene) -> Vec<Op> {
    let f = scene.frame;
    let pose = &scene.pose;
    let fx_anchor = effect_anchor(anchor, scene);
    let boxed = |front| effects::boxed(anchor, scene.base_height, pose.box_alpha, front);
    let mut out = Vec::new();
    // 畫在桌寵後面的（撐的傘、紙箱的內壁）先畫。
    let behind = effects::behind(scene.effects, scene.now, fx_anchor);
    out.extend(behind.into_iter().chain(boxed(false)).map(Op::Stamp));
    // 站在地上時腳底對齊身體重心；貼在牆上時要的是外框邊緣碰到牆，所以用外框中心。
    let left = if pose.climb.is_some() {
        anchor.x - f.width / 2.0
    } else {
        anchor.x - f.center_x
    };
    let dest = Rect {
        left,
        top: anchor.y - f.height,
        right: left + f.width,
        bottom: anchor.y,
    };
    // 分身：跟本尊同一張圖，左右各一隻、各自朝外，畫在本尊後面（合體時縮進本尊身體裡）。
    if let Some(c) = pose.clones {
        for (side, lift) in [(-1.0f32, c.lift[0]), (1.0, c.lift[1])] {
            let face = Affine::scale_around(side * c.scale, c.scale, anchor);
            let place = Affine::translation(
                side * c.offset * scene.base_height,
                lift * scene.base_height,
            );
            out.push(Op::Pet {
                dest,
                transform: face * place,
                alpha: c.alpha.clamp(0.0, 1.0),
                clip: None,
            });
        }
    }
    let appear = Affine::scale_around(scene.appear, scene.appear, anchor);
    let transform = match pose.climb {
        Some(side) => climb_transform(pose, side, scene.own_frames, anchor, &f, scene.base_height),
        None => pose_transform(pose, scene.procedural, anchor, f.height, scene.base_height),
    };
    let pet = |clip| Op::Pet {
        dest,
        transform: transform * appear,
        alpha: scene.appear.clamp(0.0, 1.0),
        clip,
    };
    // 在紙箱裡：分兩塊畫（`effects::BoxMask`）—— 箱口以上整隻照畫，箱口到箱底只畫在正面的左右範圍內，
    // 箱底以下不畫。兩塊剛好接在箱口那條線上，不會有縫。
    if pose.box_alpha > 0.0 {
        let m = box_mask(anchor, scene.base_height, pose.box_alpha);
        let far = f32::MAX / 2.0;
        out.push(pet(Some(Rect {
            left: -far,
            top: -far,
            right: far,
            bottom: m.top,
        })));
        out.push(pet(Some(Rect {
            left: m.left,
            top: m.top,
            right: m.right,
            bottom: m.floor,
        })));
    } else {
        out.push(pet(None));
    }
    // 紙箱正面蓋住桌寵沉進去的身體。
    out.extend(boxed(true).map(Op::Stamp));
    if let Some(t) = pose.zzz {
        out.extend(effects::zzz(t, fx_anchor, (f.width, f.height)).map(Op::Stamp));
    }
    let front = effects::front(scene.effects, scene.now, fx_anchor);
    out.extend(front.into_iter().map(Op::Stamp));
    out
}

/// 特效貼在桌寵身上的哪裡：頭頂跟著動作的伸縮、彈跳走。
fn effect_anchor(anchor: Vec2, scene: &Scene) -> Anchor {
    let f = scene.frame;
    let (scale_y, lift) = if scene.procedural {
        (scene.pose.scale_y, scene.pose.lift)
    } else {
        (1.0, 0.0)
    };
    let head = match scene.pose.climb {
        // 轉 90 度貼在牆上時，頭在離牆一個身高的地方。
        Some(side) if !scene.own_frames => Vec2 {
            x: anchor.x - side * f.height,
            y: anchor.y - f.width / 2.0,
        },
        Some(_) => Vec2 {
            x: anchor.x,
            y: anchor.y - f.height * scale_y + lift * scene.base_height - f.tuck * scene.pose.tuck,
        },
        None => Vec2 {
            x: anchor.x,
            y: anchor.y - f.height * scale_y + lift * scene.base_height,
        },
    };
    Anchor {
        head,
        feet: anchor,
        height: scene.base_height,
        facing_left: scene.pose.flip,
    }
}

/// 貼在牆上：`side` -1 = 左牆、1 = 右牆，`anchor` 在牆線上。
/// - 有攀爬圖：照原樣直立畫，臉朝牆、身體貼著牆的那一側（攀爬圖照規範面向右畫），縮起來的那張腳往上收。
/// - 沒有：把走路圖以腳底為軸轉 90 度（頭朝離牆的方向、臉朝上），再往上挪半個寬度，
///   整隻落在牆線的螢幕內側、腳底以上 —— 「把牆當地面」走上去。
fn climb_transform(
    pose: &Pose,
    side: f32,
    own_frames: bool,
    anchor: Vec2,
    frame: &FrameSize,
    base_height: f32,
) -> Affine {
    let width = frame.width;
    // 爬的時候一步一步離牆一點點。
    let away = -side * (-pose.lift) * base_height;
    let flip = if side < 0.0 { -1.0 } else { 1.0 };
    if own_frames {
        let breathe = Affine::scale_around(flip, pose.scale_y, anchor);
        let up = frame.tuck * pose.tuck;
        return breathe * Affine::translation(-side * width / 2.0 + away, -up);
    }
    // 走路圖面向右：右牆逆時針轉 90 度後臉剛好朝上；左牆要先左右翻再順時針轉。
    // 身體的縱軸轉 90 度後變成離牆的方向：scale_y 小於 1 = 往牆壓低。
    let face_up = Affine::scale_around(flip, pose.scale_y, anchor);
    let onto_wall = Affine::rotation_around(-side * 90.0, anchor);
    face_up * onto_wall * Affine::translation(away, -width / 2.0)
}

/// 嘴巴在螢幕上的位置。`mouth` 是站姿圖上的比例（`pet.json`，照面向右量），`feet` 是腳底（桌寵的 x、y）。
/// 跟 `pose_transform` 一樣跟著左右翻轉、伸縮、往上抬；不算旋轉（吃東西時不轉）。
/// 用站姿圖量就好：其他動作的圖照規範跟站姿同一個身高、同一個構圖。
pub fn mouth_point(
    feet: (f32, f32),
    pose: &Pose,
    procedural: bool,
    idle: &FrameSize,
    base_height: f32,
    (mx, my): (f32, f32),
) -> (f32, f32) {
    let flip = if pose.flip { -1.0 } else { 1.0 };
    let (scale_x, scale_y, lift) = if procedural {
        (pose.scale_x, pose.scale_y, pose.lift)
    } else {
        (1.0, 1.0, 0.0)
    };
    (
        feet.0 + (mx * idle.width - idle.center_x) * scale_x * flip,
        feet.1 - (1.0 - my) * idle.height * scale_y + lift * base_height,
    )
}

fn pose_transform(
    pose: &Pose,
    procedural: bool,
    anchor: Vec2,
    height: f32,
    base_height: f32,
) -> Affine {
    let flip = if pose.flip { -1.0 } else { 1.0 };
    if !procedural {
        return Affine::scale_around(flip, 1.0, anchor);
    }
    let scale = Affine::scale_around(pose.scale_x * flip, pose.scale_y, anchor);
    let pivot = match pose.pivot {
        Pivot::Feet => anchor,
        Pivot::Top => Vec2 {
            x: anchor.x,
            y: anchor.y - height * pose.scale_y,
        },
        Pivot::Center => Vec2 {
            x: anchor.x,
            y: anchor.y - height * pose.scale_y / 2.0,
        },
    };
    let rotate = Affine::rotation_around(pose.rotation_deg, pivot);
    let lift = Affine::translation(0.0, pose.lift * base_height);
    scale * rotate * lift
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::convert::Infallible;
    use std::path::PathBuf;

    use petkit::pack::{PetPack, StateAnim, Variant};
    use petkit::states;

    use super::*;
    use crate::behavior::Pet;
    use crate::sheet::{Bounds, Trimmed};

    const FEET: Vec2 = Vec2 { x: 200.0, y: 300.0 };

    /// 一組兩張：身體伸長（高 100）、縮起來（高 60），重心都在正中間。
    fn stretch_and_curl() -> SpriteSet<()> {
        let anim = || StateAnim {
            variants: vec![Variant {
                id: "default".into(),
                weight: 1,
                frames: vec![PathBuf::from("100"), PathBuf::from("60")],
                durations_ms: vec![100, 100],
                procedural: true,
                height_ratio: 1.0,
            }],
            looping: true,
            speed: None,
            height_ratio: 1.0,
        };
        let pack = PetPack {
            id: "test".into(),
            name: "test".into(),
            accent: None,
            editable: false,
            dir: PathBuf::new(),
            states: BTreeMap::from([
                (states::IDLE.to_owned(), anim()),
                (states::CLIMB.to_owned(), anim()),
            ]),
            mouth: None,
            chat: Vec::new(),
        };
        SpriteSet::load(
            &pack,
            100.0,
            96,
            |p| {
                let height: u32 = p.to_str().unwrap().parse().unwrap();
                let center = Vec2 {
                    x: 20.0,
                    y: height as f32 / 2.0,
                };
                let bounds = Bounds {
                    x: 0,
                    y: 0,
                    width: 40,
                    height,
                };
                Ok::<_, Infallible>(Trimmed::new((), (40, height), Some((bounds, center))))
            },
            |_, _, _| Ok(()),
        )
        .unwrap()
    }

    /// 這一張畫出來的上緣與下緣。
    fn edges(sprites: &SpriteSet<()>, frame: usize, climb: Option<f32>, tuck: f32) -> (f32, f32) {
        let mut pose = Pet::new(0.0, 0.0, 0.0, 1).pose(0.0);
        (pose.scale_x, pose.scale_y, pose.lift) = (1.0, 1.0, 0.0);
        (pose.climb, pose.tuck) = (climb, tuck);
        let scene = Scene {
            frame: sprites.states[states::CLIMB].variants[0].frames[frame].size,
            pose,
            procedural: true,
            base_height: 100.0,
            appear: 1.0,
            effects: &Effects::default(),
            now: 0.0,
            own_frames: true,
        };
        ops(FEET, &scene)
            .into_iter()
            .find_map(|op| match op {
                Op::Pet {
                    dest, transform, ..
                } => {
                    let y = |y| transform.apply(Vec2 { x: dest.left, y }).y;
                    Some((y(dest.top), y(dest.bottom)))
                }
                Op::Stamp(_) => None,
            })
            .unwrap()
    }

    /// 爬牆時身體縮起來：頭往下、腳往上各一半，不是腳釘住、頭往下掉。站在地上的動作照樣踩著地。
    #[test]
    fn a_climbing_body_curls_up_around_its_middle() {
        let sprites = stretch_and_curl();
        assert_eq!(edges(&sprites, 0, Some(1.0), 1.0), (200.0, 300.0));
        assert_eq!(edges(&sprites, 1, Some(1.0), 1.0), (220.0, 280.0));
        assert_eq!(
            edges(&sprites, 1, Some(1.0), 0.0),
            (240.0, 300.0),
            "準備跳下來"
        );
        assert_eq!(edges(&sprites, 1, None, 1.0), (240.0, 300.0), "站在地上");
    }
}
