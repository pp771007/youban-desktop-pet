//! 桌寵頭上的表情特效（愛心、汗滴、驚嘆號、灰塵、音符、問號、星星、生氣、頭暈、睡覺的 Z）：
//! 圖在 `assets/emotes/`（跟桌寵同一個平塗畫風），編進執行檔；動畫（彈出、飄、轉）用程式做。
//! 每一隻桌寵都有。特效數量有上限，舊的會被擠掉，不會越積越多。

use std::f32::consts::{PI, TAU};

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::{
    IsWindowVisible, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow,
};

use crate::behavior::{DUST_NORMAL_DROP, Emote};
use crate::motion::{
    ZZZ_COUNT, ZZZ_CYCLE_SECS, ZZZ_DRIFT, ZZZ_FROM, ZZZ_GROW, ZZZ_SIZE, ZZZ_TURN_DEG,
};
use crate::render::{Canvas, Gfx, TRANSPARENT};
use crate::sprites::Wic;
use crate::theme;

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
const DUST_START_X: f32 = 0.32;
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
    include_bytes!("../assets/emotes/heart.png"),
    include_bytes!("../assets/emotes/sweat.png"),
    include_bytes!("../assets/emotes/alert.png"),
    include_bytes!("../assets/emotes/question.png"),
    include_bytes!("../assets/emotes/note.png"),
    include_bytes!("../assets/emotes/dust.png"),
    include_bytes!("../assets/emotes/z.png"),
    include_bytes!("../assets/emotes/star.png"),
    include_bytes!("../assets/emotes/anger.png"),
    include_bytes!("../assets/emotes/dizzy.png"),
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
    include_bytes!("../assets/weather/cloud_rain.png"),
    include_bytes!("../assets/weather/cloud_storm.png"),
    include_bytes!("../assets/weather/sun.png"),
    include_bytes!("../assets/weather/raindrop.png"),
    include_bytes!("../assets/weather/splash.png"),
    include_bytes!("../assets/weather/snowflake_01.png"),
    include_bytes!("../assets/weather/snowflake_02.png"),
    include_bytes!("../assets/weather/umbrella.png"),
];

/// 紙箱多寬（以桌寵身高計）：寬一點才裝得下側身的桌寵；箱子正面的高度決定桌寵露出多少（`behavior::BOX_SINK` 一起調）。
const BOX_PER_HEIGHT: f32 = 1.05;
/// 紙箱的後半、前半（`EffectPainter::draw_box` 的 `front` 當索引）。
const BOX_FILES: [&[u8]; 2] = [
    include_bytes!("../assets/life/box_back.png"),
    include_bytes!("../assets/life/box_front.png"),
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
    height * BOX_PER_HEIGHT * theme::ease(theme::MOTION_SPRING, appear)
}

/// 跟 `EffectPainter::draw_box` 畫箱子的位置與大小一致（箱底貼著 `feet`，剛冒出來時從小彈到原本大小）。
pub fn box_mask(feet: Vector2, height: f32, appear: f32) -> BoxMask {
    let w = box_width(height, appear);
    let h = w * BOX_ASPECT;
    let (left, top) = (feet.X - w / 2.0, feet.Y - h);
    BoxMask {
        left: left + BOX_PANEL_LEFT * w,
        right: left + BOX_PANEL_RIGHT * w,
        top: top + BOX_PANEL_TOP * h,
        floor: top + BOX_FLOOR * h,
    }
}

/// 傘撐在哪：圖的中心與大小（長邊），以及傘面的範圍（雨滴打在上面）。
struct UmbrellaPlace {
    center: Vector2,
    size: f32,
    /// 傘面頂端（正中間）的 y、半寬、從中間到邊緣往下彎多少。
    top: f32,
    half: f32,
    droop: f32,
}

impl UmbrellaPlace {
    /// `x` 這裡落下的雨打在傘面的哪個高度；傘外是 `None`。
    fn surface(&self, x: f32) -> Option<f32> {
        let d = (x - self.center.X) / self.half;
        (d.abs() < 1.0).then(|| self.top + d * d * self.droop)
    }
}

/// 傘面下緣在頭頂上方一點，傘柄往下藏在頭後；剛開始那一下從小彈開。
fn umbrella_place(a: Anchor, age: f32) -> UmbrellaPlace {
    let open = theme::ease(
        theme::MOTION_SPRING,
        (age / WEATHER_FADE_SECS).clamp(0.0, 1.0),
    );
    let size = UMBRELLA_PER_HEIGHT * a.height * (0.4 + 0.6 * open);
    let image_top = a.head.Y - UMBRELLA_GAP_HEIGHTS * a.height - CANOPY_BOTTOM * size;
    UmbrellaPlace {
        center: Vector2 {
            X: a.head.X,
            Y: image_top + size / 2.0,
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
fn dust_reach() -> (f32, f32, f32) {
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
        let feet = Vector2 {
            X: w / 2.0,
            Y: up * h,
        };
        let anchor = Anchor {
            head: Vector2 {
                X: feet.X,
                Y: feet.Y - h,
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
        let drawn = self.painter.draw(&rt, &self.effects, now, anchor);
        unsafe { self.canvas.rt.EndDraw(None, None)? };
        drawn?;
        Ok(POINT {
            x: (self.at.0 - feet.X).round() as i32,
            y: (self.at.1 - feet.Y).round() as i32,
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

/// 特效要貼在桌寵身上的哪裡（視窗內的實體像素）。
#[derive(Clone, Copy)]
pub struct Anchor {
    /// 頭頂中心。
    pub head: Vector2,
    /// 腳底中心。
    pub feet: Vector2,
    /// 站姿身高（實體像素），特效大小以它為單位。
    pub height: f32,
    /// 桌寵面向左。
    pub facing_left: bool,
}

struct Sprite {
    bitmap: ID2D1Bitmap,
    width: f32,
    height: f32,
}

pub struct EffectPainter {
    wic: Wic,
    /// (解碼時的長邊像素, 十張圖)：桌寵大小或縮放比例變了才重新解碼。
    sprites: Option<(u32, Vec<Sprite>)>,
    /// 天氣的圖，同上；沒演過天氣就不解碼。
    weather_sprites: Option<(u32, Vec<Sprite>)>,
    /// 紙箱的後半、前半（`BOX_FILES`），同上。
    box_sprites: Option<(u32, Vec<Sprite>)>,
}

impl EffectPainter {
    pub fn new() -> Result<Self> {
        Ok(Self {
            wic: Wic::new()?,
            sprites: None,
            weather_sprites: None,
            box_sprites: None,
        })
    }

    /// 腳邊的紙箱：`front` = 畫前半（在桌寵前面），否則畫後半（內壁與蓋子，在桌寵後面）。
    /// 兩張同樣大小、疊起來就是整個箱子；箱底貼著地面，剛冒出來時從小彈到原本大小。
    pub fn draw_box(
        &mut self,
        rt: &ID2D1RenderTarget,
        feet: Vector2,
        height: f32,
        appear: f32,
        front: bool,
    ) -> Result<()> {
        if appear <= 0.0 {
            return Ok(());
        }
        let side = (height * BOX_PER_HEIGHT).round().max(1.0) as u32;
        if self.box_sprites.as_ref().is_none_or(|(s, _)| *s != side) {
            self.box_sprites = Some((side, Self::decode(&self.wic, &BOX_FILES, rt, side)?));
        }
        let Some((_, list)) = &self.box_sprites else {
            return Ok(());
        };
        let s = &list[usize::from(front)];
        let size = box_width(height, appear);
        let k = size / s.width.max(s.height);
        let c = Vector2 {
            X: feet.X,
            Y: feet.Y - s.height * k / 2.0,
        };
        // 不透明：半透明的話箱子剛冒出來那一下，看得到裡面桌寵的身體。
        Self::blit(rt, s, c, size, 1.0, false, 0.0);
        Ok(())
    }

    fn decode(
        wic: &Wic,
        files: &[&[u8]],
        rt: &ID2D1RenderTarget,
        side: u32,
    ) -> Result<Vec<Sprite>> {
        files
            .iter()
            .map(|png| {
                wic.load_embedded(png, rt, side as f32)
                    .map(|(bitmap, width, height)| Sprite {
                        bitmap,
                        width,
                        height,
                    })
            })
            .collect()
    }

    fn ensure_sprites(&mut self, rt: &ID2D1RenderTarget, height: f32) -> Result<()> {
        let side = (height * ART_PER_HEIGHT).round().max(1.0) as u32;
        if self.sprites.as_ref().is_some_and(|(s, _)| *s == side) {
            return Ok(());
        }
        self.sprites = Some((side, Self::decode(&self.wic, &ART_FILES, rt, side)?));
        Ok(())
    }

    fn ensure_weather_sprites(&mut self, rt: &ID2D1RenderTarget, height: f32) -> Result<()> {
        let side = (height * WEATHER_ART_PER_HEIGHT).round().max(1.0) as u32;
        if self
            .weather_sprites
            .as_ref()
            .is_some_and(|(s, _)| *s == side)
        {
            return Ok(());
        }
        self.weather_sprites = Some((side, Self::decode(&self.wic, &WEATHER_FILES, rt, side)?));
        Ok(())
    }

    /// 以 `c` 為中心畫一張圖，長邊 `size`；`flip` 左右翻，`turn` 旋轉角度。
    // 每個特效的呼叫都是一行寫完位置、大小、透明度、翻轉、角度；包成結構只會讓十幾個呼叫端更長。
    #[allow(clippy::too_many_arguments)]
    fn put(
        &self,
        rt: &ID2D1RenderTarget,
        art: Art,
        c: Vector2,
        size: f32,
        alpha: f32,
        flip: bool,
        turn: f32,
    ) {
        let Some((_, list)) = &self.sprites else {
            return;
        };
        Self::blit(rt, &list[art as usize], c, size, alpha, flip, turn);
    }

    fn put_weather(
        &self,
        rt: &ID2D1RenderTarget,
        art: WeatherArt,
        c: Vector2,
        size: f32,
        alpha: f32,
    ) {
        let Some((_, list)) = &self.weather_sprites else {
            return;
        };
        Self::blit(rt, &list[art as usize], c, size, alpha, false, 0.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn blit(
        rt: &ID2D1RenderTarget,
        s: &Sprite,
        c: Vector2,
        size: f32,
        alpha: f32,
        flip: bool,
        turn: f32,
    ) {
        if size <= 0.0 || alpha <= 0.0 {
            return;
        }
        let k = size / s.width.max(s.height);
        let (w, h) = (s.width * k, s.height * k);
        let dest = D2D_RECT_F {
            left: c.X - w / 2.0,
            top: c.Y - h / 2.0,
            right: c.X + w / 2.0,
            bottom: c.Y + h / 2.0,
        };
        let mirror = Matrix3x2::scale_around(if flip { -1.0 } else { 1.0 }, 1.0, c);
        unsafe {
            let mut before = Matrix3x2::identity();
            rt.GetTransform(&mut before);
            rt.SetTransform(&(mirror * Matrix3x2::rotation_around(turn, c) * before));
            rt.DrawBitmap(
                &s.bitmap,
                Some(&dest),
                alpha.clamp(0.0, 1.0),
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
            rt.SetTransform(&before);
        }
    }

    pub fn draw(
        &mut self,
        rt: &ID2D1RenderTarget,
        effects: &Effects,
        now: f64,
        a: Anchor,
    ) -> Result<()> {
        if let Some((kind, born)) = effects.weather {
            self.ensure_weather_sprites(rt, a.height)?;
            self.draw_weather(rt, kind, (now - born) as f32, a);
        }
        if effects.list.is_empty() {
            return Ok(());
        }
        self.ensure_sprites(rt, a.height)?;
        // 「前面」= 桌寵面向的那一邊。
        let front = if a.facing_left { -1.0 } else { 1.0 };
        let h = a.height;
        let at = |x: f32, y: f32| Vector2 { X: x, Y: y };
        for e in &effects.list {
            let age = (now - e.born) as f32;
            let p = (age / lifetime(e.kind)).clamp(0.0, 1.0);
            let fade = 1.0 - ((p - 0.65) / 0.35).clamp(0.0, 1.0);
            let pop = theme::ease(theme::MOTION_SPRING, (p * 4.0).min(1.0));
            let sway = (p * 9.0 + e.seed * 6.0).sin();
            match e.kind {
                Emote::Hearts => {
                    for i in 0..3 {
                        let q = ((age - i as f32 * 0.1) / (lifetime(e.kind) - 0.3)).clamp(0.0, 1.0);
                        if q <= 0.0 {
                            continue;
                        }
                        let x = a.head.X
                            + (i as f32 - 1.0) * 0.24 * h
                            + (q * 7.0 + e.seed * 6.0).sin() * 0.04 * h;
                        let y = a.head.Y - 0.04 * h - q * 0.42 * h;
                        let size = 0.17
                            * h
                            * theme::ease(theme::MOTION_SPRING, (q * 4.0).min(1.0))
                            * (1.0 - 0.15 * i as f32);
                        self.put(
                            rt,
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
                        let x = a.head.X + side * (0.3 + 0.1 * i as f32) * h + side * p * 0.14 * h;
                        let y = a.head.Y + (0.12 + 0.12 * i as f32) * h - (PI * p).sin() * 0.08 * h
                            + p * 0.06 * h;
                        self.put(
                            rt,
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
                            let x =
                                a.feet.X + side * (DUST_START_X + go * puff.reach * cos * k) * h;
                            let y = a.feet.Y - (DUST_START_Y + go * puff.reach * sin) * k * h;
                            let pop = 1.0 - (1.0 - (q / DUST_POP).min(1.0)).powi(2);
                            let size = puff.size * k * h * (0.45 + 0.55 * pop) * (1.0 - 0.3 * q);
                            let alpha =
                                shown * (1.0 - ((q - DUST_HOLD) / (1.0 - DUST_HOLD)).max(0.0));
                            let turn = side * (DUST_ART_DEG - puff.angle_deg + puff.spin_deg * go);
                            self.put(rt, Art::Dust, at(x, y), size, alpha, side < 0.0, turn);
                        }
                    }
                }
                Emote::Alert => {
                    let c = at(a.head.X + front * 0.3 * h, a.head.Y - 0.1 * h);
                    self.put(
                        rt,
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
                        a.head.X + front * 0.32 * h + sway * 0.04 * h,
                        a.head.Y - 0.12 * h,
                    );
                    self.put(
                        rt,
                        Art::Question,
                        c,
                        0.26 * h * pop,
                        fade,
                        false,
                        sway * 10.0,
                    );
                }
                Emote::Note => {
                    let c = at(
                        a.head.X + front * 0.32 * h + sway * 0.05 * h,
                        a.head.Y - 0.12 * h - p * 0.4 * h,
                    );
                    self.put(rt, Art::Note, c, 0.24 * h * pop, fade, false, sway * 15.0);
                }
                Emote::Star => {
                    // 頭的周圍三顆星星輪流一閃一閃。
                    for (i, (dx, dy)) in [(-0.38, -0.05), (0.0, -0.3), (0.38, -0.08)]
                        .into_iter()
                        .enumerate()
                    {
                        let q = ((age - i as f32 * 0.15) / 0.8).clamp(0.0, 1.0);
                        let twinkle = (PI * q).sin();
                        self.put(
                            rt,
                            Art::Star,
                            at(a.head.X + dx * h, a.head.Y + dy * h),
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
                    let c = at(a.head.X + front * 0.26 * h, a.head.Y + 0.05 * h);
                    self.put(rt, Art::Anger, c, 0.2 * h * pop * beat, fade, false, 0.0);
                }
                Emote::Dizzy => {
                    let c = at(a.head.X, a.head.Y - 0.12 * h);
                    self.put(rt, Art::Dizzy, c, 0.3 * h * pop, fade, false, 720.0 * p);
                }
            }
        }
        Ok(())
    }

    /// 天氣：雲從前方飄到頭上，雨滴（雪花）從雲底一顆顆掉到腳邊；太陽在頭的前上方一縮一放。
    /// 最後一段不再掉新的，讓掉到一半的掉完，雲再淡出。
    fn draw_weather(&self, rt: &ID2D1RenderTarget, kind: WeatherFx, age: f32, a: Anchor) {
        let h = a.height;
        let front = if a.facing_left { -1.0 } else { 1.0 };
        let fade_in = (age / WEATHER_FADE_SECS).clamp(0.0, 1.0);
        let fade_out = ((WEATHER_SECS - age) / WEATHER_FADE_SECS).clamp(0.0, 1.0);
        let alpha = fade_in.min(fade_out);
        let slide = 1.0 - theme::ease(theme::MOTION_SPRING, fade_in);
        if kind == WeatherFx::Sun {
            let pulse = 1.0 + 0.06 * (age * TAU * 0.8).sin();
            let c = Vector2 {
                X: a.head.X + front * 0.3 * h,
                Y: a.head.Y - 0.38 * h - slide * 0.15 * h,
            };
            self.put_weather(rt, WeatherArt::Sun, c, 0.4 * h * pulse, alpha);
            return;
        }
        // 雷雨的雲每隔一陣子抖一下（打雷）。
        let shake = if kind == WeatherFx::Storm && (age * 0.9).fract() < 0.12 {
            (age * 60.0).sin() * 0.012 * h
        } else {
            0.0
        };
        let bob = (age * 2.0).sin() * 0.015 * h;
        // 下雪：一朵雲在頭上飄雪。下雨、打雷：撐著傘（傘在 `draw_weather_behind`），雨從天上落下，
        // 打到傘面的在傘上濺開、傘外的落到地上；打雷時後上方多一朵小雷雲。
        let snow = kind == WeatherFx::Snow;
        let (cloud, cloud_w) = if snow {
            let c = Vector2 {
                X: a.head.X + front * slide * 0.4 * h,
                Y: a.head.Y - 0.36 * h + bob,
            };
            (c, 0.55 * h)
        } else {
            let c = Vector2 {
                X: a.head.X - front * 0.42 * h + shake,
                Y: a.head.Y - 0.74 * h + bob,
            };
            (c, 0.38 * h)
        };
        let umbrella = umbrella_place(a, age);
        let fall = if snow { SNOW_FALL_SECS } else { RAIN_FALL_SECS };
        let top = if snow {
            cloud.Y + cloud_w * 0.3
        } else {
            a.head.Y - RAIN_FROM_HEIGHTS * h
        };
        let ground = a.feet.Y - 0.03 * h;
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
                cloud.X + (hash - 0.5) * cloud_w * 0.7
            } else {
                a.head.X + (hash - 0.5) * RAIN_SPREAD_HEIGHTS * h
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
                    self.put_weather(rt, art, Vector2 { X: x, Y: y }, 0.12 * h, alpha * melt);
                }
                // 雨滴、水花都用「底」對齊落點：用中心對齊的話會有一半陷進傘裡。
                _ => {
                    let drop_size = 0.085 * h;
                    // 從 `bottom` 這個高度畫一顆雨滴（底在 `bottom`）。
                    let drop_at = |x: f32, bottom: f32, size: f32| Vector2 {
                        X: x,
                        Y: bottom - size / 2.0,
                    };
                    match umbrella.surface(x0) {
                        // 傘外：落到地上濺開。
                        None => {
                            const SPLASH_FROM: f32 = 0.6;
                            if phase < SPLASH_FROM {
                                let bottom = top + (ground - top) * (phase / SPLASH_FROM);
                                let drop = drop_at(x0, bottom, drop_size);
                                self.put_weather(rt, WeatherArt::Raindrop, drop, drop_size, alpha);
                            } else {
                                let k = (phase - SPLASH_FROM) / (1.0 - SPLASH_FROM);
                                let size = 0.1 * h;
                                let c = Vector2 {
                                    X: x0,
                                    Y: ground - size * SPLASH_HALF_HEIGHT,
                                };
                                self.put_weather(
                                    rt,
                                    WeatherArt::Splash,
                                    c,
                                    size,
                                    alpha * (1.0 - k),
                                );
                            }
                        }
                        // 打到傘：濺一下，水珠沿著傘面往外滑到傘緣，再從傘緣往斜下方掉到地上。
                        Some(hit) => {
                            const HIT_AT: f32 = 0.4;
                            const SLIDE: f32 = 0.45;
                            if phase < HIT_AT {
                                let bottom = top + (hit - top) * (phase / HIT_AT);
                                let drop = drop_at(x0, bottom, drop_size);
                                self.put_weather(rt, WeatherArt::Raindrop, drop, drop_size, alpha);
                                continue;
                            }
                            let k = (phase - HIT_AT) / (1.0 - HIT_AT);
                            let splash = 0.06 * h;
                            if k < SLIDE {
                                let c = Vector2 {
                                    X: x0,
                                    Y: hit - splash * SPLASH_HALF_HEIGHT,
                                };
                                let fade = 1.0 - k / SLIDE;
                                self.put_weather(rt, WeatherArt::Splash, c, splash, alpha * fade);
                            }
                            let out = if x0 >= umbrella.center.X { 1.0 } else { -1.0 };
                            let edge_x = umbrella.center.X + out * umbrella.half;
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
                            self.put_weather(rt, WeatherArt::Raindrop, drop, bead, alpha);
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
        self.put_weather(rt, art, cloud, cloud_w, alpha);
    }

    /// 畫在桌寵後面的天氣：下雨、打雷時撐的傘（傘柄藏在頭後面）。開的時候彈開，收的時候淡出。
    pub fn draw_behind(
        &mut self,
        rt: &ID2D1RenderTarget,
        effects: &Effects,
        now: f64,
        a: Anchor,
    ) -> Result<()> {
        let Some((kind, born)) = effects.weather else {
            return Ok(());
        };
        if !matches!(kind, WeatherFx::Rain | WeatherFx::Storm) {
            return Ok(());
        }
        self.ensure_weather_sprites(rt, a.height)?;
        let age = (now - born) as f32;
        let fade_out = ((WEATHER_SECS - age) / WEATHER_FADE_SECS).clamp(0.0, 1.0);
        let u = umbrella_place(a, age);
        self.put_weather(rt, WeatherArt::Umbrella, u.center, u.size, fade_out);
        Ok(())
    }

    /// 睡覺：頭的前上方一個接一個飄出 Z，越飄越大、越淡。
    /// `frame`：睡姿圖的寬、高。
    pub fn draw_zzz(
        &mut self,
        rt: &ID2D1RenderTarget,
        t: f32,
        a: Anchor,
        frame: (f32, f32),
    ) -> Result<()> {
        self.ensure_sprites(rt, a.height)?;
        for i in 0..ZZZ_COUNT {
            let phase = (t / ZZZ_CYCLE_SECS + i as f32 / ZZZ_COUNT as f32).fract();
            let (c, turn) = zzz_at(phase, a, frame);
            self.put(
                rt,
                Art::Z,
                c,
                a.height * (ZZZ_SIZE + ZZZ_GROW * phase),
                (PI * phase).sin(),
                false,
                turn,
            );
        }
        Ok(())
    }
}

/// 飄到 `phase`（0～1）的 Z 在哪、轉幾度。睡姿的頭在面向的那一邊，Z 從那邊往外、往上飄。
fn zzz_at(phase: f32, a: Anchor, (width, height): (f32, f32)) -> (Vector2, f32) {
    let front = if a.facing_left { -1.0 } else { 1.0 };
    let c = Vector2 {
        X: a.feet.X + front * (width * ZZZ_FROM.0 + phase * a.height * ZZZ_DRIFT.0),
        Y: a.feet.Y - height * ZZZ_FROM.1 - phase * a.height * ZZZ_DRIFT.1,
    };
    (c, front * (-ZZZ_TURN_DEG + 2.0 * ZZZ_TURN_DEG * phase))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zzz_rises_from_the_side_the_head_is_on() {
        let feet = Vector2 { X: 100.0, Y: 200.0 };
        let x = |facing_left, phase| {
            let a = Anchor {
                head: feet,
                feet,
                height: 128.0,
                facing_left,
            };
            zzz_at(phase, a, (150.0, 80.0)).0.X
        };
        assert!(x(false, 0.0) > feet.X && x(false, 1.0) > x(false, 0.0));
        assert!(x(true, 0.0) < feet.X && x(true, 1.0) < x(true, 0.0));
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
