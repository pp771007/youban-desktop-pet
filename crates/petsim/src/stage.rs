//! 不開視窗，把每個動作在一個固定大小的「舞台」上演一遍（地面在下緣、左右是螢幕邊）：
//! `Youban.exe --frames` 與 `petplay` 共用同一份劇本、同一套時間軸，只有把圖貼上去的那一層各做各的。

use petkit::config::Activity;
use petkit::pack::{PetPack, Resolution};
use petkit::states;

use crate::behavior::{Demo, Env, Happening, Input, ItemView, Pet, Platform};
use crate::compose::{Op, Scene, anchor, mouth_point, ops, window_size};
use crate::effects::{Effects, WeatherFx};
use crate::geom::Vec2;
use crate::sheet::SpriteSet;
use crate::toy::{self, CarryStart, Toy, ToyKind};

pub const FPS: f32 = 25.0;
/// 物理每一格切成幾小步算，跟實機的 60fps 接近。
const SUBSTEPS: usize = 3;
/// 舞台大小（桌寵身高的倍數）。
const STAGE_W_HEIGHTS: f32 = 5.5;
const STAGE_H_HEIGHTS: f32 = 3.0;
const BYTES_PER_PIXEL: usize = 4;
/// 預覽時當作使用者剛離開這麼久：睡著的不會被「有人在用電腦」吵醒，
/// 又還不到會自己打瞌睡的時間（不會干擾其他動作的劇本）。
const IDLE_INPUT_SECS: f32 = 10.0;
/// 每個劇本的桌寵都用同一個亂數種子：同一包圖每次演出來都一樣。
const SEED: u64 = 99;

/// 點心從桌寵旁邊掉下來：走過去、叼起來一口一口吃掉。
const EAT_SCRIPT: &str = "28-eat";
/// 點心掉在右邊高高的視窗頂上：牠搆不到，冒問號放棄。
const FOOD_OUT_OF_REACH_SCRIPT: &str = "29-food-out-of-reach";
/// 牠自己的便當放在面前：坐著吃完，便當變空的。
const BENTO_SCRIPT: &str = "30-bento";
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
/// 點心從桌寵右邊幾個身高、地面往上幾個身高的地方掉下來。
const FOOD_DROP_SIDE_HEIGHTS: f32 = 1.4;
const FOOD_DROP_HEIGHTS: f32 = 2.0;
/// 搆不到的那個視窗：從桌寵右邊幾個身高開始、頂端離地幾個身高。
const HIGH_WINDOW_SIDE_HEIGHTS: f32 = 0.9;
const HIGH_WINDOW_TOP_HEIGHTS: f32 = 1.5;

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

/// 一個動作的劇本：每一格開始前可以對桌寵做事（按下、移動、放開…）。
pub struct Script {
    pub name: &'static str,
    pub secs: f32,
    pub start_x: f32,
    pub setup: fn(&mut Pet, f64, &Env, f32),
    /// 每一小步之前；最後一個數字是演到第幾秒。
    pub each: fn(&mut Pet, f64, &Env, f32, f32),
}

pub fn nothing(_: &mut Pet, _: f64, _: &Env, _: f32) {}
pub fn nothing_each(_: &mut Pet, _: f64, _: &Env, _: f32, _: f32) {}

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

pub fn demo(d: Demo) -> impl Fn(&mut Pet, f64, &Env) {
    move |pet, now, env| pet.start_demo(d, now, env)
}

/// 每個動作的劇本（小蟲、抽籤、撞禁止範圍要用到柚伴自己的畫面，在 `petcore` 的 `preview.rs`）。
pub fn scripts() -> Vec<Script> {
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
    out.extend(leaps);
    out
}

/// 一張畫面（預乘透明度的 BGRA，由上往下）。
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl Picture {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width * height * BYTES_PER_PIXEL],
        }
    }

    /// 把一個視窗的內容疊上來（預乘透明度的「疊在上面」），左上角放在 `(ox, oy)`，
    /// 整張再乘上 `opacity`（跟分層視窗的整體透明度一樣）。
    pub fn blit(
        &mut self,
        src: &[u8],
        (src_w, src_h): (i32, i32),
        (ox, oy): (i32, i32),
        opacity: f32,
    ) {
        for y in 0..src_h {
            let sy = oy + y;
            if sy < 0 || sy >= self.height as i32 {
                continue;
            }
            for x in 0..src_w {
                let sx = ox + x;
                if sx < 0 || sx >= self.width as i32 {
                    continue;
                }
                let s = (y * src_w + x) as usize * BYTES_PER_PIXEL;
                let scaled = |c: usize| (src[s + c] as f32 * opacity).round() as u32;
                let a = scaled(3);
                if a == 0 {
                    continue;
                }
                let d = (sy as usize * self.width + sx as usize) * BYTES_PER_PIXEL;
                for c in 0..BYTES_PER_PIXEL {
                    let under = self.pixels[d + c] as u32 * (255 - a) / 255;
                    self.pixels[d + c] = (scaled(c) + under).min(255) as u8;
                }
            }
        }
    }

    /// 把視窗畫成實心方塊（頂端一條深色邊），桌寵跳的時候看得出縫在哪。
    fn windows(&mut self, windows: &[Platform]) {
        for w in windows {
            let (x0, x1) = (w.left.max(0.0) as usize, (w.right as usize).min(self.width));
            for y in (w.y.max(0.0) as usize)..(w.bottom as usize).min(self.height) {
                let color = if y < w.y as usize + 2 {
                    WINDOW_TOP_EDGE
                } else {
                    WINDOW_FILL
                };
                for x in x0..x1 {
                    let i = (y * self.width + x) * BYTES_PER_PIXEL;
                    self.pixels[i..i + BYTES_PER_PIXEL].copy_from_slice(&color);
                }
            }
        }
    }
}

/// 把圖貼上去的那一層。回傳的都是預乘透明度的 BGRA。
pub trait Painter {
    type Bitmap;
    type Error;

    /// 在 `size` 大的透明底上，由後往前貼 `ops`；`height` 是站姿身高（特效的圖照它解碼）。
    fn pet(
        &mut self,
        size: (i32, i32),
        bitmap: &Self::Bitmap,
        ops: &[Op],
        height: f32,
    ) -> Result<&[u8], Self::Error>;

    /// 一個點心（大小是 `Toy::window`）。
    fn toy(&mut self, toy: &Toy) -> Result<&[u8], Self::Error>;
}

/// 舞台上除了桌寵和點心，還要一起演的東西。
pub trait Extras<E> {
    /// 每一小步之前：可以改桌寵看到的環境。
    fn before(&mut self, _env: &mut Env) {}
    fn happened(&mut self, _what: &Happening, _pet: &Pet) {}
    /// 每一小步、桌寵動完之後。
    fn after(&mut self, _moment: Moment) {}
    /// 畫在桌寵後面、前面的。
    fn under(&mut self, _layer: Layer) -> Result<(), E> {
        Ok(())
    }
    fn over(&mut self, _layer: Layer) -> Result<(), E> {
        Ok(())
    }
}

/// 沒有別的要演。
impl<E> Extras<E> for () {}

pub struct Moment<'a> {
    pub now: f64,
    pub dt: f32,
    pub pet: &'a mut Pet,
    pub env: &'a Env,
    pub mouth: Option<(f32, f32)>,
}

pub struct Layer<'a> {
    pub picture: &'a mut Picture,
    pub now: f64,
    pub pet: &'a Pet,
    pub env: &'a Env,
}

/// 一個劇本從頭演到尾：先 `begin`，再每一格輪流 `step`、`paint`。
pub struct Play<'a, B> {
    script: &'a Script,
    pack: &'a PetPack,
    sprites: &'a SpriteSet<B>,
    pub pet: Pet,
    pub env: Env,
    now: f64,
    effects: Effects,
    windows: Vec<Platform>,
    /// 桌面上那一個點心、被叼起來那一刻的位置與大小。
    food: Option<(Toy, Option<CarryStart>)>,
    stage: (usize, usize),
    window: (i32, i32),
    anchor: Vec2,
    anim_state: &'static str,
    anim_frame: usize,
    anim_elapsed_ms: f32,
}

impl<'a, B> Play<'a, B> {
    pub fn new(
        script: &'a Script,
        pack: &'a PetPack,
        sprites: &'a SpriteSet<B>,
        px_per_dip: f32,
    ) -> Self {
        let h = sprites.base_height;
        let half = sprites.states[states::IDLE].variants[0].frames[0].width / 2.0;
        let stage = (
            (h * STAGE_W_HEIGHTS) as usize,
            (h * STAGE_H_HEIGHTS) as usize,
        );
        let mut env = Env {
            ground_y: stage.1 as f32 - 2.0,
            min_x: half,
            max_x: stage.0 as f32 - half,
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
            wall_right: stage.0 as f32,
            ceiling: 0.0,
            item: None,
            critter: None,
            focus_progress: None,
            music: script.name == DANCE_SCRIPT,
        };
        let x = env.min_x + (env.max_x - env.min_x) * script.start_x;
        let mut pet = Pet::new(x, env.ground_y, 0.0, SEED);
        let mut windows = Vec::new();
        if let Some(&(_, seed, gap, rise)) = LEAP_SCRIPTS.iter().find(|s| s.0 == script.name) {
            windows = leap_windows(stage.0 as f32, env.ground_y, h, half, gap, rise);
            pet = Pet::new(
                windows[0].right - h * LEAP_START_INSET_HEIGHTS,
                windows[0].y,
                0.0,
                seed,
            );
        }
        if script.name == FOOD_OUT_OF_REACH_SCRIPT {
            let left = pet.x + h * HIGH_WINDOW_SIDE_HEIGHTS;
            windows = vec![Platform {
                left,
                right: stage.0 as f32,
                y: env.ground_y - h * HIGH_WINDOW_TOP_HEIGHTS,
                window: 1,
                window_left: left,
                sides: (Some(env.ground_y), None),
                bottom: env.ground_y,
            }];
        }
        env.platforms = windows.clone();
        let food = match script.name {
            EAT_SCRIPT | FOOD_OUT_OF_REACH_SCRIPT => Some(Toy::new(
                ToyKind::Food(0),
                pet.x + h * FOOD_DROP_SIDE_HEIGHTS,
                env.ground_y - h * FOOD_DROP_HEIGHTS,
                0.0,
                0.0,
                h * toy::SIZE_PER_HEIGHT,
            )),
            BENTO_SCRIPT => Some(Toy::new(
                ToyKind::Bento { eaten: false },
                pet.x + h * toy::BENTO_AHEAD_HEIGHTS,
                env.ground_y,
                0.0,
                0.0,
                h * toy::BENTO_SIZE_PER_HEIGHT,
            )),
            _ => None,
        };
        let mut effects = Effects::default();
        if let Some(&(_, fx)) = WEATHER_SCRIPTS.iter().find(|w| w.0 == script.name) {
            effects.spawn_weather(fx, 0.0);
        }
        let window = window_size(sprites);
        Self {
            script,
            pack,
            sprites,
            pet,
            env,
            now: 0.0,
            effects,
            windows,
            food: food.map(|t| (t, None)),
            stage,
            window,
            anchor: anchor(window),
            anim_state: "",
            anim_frame: 0,
            anim_elapsed_ms: 0.0,
        }
    }

    pub fn begin(&mut self) {
        let h = self.sprites.base_height;
        (self.script.setup)(&mut self.pet, self.now, &self.env, h);
    }

    /// 總共幾格。
    pub fn frames(&self) -> usize {
        (self.script.secs * FPS) as usize
    }

    /// 這個狀態用哪組圖；過場動作沒有圖時用站姿（跟實機一樣）。
    fn picture_of(&self, state: &str) -> Resolution<'a> {
        self.pack
            .resolve(state)
            .or_else(|| self.pack.resolve(states::IDLE))
            .expect("a loaded pack has idle frames")
    }

    /// 嘴巴現在在舞台上的哪裡；桌寵包沒寫 `mouth` 就是 `None`。
    fn mouth(&self) -> Option<(f32, f32)> {
        let mouth = self.pack.mouth?;
        let pose = self.pet.pose(self.now);
        let res = self.picture_of(pose.state);
        let variant = &self.sprites.states[res.source].variants[0];
        Some(mouth_point(
            (self.pet.x, self.pet.y),
            &pose,
            !res.own || variant.procedural,
            &self.sprites.states[states::IDLE].variants[0].frames[0],
            self.sprites.base_height,
            mouth,
        ))
    }

    /// 往前演一格。
    pub fn step<E>(&mut self, extras: &mut impl Extras<E>) {
        let h = self.sprites.base_height;
        let dt = 1.0 / FPS / SUBSTEPS as f32;
        for _ in 0..SUBSTEPS {
            (self.script.each)(&mut self.pet, self.now, &self.env, h, self.now as f32);
            self.now += dt as f64;
            self.env.item = self.food.as_ref().map(|(t, _)| ItemView {
                x: t.x,
                y: t.y,
                food: true,
                grounded: t.grounded(),
                wanted: t.kind.edible(),
                meal: t.kind.is_meal(),
            });
            extras.before(&mut self.env);
            self.pet.update(self.now, dt, &self.env);
            for happening in self.pet.drain_happenings() {
                // 跟實機一樣（`App::frame`）：便當吃完變空的，點心吃完就沒了。
                if matches!(happening, Happening::Ate) {
                    match self.food.as_mut() {
                        Some((t, _)) if t.kind.is_meal() => t.kind = ToyKind::Bento { eaten: true },
                        _ => self.food = None,
                    }
                }
                extras.happened(&happening, &self.pet);
            }
            let mouth = self.mouth();
            extras.after(Moment {
                now: self.now,
                dt,
                pet: &mut self.pet,
                env: &self.env,
                mouth,
            });
            if let Some((t, None)) = self.food.as_mut() {
                t.update(dt, &world(&self.env));
            }
            for e in self.pet.drain_emotes() {
                self.effects.spawn(e, self.now);
            }
        }
        self.effects.prune(self.now);
    }

    /// 畫出現在這一格。
    pub fn paint<P: Painter<Bitmap = B>>(
        &mut self,
        painter: &mut P,
        extras: &mut impl Extras<P::Error>,
    ) -> Result<Picture, P::Error> {
        let h = self.sprites.base_height;
        let pose = self.pet.pose(self.now);
        let res = self.picture_of(pose.state);
        let variant = &self.sprites.states[res.source].variants[0];
        if pose.state != self.anim_state {
            self.anim_state = pose.state;
            self.anim_frame = 0;
            self.anim_elapsed_ms = 0.0;
        } else if !pose.still && variant.durations_ms.len() > 1 {
            self.anim_elapsed_ms += 1000.0 / FPS;
            while self.anim_elapsed_ms >= variant.durations_ms[self.anim_frame] as f32 {
                self.anim_elapsed_ms -= variant.durations_ms[self.anim_frame] as f32;
                self.anim_frame = (self.anim_frame + 1) % variant.durations_ms.len();
            }
        }
        // 跟實機一樣（`App::update_toy`）：吃的時候點心叼在嘴邊，吃到一半停了就照物理掉下去。
        let mouth = self.pet.eating(self.now).zip(self.mouth());
        if let Some((t, from)) = self.food.as_mut().filter(|(t, _)| !t.kind.is_meal()) {
            match mouth {
                Some((progress, mouth)) => {
                    let start = *from.get_or_insert((t.x, t.y, t.size));
                    let (x, y, size) = toy::carried(start, mouth, progress);
                    t.carry_to(x, y, size);
                }
                None => *from = None,
            }
        }
        let mut picture = Picture::new(self.stage.0, self.stage.1);
        picture.windows(&self.windows);
        // 點心平常墊在桌寵下面，叼在嘴邊時、自己的便當蓋在上面（同實機的視窗順序）。
        let in_front = self
            .food
            .as_ref()
            .is_some_and(|(t, from)| from.is_some() || t.kind.is_meal());
        let food = self.food.as_ref().map(|(t, _)| t);
        if let Some(t) = food.filter(|_| !in_front) {
            let (side, at) = t.window();
            picture.blit(painter.toy(t)?, (side, side), at, 1.0);
        }
        extras.under(Layer {
            picture: &mut picture,
            now: self.now,
            pet: &self.pet,
            env: &self.env,
        })?;
        let frame = &variant.frames[self.anim_frame.min(variant.frames.len() - 1)];
        let list = ops(
            self.anchor,
            &Scene {
                frame: frame.size,
                pose,
                procedural: !res.own || variant.procedural,
                base_height: h,
                appear: 1.0,
                effects: &self.effects,
                now: self.now,
                own_frames: res.own,
            },
        );
        let at = (
            (self.pet.x - self.anchor.x).round() as i32,
            (self.pet.y - self.anchor.y).round() as i32,
        );
        let drawn = painter.pet(self.window, &frame.bitmap, &list, h)?;
        picture.blit(drawn, self.window, at, 1.0);
        if let Some(t) = food.filter(|_| in_front) {
            let (side, at) = t.window();
            picture.blit(painter.toy(t)?, (side, side), at, 1.0);
        }
        extras.over(Layer {
            picture: &mut picture,
            now: self.now,
            pet: &self.pet,
            env: &self.env,
        })?;
        Ok(picture)
    }
}

/// 舞台上的東西掉下來時要看的環境。
pub fn world(env: &Env) -> toy::World<'_> {
    toy::World {
        ground_y: env.ground_y,
        wall_left: env.wall_left,
        wall_right: env.wall_right,
        platforms: &env.platforms,
        px_per_dip: env.px_per_dip,
    }
}
