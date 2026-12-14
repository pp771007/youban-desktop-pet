//! `Youban.exe --frames <資料夾> [dpi] [桌寵]`：不開視窗，把每個動作跑一遍、每秒 25 格輸出成 PNG 序列，
//! 放在一個固定大小的「舞台」上（地面在下緣、左右是螢幕邊），用來檢查動態是否自然。
//! 舞台背景是透明的，轉成 GIF 時再墊背景。

use std::fs;
use std::path::Path;

use petkit::config::{Activity, Config};
use petkit::{pack, states};
use windows::Win32::Foundation::E_FAIL;
use windows::core::{Error, Result};

use crate::app::{anchor, window_size};
use crate::behavior::{self, Demo, Env, Happening, Input, ItemView, Pet, Platform, Rect};
use crate::critter::{Critter, CritterKind, CritterPainter, Sky};
use crate::decide::{self, Decide, Out, Style};
use crate::decide_paper::{self, PaperPainter, PaperScene};
use crate::effects::{Effects, WeatherFx};
use crate::glow::{GlowPainter, GlowStyle};
use crate::paths;
use crate::render::{Gfx, PetRenderer, Scene, mouth_point};
use crate::sprites::Wic;
use crate::theme;
use crate::toy::{self, CarryStart, Toy, ToyKind, ToyPainter};

const BASE_DPI: f32 = 96.0;
const FPS: f32 = 25.0;
/// 物理每一格切成幾小步算，跟實機的 60fps 接近。
const SUBSTEPS: usize = 3;
/// 舞台大小（桌寵身高的倍數）。
const STAGE_W_HEIGHTS: f32 = 5.5;
const STAGE_H_HEIGHTS: f32 = 3.0;
const BYTES_PER_PIXEL: usize = 4;
/// 預覽時當作使用者剛離開這麼久：睡著的不會被「有人在用電腦」吵醒，
/// 又還不到會自己打瞌睡的時間（不會干擾其他動作的劇本）。
const IDLE_INPUT_SECS: f32 = 10.0;

/// 「撞上禁止範圍」劇本裡那一塊：從舞台的這個比例開始、寬與高（桌寵身高的倍數），貼著地面。
const WALL_LEFT_RATIO: f32 = 0.42;
const WALL_W_HEIGHTS: f32 = 1.3;
const WALL_H_HEIGHTS: f32 = 0.9;

/// 跳視窗的劇本：舞台上兩個視窗，桌寵站在左邊那個靠右邊緣的地方往右走。
/// (名稱, 亂數種子, 兩個視窗中間的縫（身寬倍數）, 右邊比左邊高多少（身高倍數，負的是比較低）)。
/// 種子決定「只差一點」時硬跳還是停下來看：99 會跳、92 只看。
const LEAP_SCRIPTS: &[(&str, u64, f32, f32)] = &[
    ("21-leap-step", 99, 0.15, 0.0),
    ("22-leap-across", 99, 1.0, 0.0),
    ("23-leap-up", 99, 0.6, 0.35),
    ("24-leap-down", 99, 0.8, -0.6),
    ("25-leap-climb", 99, 0.7, 0.9),
    ("26-leap-miss", 99, 1.8, 0.0),
    ("27-leap-look", 92, 1.8, 0.0),
];
/// 左邊視窗：從舞台左緣到這個比例，頂端在地面往上這麼多個身高；桌寵起點在它右邊緣往內這麼多個身高。
const LEAP_LEFT_WINDOW_RATIO: f32 = 0.38;
const LEAP_WINDOW_TOP_HEIGHTS: f32 = 1.0;
const LEAP_START_INSET_HEIGHTS: f32 = 0.9;
const LEAP_WALK_SECS: f32 = 6.0;
const LEAP_SCRIPT_SECS: f32 = 8.0;
/// 舞台上畫視窗的顏色（BGRA，不透明）。
const WINDOW_FILL: [u8; 4] = [236, 232, 228, 255];
const WINDOW_TOP_EDGE: [u8; 4] = [120, 110, 100, 255];

/// 左、右兩個視窗的頂端（跳視窗劇本用）。
fn leap_windows(
    stage_w: f32,
    ground_y: f32,
    h: f32,
    half: f32,
    gap_widths: f32,
    rise_heights: f32,
) -> Vec<Platform> {
    let top = ground_y - h * LEAP_WINDOW_TOP_HEIGHTS;
    let left_right = stage_w * LEAP_LEFT_WINDOW_RATIO;
    let right_left = left_right + gap_widths * 2.0 * half;
    vec![
        Platform {
            left: 0.0,
            right: left_right,
            y: top,
            window: 1,
            window_left: 0.0,
            sides: (Some(ground_y), Some(ground_y)),
            bottom: ground_y,
        },
        Platform {
            left: right_left,
            right: stage_w,
            y: top - rise_heights * h,
            window: 2,
            window_left: right_left,
            sides: (Some(ground_y), Some(ground_y)),
            bottom: ground_y,
        },
    ]
}

/// 把視窗畫成實心方塊（頂端一條深色邊），桌寵跳的時候看得出縫在哪。
fn paint_windows(stage: &mut [u8], stage_w: usize, stage_h: usize, windows: &[Platform]) {
    for w in windows {
        let (x0, x1) = (w.left.max(0.0) as usize, (w.right as usize).min(stage_w));
        for y in (w.y.max(0.0) as usize)..(w.bottom as usize).min(stage_h) {
            let color = if y < w.y as usize + 2 {
                WINDOW_TOP_EDGE
            } else {
                WINDOW_FILL
            };
            for x in x0..x1 {
                let i = (y * stage_w + x) * BYTES_PER_PIXEL;
                stage[i..i + BYTES_PER_PIXEL].copy_from_slice(&color);
            }
        }
    }
}

/// 一個動作的劇本：每一格開始前可以對桌寵做事（按下、移動、放開…）。
struct Script {
    name: &'static str,
    secs: f32,
    start_x: f32,
    setup: fn(&mut Pet, f64, &Env, f32),
    each: fn(&mut Pet, f64, &Env, f32, f32),
}

/// 這個劇本的舞台中間放一塊看不見的禁止範圍（碰到時亮紅光）。
const WALL_SCRIPT: &str = "20-wall";
/// 點心從桌寵旁邊掉下來：走過去、叼起來一口一口吃掉。
const EAT_SCRIPT: &str = "28-eat";
/// 點心掉在右邊高高的視窗頂上：牠搆不到，冒問號放棄。
const FOOD_OUT_OF_REACH_SCRIPT: &str = "29-food-out-of-reach";
/// 牠自己的便當放在面前：坐著吃完，便當變空的。
const BENTO_SCRIPT: &str = "30-bento";
/// 小蟲飛來：追過去、撲、蟲閃開。
const CRITTER_SCRIPTS: &[(&str, CritterKind)] = &[
    ("31-butterfly", CritterKind::Butterfly),
    ("32-dragonfly", CritterKind::Dragonfly),
    ("33-bee", CritterKind::Bee),
];
/// 電腦在放音樂：一開始就跟著搖。
const DANCE_SCRIPT: &str = "38-dance";
/// 頭上的天氣：一開始就演一陣，劇本長度剛好演完。
const WEATHER_SCRIPTS: &[(&str, WeatherFx)] = &[
    ("34-weather-rain", WeatherFx::Rain),
    ("35-weather-storm", WeatherFx::Storm),
    ("36-weather-snow", WeatherFx::Snow),
    ("37-weather-sun", WeatherFx::Sun),
];
const WEATHER_SCRIPT_SECS: f32 = 6.5;
/// 劇本長度涵蓋整段來去：繞最短的時間（`CRITTER_STAY_PICK` = 0）再淡出完。
const CRITTER_SCRIPT_SECS: f32 = 33.0;
const CRITTER_STAY_PICK: f32 = 0.0;
/// 幫我決定：(名稱, 抽法, 要不要先重抽一次)。三張紙條，抽中第二張；
/// 紙條寫好掉下來之後多久交給牠、打開的紙條給人看多久才按按鈕。
const DECIDE_SCRIPTS: &[(&str, Style, bool)] = &[
    ("41-decide-pounce", Style::Pounce, false),
    ("42-decide-box", Style::Box, false),
    ("43-decide-reroll", Style::Box, true),
];
const DECIDE_OPTIONS: [&str; 3] = ["拉麵", "便當", "滷肉飯"];
const DECIDE_WINNER: usize = 1;
const DECIDE_SCRIPT_SECS: f32 = 16.0;
const DECIDE_START_SECS: f64 = 1.5;
const DECIDE_HOLD_SECS: f64 = 2.0;
/// 預覽沒有講話系統：紙條上那句固定用這句。
const DECIDE_CAPTION: &str = "就決定是…";
/// 點心從桌寵右邊幾個身高、地面往上幾個身高的地方掉下來。
const FOOD_DROP_SIDE_HEIGHTS: f32 = 1.4;
const FOOD_DROP_HEIGHTS: f32 = 2.0;
/// 搆不到的那個視窗：從桌寵右邊幾個身高開始、頂端離地幾個身高。
const HIGH_WINDOW_SIDE_HEIGHTS: f32 = 0.9;
const HIGH_WINDOW_TOP_HEIGHTS: f32 = 1.5;

fn nothing(_: &mut Pet, _: f64, _: &Env, _: f32) {}
fn nothing_each(_: &mut Pet, _: f64, _: &Env, _: f32, _: f32) {}

/// 在身體中間按下滑鼠（拎起來的起點）。
fn grab(p: &mut Pet, now: f64, env: &Env, h: f32) {
    p.input(
        Input::PointerDown {
            x: p.x,
            y: p.y - h / 2.0,
        },
        now,
        env,
    );
}

fn demo(d: Demo) -> impl Fn(&mut Pet, f64, &Env) {
    move |pet, now, env| pet.start_demo(d, now, env)
}

fn scripts() -> Vec<Script> {
    let leaps = LEAP_SCRIPTS.iter().map(|&(name, ..)| Script {
        name,
        secs: LEAP_SCRIPT_SECS,
        start_x: 0.0,
        setup: |p, n, e, _| {
            demo(Demo::Walk {
                secs: LEAP_WALK_SECS,
            })(p, n, e)
        },
        each: nothing_each,
    });
    let mut out = vec![
        // 長到看得到一次眨眼。
        Script {
            name: "01-idle",
            secs: 4.5,
            start_x: 0.5,
            setup: nothing,
            each: nothing_each,
        },
        Script {
            name: "02-walk",
            secs: 3.0,
            start_x: 0.25,
            setup: |p, n, e, _| demo(Demo::Walk { secs: 2.6 })(p, n, e),
            each: nothing_each,
        },
        Script {
            name: "03-hop",
            secs: 1.2,
            start_x: 0.5,
            setup: |p, n, e, _| demo(Demo::Hop)(p, n, e),
            each: nothing_each,
        },
        Script {
            name: "04-click",
            secs: 1.4,
            start_x: 0.5,
            setup: |p, n, e, h| {
                p.input(
                    Input::PointerDown {
                        x: p.x,
                        y: p.y - h / 2.0,
                    },
                    n,
                    e,
                );
                p.input(Input::PointerUp, n, e);
            },
            each: nothing_each,
        },
        Script {
            name: "05-look",
            secs: 2.2,
            start_x: 0.5,
            setup: |p, n, e, _| demo(Demo::Look)(p, n, e),
            each: nothing_each,
        },
        Script {
            name: "06-stretch",
            secs: 1.5,
            start_x: 0.5,
            setup: |p, n, e, _| demo(Demo::Stretch)(p, n, e),
            each: nothing_each,
        },
        Script {
            name: "07-doze",
            secs: 3.0,
            start_x: 0.5,
            setup: |p, n, e, _| demo(Demo::Doze)(p, n, e),
            each: nothing_each,
        },
        Script {
            name: "08-petted",
            secs: 1.8,
            start_x: 0.5,
            setup: |p, n, e, _| demo(Demo::Petted)(p, n, e),
            each: nothing_each,
        },
        Script {
            // 拎起來左右甩兩下，放開掉下來。
            name: "09-drag",
            secs: 3.6,
            start_x: 0.5,
            setup: grab,
            each: |p, n, e, h, t| {
                let cx = e.min_x + (e.max_x - e.min_x) / 2.0;
                if t < 2.4 {
                    let lift = (t / 0.3).min(1.0) * h * 1.3;
                    let x = cx + (std::f32::consts::TAU * t / 1.2).sin() * h * 1.2;
                    p.input(
                        Input::PointerMove {
                            x,
                            y: e.ground_y - h / 2.0 - lift,
                        },
                        n,
                        e,
                    );
                } else if t < 2.45 {
                    p.input(Input::PointerUp, n, e);
                }
            },
        },
        Script {
            // 往右甩出去：撞牆反彈、落地。
            name: "10-throw",
            secs: 2.6,
            start_x: 0.3,
            setup: grab,
            each: |p, n, e, h, t| {
                if t < 0.4 {
                    let x = e.min_x + h * 0.6 + t * h * 9.0;
                    p.input(
                        Input::PointerMove {
                            x,
                            y: e.ground_y - h * 1.6 - t * h * 2.0,
                        },
                        n,
                        e,
                    );
                } else if t < 0.45 {
                    p.input(Input::PointerUp, n, e);
                }
            },
        },
        Script {
            name: "11-climb",
            secs: 13.0,
            start_x: 0.0,
            setup: |p, n, e, _| demo(Demo::ClimbLeft)(p, n, e),
            each: nothing_each,
        },
        Script {
            name: "12-notify",
            secs: 3.4,
            start_x: 0.5,
            setup: |p, n, _, _| p.set_attention(true, n),
            each: nothing_each,
        },
        Script {
            name: "13-sleep",
            secs: 4.0,
            start_x: 0.5,
            setup: |p, n, e, _| demo(Demo::Sleep)(p, n, e),
            each: nothing_each,
        },
        Script {
            name: "14-sit",
            secs: 3.0,
            start_x: 0.5,
            setup: |p, n, e, _| demo(Demo::Sit)(p, n, e),
            each: nothing_each,
        },
        Script {
            name: "15-yawn",
            secs: 2.0,
            start_x: 0.5,
            setup: |p, n, e, _| demo(Demo::Yawn)(p, n, e),
            each: nothing_each,
        },
        Script {
            name: "16-talk",
            secs: 3.0,
            start_x: 0.5,
            setup: |p, n, e, _| demo(Demo::Talk)(p, n, e),
            each: nothing_each,
        },
        Script {
            name: "17-spin",
            secs: 1.2,
            start_x: 0.5,
            setup: |p, n, e, _| demo(Demo::Spin)(p, n, e),
            each: nothing_each,
        },
        Script {
            name: "18-roll",
            secs: 1.4,
            start_x: 0.3,
            setup: |p, n, e, _| demo(Demo::Roll)(p, n, e),
            each: nothing_each,
        },
        Script {
            name: "19-dizzy",
            secs: 3.6,
            start_x: 0.5,
            setup: |p, n, e, _| demo(Demo::Dizzy)(p, n, e),
            each: nothing_each,
        },
        Script {
            name: WALL_SCRIPT,
            secs: 12.0,
            start_x: 0.1,
            setup: |p, n, e, _| demo(Demo::Walk { secs: 4.0 })(p, n, e),
            each: nothing_each,
        },
        Script {
            name: EAT_SCRIPT,
            secs: 6.0,
            start_x: 0.25,
            setup: nothing,
            each: nothing_each,
        },
        Script {
            name: FOOD_OUT_OF_REACH_SCRIPT,
            secs: 4.0,
            start_x: 0.25,
            setup: nothing,
            each: nothing_each,
        },
        Script {
            name: BENTO_SCRIPT,
            secs: 9.0,
            start_x: 0.35,
            setup: nothing,
            each: nothing_each,
        },
    ];
    out.extend(CRITTER_SCRIPTS.iter().map(|(name, _)| Script {
        name,
        secs: CRITTER_SCRIPT_SECS,
        start_x: 0.3,
        setup: nothing,
        each: nothing_each,
    }));
    out.push(Script {
        name: "39-box",
        secs: 7.5,
        start_x: 0.5,
        setup: |pet, now, _, _| {
            pet.enter_box(6.5, now);
        },
        each: nothing_each,
    });
    out.push(Script {
        name: "40-clones",
        secs: 5.0,
        start_x: 0.5,
        setup: |pet, now, _, _| {
            pet.split(now);
        },
        each: nothing_each,
    });
    out.push(Script {
        name: DANCE_SCRIPT,
        secs: 6.0,
        start_x: 0.5,
        setup: |pet, now, _, _| pet.dance(now),
        each: nothing_each,
    });
    out.extend(WEATHER_SCRIPTS.iter().map(|(name, _)| Script {
        name,
        secs: WEATHER_SCRIPT_SECS,
        start_x: 0.5,
        setup: nothing,
        each: nothing_each,
    }));
    out.extend(DECIDE_SCRIPTS.iter().map(|(name, ..)| Script {
        name,
        secs: DECIDE_SCRIPT_SECS,
        start_x: 0.5,
        setup: nothing,
        each: nothing_each,
    }));
    out.extend(leaps);
    out
}

/// 把一個視窗的內容疊到舞台上（預乘透明度的「疊在上面」），整張再乘上 `opacity`（跟分層視窗的整體透明度一樣）。
// 兩張點陣圖各自的像素與寬高、貼上的位置：每個參數都是獨立的量，包成結構只會讓呼叫端更長。
#[allow(clippy::too_many_arguments)]
fn blit(
    stage: &mut [u8],
    stage_w: usize,
    stage_h: usize,
    src: &[u8],
    src_w: usize,
    src_h: usize,
    ox: i32,
    oy: i32,
    opacity: f32,
) {
    for y in 0..src_h {
        let sy = oy + y as i32;
        if sy < 0 || sy >= stage_h as i32 {
            continue;
        }
        for x in 0..src_w {
            let sx = ox + x as i32;
            if sx < 0 || sx >= stage_w as i32 {
                continue;
            }
            let s = (y * src_w + x) * BYTES_PER_PIXEL;
            let scaled = |c: usize| (src[s + c] as f32 * opacity).round() as u32;
            let a = scaled(3);
            if a == 0 {
                continue;
            }
            let d = (sy as usize * stage_w + sx as usize) * BYTES_PER_PIXEL;
            for c in 0..BYTES_PER_PIXEL {
                stage[d + c] = (scaled(c) + stage[d + c] as u32 * (255 - a) / 255).min(255) as u8;
            }
        }
    }
}

/// `pet` 沒給就用預設的那一隻；`only` 給了就只輸出名稱含這段字的動作（全部輸出要一分多鐘）。
pub fn frames(out_dir: &Path, dpi: u32, pet: Option<&str>, only: Option<&str>) -> Result<()> {
    let config = Config::default();
    let pets_dir = paths::pets_dir().ok_or_else(|| Error::new(E_FAIL, "找不到 pets 資料夾"))?;
    let pack = pack::load(&pets_dir.join(pet.unwrap_or(&config.pet)))
        .map_err(|e| Error::new(E_FAIL, e.to_string()))?;
    let gfx = Gfx::new()?;
    let wic = Wic::new()?;
    let mut renderer = PetRenderer::new(&gfx)?;
    let px_per_dip = dpi as f32 / BASE_DPI;
    let sprites = wic.load_pet(
        &pack,
        &renderer.canvas.target(),
        config.size_dip as f32 * px_per_dip,
        dpi,
    )?;
    let size = window_size(&sprites);
    renderer.canvas.ensure_size(size.0, size.1)?;
    let h = sprites.base_height;
    let half = sprites.states[states::IDLE].variants[0].frames[0].width / 2.0;
    let (stage_w, stage_h) = (
        (h * STAGE_W_HEIGHTS) as usize,
        (h * STAGE_H_HEIGHTS) as usize,
    );
    let env = Env {
        ground_y: stage_h as f32 - 2.0,
        min_x: half,
        max_x: stage_w as f32 - half,
        px_per_dip,
        idle_input_secs: IDLE_INPUT_SECS,
        sleep_after_secs: f32::MAX,
        walk_speed_dip: None,
        cursor: None,
        held: false,
        pet_height: h,
        pet_half_width: half,
        platforms: Vec::new(),
        activity: Activity::Normal,
        blocks: Vec::new(),
        invisible_floor: false,
        invisible_walls: (false, false),
        invisible_ceiling: false,
        wall_left: 0.0,
        wall_right: stage_w as f32,
        ceiling: 0.0,
        item: None,
        critter: None,
        focus_progress: None,
        music: false,
    };
    let frame_dt = 1.0 / FPS;
    let anchor = anchor(size);
    let mut glow = GlowPainter::new(&gfx)?;
    let glow_style = GlowStyle {
        pet_height: h,
        scale: px_per_dip,
        color: theme::current(petkit::config::ColorScheme::System)
            .danger
            .d2d(),
    };
    for script in scripts() {
        if only.is_some_and(|o| !script.name.contains(o)) {
            continue;
        }
        let dir = out_dir.join(script.name);
        fs::create_dir_all(&dir).map_err(|e| Error::new(E_FAIL, e.to_string()))?;
        let mut env = env.clone();
        env.music = script.name == DANCE_SCRIPT;
        if script.name == WALL_SCRIPT {
            let left = stage_w as f32 * WALL_LEFT_RATIO;
            env.blocks = vec![Rect {
                left,
                top: env.ground_y - h * WALL_H_HEIGHTS,
                right: left + h * WALL_W_HEIGHTS,
                bottom: env.ground_y,
            }];
            env.platforms = behavior::block_platforms(&env.blocks, env.ceiling, h);
        }
        let x = env.min_x + (env.max_x - env.min_x) * script.start_x;
        let mut pet = Pet::new(x, env.ground_y, 0.0, 99);
        let mut windows = Vec::new();
        if let Some(&(_, seed, gap, rise)) = LEAP_SCRIPTS.iter().find(|s| s.0 == script.name) {
            windows = leap_windows(stage_w as f32, env.ground_y, h, half, gap, rise);
            env.platforms = windows.clone();
            pet = Pet::new(
                windows[0].right - h * LEAP_START_INSET_HEIGHTS,
                windows[0].y,
                0.0,
                seed,
            );
        }
        // 點心劇本：桌面上那一個點心、被叼起來那一刻的位置與大小。
        let mut food: Option<(Toy, Option<CarryStart>)> = None;
        if script.name == EAT_SCRIPT || script.name == FOOD_OUT_OF_REACH_SCRIPT {
            if script.name == FOOD_OUT_OF_REACH_SCRIPT {
                let left = pet.x + h * HIGH_WINDOW_SIDE_HEIGHTS;
                windows = vec![Platform {
                    left,
                    right: stage_w as f32,
                    y: env.ground_y - h * HIGH_WINDOW_TOP_HEIGHTS,
                    window: 1,
                    window_left: left,
                    sides: (Some(env.ground_y), None),
                    bottom: env.ground_y,
                }];
                env.platforms = windows.clone();
            }
            let size = h * toy::SIZE_PER_HEIGHT;
            food = Some((
                Toy::new(
                    ToyKind::Food(0),
                    pet.x + h * FOOD_DROP_SIDE_HEIGHTS,
                    env.ground_y - h * FOOD_DROP_HEIGHTS,
                    0.0,
                    0.0,
                    size,
                ),
                None,
            ));
        }
        if script.name == BENTO_SCRIPT {
            food = Some((
                Toy::new(
                    ToyKind::Bento { eaten: false },
                    pet.x + h * toy::BENTO_AHEAD_HEIGHTS,
                    env.ground_y,
                    0.0,
                    0.0,
                    h * toy::BENTO_SIZE_PER_HEIGHT,
                ),
                None,
            ));
        }
        let sky = Sky {
            left: 0.0,
            right: stage_w as f32,
            top: 0.0,
        };
        let mut critter = CRITTER_SCRIPTS
            .iter()
            .find(|(name, _)| *name == script.name)
            .map(|&(_, kind)| {
                Critter::arrive(kind, sky, (pet.x, pet.y), h, (CRITTER_STAY_PICK, 0.25))
            });
        let mut critter_painter = CritterPainter::new(&gfx)?;
        let mut toy_painter = ToyPainter::new(&gfx)?;
        let mut effects = Effects::default();
        if let Some(&(_, fx)) = WEATHER_SCRIPTS
            .iter()
            .find(|(name, _)| *name == script.name)
        {
            effects.spawn_weather(fx, 0.0);
        }
        // 幫我決定：一開始就寫好三張紙條，過一下交給牠，打開後看一下就按按鈕（重抽的劇本先按一次「再抽一次」）。
        let decide_script = DECIDE_SCRIPTS.iter().find(|d| d.0 == script.name);
        let mut decide = decide_script.map(|&(_, style, _)| {
            let mut d = Decide::new(5);
            d.force(Some(style), Some(DECIDE_WINNER));
            pet.begin_script(0.0);
            for o in DECIDE_OPTIONS {
                d.add(o, &pet, &env);
            }
            d
        });
        let mut decide_started = false;
        let mut revealed_at: Option<f64> = None;
        let mut rerolls_left = decide_script.map_or(0, |d| d.2 as u32);
        let mut paper = PaperPainter::new(&gfx)?;
        let mut slip_painter = ToyPainter::new(&gfx)?;
        let mut now = 0.0f64;
        (script.setup)(&mut pet, now, &env, h);
        let mut last_state = "";
        let mut anim_frame = 0usize;
        let mut anim_elapsed = 0.0f32;
        let mut lit = None;
        for i in 0..(script.secs * FPS) as usize {
            for _ in 0..SUBSTEPS {
                let dt = frame_dt / SUBSTEPS as f32;
                (script.each)(&mut pet, now, &env, h, now as f32);
                now += dt as f64;
                env.item = food.as_ref().map(|(t, _)| ItemView {
                    x: t.x,
                    y: t.y,
                    food: true,
                    grounded: t.grounded(),
                    wanted: t.kind.edible(),
                    meal: t.kind.is_meal(),
                });
                env.critter = critter
                    .as_ref()
                    .filter(|c| c.visiting())
                    .map(|c| (c.x, c.y));
                pet.update(now, dt, &env);
                // 跟實機一樣（`App::frame` 處理 `Happening`）：便當吃完變空的，點心吃完就沒了；被撲的小蟲閃開。
                for happening in pet.drain_happenings() {
                    match happening {
                        Happening::Ate => match food.as_mut() {
                            Some((t, _)) if t.kind.is_meal() => {
                                t.kind = ToyKind::Bento { eaten: true }
                            }
                            _ => food = None,
                        },
                        Happening::Pounced => {
                            if let Some(c) = critter.as_mut() {
                                c.startle(pet.x);
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(c) = critter.as_mut()
                    && c.update(dt, (pet.x, pet.y), h, sky)
                {
                    critter = None;
                }
                if let Some(d) = decide.as_mut() {
                    if !decide_started && now >= DECIDE_START_SECS {
                        decide_started = d.start(&mut pet, &env, now);
                    }
                    let world = toy::World {
                        ground_y: env.ground_y,
                        wall_left: 0.0,
                        wall_right: stage_w as f32,
                        platforms: &env.platforms,
                        px_per_dip,
                    };
                    let pose = pet.pose(now);
                    let mouth = pack.mouth.zip(pack.resolve(pose.state)).map(|(m, res)| {
                        let variant = &sprites.states[res.source].variants[0];
                        let idle = &sprites.states[states::IDLE].variants[0].frames[0];
                        mouth_point(
                            (pet.x, pet.y),
                            &pose,
                            !res.own || variant.procedural,
                            idle,
                            h,
                            m,
                        )
                    });
                    d.update(now, dt, &mut pet, &env, &world, mouth);
                    for out in d.drain() {
                        if let Out::Revealed { .. } = out
                            && let Some(r) = d.reveal()
                        {
                            let answer = r.answer.clone();
                            d.set_words(DECIDE_CAPTION.into(), answer);
                            revealed_at = Some(now);
                        }
                    }
                    if revealed_at.is_some_and(|t| now - t >= DECIDE_HOLD_SECS) {
                        revealed_at = None;
                        let accept = rerolls_left == 0;
                        rerolls_left = rerolls_left.saturating_sub(1);
                        d.choose(accept, &mut pet, now);
                    }
                }
                if let Some((t, None)) = food.as_mut() {
                    let world = toy::World {
                        ground_y: env.ground_y,
                        wall_left: 0.0,
                        wall_right: stage_w as f32,
                        platforms: &env.platforms,
                        px_per_dip,
                    };
                    t.update(dt, &world);
                }
                lit = glow.advance(&pet.glows(&env, now), dt);
                for e in pet.drain_emotes() {
                    effects.spawn(e, now);
                }
            }
            effects.prune(now);
            let pose = pet.pose(now);
            let res = pack
                .resolve(pose.state)
                .or_else(|| pack.resolve(states::IDLE))
                .ok_or_else(|| Error::new(E_FAIL, "no idle frames"))?;
            let variant = &sprites.states[res.source].variants[0];
            if pose.state != last_state {
                last_state = pose.state;
                anim_frame = 0;
                anim_elapsed = 0.0;
            } else if !pose.still && variant.durations_ms.len() > 1 {
                anim_elapsed += frame_dt * 1000.0;
                while anim_elapsed >= variant.durations_ms[anim_frame] as f32 {
                    anim_elapsed -= variant.durations_ms[anim_frame] as f32;
                    anim_frame = (anim_frame + 1) % variant.durations_ms.len();
                }
            }
            let procedural = !res.own || variant.procedural;
            // 跟實機一樣（`App::update_toy`）：吃的時候點心叼在嘴邊，吃到一半停了就照物理掉下去。
            if let Some((t, from)) = food.as_mut().filter(|(t, _)| !t.kind.is_meal()) {
                match pet.eating(now).zip(pack.mouth) {
                    Some((progress, mouth)) => {
                        let start = *from.get_or_insert((t.x, t.y, t.size));
                        let idle = &sprites.states[states::IDLE].variants[0].frames[0];
                        let m = mouth_point((pet.x, pet.y), &pose, procedural, idle, h, mouth);
                        let (x, y, size) = toy::carried(start, m, progress);
                        t.carry_to(x, y, size);
                    }
                    None => *from = None,
                }
            }
            let carried = food
                .as_ref()
                .is_some_and(|(t, from)| from.is_some() || t.kind.is_meal());
            let scene = Scene {
                frame: &variant.frames[anim_frame.min(variant.frames.len() - 1)],
                pose,
                procedural,
                base_height: h,
                appear: 1.0,
                effects: &effects,
                now,
                own_frames: res.own,
            };
            renderer.draw(anchor, &scene)?;
            let mut stage = vec![0u8; stage_w * stage_h * BYTES_PER_PIXEL];
            paint_windows(&mut stage, stage_w, stage_h, &windows);
            if let Some((g, opacity)) = &lit {
                let origin = glow.render(g, &glow_style)?;
                let (gw, gh) = glow.canvas.size();
                blit(
                    &mut stage,
                    stage_w,
                    stage_h,
                    glow.canvas.pixels(),
                    gw as usize,
                    gh as usize,
                    origin.x,
                    origin.y,
                    *opacity,
                );
            }
            let (ox, oy) = (
                (pet.x - anchor.X).round() as i32,
                (pet.y - anchor.Y).round() as i32,
            );
            // 點心平常墊在桌寵下面，叼在嘴邊時、自己的便當蓋在上面（同實機的視窗順序）。
            let mut blit_food = |stage: &mut [u8]| -> Result<()> {
                if let Some((t, _)) = &food {
                    toy_painter.draw(t)?;
                    let (side, origin) = t.window();
                    blit(
                        stage,
                        stage_w,
                        stage_h,
                        toy_painter.canvas.pixels(),
                        side as usize,
                        side as usize,
                        origin.x,
                        origin.y,
                        1.0,
                    );
                }
                Ok(())
            };
            if !carried {
                blit_food(&mut stage)?;
            }
            // 地上的紙條墊在桌寵下面（同實機的視窗順序）。
            for (t, alpha) in decide.iter().flat_map(|d| d.visible()) {
                slip_painter.draw(t)?;
                let (side, origin) = t.window();
                blit(
                    &mut stage,
                    stage_w,
                    stage_h,
                    slip_painter.canvas.pixels(),
                    side as usize,
                    side as usize,
                    origin.x,
                    origin.y,
                    alpha,
                );
            }
            blit(
                &mut stage,
                stage_w,
                stage_h,
                renderer.canvas.pixels(),
                size.0 as usize,
                size.1 as usize,
                ox,
                oy,
                1.0,
            );
            if carried {
                blit_food(&mut stage)?;
            }
            // 小蟲飛在桌寵前面（同實機的視窗順序）。
            if let Some(c) = &critter {
                critter_painter.draw(c, h)?;
                let (side, origin) = c.window(h);
                blit(
                    &mut stage,
                    stage_w,
                    stage_h,
                    critter_painter.canvas.pixels(),
                    side as usize,
                    side as usize,
                    origin.x,
                    origin.y,
                    c.opacity(),
                );
            }
            // 打開的紙條蓋在桌寵上面。
            if let Some(r) = decide.as_ref().and_then(|d| d.reveal()) {
                let alpha = r
                    .closing
                    .map_or(1.0, |c| 1.0 - (now - c) as f32 / decide::FADE_SECS);
                if alpha > 0.0 {
                    let folded = decide::SLIP_PER_HEIGHT * h;
                    let place = decide_paper::place(
                        (pet.x, pet.y),
                        h,
                        px_per_dip,
                        r.from,
                        folded,
                        (0.0, 0.0, stage_w as f32, env.ground_y),
                    );
                    paper.draw(&PaperScene {
                        width: place.width,
                        height: place.height,
                        from: place.from,
                        folded_size: folded,
                        to: place.to,
                        unfold: ((now - r.opened_at) as f32 / decide::UNFOLD_SECS).min(1.0),
                        caption: &r.caption,
                        answer: &r.shown_answer,
                        hover: None,
                        pressed: None,
                        palette: &theme::LIGHT,
                        s: px_per_dip,
                    })?;
                    blit(
                        &mut stage,
                        stage_w,
                        stage_h,
                        paper.canvas.pixels(),
                        place.width as usize,
                        place.height as usize,
                        place.origin.0,
                        place.origin.1,
                        alpha,
                    );
                }
            }
            wic.save_png(
                &dir.join(format!("{i:03}.png")),
                stage_w as u32,
                stage_h as u32,
                &stage,
            )?;
        }
        println!("{} ({} frames)", script.name, (script.secs * FPS) as usize);
    }
    Ok(())
}
