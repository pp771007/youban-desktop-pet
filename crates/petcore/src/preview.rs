//! `Youban.exe --frames <資料夾> [dpi] [桌寵]`：不開視窗，把每個動作跑一遍、每秒 25 格輸出成 PNG 序列，
//! 用來檢查動態是否自然。舞台、劇本、時間軸在 `petsim::stage`（跟 `petplay` 共用）；
//! 這裡是柚伴的繪圖層，加上只有柚伴才畫得出來的劇本：撞禁止範圍的紅光、小蟲、幫我決定。
//! 舞台背景是透明的，轉成 GIF 時再墊背景。

use std::fs;
use std::path::Path;

use petkit::config::{ColorScheme, Config};
use petkit::pack;
use petsim::compose::Op;
use petsim::stage::{self, Extras, Layer, Moment, Painter, Play, Script};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::core::{Error, Result};

use crate::behavior::{self, Demo, Env, Glow, Happening, Pet, Rect};
use crate::critter::{Critter, CritterKind, CritterPainter, Sky};
use crate::decide::{self, Decide, Out, Style};
use crate::decide_paper::{self, PaperPainter, PaperScene};
use crate::glow::{GlowPainter, GlowStyle};
use crate::paths;
use crate::render::{Gfx, PetRenderer};
use crate::sprites::Wic;
use crate::theme;
use crate::toy::{Toy, ToyPainter};

const BASE_DPI: f32 = 96.0;

/// 「撞上禁止範圍」劇本裡那一塊：從舞台的這個比例開始、寬與高（桌寵身高的倍數），貼著地面。
const WALL_LEFT_RATIO: f32 = 0.42;
const WALL_W_HEIGHTS: f32 = 1.3;
const WALL_H_HEIGHTS: f32 = 0.9;

/// 這個劇本的舞台中間放一塊看不見的禁止範圍（碰到時亮紅光）。
const WALL_SCRIPT: &str = "20-wall";
/// 小蟲飛來：追過去、撲、蟲閃開。
const CRITTER_SCRIPTS: &[(&str, CritterKind)] = &[
    ("31-butterfly", CritterKind::Butterfly),
    ("32-dragonfly", CritterKind::Dragonfly),
    ("33-bee", CritterKind::Bee),
];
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

/// 只有柚伴才畫得出來的劇本。
fn engine_scripts() -> Vec<Script> {
    let mut out = vec![Script {
        name: WALL_SCRIPT,
        secs: 12.0,
        start_x: 0.1,
        setup: |p, n, e, _| stage::demo(Demo::Walk { secs: 4.0 })(p, n, e),
        each: stage::nothing_each,
    }];
    out.extend(CRITTER_SCRIPTS.iter().map(|(name, _)| Script {
        name,
        secs: CRITTER_SCRIPT_SECS,
        start_x: 0.3,
        setup: stage::nothing,
        each: stage::nothing_each,
    }));
    out.extend(DECIDE_SCRIPTS.iter().map(|(name, ..)| Script {
        name,
        secs: DECIDE_SCRIPT_SECS,
        start_x: 0.5,
        setup: stage::nothing,
        each: stage::nothing_each,
    }));
    out
}

struct EnginePainter {
    renderer: PetRenderer,
    toys: ToyPainter,
}

impl Painter for EnginePainter {
    type Bitmap = ID2D1Bitmap;
    type Error = Error;

    fn pet(
        &mut self,
        size: (i32, i32),
        bitmap: &ID2D1Bitmap,
        ops: &[Op],
        height: f32,
    ) -> Result<&[u8]> {
        self.renderer.canvas.ensure_size(size.0, size.1)?;
        self.renderer.draw_ops(bitmap, ops, height)?;
        Ok(self.renderer.canvas.pixels())
    }

    fn toy(&mut self, toy: &Toy) -> Result<&[u8]> {
        self.toys.draw(toy)?;
        Ok(self.toys.canvas.pixels())
    }
}

/// 幫我決定：一開始就寫好三張紙條，過一下交給牠，打開後看一下就按按鈕（重抽的劇本先按一次「再抽一次」）。
struct DecideShow {
    decide: Decide,
    started: bool,
    revealed_at: Option<f64>,
    rerolls_left: u32,
}

impl DecideShow {
    fn new(style: Style, reroll: bool, pet: &mut Pet, env: &Env) -> Self {
        let mut decide = Decide::new(5);
        decide.force(Some(style), Some(DECIDE_WINNER));
        pet.begin_script(0.0);
        for o in DECIDE_OPTIONS {
            decide.add(o, pet, env);
        }
        Self {
            decide,
            started: false,
            revealed_at: None,
            rerolls_left: reroll as u32,
        }
    }

    fn update(&mut self, m: Moment) {
        let d = &mut self.decide;
        if !self.started && m.now >= DECIDE_START_SECS {
            self.started = d.start(m.pet, m.env, m.now);
        }
        d.update(m.now, m.dt, m.pet, m.env, &stage::world(m.env), m.mouth);
        for out in d.drain() {
            if let Out::Revealed { .. } = out
                && let Some(r) = d.reveal()
            {
                let answer = r.answer.clone();
                d.set_words(DECIDE_CAPTION.into(), answer);
                self.revealed_at = Some(m.now);
            }
        }
        if self
            .revealed_at
            .is_some_and(|t| m.now - t >= DECIDE_HOLD_SECS)
        {
            self.revealed_at = None;
            let accept = self.rerolls_left == 0;
            self.rerolls_left = self.rerolls_left.saturating_sub(1);
            d.choose(accept, m.pet, m.now);
        }
    }
}

/// 舞台上只有柚伴畫得出來的那幾樣。
struct EngineExtras {
    glow: GlowPainter,
    glow_style: GlowStyle,
    lit: Option<(Vec<Glow>, f32)>,
    critter: Option<Critter>,
    critter_painter: CritterPainter,
    decide: Option<DecideShow>,
    slips: ToyPainter,
    paper: PaperPainter,
}

fn sky(env: &Env) -> Sky {
    Sky {
        left: env.wall_left,
        right: env.wall_right,
        top: env.ceiling,
    }
}

impl Extras<Error> for EngineExtras {
    fn before(&mut self, env: &mut Env) {
        env.critter = self
            .critter
            .as_ref()
            .filter(|c| c.visiting())
            .map(|c| (c.x, c.y));
    }

    fn happened(&mut self, what: &Happening, pet: &Pet) {
        // 跟實機一樣（`App::frame`）：被撲的小蟲閃開。
        if let (Happening::Pounced, Some(c)) = (what, self.critter.as_mut()) {
            c.startle(pet.x);
        }
    }

    fn after(&mut self, m: Moment) {
        if let Some(c) = self.critter.as_mut()
            && c.update(m.dt, (m.pet.x, m.pet.y), m.env.pet_height, sky(m.env))
        {
            self.critter = None;
        }
        self.lit = self.glow.advance(&m.pet.glows(m.env, m.now), m.dt);
        if let Some(d) = self.decide.as_mut() {
            d.update(m);
        }
    }

    fn under(&mut self, l: Layer) -> Result<()> {
        if let Some((g, opacity)) = &self.lit {
            let at = self.glow.render(g, &self.glow_style)?;
            let canvas = &self.glow.canvas;
            l.picture
                .blit(canvas.pixels(), canvas.size(), (at.x, at.y), *opacity);
        }
        // 地上的紙條墊在桌寵下面（同實機的視窗順序）。
        for (t, alpha) in self.decide.iter().flat_map(|d| d.decide.visible()) {
            self.slips.draw(t)?;
            let (side, at) = t.window();
            l.picture
                .blit(self.slips.canvas.pixels(), (side, side), at, alpha);
        }
        Ok(())
    }

    fn over(&mut self, l: Layer) -> Result<()> {
        let h = l.env.pet_height;
        // 小蟲飛在桌寵前面（同實機的視窗順序）。
        if let Some(c) = &self.critter {
            self.critter_painter.draw(c, h)?;
            let (side, at) = c.window(h);
            l.picture.blit(
                self.critter_painter.canvas.pixels(),
                (side, side),
                (at.x, at.y),
                c.opacity(),
            );
        }
        // 打開的紙條蓋在桌寵上面。
        let Some(r) = self.decide.as_ref().and_then(|d| d.decide.reveal()) else {
            return Ok(());
        };
        let alpha = r
            .closing
            .map_or(1.0, |c| 1.0 - (l.now - c) as f32 / decide::FADE_SECS);
        if alpha <= 0.0 {
            return Ok(());
        }
        let s = l.env.px_per_dip;
        let folded = decide::SLIP_PER_HEIGHT * h;
        let place = decide_paper::place(
            (l.pet.x, l.pet.y),
            h,
            s,
            r.from,
            folded,
            (0.0, 0.0, l.env.wall_right, l.env.ground_y),
        );
        self.paper.draw(&PaperScene {
            width: place.width,
            height: place.height,
            from: place.from,
            folded_size: folded,
            to: place.to,
            unfold: ((l.now - r.opened_at) as f32 / decide::UNFOLD_SECS).min(1.0),
            caption: &r.caption,
            answer: &r.shown_answer,
            hover: None,
            pressed: None,
            palette: &theme::LIGHT,
            s,
        })?;
        l.picture.blit(
            self.paper.canvas.pixels(),
            (place.width, place.height),
            place.origin,
            alpha,
        );
        Ok(())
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
    let mut painter = EnginePainter {
        renderer: PetRenderer::new(&gfx)?,
        toys: ToyPainter::new(&gfx)?,
    };
    let px_per_dip = dpi as f32 / BASE_DPI;
    let sprites = wic.load_pet(
        &pack,
        &painter.renderer.canvas.target(),
        config.size_dip as f32 * px_per_dip,
        dpi,
    )?;
    let h = sprites.base_height;
    for script in stage::scripts().into_iter().chain(engine_scripts()) {
        if only.is_some_and(|o| !script.name.contains(o)) {
            continue;
        }
        let dir = out_dir.join(script.name);
        fs::create_dir_all(&dir).map_err(|e| Error::new(E_FAIL, e.to_string()))?;
        let mut play = Play::new(&script, &pack, &sprites, px_per_dip);
        if script.name == WALL_SCRIPT {
            let env = &mut play.env;
            let left = env.wall_right * WALL_LEFT_RATIO;
            env.blocks = vec![Rect {
                left,
                top: env.ground_y - h * WALL_H_HEIGHTS,
                right: left + h * WALL_W_HEIGHTS,
                bottom: env.ground_y,
            }];
            env.platforms = behavior::block_platforms(&env.blocks, env.ceiling, h);
        }
        let critter = CRITTER_SCRIPTS.iter().find(|c| c.0 == script.name);
        let decide = DECIDE_SCRIPTS.iter().find(|d| d.0 == script.name);
        let mut extras = EngineExtras {
            glow: GlowPainter::new(&gfx)?,
            glow_style: GlowStyle {
                pet_height: h,
                scale: px_per_dip,
                color: theme::current(ColorScheme::System).danger.d2d(),
            },
            lit: None,
            critter: critter.map(|&(_, kind)| {
                let stay = (CRITTER_STAY_PICK, 0.25);
                Critter::arrive(kind, sky(&play.env), (play.pet.x, play.pet.y), h, stay)
            }),
            critter_painter: CritterPainter::new(&gfx)?,
            decide: decide.map(|&(_, style, reroll)| {
                DecideShow::new(style, reroll, &mut play.pet, &play.env)
            }),
            slips: ToyPainter::new(&gfx)?,
            paper: PaperPainter::new(&gfx)?,
        };
        play.begin();
        for i in 0..play.frames() {
            play.step(&mut extras);
            let picture = play.paint(&mut painter, &mut extras)?;
            wic.save_png(
                &dir.join(format!("{i:03}.png")),
                picture.width as u32,
                picture.height as u32,
                &picture.pixels,
            )?;
        }
        println!("{} ({} frames)", script.name, play.frames());
    }
    Ok(())
}
