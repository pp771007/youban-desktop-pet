//! 不開視窗的截圖工具（檢查畫面用，不需要把東西放到使用者桌面上、也不用擷取螢幕）：
//! - `Youban.exe --snapshot <out.png> [dpi]`：每個狀態各畫一格桌寵，排成一張
//! - `Youban.exe --snapshot-cards <out.png> [dpi]`：每種卡片的淺色與深色版本，排成一張（最後附上點心與球）
//! - `Youban.exe --snapshot-snip <out.png> [dpi]`：區域截圖框選畫面的幾個狀態（底圖是畫出來的假視窗），淺色、深色各一列；
//!   最後一格是釘圖（由寬到窄的按鈕列、調透明度中、太矮沒有按鈕列）

use std::path::Path;

use petkit::config::Config;
use petkit::pack;
use petkit::states;
use windows::Win32::Foundation::E_FAIL;
use windows::core::{Error, Result};

use crate::behavior::{Emote, Env, Input, Pet, Pose};
use crate::bubble::{
    Card, CardPainter, HOURS_PER_DAY, HourlyRain, Scene as CardScene, Shown, Snooze, ZONES,
};
use crate::card_stack;
use crate::decide_note::{NoteHit, NotePainter, NoteScene};
use crate::decide_paper::{self, PaperButton, PaperPainter, PaperScene};
use crate::effects::Effects;
use crate::icons::Icon;
use crate::paths;
use crate::popup_menu::{Entry, Item, MenuPainter};
use crate::render::{Gfx, PetRenderer, Scene, anchor, window_size};
use crate::sprites::Wic;
use crate::text_line::TextLine;
use crate::theme;
use crate::toy::{self, Toy, ToyKind, ToyPainter};

const BASE_DPI: f32 = 96.0;
const DT: f32 = 1.0 / 60.0;
/// 模擬「使用者離開一陣子」，打瞌睡才會出現（但還沒到睡著）。
const DOZE_IDLE_SECS: f32 = 90.0;
/// 模擬時最多推進幾秒去等某個狀態出現（散步是隨機的）。
const MAX_WAIT_SECS: f32 = 600.0;
const BYTES_PER_PIXEL: usize = 4;

struct Sim {
    pet: Pet,
    now: f64,
    env: Env,
}

impl Sim {
    fn step(&mut self, secs: f32) {
        for _ in 0..(secs / DT).round() as usize {
            self.now += DT as f64;
            self.pet.update(self.now, DT, &self.env);
        }
    }

    fn until(&mut self, state: &str) {
        let mut waited = 0.0;
        while self.pet.state() != state && waited < MAX_WAIT_SECS {
            self.step(DT);
            waited += DT;
        }
    }

    fn input(&mut self, input: Input) {
        self.pet.input(input, self.now, &self.env);
    }

    fn pose(&self) -> Pose {
        self.pet.pose(self.now)
    }
}

/// 把幾張同高或不同高的圖橫向排成一張（不足的高度留透明）。
struct Sheet {
    tiles: Vec<(usize, usize, Vec<u8>)>,
}

impl Sheet {
    fn push(&mut self, w: i32, h: i32, px: &[u8]) {
        self.tiles.push((w as usize, h as usize, px.to_vec()));
    }

    fn save(&self, wic: &Wic, out: &Path) -> Result<()> {
        let width: usize = self.tiles.iter().map(|t| t.0).sum();
        let height = self.tiles.iter().map(|t| t.1).max().unwrap_or(1);
        let row = width * BYTES_PER_PIXEL;
        let mut sheet = vec![0u8; row * height];
        let mut x0 = 0;
        for (w, h, px) in &self.tiles {
            let tile_row = w * BYTES_PER_PIXEL;
            for y in 0..*h {
                let dst = y * row + x0 * BYTES_PER_PIXEL;
                sheet[dst..dst + tile_row].copy_from_slice(&px[y * tile_row..(y + 1) * tile_row]);
            }
            x0 += w;
        }
        wic.save_png(out, width as u32, height as u32, &sheet)
    }
}

pub fn pet(out: &Path, dpi: u32) -> Result<()> {
    let config = Config::default();
    let pets_dir = paths::pets_dir().ok_or_else(|| Error::new(E_FAIL, "找不到 pets 資料夾"))?;
    let pack =
        pack::load(&pets_dir.join(&config.pet)).map_err(|e| Error::new(E_FAIL, e.to_string()))?;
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

    let ground = 2000.0;
    let env = Env {
        ground_y: ground,
        min_x: 0.0,
        max_x: 10_000.0,
        px_per_dip,
        idle_input_secs: DOZE_IDLE_SECS,
        sleep_after_secs: config.sleep_after_secs as f32,
        walk_speed_dip: None,
        cursor: None,
        held: false,
        pet_height: sprites.base_height,
        pet_half_width: sprites.states[petkit::states::IDLE].variants[0].frames[0].width / 2.0,
        platforms: Vec::new(),
        activity: petkit::config::Activity::Normal,
        blocks: Vec::new(),
        invisible_floor: false,
        invisible_walls: (false, false),
        invisible_ceiling: false,
        wall_left: 0.0,
        wall_right: 10_000.0,
        ceiling: 0.0,
        item: None,
        critter: None,
        focus_progress: None,
        music: false,
    };
    let mut sim = Sim {
        pet: Pet::new(5000.0, ground, 0.0, 12345),
        now: 0.0,
        env,
    };
    // (姿勢, 要一起畫的特效與它已經播了幾秒)
    let mut shots: Vec<(Pose, Option<(Emote, f32)>)> = Vec::new();

    sim.step(0.75);
    shots.push((sim.pose(), None));
    sim.until(states::WALK);
    sim.step(0.12);
    shots.push((sim.pose(), None));
    for (state, at, emote) in [
        (states::HOP, 0.22, Some((Emote::Note, 0.5))),
        (states::LOOK, 0.9, Some((Emote::Question, 0.4))),
        (states::WAKE, 0.6, None),
        (states::DOZE, 0.6, None),
    ] {
        sim.until(state);
        sim.step(at);
        shots.push((sim.pose(), emote));
    }
    sim.until(states::IDLE);
    sim.input(Input::PointerDown {
        x: 5000.0,
        y: ground - 50.0,
    });
    sim.input(Input::PointerUp);
    sim.step(0.3);
    shots.push((sim.pose(), Some((Emote::Hearts, 0.45))));
    sim.until(states::IDLE);
    sim.input(Input::PointerDown {
        x: sim.pet.x,
        y: ground - 50.0,
    });
    for i in 0..15 {
        let x = 5000.0 + i as f32 * 25.0 * px_per_dip;
        sim.input(Input::PointerMove {
            x,
            y: ground - 400.0,
        });
        sim.step(DT);
    }
    shots.push((sim.pose(), Some((Emote::Sweat, 0.3))));
    sim.input(Input::PointerUp);
    sim.until(states::LAND);
    sim.step(0.1);
    shots.push((
        sim.pose(),
        Some((
            Emote::Dust {
                drop: crate::behavior::DUST_NORMAL_DROP,
            },
            0.15,
        )),
    ));
    sim.until(states::IDLE);
    sim.pet.set_attention(true, sim.now);
    sim.step(0.2);
    shots.push((sim.pose(), Some((Emote::Alert, 0.35))));
    sim.pet.set_attention(false, sim.now);
    sim.until(states::IDLE);
    for (emote, age) in [(Emote::Star, 0.5), (Emote::Anger, 0.3), (Emote::Dizzy, 0.5)] {
        shots.push((sim.pose(), Some((emote, age))));
    }
    // 爬牆（左牆、右牆）：直接造姿勢，不用等它隨機走到螢幕邊。
    for side in [-1.0, 1.0] {
        let mut climb = sim.pose();
        climb.state = states::CLIMB;
        climb.climb = Some(side);
        climb.flip = false;
        shots.push((climb, None));
    }
    sim.env.idle_input_secs = sim.env.sleep_after_secs + 1.0;
    sim.step(1.0);
    shots.push((sim.pose(), None));

    let mut sheet = Sheet { tiles: Vec::new() };
    for (pose, emote) in &shots {
        // 過場動作沒有圖時直接用站姿（跟主程式一樣）。
        let res = pack
            .resolve(pose.state)
            .or_else(|| pack.resolve(states::IDLE))
            .ok_or_else(|| Error::new(E_FAIL, "no idle frames"))?;
        let variant = &sprites.states[res.source].variants[0];
        let mut effects = Effects::default();
        let now = 100.0;
        if let Some((kind, age)) = emote {
            effects.spawn(*kind, now - *age as f64);
        }
        let frame = &variant.frames[0];
        let scene = Scene {
            frame: frame.size,
            pose: *pose,
            procedural: !res.own || variant.procedural,
            base_height: sprites.base_height,
            appear: 1.0,
            effects: &effects,
            now,
            own_frames: res.own,
        };
        renderer.draw(anchor(size), &frame.bitmap, &scene)?;
        sheet.push(size.0, size.1, renderer.canvas.pixels());
        println!("{}", pose.state);
    }
    sheet.save(&wic, out)
}

/// 天氣框的降雨條：沒列到的鐘點降雨 10%，前 `past` 格已經過去。
fn sample_rain(wet: &[(usize, u8)], past: usize) -> HourlyRain {
    let mut chances = vec![Some(10); HOURS_PER_DAY];
    for &(h, c) in wet {
        chances[h] = Some(c);
    }
    HourlyRain { chances, past }
}

/// 框選畫面的假底圖：桌面底色上一個淺色視窗（標題列、側欄、按鈕、幾行字的色條）。
fn saved_card() -> Card {
    crate::app::snip_saved_card(Path::new(r"C:\Users\me\Desktop\截圖_20261214_093000.png"))
}

fn snip_backdrop(w: i32, h: i32) -> crate::snip_io::Image {
    let mut px = vec![0u8; (w * h) as usize * BYTES_PER_PIXEL];
    let mut fill = |l: i32, t: i32, r: i32, b: i32, (cr, cg, cb): (u8, u8, u8)| {
        for y in t.max(0)..b.min(h) {
            for x in l.max(0)..r.min(w) {
                let i = (y * w + x) as usize * BYTES_PER_PIXEL;
                px[i..i + 4].copy_from_slice(&[cb, cg, cr, 255]);
            }
        }
    };
    fill(0, 0, w, h, (58, 92, 128));
    fill(80, 60, 900, 640, (250, 250, 250));
    fill(80, 60, 900, 92, (232, 234, 238));
    fill(80, 92, 260, 640, (240, 242, 245));
    for i in 0..6 {
        fill(100, 120 + i * 40, 240, 144 + i * 40, (220, 224, 230));
    }
    fill(300, 120, 440, 160, (30, 136, 229));
    for i in 0..8 {
        fill(
            300,
            200 + i * 30,
            300 + 420 - (i % 3) * 90,
            212 + i * 30,
            (190, 190, 196),
        );
    }
    fill(560, 120, 860, 330, (255, 214, 153));
    crate::snip_io::Image {
        width: w,
        height: h,
        pixels: px,
    }
}

/// 框選畫面的幾個狀態：滑鼠移到按鈕上（放大鏡）、選好了（滑過複製鈕）、拿著框框工具畫了幾筆。
/// 截圖畫面上轉過的標註轉幾度。
const SPIN_DEG: f32 = 20.0;

/// 把選著的標註轉 `deg` 度：跟使用者一樣抓旋轉鈕拖過去。
fn spin(a: &mut crate::snip_mark::Annotator, deg: f32, s: f32) {
    use crate::snip_mark::{Handle, turn};
    use crate::snip_paint::{ROTATE_STEM_DIP, SELECTED_PAD_DIP};
    let (pad, stem) = (SELECTED_PAD_DIP * s, ROTATE_STEM_DIP * s);
    let Some(knob) = a
        .grips(pad, stem)
        .into_iter()
        .find_map(|(h, at)| (h == Handle::Rotate).then_some(at))
    else {
        return;
    };
    let center = a.selected_frame().expect("something is picked").center();
    a.grab_grip(Handle::Rotate, knob);
    a.drag_to(turn(knob, center, deg.to_radians()), false);
    a.release();
}

pub fn snip(out: &Path, dpi: u32) -> Result<()> {
    use crate::snip_mark::{Annotator, Kind, MosaicCache, Style, TextLook};
    use crate::snip_paint::{SnipPainter, SnipScene, Tool, toolbar_layout};
    use petkit::config::Area;

    const W: i32 = 1000;
    const H: i32 = 720;
    let gfx = Gfx::new()?;
    let wic = Wic::new()?;
    let s = dpi as f32 / BASE_DPI;
    let image = snip_backdrop(W, H);
    let monitor = Area {
        left: 0,
        top: 0,
        right: W,
        bottom: H,
    };
    let button = Area {
        left: 300,
        top: 120,
        right: 440,
        bottom: 160,
    };
    let sel = Area {
        left: 280,
        top: 100,
        right: 880,
        bottom: 420,
    };
    let mut marked = Annotator::new(Style::default());
    // 藍色按鈕上一塊橢圓的馬賽克（邊緣要平滑、橢圓外面不留格子）。
    // 格子不用預設的 10：按鈕的邊剛好對齊 10 的格線，打完看起來跟原圖一樣。
    marked.style.oval = true;
    marked.style.set_amount(Kind::Mosaic, 16);
    marked.pick(Kind::Mosaic);
    marked.down((292.0, 102.0), s);
    marked.moved((470.0, 168.0), false);
    marked.refresh_mosaic(&image, &mut MosaicCache::default());
    marked.up((470.0, 168.0), false);
    marked.style.oval = false;
    marked
        .style
        .set_amount(Kind::Mosaic, Style::default().amount(Kind::Mosaic));
    marked.pick(Kind::Arrow);
    marked.down((620.0, 360.0), s);
    marked.moved((700.0, 260.0), false);
    marked.up((700.0, 260.0), false);
    marked.pick(Kind::Rect);
    marked.down((550.0, 110.0), s);
    marked.moved((870.0, 340.0), false);
    marked.up((870.0, 340.0), false);
    // 框轉一點：轉過的框照它的方向畫。
    spin(&mut marked, SPIN_DEG, s);
    marked.pick(Kind::Line);
    marked.down((300.0, 395.0), s);
    marked.up((520.0, 395.0), false);
    marked.pick(Kind::Blur);
    marked.down((290.0, 170.0), s);
    marked.moved((530.0, 370.0), false);
    marked.refresh_mosaic(&image, &mut MosaicCache::default());
    marked.up((530.0, 370.0), false);
    // 模糊那塊選著：四角四邊的拉點、工具列的數字是它的。
    marked.pick(Kind::Blur);
    marked.grab_at((400.0, 270.0), 2.0);
    marked.release();
    // 聚光燈照著按鈕、放大鏡、三個編號（黃底的字要是深色）。
    let mut lit = Annotator::new(Style::default());
    lit.pick(Kind::Spotlight);
    lit.down((292.0, 112.0), s);
    lit.up((450.0, 170.0), false);
    lit.pick(Kind::Magnify);
    lit.down((620.0, 250.0), s);
    lit.moved((800.0, 410.0), true);
    lit.refresh_mosaic(&image, &mut MosaicCache::default());
    lit.up((800.0, 410.0), true);
    lit.pick(Kind::Step);
    for (i, (at, size)) in [
        ((300.0, 200.0), 22),
        ((440.0, 240.0), 30),
        ((560.0, 380.0), 40),
    ]
    .into_iter()
    .enumerate()
    {
        lit.style.color = i;
        lit.style.set_amount(Kind::Step, size);
        lit.down(at, s);
        lit.up(at, false);
    }
    lit.pick(Kind::Spotlight);
    let plain = Annotator::new(Style::default());
    // （亮著的框, 把手, 滑鼠, 放大鏡, 工具列, 滑過的按鈕, 標註）
    // 三種樣子的字：直接寫（紅）、黃底（字要是深色）、白字描深色邊（壓在淺色塊上）。
    let mut text = Annotator::new(Style::default());
    text.pick(Kind::Text);
    for (at, color, look) in [
        ((300.0, 190.0), 0, TextLook::Plain),
        ((300.0, 260.0), 1, TextLook::Boxed),
        ((590.0, 200.0), 5, TextLook::Outlined),
    ] {
        text.style.color = color;
        text.style.look = look;
        text.down(at, s);
        text.insert("重點在這");
        text.finish_text();
    }
    // 最後那段字選著、轉一點：虛線框、旋轉鈕跟著轉。
    spin(&mut text, -SPIN_DEG, s);
    text.style.look = TextLook::Boxed;
    /// 第幾格的滑過按鈕畫成按下去的樣子（畫好標註那格）。
    const PRESSED_STATE: usize = 2;
    let states: [(
        Area,
        bool,
        (i32, i32),
        bool,
        Option<Option<Kind>>,
        Option<Tool>,
        &Annotator,
    ); 5] = [
        (button, false, (360, 140), true, None, None, &plain),
        (
            sel,
            true,
            (600, 300),
            false,
            Some(None),
            Some(Tool::Copy),
            &plain,
        ),
        (
            sel,
            true,
            (600, 300),
            false,
            Some(Some(Kind::Blur)),
            Some(Tool::Mark(Kind::Line)),
            &marked,
        ),
        (
            sel,
            true,
            (600, 300),
            false,
            Some(Some(Kind::Text)),
            Some(Tool::Look(TextLook::Outlined)),
            &text,
        ),
        (
            sel,
            true,
            (600, 300),
            false,
            Some(Some(Kind::Spotlight)),
            Some(Tool::Mark(Kind::Step)),
            &lit,
        ),
    ];
    let mut tiles = Vec::new();
    for palette in [&theme::LIGHT, &theme::DARK] {
        for (i, &(shown, handles, cursor, magnifier, toolbar, hover, annotator)) in
            states.iter().enumerate()
        {
            let mut painter = SnipPainter::new(&gfx)?;
            let scene = SnipScene {
                image: &image,
                shown: Some(shown),
                handles,
                cursor,
                origin: (0, 0),
                magnifier,
                hex: true,
                layers: magnifier,
                pin_key: Some("F3"),
                toolbar: toolbar
                    .map(|k| toolbar_layout(&shown, &monitor, s, k, None))
                    .unwrap_or_default(),
                hover_tool: hover,
                // 畫好標註那格的按鈕畫成按下去的樣子。
                pressed_tool: hover.filter(|_| i == PRESSED_STATE),
                style_shown: annotator.shown_style(),
                annotator,
                monitor,
                scale: s,
                palette,
            };
            tiles.push(render_snip(&gfx, &mut painter, &scene)?);
        }
        tiles.push(render_pins(&gfx, &image, palette.accent, s)?);
    }
    let cols = states.len() + 1;
    let (tw, th) = (W as usize, H as usize);
    let (ow, oh) = (tw * cols, th * 2);
    let mut sheet = vec![0u8; ow * oh * BYTES_PER_PIXEL];
    for (i, tile) in tiles.iter().enumerate() {
        let (ox, oy) = ((i % cols) * tw, (i / cols) * th);
        for y in 0..th {
            let from = y * tw * BYTES_PER_PIXEL;
            let to = ((oy + y) * ow + ox) * BYTES_PER_PIXEL;
            sheet[to..to + tw * BYTES_PER_PIXEL]
                .copy_from_slice(&tile[from..from + tw * BYTES_PER_PIXEL]);
        }
    }
    wic.save_png(out, ow as u32, oh as u32, &sheet)
}

/// 假桌面上擺幾張釘圖：按鈕列由寬到窄（最寬的是作用中、放大過）、沒焦點正在調透明度、太矮放不下按鈕列。
fn render_pins(
    gfx: &Gfx,
    backdrop: &crate::snip_io::Image,
    accent: theme::Rgba,
    s: f32,
) -> Result<Vec<u8>> {
    use crate::pin_paint::{PinButton, PinPainter, PinScene, bar_layout, rectf};
    use petkit::config::Area;
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_BITMAP_PROPERTIES,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

    let crop = |l, t, r, b| {
        backdrop.crop(&Area {
            left: l,
            top: t,
            right: r,
            bottom: b,
        })
    };
    let pins: [(
        crate::snip_io::Image,
        (f32, f32),
        bool,
        Option<PinButton>,
        Option<&str>,
    ); 6] = [
        (
            crop(280, 100, 880, 420),
            (60.0, 330.0),
            true,
            Some(PinButton::Left),
            None,
        ),
        (
            crop(280, 100, 600, 220),
            (40.0, 40.0),
            false,
            Some(PinButton::QuickSave),
            None,
        ),
        (
            crop(280, 100, 420, 220),
            (380.0, 40.0),
            false,
            Some(PinButton::Copy),
            None,
        ),
        (
            crop(280, 100, 350, 200),
            (540.0, 40.0),
            false,
            Some(PinButton::Save),
            None,
        ),
        (
            crop(80, 60, 400, 300),
            (680.0, 60.0),
            false,
            None,
            Some("不透明 60%"),
        ),
        (crop(300, 120, 440, 160), (740.0, 520.0), false, None, None),
    ];
    let (w, h) = (backdrop.width as u32, backdrop.height as u32);
    let (bitmap, rt) = wic_target(gfx, w, h)?;
    unsafe {
        let format = D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        };
        let back = rt.CreateBitmap(
            D2D_SIZE_U {
                width: w,
                height: h,
            },
            Some(backdrop.pixels.as_ptr() as *const _),
            w * BYTES_PER_PIXEL as u32,
            &D2D1_BITMAP_PROPERTIES {
                pixelFormat: format,
                dpiX: BASE_DPI,
                dpiY: BASE_DPI,
            },
        )?;
        rt.BeginDraw();
        rt.DrawBitmap(
            &back,
            Some(&rectf(0.0, 0.0, w as f32, h as f32)),
            1.0,
            D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            None,
        );
        for (image, (x, y), focused, hover, chip) in &pins {
            let frame: D2D_RECT_F = rectf(*x, *y, x + image.width as f32, y + image.height as f32);
            let bar = hover.and_then(|_| bar_layout(&frame, s));
            let mut painter = PinPainter::new(&gfx.dwrite);
            painter.paint(
                &rt,
                &PinScene {
                    image,
                    frame,
                    smooth: false,
                    focused: *focused,
                    bar: bar.as_ref(),
                    hover: *hover,
                    zoom_percent: 150,
                    chip: chip.map(|c| (c, 1.0)),
                    accent,
                    scale: s,
                },
            )?;
        }
        rt.EndDraw(None, None)?;
        let mut pixels = vec![0u8; (w * h) as usize * BYTES_PER_PIXEL];
        bitmap.CopyPixels(std::ptr::null(), w * BYTES_PER_PIXEL as u32, &mut pixels)?;
        Ok(pixels)
    }
}

/// 畫在記憶體裡的畫布（軟體算圖，一個單位 = 一個像素）。
fn wic_target(
    gfx: &Gfx,
    w: u32,
    h: u32,
) -> Result<(
    windows::Win32::Graphics::Imaging::IWICBitmap,
    windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
)> {
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
        WICBitmapCacheOnLoad,
    };
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};

    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bitmap =
            factory.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        let rt = gfx.d2d.CreateWicBitmapRenderTarget(
            &bitmap,
            &D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: BASE_DPI,
                dpiY: BASE_DPI,
                ..Default::default()
            },
        )?;
        Ok((bitmap, rt))
    }
}

fn render_snip(
    gfx: &Gfx,
    painter: &mut crate::snip_paint::SnipPainter,
    scene: &crate::snip_paint::SnipScene,
) -> Result<Vec<u8>> {
    let (w, h) = (scene.image.width as u32, scene.image.height as u32);
    let (bitmap, rt) = wic_target(gfx, w, h)?;
    unsafe {
        painter.paint(&rt, scene)?;
        let mut pixels = vec![0u8; (w * h) as usize * BYTES_PER_PIXEL];
        bitmap.CopyPixels(std::ptr::null(), w * BYTES_PER_PIXEL as u32, &mut pixels)?;
        Ok(pixels)
    }
}

pub fn cards(out: &Path, dpi: u32) -> Result<()> {
    let gfx = Gfx::new()?;
    let wic = Wic::new()?;
    let mut painter = CardPainter::new(&gfx)?;
    let s = dpi as f32 / BASE_DPI;
    let samples = [
        (Card::Confirm { title: "喝水時間".into(), time: "14:00".into(), snooze_open: false, icon: Icon::BellRing, rain: None }, Some(0)),
        (Card::Notice { title: "看看遠方，讓眼睛休息".into(), time: "14:30".into(), icon: Icon::BellRing, rain: None }, None),
        (crate::app::rest_card("已經連續用電腦 50 分鐘了，起來走走吧".into(), "15:20".into(), petkit::reminders::Style::Notice), None),
        (Card::Confirm { title: "再 3 天就是媽媽生日囉～".into(), time: "5/21（四） · 農曆四月初五 · 滿 60 年".into(), snooze_open: false, icon: Icon::Cake, rain: None }, None),
        (Card::Confirm { title: "繳信用卡費：這個月記得用網銀轉帳，順便確認自動扣款有沒有設定成功".into(), time: "10:30".into(), snooze_open: true, icon: Icon::BellRing, rain: None }, None),
        // 滑過框本身（完成、稍後之後的第三顆）：外框變深。
        (Card::Confirm { title: "PR 有 2 則新留言，要你看一下".into(), time: "Claude・柚伴 · 14:02".into(), snooze_open: false, icon: Icon::MessageDots, rain: None }, Some(2)),
        (Card::Notice { title: "測試全部通過了".into(), time: "Codex・網站 · 14:05".into(), icon: Icon::MessageDots, rain: None }, None),
        // 天氣：最長的鄉鎮名稱＋最長的那句。
        (Card::Notice { title: "今天晴時多雲耶～".into(), time: "西屯區 · 17～27 度 · 降雨 20%".into(), icon: Icon::CloudSun, rain: Some(sample_rain(&[(2, 30), (15, 20), (16, 20)], 9)) }, None),
        (Card::Confirm { title: "明天早上 11 點到下午 2 點可能有雷雨，記得帶傘喔～".into(), time: "那瑪夏區 · 18～24 度 · 降雨 100%".into(), snooze_open: false, icon: Icon::CloudLightning, rain: Some(sample_rain(&[(3, 40), (10, 40), (11, 90), (12, 100), (13, 80), (19, 60), (20, 30)], 0)) }, None),
        (Card::Notice { title: "明天是大晴天，放假可以出去走走耶～".into(), time: "中正區 · 12～16 度 · 降雨 0%".into(), icon: Icon::Sun, rain: None }, None),
        (
            Card::NoticeList {
                rows: vec![
                    ("建置完成".into(), "Claude・柚伴 · 14:02".into()),
                    ("測試全部通過了".into(), "Claude・柚伴 · 14:05".into()),
                    ("部署到測試站了，可以去點點看".into(), "Codex・網站 · 14:03".into()),
                    ("磁碟剩不到 10%".into(), "備份腳本 · 14:06".into()),
                ],
                more: 3,
            },
            None,
        ),
        // 上一個點了「還有 3 則」：原地攤開，列出全部。
        (
            Card::NoticeList {
                rows: vec![
                    ("建置完成".into(), "Claude・柚伴 · 14:02".into()),
                    ("測試全部通過了".into(), "Claude・柚伴 · 14:05".into()),
                    ("部署到測試站了，可以去點點看".into(), "Codex・網站 · 14:03".into()),
                    ("磁碟剩不到 10%".into(), "備份腳本 · 14:06".into()),
                    ("坐好久囉，起來動一動嘛".into(), "14:06".into()),
                    ("今天多雲耶～".into(), "北區 · 20～27 度 · 降雨 0%".into()),
                    ("看看遠方，讓眼睛休息".into(), "14:07".into()),
                ],
                more: 0,
            },
            None,
        ),
        // 不同功能的提示框同時跳：併成一個清單。
        (
            Card::NoticeList {
                rows: vec![
                    ("今天多雲耶～".into(), "北區 · 20～27 度 · 降雨 0%".into()),
                    ("明天是大晴天耶～".into(), "北區 · 17～29 度 · 降雨 0%".into()),
                    ("看看遠方，讓眼睛休息".into(), "14:30".into()),
                ],
                more: 0,
            },
            None,
        ),
        (
            Card::Missed {
                rows: vec![("喝水".into(), "14:00（3 次）".into()), ("站起來走走".into(), "15:30".into()), ("週報".into(), "11/20 17:00".into())],
                more: 2,
            },
            None,
        ),
        (crate::window_restore::restored_card(12, 2), None),
        (crate::app::pack_failed_card(&petkit::pack::PackError::MissingIdle), None),
        // 截圖快速存檔：底下一顆鈕打開資料夾；第二張滑過那顆鈕（上面那區的鈕依序是 ✕、它、整個框）。
        (saved_card(), None),
        (saved_card(), Some(1)),
        (crate::clicker::blocked_card(), None),
        // 吃檔案：問要不要吃（字最短的鈕）、吃完可以吐回來。
        (crate::eat::ask_card(&[std::path::PathBuf::from(r"C:\Users\me\Desktop\舊報告.docx")], false), None),
        (
            crate::eat::outcome(
                &crate::eat::Report {
                    eaten: vec![crate::eat::Eaten {
                        original: std::path::PathBuf::from(r"C:\Users\me\Desktop\舊報告.docx"),
                        recycled: Some(std::path::PathBuf::from(r"C:\$Recycle.Bin\S\$R1.docx")),
                    }],
                    ..Default::default()
                },
                false,
            )
            .0,
            None,
        ),
        (
            crate::app::hotkey_taken_card(&[
                petkit::hotkey::Hotkey::parse("F1").unwrap(),
                petkit::hotkey::Hotkey::parse("Shift+F3").unwrap(),
            ]),
            None,
        ),
        (Card::Speech { text: "嗯？".into() }, None),
        (Card::Speech { text: "已經連續用電腦 50 分鐘了，起來走走吧".into() }, None),
        (Card::Speech { text: "早安！今天也一起加油吧。昨天睡得好嗎？我做了一個很長很長的夢，夢到一大片橘子園，還有溫泉可以泡，真想再睡一次".into() }, None),
    ];
    // 會自己消失的放上面那區（倒數走了三分之一），其他放下面那區；講話泡泡在下面那區，一樣倒數走了三分之一。
    let mut scenes: Vec<(CardScene, Option<usize>)> = samples
        .into_iter()
        .map(|(card, hover)| {
            let transient = card_stack::lingers(&card);
            // 傳話的框（圖示是對話框的那些）點了會打開傳話紀錄。
            let opens = matches!(
                &card,
                Card::Confirm {
                    icon: Icon::MessageDots,
                    ..
                } | Card::Notice {
                    icon: Icon::MessageDots,
                    ..
                } | Card::NoticeList { .. }
                    | Card::Info { link: Some(_), .. }
            );
            let speech = matches!(card, Card::Speech { .. });
            let shown = Some(Shown { id: 1, card, opens });
            let scene = if transient {
                CardScene {
                    top: shown,
                    progress: 0.35,
                    ..CardScene::default()
                }
            } else {
                CardScene {
                    front: shown,
                    progress: if speech { 0.35 } else { 0.0 },
                    // 「稍後」展開的那張用不是預設的時間：看得到「分鐘」「小時」兩種字放不放得下。
                    snooze: Snooze(vec![10, 90, 120]),
                    ..CardScene::default()
                }
            };
            (scene, hover)
        })
        .collect();
    // 「稍後」選滿 `SNOOZE_MAX` 個：排成兩排；滑過「返回」。
    scenes.push((
        CardScene {
            front: Some(Shown {
                id: 1,
                card: Card::Confirm {
                    title: "回覆客戶的信".into(),
                    time: "Claude・柚伴 · 16:40".into(),
                    snooze_open: true,
                    icon: Icon::MessageDots,
                    rain: None,
                },
                opens: false,
            }),
            snooze: Snooze(vec![1, 3, 5, 15, 60, 120]),
            ..CardScene::default()
        },
        Some(0),
    ));
    let reminder = Card::Confirm {
        title: "繳電話費".into(),
        time: "14:00".into(),
        snooze_open: false,
        icon: Icon::BellRing,
        rain: None,
    };
    let relayed = |title: &str, time: &str| Card::Confirm {
        title: title.into(),
        time: time.into(),
        snooze_open: false,
        icon: Icon::MessageDots,
        rain: None,
    };
    let behind = vec![
        relayed("PR 有 2 則新留言", "Claude · 14:02"),
        relayed("要你確認部署", "Codex · 14:05"),
        relayed("磁碟快滿了", "備份腳本 · 14:06"),
    ];
    let notice = Shown {
        id: 2,
        card: Card::Notice {
            title: "測試全部通過了".into(),
            time: "Claude · 14:07".into(),
            icon: Icon::MessageDots,
            rain: None,
        },
        opens: true,
    };
    // 兩區都有、後面疊著三則（滑過「+3」）；同一個畫面攤開（滑過清單第一列的 ✓）。
    let stacked = CardScene {
        top: Some(notice),
        progress: 0.6,
        top_waiting: 0,
        front: Some(Shown {
            id: 1,
            card: reminder,
            opens: false,
        }),
        behind,
        waiting: 0,
        expanded: false,
        snooze: Default::default(),
    };
    // 上面那則提示框是傳話的，✕ 後面多一顆蓋住整個框的，所以都往後一格。
    scenes.push((stacked.clone(), Some(2)));
    scenes.push((
        CardScene {
            expanded: true,
            ..stacked
        },
        Some(3),
    ));
    // 上面那區後面還有在排隊的：露出邊、騎一個「+N」（只給看）。
    for top_waiting in [1, 3] {
        scenes.push((
            CardScene {
                top: Some(Shown {
                    id: 3,
                    card: Card::success("幫你記住 5 個視窗囉～", None),
                    opens: false,
                }),
                top_waiting,
                ..CardScene::default()
            },
            None,
        ));
    }
    // 頭上放不下：內容那段削矮、可以捲動（視窗最高多高 DIP、各區捲到哪 DIP）。
    let long_rows: Vec<(String, String)> = (1..=9)
        .map(|i| {
            (
                format!("第 {i} 件：明天晴時多雲，記得帶件薄外套，傍晚可能有短暫陣雨喔～"),
                format!("那瑪夏區 · 18～24 度 · 降雨 {}0%", i),
            )
        })
        .collect();
    let long_title = "繳信用卡費：這個月記得用網銀轉帳，順便確認自動扣款有沒有設定成功，\
        還有把上個月的帳單對一下，看有沒有重複扣款，有的話要打電話給銀行客服處理，\
        順便問一下年費能不能減免，最後把收據存進記帳本裡喔～";
    let list = |id| Shown {
        id,
        card: Card::NoticeList {
            rows: long_rows.clone(),
            more: 0,
        },
        opens: false,
    };
    let confirm = |id| Shown {
        id,
        card: Card::Confirm {
            title: long_title.into(),
            time: "10:30".into(),
            snooze_open: false,
            icon: Icon::BellRing,
            rain: None,
        },
        opens: false,
    };
    let scrolled: Vec<(CardScene, f32, [f32; ZONES])> = vec![
        (
            CardScene {
                top: Some(list(1)),
                ..CardScene::default()
            },
            360.0,
            [0.0; ZONES],
        ),
        (
            CardScene {
                top: Some(list(1)),
                ..CardScene::default()
            },
            360.0,
            [120.0, 0.0, 0.0],
        ),
        (
            CardScene {
                front: Some(confirm(2)),
                ..CardScene::default()
            },
            200.0,
            [0.0; ZONES],
        ),
        (
            CardScene {
                top: Some(list(1)),
                front: Some(confirm(2)),
                behind: long_rows
                    .iter()
                    .take(3)
                    .map(|(title, time)| Card::Notice {
                        title: title.clone(),
                        time: time.clone(),
                        icon: Icon::CloudSun,
                        rain: None,
                    })
                    .collect(),
                expanded: true,
                ..CardScene::default()
            },
            560.0,
            [0.0; ZONES],
        ),
    ];
    let mut sheet = Sheet { tiles: Vec::new() };
    for palette in [&theme::LIGHT, &theme::DARK] {
        for (scene, hover) in &scenes {
            let (w, h) = painter.render(scene, palette, s, *hover, None, f32::MAX, [0.0; ZONES])?;
            sheet.push(w, h, painter.canvas.pixels());
        }
        for (scene, room, scroll) in &scrolled {
            let (w, h) = painter.render(
                scene,
                palette,
                s,
                None,
                None,
                room * s,
                scroll.map(|d| d * s),
            )?;
            sheet.push(w, h, painter.canvas.pixels());
        }
    }
    let mut toys = ToyPainter::new(&gfx)?;
    let size = Config::default().size_dip as f32 * s * toy::SIZE_PER_HEIGHT;
    let kinds = ToyKind::all()
        .map(|k| (k, 0.0, true))
        .chain([(ToyKind::Ball(0), 50.0, false)]);
    for (kind, spin, resting) in kinds {
        let mut t = Toy::new(kind, 0.0, 0.0, 0.0, 0.0, size);
        t.spin_deg = spin;
        t.resting = resting;
        toys.draw(&t)?;
        let (w, h) = toys.canvas.size();
        sheet.push(w, h, toys.canvas.pixels());
    }
    // 第二層用 repo 裡真的桌寵（小圖讀圖檔）。
    let mut pets: Vec<_> = paths::pets_dir()
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = pack::load(&e.path()).ok()?;
            let picture = p
                .states
                .get(states::IDLE)?
                .variants
                .first()?
                .frames
                .first()?
                .clone();
            Some((p.name, picture))
        })
        .collect();
    pets.sort();
    // 真的選單只列最近用過的幾隻（`app.rs` 的 `MENU_PETS_MAX`）。
    pets.truncate(crate::app::MENU_PETS_MAX);
    let mut children: Vec<Entry> = pets
        .into_iter()
        .enumerate()
        .map(|(i, (name, picture))| {
            Entry::Item(Item {
                id: 10 + i as u32,
                label: name,
                icon: None,
                picture: Some(picture),
                checked: i == 1,
                children: Vec::new(),
                beside: false,
                key: None,
            })
        })
        .collect();
    children.push(Entry::Separator);
    children.push(Item::entry(34, "全部桌寵…", Icon::Book));
    children.push(Item::entry(30, "桌寵設定…", Icon::Settings));
    let switch = Item {
        id: 2,
        label: "換一隻桌寵".into(),
        icon: Some(Icon::PawPrint),
        picture: None,
        checked: false,
        children: children.clone(),
        beside: false,
        key: None,
    };
    let play = vec![
        Item::entry(33, "幫我決定…", Icon::Dice),
        Item::entry(31, "餵點心", Icon::Cookie),
        Item::entry(32, "丟球", Icon::Ball),
    ];
    // 「工作區」那一層：名稱後面淡淡寫著哪時候存的；舊版存的沒有時間。
    let workspaces = vec![
        Item::keyed(60, "上班", Icon::LayoutGrid, Some("12/7".into())),
        Item::keyed(61, "工作區 1", Icon::LayoutGrid, Some("20 分鐘前".into())),
        Item::entry(62, "寫報告", Icon::LayoutGrid),
        Entry::Separator,
        Item::entry(63, "新增工作區…", Icon::Plus),
        Item::entry(64, "管理工作區…", Icon::Settings),
    ];
    // 「不擋路」那一層（真的產生函式）：穿透開著、透明度選在「半透明」、活潑程度選在「安靜」。
    /// 截圖裡選著的那檔。
    const SHOWN_OPACITY: u32 = 45;
    let unblock = crate::app::unblock_entries(&petkit::config::Config {
        click_through: true,
        pet_opacity: SHOWN_OPACITY,
        activity: petkit::config::Activity::Calm,
        ..Default::default()
    });
    // 功能全開：天氣、視窗歸位是名稱加一排小按鈕。
    let main = vec![
        Entry::Header("小柚・陪你第 12 天".into()),
        Entry::Item(Item {
            id: 53,
            label: "不擋路".into(),
            icon: Some(Icon::EyeOff),
            picture: None,
            checked: false,
            children: unblock.clone(),
            beside: false,
            key: None,
        }),
        // 能點的一行後面接小按鈕：快捷鍵要靠在小按鈕左邊。
        Item::keyed(25, "截圖", Icon::Screenshot, Some("Ctrl+Shift+A".into())),
        Item::beside(27, "立即", Some(Icon::Screenshot)),
        Item::beside(26, "3 秒後", Some(Icon::Clock)),
        Entry::Item(switch.clone()),
        Entry::Item(Item {
            id: 3,
            label: "互動".into(),
            icon: Some(Icon::Yarn),
            picture: None,
            checked: false,
            children: play.clone(),
            beside: false,
            key: None,
        }),
        Entry::Separator,
        Item::entry(31, "專注（25 分）", Icon::Tomato),
        Item::beside(4, "開始", Some(Icon::Clock)),
        Item::entry(30, "提醒", Icon::Bell),
        Item::beside(5, "新增", Some(Icon::Plus)),
        Item::entry(28, "天氣", Icon::CloudSun),
        Item::beside(22, "今天", Some(Icon::CloudRain)),
        Item::beside(23, "明天", Some(Icon::Sun)),
        Item::entry(29, "視窗歸位", Icon::AppWindow),
        Item::beside(6, "記住", Some(Icon::WindowPin)),
        Item::beside(7, "恢復", Some(Icon::WindowReturn)),
        Item::entry(24, "傳話紀錄（2）", Icon::History),
        Entry::Separator,
        Item::entry(8, "設定…", Icon::Settings),
        Item::entry(9, "結束", Icon::Power),
    ];
    // 藏起來時從托盤打開的選單：第一項是「顯示桌寵」，沒有點心和球。
    let hidden = vec![
        Entry::Header("小柚・陪你第 12 天".into()),
        Item::entry(21, "顯示桌寵", Icon::Eye),
        Item::keyed(25, "截圖", Icon::Screenshot, Some("F1".into())),
        Item::beside(27, "立即", Some(Icon::Screenshot)),
        Item::beside(26, "3 秒後", Some(Icon::Clock)),
        Entry::Item(switch.clone()),
        Entry::Separator,
        Item::entry(8, "設定…", Icon::Settings),
        Item::entry(9, "結束", Icon::Power),
    ];
    // 釘圖的右鍵選單：右邊寫著快捷鍵。
    let pin = vec![
        Item::keyed(40, "複製", Icon::Copy, Some("Ctrl+C".into())),
        Item::keyed(52, "快速存檔", Icon::Download, Some("Ctrl+Shift+S".into())),
        Item::keyed(41, "存檔…", Icon::Save, Some("Ctrl+S".into())),
        Item::entry(51, "畫重點", Icon::Pencil),
        Item::keyed(42, "收掉", Icon::Close, Some("Esc".into())),
        Item::keyed(44, "縮成小圖", Icon::Minimize, Some("Shift+雙擊".into())),
        Entry::Label {
            text: "轉向".into(),
            icon: Icon::Rotate,
        },
        Item::beside(46, "左轉", None),
        Item::beside(47, "右轉", None),
        Entry::Label {
            text: "翻面".into(),
            icon: Icon::Flip,
        },
        Item::beside(48, "左右", None),
        Item::beside(49, "上下", None),
        Item::entry(50, "讓滑鼠穿過去", Icon::ClickThrough),
        Item::keyed(45, "全部藏起來", Icon::EyeOff, Some("Shift+F3".into())),
        Item::entry(43, "全部收掉（2 張）", Icon::Close),
    ];
    let mut chip =
        crate::countdown::Countdown::new(&gfx, windows::Win32::Foundation::HWND::default())?;
    for palette in [&theme::LIGHT, &theme::DARK] {
        use crate::countdown::{CLICKING_TEXT, COPIED_TEXT, Chip, PAUSED_TEXT};
        for (text, kind) in [
            ("24:59", Chip::Focus),
            ("03:07", Chip::Break),
            (CLICKING_TEXT, Chip::Clicking),
            (PAUSED_TEXT, Chip::Paused),
            (COPIED_TEXT, Chip::Copied),
        ] {
            let shown = crate::countdown::Shown {
                text: text.into(),
                kind,
                head: windows_numerics::Vector2 { X: 0.0, Y: 0.0 },
            };
            let (w, h) = chip.render(&shown, s, palette)?;
            sheet.push(w, h, chip.pixels());
        }
    }
    let mut menus = MenuPainter::new(&gfx)?;
    menus.load_pictures(&wic, &children, s);
    for palette in [&theme::LIGHT, &theme::DARK] {
        for (entries, hover) in [
            (main.clone(), Some(5)),
            (main.clone(), Some(13)),
            // 字前面有圖示的小按鈕（視窗歸位的「記住」）滑過的樣子。
            (main.clone(), Some(16)),
            // 能點的一行（截圖）後面的小按鈕滑過：只亮小按鈕，那一行不亮。
            (main.clone(), Some(3)),
            // 滑過能點的名稱（天氣）：整行亮、小按鈕照舊只有外框。
            (main.clone(), Some(12)),
            (children.clone(), Some(3)),
            (play.clone(), Some(1)),
            (workspaces.clone(), Some(1)),
            (unblock.clone(), Some(1)),
            // 滑過沒選中、選中的小按鈕（透明度的「淡一點」「半透明」）。
            (unblock.clone(), Some(4)),
            (unblock.clone(), Some(5)),
            (hidden.clone(), Some(1)),
            (pin.clone(), Some(0)),
        ] {
            let (w, h) = menus.render(entries, palette, s, hover)?;
            sheet.push(w, h, menus.canvas.pixels());
        }
        let (w, h) = menus.render_close_hover(main.clone(), palette, s)?;
        sheet.push(w, h, menus.canvas.pixels());
    }
    // 幫我決定：便條紙（空的、有最近用過的、打到一半在組字、寫了幾個選項、滿了），打開的紙條（平常、滑過、問要不要）。
    let mut note = NotePainter::new(&gfx)?;
    let recent = [
        vec!["拉麵".to_string(), "便當".into(), "滷肉飯".into()],
        vec!["要不要去運動".to_string()],
        // 最近用過的一組很長：換行、那條長高。
        vec![
            "巷口那家很好吃的咖哩飯".to_string(),
            "週末跟朋友去爬山然後再吃燒肉好了".into(),
            "7-11 御飯糰".into(),
            "滷肉飯".into(),
        ],
    ];
    let mut typing = TextLine::new(crate::decide::MAX_CHARS);
    typing.insert("麥當");
    typing.set_comp("ㄌㄠˊ");
    let empty = TextLine::new(crate::decide::MAX_CHARS);
    let written: Vec<String> = [
        "拉麵",
        "便當",
        "巷口那家很好吃的咖哩飯",
        "滷肉飯",
        "7-11 御飯糰",
        // 剛好 `MAX_CHARS` 個字：一整列要放得下。
        "週末跟朋友去爬山然後再吃燒肉好了",
    ]
    .map(String::from)
    .into();
    let eight: Vec<String> = (1..=8).map(|i| format!("選項 {i}")).collect();
    for palette in [&theme::LIGHT, &theme::DARK] {
        for (text, recent, options, full, hover) in [
            (&empty, &[][..], &[][..], false, None),
            (
                &typing,
                &recent[..],
                &written[..2],
                false,
                Some(NoteHit::Recent(0)),
            ),
            (
                &empty,
                &[][..],
                &written[..],
                false,
                Some(NoteHit::Remove(1)),
            ),
            (
                &empty,
                &recent[..1],
                &eight[..],
                true,
                Some(NoteHit::Forget(0)),
            ),
            (&empty, &recent[..], &written[..2], false, None),
        ] {
            note.draw(&NoteScene {
                text,
                recent,
                options,
                full,
                hover,
                pressed: None,
                caret_on: true,
                // 滿了那張畫成按著 Enter 的樣子（鍵帽沉下去）。
                enter_down: full,
                palette,
                s,
            })?;
            let (w, h) = note.canvas.size();
            sheet.push(w, h, note.canvas.pixels());
        }
    }
    let mut paper = PaperPainter::new(&gfx)?;
    let pw = decide_paper::PAPER_DIP * s;
    let ph = pw * decide_paper::open_aspect();
    for (caption, answer, hover) in [
        ("就決定是…", "拉麵", None),
        ("我抽到的是…", "巷口那家咖哩飯", Some(PaperButton::Reroll)),
        ("要不要去運動？", "先不要好了～", Some(PaperButton::Accept)),
        // 最長的答案、最長的題目：都整段寫出來。
        ("我抽到的是…", "週末跟朋友去爬山然後再吃燒肉好了", None),
        ("週末跟朋友去爬山然後再吃燒肉好了？", "先不要好了～", None),
    ] {
        paper.draw(&PaperScene {
            width: pw.ceil() as i32,
            height: ph.ceil() as i32,
            from: windows_numerics::Vector2 { X: 0.0, Y: 0.0 },
            folded_size: 40.0 * s,
            to: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: pw,
                bottom: ph,
            },
            unfold: 1.0,
            caption,
            answer,
            hover,
            pressed: None,
            palette: &theme::LIGHT,
            s,
        })?;
        let (w, h) = paper.canvas.size();
        sheet.push(w, h, paper.canvas.pixels());
    }
    sheet.save(&wic, out)
}
