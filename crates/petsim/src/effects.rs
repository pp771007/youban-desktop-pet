//! 頭上的表情、腳邊的灰塵與紙箱、睡覺的 Z、天氣：什麼時候出現、每一張貼在哪、多大、轉幾度。
//! 只算出要貼哪些圖（`Stamp`），真的貼上去由各自的繪圖層做（柚伴的 `EffectPainter`、`petplay`）。

use std::f32::consts::{PI, TAU};

use crate::behavior::{DUST_NORMAL_DROP, Emote, Rect};
use crate::easing::spring;
use crate::geom::{Affine, Vec2};
use crate::motion::{
    ZZZ_COUNT, ZZZ_CYCLE_SECS, ZZZ_DRIFT, ZZZ_FROM, ZZZ_GROW, ZZZ_SIZE, ZZZ_TURN_DEG,
};

/// 同時存在的特效上限。
const MAX_EFFECTS: usize = 16;
/// 圖解碼成多大（長邊，以桌寵身高計）：畫的時候只縮不放，才不會糊。
const ART_PER_HEIGHT: f32 = 0.3;

/// 落地的煙：一邊的每一團。`delay`：晚多少才噴（占整段的比例）；`angle_deg`：往外飛的方向（離地面幾度）；
/// `reach`：飛多遠、`size`：多大（以桌寵身高計，不超過 `ART_PER_HEIGHT` 才不會放大變糊）；`spin_deg`：飛的途中轉多少。
struct Puff {
    delay: f32,
    angle_deg: f32,
    reach: f32,
    size: f32,
    spin_deg: f32,
}

/// 低而遠的大團、斜一點的中團、陡而近的小團：三團錯開，看起來是一陣煙而不是兩張貼圖。
/// 落得越高冒出越多團（照順序加上去，`dust_look`）；最後那團貼著地面衝最遠，只有摔得重才有。
const DUST_PUFFS: [Puff; 4] = [
    Puff {
        delay: 0.0,
        angle_deg: 10.0,
        reach: 0.42,
        size: 0.3,
        spin_deg: 20.0,
    },
    Puff {
        delay: 0.06,
        angle_deg: 32.0,
        reach: 0.3,
        size: 0.22,
        spin_deg: -25.0,
    },
    Puff {
        delay: 0.12,
        angle_deg: 58.0,
        reach: 0.2,
        size: 0.15,
        spin_deg: 35.0,
    },
    Puff {
        delay: 0.03,
        angle_deg: 4.0,
        reach: 0.5,
        size: 0.2,
        spin_deg: -15.0,
    },
];
/// 落差是 `DUST_NORMAL_DROP` 時冒幾團（其他落差照落地速度的比例增減）。
const DUST_PUFFS_AT_NORMAL: f32 = 3.0;
/// 煙最小、最大放到原本的幾倍。最大受桌寵視窗寬度限制（爬牆用的半寬至少 1.1 個身高）：
/// 再大最遠那團會被視窗兩側切掉。
const DUST_MIN_SCALE: f32 = 0.5;
const DUST_MAX_SCALE: f32 = 1.25;

/// 從多高落下來（以身高計）→ (煙放大幾倍, 每一團多濃)。看的是落地速度（落差的平方根）跟一般落地比：
/// 速度快一倍就多一倍的團數；大小只跟著速度的平方根長，摔得再重也不會大到蓋住桌寵。
fn dust_look(drop: f32) -> (f32, [f32; DUST_PUFFS.len()]) {
    let speed = (drop.max(0.0) / DUST_NORMAL_DROP).sqrt();
    let scale = speed.sqrt().clamp(DUST_MIN_SCALE, DUST_MAX_SCALE);
    (
        scale,
        std::array::from_fn(|i| (DUST_PUFFS_AT_NORMAL * speed - i as f32).clamp(0.0, 1.0)),
    )
}
/// 煙從腳邊多遠的地方冒出來（以桌寵身高計：往旁邊、往上）。往上至少半團最大的煙，
/// 不然撐到最大時下半截超出地面，被視窗底邊切掉。
pub const DUST_START_X: f32 = 0.32;
const DUST_START_Y: f32 = 0.12;
/// 每團花多少比例的時間撐到最大、前多少比例不淡（之後一路淡到沒有）。
const DUST_POP: f32 = 0.3;
const DUST_HOLD: f32 = 0.45;
/// 灰塵圖本身往哪個方向飄（尾巴朝左下 = 往右上 45 度）。
const DUST_ART_DEG: f32 = 45.0;

fn lifetime(kind: Emote) -> f32 {
    match kind {
        Emote::Hearts => 1.3,
        Emote::Sweat => 0.8,
        Emote::Alert => 1.2,
        Emote::Dust { .. } => 0.7,
        Emote::Note => 1.6,
        Emote::Question => 1.3,
        Emote::Star => 1.4,
        Emote::Anger => 1.2,
        Emote::Dizzy => 1.8,
    }
}

#[derive(Debug, Clone, Copy)]
enum Art {
    Heart,
    Sweat,
    Alert,
    Question,
    Note,
    Dust,
    Z,
    Star,
    Anger,
    Dizzy,
}

/// 跟 `Art` 同順序。
const ART_FILES: [&[u8]; 10] = [
    include_bytes!("../../petcore/assets/emotes/heart.png"),
    include_bytes!("../../petcore/assets/emotes/sweat.png"),
    include_bytes!("../../petcore/assets/emotes/alert.png"),
    include_bytes!("../../petcore/assets/emotes/question.png"),
    include_bytes!("../../petcore/assets/emotes/note.png"),
    include_bytes!("../../petcore/assets/emotes/dust.png"),
    include_bytes!("../../petcore/assets/emotes/z.png"),
    include_bytes!("../../petcore/assets/emotes/star.png"),
    include_bytes!("../../petcore/assets/emotes/anger.png"),
    include_bytes!("../../petcore/assets/emotes/dizzy.png"),
];

struct Effect {
    kind: Emote,
    born: f64,
    /// 每個特效一點點不一樣（飄的方向、晃的節奏）。
    seed: f32,
}

/// 頭上的天氣：一朵小雲飄過來下一陣雨／雷雨／雪，或冒一顆太陽（很熱）。圖在 `assets/weather/`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeatherFx {
    Rain,
    Storm,
    Snow,
    Sun,
}

/// 一陣天氣演多久（含進場、退場）。
const WEATHER_SECS: f32 = 6.0;
/// 進場、退場各佔幾秒（雲飄進來、淡出去）。
const WEATHER_FADE_SECS: f32 = 0.8;
/// 天氣的圖解碼成多大（長邊，以桌寵身高計）：傘最大，畫的時候只縮不放才不會糊。
const WEATHER_ART_PER_HEIGHT: f32 = UMBRELLA_PER_HEIGHT;
/// 雨滴、雪花同時幾顆、多久從雲底掉到腳邊。
const DROP_COUNT: usize = 10;
/// 下雨的一輪：從天上掉下來，打到傘的再沿傘面滑下、從傘緣滴落，所以比單純掉到地上長。
const RAIN_FALL_SECS: f32 = 1.3;
/// 水珠從傘緣滴落時往外帶多遠（以桌寵身高計）。
const DRIP_OUT_HEIGHTS: f32 = 0.12;
const SNOW_FALL_SECS: f32 = 2.6;
/// 水花圖（`splash.png`，64×53）的半高佔長邊的幾成：水花的底要貼在落點上。
const SPLASH_HALF_HEIGHT: f32 = 0.41;
/// 撐傘時的雨從頭頂上方多高落下、左右散多寬（以桌寵身高計；視窗頭上約有一個身高的空間）。
const RAIN_FROM_HEIGHTS: f32 = 0.85;
const RAIN_SPREAD_HEIGHTS: f32 = 1.3;
/// 傘多大（圖的長邊，以桌寵身高計）、傘面下緣離頭頂多高。
const UMBRELLA_PER_HEIGHT: f32 = 0.85;
const UMBRELLA_GAP_HEIGHTS: f32 = 0.04;
/// 傘的圖（`assets/weather/umbrella.png`）裡傘面在哪：上緣、下緣在圖高的幾成，傘面半寬佔圖寬的幾成。
const CANOPY_TOP: f32 = 0.07;
const CANOPY_BOTTOM: f32 = 0.46;
const CANOPY_HALF: f32 = 0.48;

#[derive(Debug, Clone, Copy)]
enum WeatherArt {
    CloudRain,
    CloudStorm,
    Sun,
    Raindrop,
    Splash,
    Snowflake1,
    Snowflake2,
    Umbrella,
}

/// 跟 `WeatherArt` 同順序。
const WEATHER_FILES: [&[u8]; 8] = [
    include_bytes!("../../petcore/assets/weather/cloud_rain.png"),
    include_bytes!("../../petcore/assets/weather/cloud_storm.png"),
    include_bytes!("../../petcore/assets/weather/sun.png"),
    include_bytes!("../../petcore/assets/weather/raindrop.png"),
    include_bytes!("../../petcore/assets/weather/splash.png"),
    include_bytes!("../../petcore/assets/weather/snowflake_01.png"),
    include_bytes!("../../petcore/assets/weather/snowflake_02.png"),
    include_bytes!("../../petcore/assets/weather/umbrella.png"),
];

/// 紙箱多寬（以桌寵身高計）：寬一點才裝得下側身的桌寵；箱子正面的高度決定桌寵露出多少（`behavior::BOX_SINK` 一起調）。
const BOX_PER_HEIGHT: f32 = 1.05;
/// 紙箱的後半、前半（`boxed` 的 `front` 當索引）。
const BOX_FILES: [&[u8]; 2] = [
    include_bytes!("../../petcore/assets/life/box_back.png"),
    include_bytes!("../../petcore/assets/life/box_front.png"),
];
/// 紙箱圖（160×110）的高寬比，與正面在圖裡的位置：左右邊、上緣、箱底在圖寬／圖高的幾成（左右往內縮一點，
/// 藏在正面的外框線後面）。
const BOX_ASPECT: f32 = 110.0 / 160.0;
const BOX_PANEL_LEFT: f32 = 0.18;
const BOX_PANEL_RIGHT: f32 = 0.81;
const BOX_PANEL_TOP: f32 = 0.30;
const BOX_FLOOR: f32 = 0.975;

/// 桌寵在紙箱裡時能畫在哪：正面上緣以上不限（露出來的頭），上緣到箱底之間只能在正面的左右範圍內
/// （身體在箱子裡，比箱子寬的部分不能從側邊露出來），箱底以下都不畫。
pub struct BoxMask {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub floor: f32,
}

/// 紙箱現在多寬：剛冒出來時從小彈到原本大小。畫箱子和算遮罩都用它，兩邊才會對得上。
fn box_width(height: f32, appear: f32) -> f32 {
    height * BOX_PER_HEIGHT * spring(appear)
}

/// 跟 `boxed` 畫箱子的位置與大小一致（箱底貼著 `feet`，剛冒出來時從小彈到原本大小）。
pub fn box_mask(feet: Vec2, height: f32, appear: f32) -> BoxMask {
    let w = box_width(height, appear);
    let h = w * BOX_ASPECT;
    let (left, top) = (feet.x - w / 2.0, feet.y - h);
    BoxMask {
        left: left + BOX_PANEL_LEFT * w,
        right: left + BOX_PANEL_RIGHT * w,
        top: top + BOX_PANEL_TOP * h,
        floor: top + BOX_FLOOR * h,
    }
}

/// 傘撐在哪：圖的中心與大小（長邊），以及傘面的範圍（雨滴打在上面）。
struct UmbrellaPlace {
    center: Vec2,
    size: f32,
    /// 傘面頂端（正中間）的 y、半寬、從中間到邊緣往下彎多少。
    top: f32,
    half: f32,
    droop: f32,
}

impl UmbrellaPlace {
    /// `x` 這裡落下的雨打在傘面的哪個高度；傘外是 `None`。
    fn surface(&self, x: f32) -> Option<f32> {
        let d = (x - self.center.x) / self.half;
        (d.abs() < 1.0).then(|| self.top + d * d * self.droop)
    }
}

/// 傘面下緣在頭頂上方一點，傘柄往下藏在頭後；剛開始那一下從小彈開。
fn umbrella_place(a: Anchor, age: f32) -> UmbrellaPlace {
    let open = spring((age / WEATHER_FADE_SECS).clamp(0.0, 1.0));
    let size = UMBRELLA_PER_HEIGHT * a.height * (0.4 + 0.6 * open);
    let image_top = a.head.y - UMBRELLA_GAP_HEIGHTS * a.height - CANOPY_BOTTOM * size;
    UmbrellaPlace {
        center: Vec2 {
            x: a.head.x,
            y: image_top + size / 2.0,
        },
        size,
        top: image_top + CANOPY_TOP * size,
        half: CANOPY_HALF * size,
        droop: (CANOPY_BOTTOM - CANOPY_TOP) * size * 0.8,
    }
}

#[derive(Default)]
pub struct Effects {
    list: Vec<Effect>,
    counter: u32,
    /// 同時只演一陣天氣（新的蓋掉舊的）。
    weather: Option<(WeatherFx, f64)>,
}

impl Effects {
    pub fn spawn(&mut self, kind: Emote, now: f64) {
        if self.list.len() >= MAX_EFFECTS {
            self.list.remove(0);
        }
        self.counter = self.counter.wrapping_add(1);
        let seed = (self.counter.wrapping_mul(2_654_435_761) >> 16) as f32 / 65_536.0;
        self.list.push(Effect {
            kind,
            born: now,
            seed,
        });
    }

    pub fn spawn_weather(&mut self, kind: WeatherFx, now: f64) {
        self.weather = Some((kind, now));
    }

    pub fn prune(&mut self, now: f64) {
        self.list
            .retain(|e| ((now - e.born) as f32) < lifetime(e.kind));
        if self
            .weather
            .is_some_and(|(_, born)| (now - born) as f32 >= WEATHER_SECS)
        {
            self.weather = None;
        }
    }

    pub fn active(&self) -> bool {
        !self.list.is_empty() || self.weather.is_some()
    }
}

/// 最大的那陣煙往外、往上、往下各伸到多遠（以 `Anchor::height` 計，從腳底中心算）。
pub fn dust_reach() -> (f32, f32, f32) {
    let k = DUST_MAX_SCALE;
    DUST_PUFFS
        .iter()
        .fold((0.0f32, 0.0f32, 0.0f32), |(side, up, down), p| {
            let (sin, cos) = p.angle_deg.to_radians().sin_cos();
            let half = p.size / 2.0;
            (
                side.max(DUST_START_X + (p.reach * cos + half) * k),
                up.max((DUST_START_Y + p.reach * sin + half) * k),
                down.max((half - DUST_START_Y) * k),
            )
        })
}

/// 特效要貼在桌寵身上的哪裡（視窗內的實體像素）。
#[derive(Clone, Copy)]
pub struct Anchor {
    /// 頭頂中心。
    pub head: Vec2,
    /// 腳底中心。
    pub feet: Vec2,
    /// 站姿身高（實體像素），特效大小以它為單位。
    pub height: f32,
    /// 桌寵面向左。
    pub facing_left: bool,
}

/// 特效的圖分三組，每組解碼成一種大小。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sheet {
    Emotes,
    Weather,
    Box,
}

impl Sheet {
    pub fn files(self) -> &'static [&'static [u8]] {
        match self {
            Sheet::Emotes => &ART_FILES,
            Sheet::Weather => &WEATHER_FILES,
            Sheet::Box => &BOX_FILES,
        }
    }

    /// 桌寵身高 `height` 時解碼成多大（長邊，實體像素）。
    pub fn side(self, height: f32) -> u32 {
        let per_height = match self {
            Sheet::Emotes => ART_PER_HEIGHT,
            Sheet::Weather => WEATHER_ART_PER_HEIGHT,
            Sheet::Box => BOX_PER_HEIGHT,
        };
        (height * per_height).round().max(1.0) as u32
    }
}

/// 要貼的一張圖。
#[derive(Debug, Clone, Copy)]
pub struct Stamp {
    pub sheet: Sheet,
    /// 是 `Sheet::files` 的第幾張。
    pub index: usize,
    pub alpha: f32,
    /// 圖的中心；`stands` 時是底部中心。
    at: Vec2,
    stands: bool,
    /// 長邊多長。
    size: f32,
    flip: bool,
    turn: f32,
}

impl Stamp {
    /// 寬 `w`、高 `h` 的圖要畫在哪個框、再怎麼轉；看不到就是 `None`。
    pub fn place(&self, (w, h): (f32, f32)) -> Option<(Rect, Affine)> {
        if self.size <= 0.0 || self.alpha <= 0.0 {
            return None;
        }
        let k = self.size / w.max(h);
        let (w, h) = (w * k, h * k);
        let c = Vec2 {
            x: self.at.x,
            y: if self.stands {
                self.at.y - h / 2.0
            } else {
                self.at.y
            },
        };
        let dest = Rect {
            left: c.x - w / 2.0,
            top: c.y - h / 2.0,
            right: c.x + w / 2.0,
            bottom: c.y + h / 2.0,
        };
        let mirror = Affine::scale_around(if self.flip { -1.0 } else { 1.0 }, 1.0, c);
        Some((dest, mirror * Affine::rotation_around(self.turn, c)))
    }
}

/// 腳邊的紙箱：`front` = 前半（畫在桌寵前面），否則後半（內壁與蓋子，畫在桌寵後面）。
/// 兩張同樣大小、疊起來就是整個箱子；箱底貼著地面，剛冒出來時從小彈到原本大小。
pub fn boxed(feet: Vec2, height: f32, appear: f32, front: bool) -> Option<Stamp> {
    (appear > 0.0).then(|| Stamp {
        sheet: Sheet::Box,
        index: usize::from(front),
        // 不透明：半透明的話箱子剛冒出來那一下，看得到裡面桌寵的身體。
        alpha: 1.0,
        at: feet,
        stands: true,
        size: box_width(height, appear),
        flip: false,
        turn: 0.0,
    })
}

/// 畫在桌寵前面的：天氣、頭上的表情、腳邊的灰塵。
pub fn front(effects: &Effects, now: f64, a: Anchor) -> Vec<Stamp> {
    let mut out = Vec::new();
    if let Some((kind, born)) = effects.weather {
        weather(kind, (now - born) as f32, a, &mut out);
    }
    emotes(effects, now, a, &mut out);
    out
}

fn emotes(effects: &Effects, now: f64, a: Anchor, out: &mut Vec<Stamp>) {
    // 每個特效的呼叫都是一行寫完位置、大小、透明度、翻轉、角度。
    let mut put = |art: Art, at: Vec2, size: f32, alpha: f32, flip: bool, turn: f32| {
        out.push(Stamp {
            sheet: Sheet::Emotes,
            index: art as usize,
            alpha,
            at,
            stands: false,
            size,
            flip,
            turn,
        });
    };
    // 「前面」= 桌寵面向的那一邊。
    let front = if a.facing_left { -1.0 } else { 1.0 };
    let h = a.height;
    let at = |x: f32, y: f32| Vec2 { x: x, y: y };
    for e in &effects.list {
        let age = (now - e.born) as f32;
        let p = (age / lifetime(e.kind)).clamp(0.0, 1.0);
        let fade = 1.0 - ((p - 0.65) / 0.35).clamp(0.0, 1.0);
        let pop = spring((p * 4.0).min(1.0));
        let sway = (p * 9.0 + e.seed * 6.0).sin();
        match e.kind {
            Emote::Hearts => {
                for i in 0..3 {
                    let q = ((age - i as f32 * 0.1) / (lifetime(e.kind) - 0.3)).clamp(0.0, 1.0);
                    if q <= 0.0 {
                        continue;
                    }
                    let x = a.head.x
                        + (i as f32 - 1.0) * 0.24 * h
                        + (q * 7.0 + e.seed * 6.0).sin() * 0.04 * h;
                    let y = a.head.y - 0.04 * h - q * 0.42 * h;
                    let size = 0.17 * h * spring((q * 4.0).min(1.0)) * (1.0 - 0.15 * i as f32);
                    put(
                        Art::Heart,
                        at(x, y),
                        size,
                        1.0 - ((q - 0.6) / 0.4).clamp(0.0, 1.0),
                        false,
                        (i as f32 - 1.0) * 12.0,
                    );
                }
            }
            Emote::Sweat => {
                // 汗滴從頭的後面往外甩。
                let side = -front;
                for i in 0..2 {
                    let x = a.head.x + side * (0.3 + 0.1 * i as f32) * h + side * p * 0.14 * h;
                    let y = a.head.y + (0.12 + 0.12 * i as f32) * h - (PI * p).sin() * 0.08 * h
                        + p * 0.06 * h;
                    put(
                        Art::Sweat,
                        at(x, y),
                        0.13 * h * pop,
                        fade,
                        false,
                        side * 25.0,
                    );
                }
            }
            Emote::Dust { drop } => {
                // 落地時從腳邊往兩側噴出一陣煙（不放在身體正下方，那裡會被視窗底邊切掉）：
                // 每邊幾團大小不一、稍微錯開，先快後慢往外衝，先撐大再縮小，後半段才淡掉。
                // 圖的尾巴朝左下 = 往右上 45 度飄：每團轉到尾巴對著它飛出來的方向；左邊左右翻。
                // 離地多高跟著放大：放大後的煙一樣不會超出地面。
                let (k, strength) = dust_look(drop);
                for side in [-1.0f32, 1.0] {
                    for (puff, &shown) in DUST_PUFFS.iter().zip(&strength) {
                        if p < puff.delay || shown <= 0.0 {
                            continue;
                        }
                        let q = (p - puff.delay) / (1.0 - puff.delay);
                        let go = 1.0 - (1.0 - q).powi(3);
                        let (sin, cos) = puff.angle_deg.to_radians().sin_cos();
                        let x = a.feet.x + side * (DUST_START_X + go * puff.reach * cos * k) * h;
                        let y = a.feet.y - (DUST_START_Y + go * puff.reach * sin) * k * h;
                        let pop = 1.0 - (1.0 - (q / DUST_POP).min(1.0)).powi(2);
                        let size = puff.size * k * h * (0.45 + 0.55 * pop) * (1.0 - 0.3 * q);
                        let alpha = shown * (1.0 - ((q - DUST_HOLD) / (1.0 - DUST_HOLD)).max(0.0));
                        let turn = side * (DUST_ART_DEG - puff.angle_deg + puff.spin_deg * go);
                        put(Art::Dust, at(x, y), size, alpha, side < 0.0, turn);
                    }
                }
            }
            Emote::Alert => {
                let c = at(a.head.x + front * 0.3 * h, a.head.y - 0.1 * h);
                put(
                    Art::Alert,
                    c,
                    0.28 * h * pop,
                    fade,
                    false,
                    front * 8.0 * (TAU * p * 2.0).sin() * (1.0 - p),
                );
            }
            Emote::Question => {
                let c = at(
                    a.head.x + front * 0.32 * h + sway * 0.04 * h,
                    a.head.y - 0.12 * h,
                );
                put(Art::Question, c, 0.26 * h * pop, fade, false, sway * 10.0);
            }
            Emote::Note => {
                let c = at(
                    a.head.x + front * 0.32 * h + sway * 0.05 * h,
                    a.head.y - 0.12 * h - p * 0.4 * h,
                );
                put(Art::Note, c, 0.24 * h * pop, fade, false, sway * 15.0);
            }
            Emote::Star => {
                // 頭的周圍三顆星星輪流一閃一閃。
                for (i, (dx, dy)) in [(-0.38, -0.05), (0.0, -0.3), (0.38, -0.08)]
                    .into_iter()
                    .enumerate()
                {
                    let q = ((age - i as f32 * 0.15) / 0.8).clamp(0.0, 1.0);
                    let twinkle = (PI * q).sin();
                    put(
                        Art::Star,
                        at(a.head.x + dx * h, a.head.y + dy * h),
                        0.18 * h * twinkle,
                        fade,
                        false,
                        q * 40.0,
                    );
                }
            }
            Emote::Anger => {
                // 太陽穴上的青筋，跟著心跳一鼓一鼓。
                let beat = 1.0 + 0.18 * (TAU * p * 3.0).sin().abs();
                let c = at(a.head.x + front * 0.26 * h, a.head.y + 0.05 * h);
                put(Art::Anger, c, 0.2 * h * pop * beat, fade, false, 0.0);
            }
            Emote::Dizzy => {
                let c = at(a.head.x, a.head.y - 0.12 * h);
                put(Art::Dizzy, c, 0.3 * h * pop, fade, false, 720.0 * p);
            }
        }
    }
}

fn weather_stamp(art: WeatherArt, at: Vec2, size: f32, alpha: f32) -> Stamp {
    Stamp {
        sheet: Sheet::Weather,
        index: art as usize,
        alpha,
        at,
        stands: false,
        size,
        flip: false,
        turn: 0.0,
    }
}

/// 天氣：雲從前方飄到頭上，雨滴（雪花）從雲底一顆顆掉到腳邊；太陽在頭的前上方一縮一放。
/// 最後一段不再掉新的，讓掉到一半的掉完，雲再淡出。
fn weather(kind: WeatherFx, age: f32, a: Anchor, out: &mut Vec<Stamp>) {
    let mut put = |art: WeatherArt, at: Vec2, size: f32, alpha: f32| {
        out.push(weather_stamp(art, at, size, alpha));
    };
    let h = a.height;
    let front = if a.facing_left { -1.0 } else { 1.0 };
    let fade_in = (age / WEATHER_FADE_SECS).clamp(0.0, 1.0);
    let fade_out = ((WEATHER_SECS - age) / WEATHER_FADE_SECS).clamp(0.0, 1.0);
    let alpha = fade_in.min(fade_out);
    let slide = 1.0 - spring(fade_in);
    if kind == WeatherFx::Sun {
        let pulse = 1.0 + 0.06 * (age * TAU * 0.8).sin();
        let c = Vec2 {
            x: a.head.x + front * 0.3 * h,
            y: a.head.y - 0.38 * h - slide * 0.15 * h,
        };
        put(WeatherArt::Sun, c, 0.4 * h * pulse, alpha);
        return;
    }
    // 雷雨的雲每隔一陣子抖一下（打雷）。
    let shake = if kind == WeatherFx::Storm && (age * 0.9).fract() < 0.12 {
        (age * 60.0).sin() * 0.012 * h
    } else {
        0.0
    };
    let bob = (age * 2.0).sin() * 0.015 * h;
    // 下雪：一朵雲在頭上飄雪。下雨、打雷：撐著傘（傘在 `behind`），雨從天上落下，
    // 打到傘面的在傘上濺開、傘外的落到地上；打雷時後上方多一朵小雷雲。
    let snow = kind == WeatherFx::Snow;
    let (cloud, cloud_w) = if snow {
        let c = Vec2 {
            x: a.head.x + front * slide * 0.4 * h,
            y: a.head.y - 0.36 * h + bob,
        };
        (c, 0.55 * h)
    } else {
        let c = Vec2 {
            x: a.head.x - front * 0.42 * h + shake,
            y: a.head.y - 0.74 * h + bob,
        };
        (c, 0.38 * h)
    };
    let umbrella = umbrella_place(a, age);
    let fall = if snow { SNOW_FALL_SECS } else { RAIN_FALL_SECS };
    let top = if snow {
        cloud.y + cloud_w * 0.3
    } else {
        a.head.y - RAIN_FROM_HEIGHTS * h
    };
    let ground = a.feet.y - 0.03 * h;
    let last_start = WEATHER_SECS - WEATHER_FADE_SECS - fall;
    let running = age - WEATHER_FADE_SECS;
    for i in 0..DROP_COUNT {
        if running <= 0.0 {
            break;
        }
        let offset = i as f32 / DROP_COUNT as f32;
        let t = running / fall + offset;
        let cycle = t.floor();
        let start = WEATHER_FADE_SECS + (cycle - offset) * fall;
        if start > last_start {
            continue;
        }
        let phase = t.fract();
        // 每一顆每一輪落在雲底不同的位置（雜湊出來的，不用亂數狀態）。
        let hash = ((i as f32 * 12.9898 + cycle * 78.233).sin() * 43_758.547)
            .fract()
            .abs();
        let x0 = if snow {
            cloud.x + (hash - 0.5) * cloud_w * 0.7
        } else {
            a.head.x + (hash - 0.5) * RAIN_SPREAD_HEIGHTS * h
        };
        match kind {
            WeatherFx::Snow => {
                let x = x0 + (phase * TAU + hash * 6.0).sin() * 0.05 * h;
                let y = top + (ground - top) * phase;
                let art = if i % 2 == 0 {
                    WeatherArt::Snowflake1
                } else {
                    WeatherArt::Snowflake2
                };
                let melt = 1.0 - ((phase - 0.8) / 0.2).clamp(0.0, 1.0);
                put(art, Vec2 { x: x, y: y }, 0.12 * h, alpha * melt);
            }
            // 雨滴、水花都用「底」對齊落點：用中心對齊的話會有一半陷進傘裡。
            _ => {
                let drop_size = 0.085 * h;
                // 從 `bottom` 這個高度畫一顆雨滴（底在 `bottom`）。
                let drop_at = |x: f32, bottom: f32, size: f32| Vec2 {
                    x: x,
                    y: bottom - size / 2.0,
                };
                match umbrella.surface(x0) {
                    // 傘外：落到地上濺開。
                    None => {
                        const SPLASH_FROM: f32 = 0.6;
                        if phase < SPLASH_FROM {
                            let bottom = top + (ground - top) * (phase / SPLASH_FROM);
                            let drop = drop_at(x0, bottom, drop_size);
                            put(WeatherArt::Raindrop, drop, drop_size, alpha);
                        } else {
                            let k = (phase - SPLASH_FROM) / (1.0 - SPLASH_FROM);
                            let size = 0.1 * h;
                            let c = Vec2 {
                                x: x0,
                                y: ground - size * SPLASH_HALF_HEIGHT,
                            };
                            put(WeatherArt::Splash, c, size, alpha * (1.0 - k));
                        }
                    }
                    // 打到傘：濺一下，水珠沿著傘面往外滑到傘緣，再從傘緣往斜下方掉到地上。
                    Some(hit) => {
                        const HIT_AT: f32 = 0.4;
                        const SLIDE: f32 = 0.45;
                        if phase < HIT_AT {
                            let bottom = top + (hit - top) * (phase / HIT_AT);
                            let drop = drop_at(x0, bottom, drop_size);
                            put(WeatherArt::Raindrop, drop, drop_size, alpha);
                            continue;
                        }
                        let k = (phase - HIT_AT) / (1.0 - HIT_AT);
                        let splash = 0.06 * h;
                        if k < SLIDE {
                            let c = Vec2 {
                                x: x0,
                                y: hit - splash * SPLASH_HALF_HEIGHT,
                            };
                            let fade = 1.0 - k / SLIDE;
                            put(WeatherArt::Splash, c, splash, alpha * fade);
                        }
                        let out = if x0 >= umbrella.center.x { 1.0 } else { -1.0 };
                        let edge_x = umbrella.center.x + out * umbrella.half;
                        let edge_y = umbrella.top + umbrella.droop;
                        let bead = 0.055 * h;
                        let (x, bottom) = if k < SLIDE {
                            // 越滑越快。
                            let s = (k / SLIDE) * (k / SLIDE);
                            let x = x0 + (edge_x - x0) * s;
                            (x, umbrella.surface(x).unwrap_or(edge_y))
                        } else {
                            // 離開傘緣：往外帶一點、越掉越快。
                            let f = (k - SLIDE) / (1.0 - SLIDE);
                            (
                                edge_x + out * DRIP_OUT_HEIGHTS * h * f,
                                edge_y + (ground - edge_y) * f * f,
                            )
                        };
                        let drop = drop_at(x, bottom, bead);
                        put(WeatherArt::Raindrop, drop, bead, alpha);
                    }
                }
            }
        }
    }
    if kind == WeatherFx::Rain {
        return;
    }
    let art = if snow {
        WeatherArt::CloudRain
    } else {
        WeatherArt::CloudStorm
    };
    // 雲最後畫：雪花剛冒出來的那一截被雲蓋住，看起來才像從雲裡掉出來。
    put(art, cloud, cloud_w, alpha);
}

/// 畫在桌寵後面的天氣：下雨、打雷時撐的傘（傘柄藏在頭後面）。開的時候彈開，收的時候淡出。
pub fn behind(effects: &Effects, now: f64, a: Anchor) -> Option<Stamp> {
    let (kind, born) = effects.weather?;
    if !matches!(kind, WeatherFx::Rain | WeatherFx::Storm) {
        return None;
    }
    let age = (now - born) as f32;
    let fade_out = ((WEATHER_SECS - age) / WEATHER_FADE_SECS).clamp(0.0, 1.0);
    let u = umbrella_place(a, age);
    Some(weather_stamp(
        WeatherArt::Umbrella,
        u.center,
        u.size,
        fade_out,
    ))
}

/// 睡覺：頭的前上方一個接一個飄出 Z，越飄越大、越淡。`frame`：睡姿圖的寬、高。
pub fn zzz(t: f32, a: Anchor, frame: (f32, f32)) -> [Stamp; ZZZ_COUNT] {
    std::array::from_fn(|i| {
        let phase = (t / ZZZ_CYCLE_SECS + i as f32 / ZZZ_COUNT as f32).fract();
        let (at, turn) = zzz_at(phase, a, frame);
        Stamp {
            sheet: Sheet::Emotes,
            index: Art::Z as usize,
            alpha: (PI * phase).sin(),
            at,
            stands: false,
            size: a.height * (ZZZ_SIZE + ZZZ_GROW * phase),
            flip: false,
            turn,
        }
    })
}

/// 飄到 `phase`（0～1）的 Z 在哪、轉幾度。睡姿的頭在面向的那一邊，Z 從那邊往外、往上飄。
fn zzz_at(phase: f32, a: Anchor, (width, height): (f32, f32)) -> (Vec2, f32) {
    let front = if a.facing_left { -1.0 } else { 1.0 };
    let c = Vec2 {
        x: a.feet.x + front * (width * ZZZ_FROM.0 + phase * a.height * ZZZ_DRIFT.0),
        y: a.feet.y - height * ZZZ_FROM.1 - phase * a.height * ZZZ_DRIFT.1,
    };
    (c, front * (-ZZZ_TURN_DEG + 2.0 * ZZZ_TURN_DEG * phase))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zzz_rises_from_the_side_the_head_is_on() {
        let feet = Vec2 { x: 100.0, y: 200.0 };
        let x = |facing_left, phase| {
            let a = Anchor {
                head: feet,
                feet,
                height: 128.0,
                facing_left,
            };
            zzz_at(phase, a, (150.0, 80.0)).0.x
        };
        assert!(x(false, 0.0) > feet.x && x(false, 1.0) > x(false, 0.0));
        assert!(x(true, 0.0) < feet.x && x(true, 1.0) < x(true, 0.0));
    }

    #[test]
    fn effects_are_capped_and_expire() {
        let mut fx = Effects::default();
        for i in 0..100 {
            fx.spawn(Emote::Hearts, i as f64 * 0.01);
        }
        assert_eq!(fx.list.len(), MAX_EFFECTS);
        fx.prune(10.0);
        assert!(!fx.active());
    }

    #[test]
    fn dust_grows_with_the_drop_and_a_normal_landing_keeps_the_original_look() {
        let total = |s: [f32; DUST_PUFFS.len()]| s.iter().sum::<f32>();
        let (k, normal) = dust_look(DUST_NORMAL_DROP);
        assert_eq!(k, 1.0);
        assert_eq!(normal, [1.0, 1.0, 1.0, 0.0], "the three original puffs");
        // 摔得再重也只到上限（視窗寬度），所以只要求不會變小，最低跟最高看得出差別。
        let mut last = (0.0, 0.0);
        for drop in [0.1, 0.5, 1.0, 2.0, 4.0, 10.0] {
            let (k, s) = dust_look(drop);
            assert!(k >= last.0 && total(s) >= last.1, "drop {drop}");
            last = (k, total(s));
        }
        let (low_k, low) = dust_look(0.1);
        assert!(low_k < last.0 && total(low) < 1.0 && last.1 == 4.0);
    }
}
