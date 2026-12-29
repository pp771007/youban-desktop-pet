//! 把圖貼到畫面上（柚伴用 Direct2D，這裡自己算）。貼哪些、貼在哪由 `petsim` 決定。
//! 顏色都是預乘透明度的 BGRA，跟柚伴一樣。

use std::io::Cursor;
use std::path::Path;

use image::imageops::{self, FilterType};
use image::{ImageError, ImageFormat, ImageReader, RgbaImage};
use petkit::pack::PetPack;
use petsim::behavior::Rect;
use petsim::compose::Op;
use petsim::effects::Sheet;
use petsim::geom::{Affine, Vec2};
use petsim::sheet::{BYTES_PER_PIXEL, SpriteSet, Trimmed, clean_and_bound};
use petsim::stage::{Painter, Picture};
use petsim::toy::{SHADOW_ALPHA, Shadow, Toy, ToyKind};

const CHANNELS: usize = BYTES_PER_PIXEL as usize;

/// 一張圖。型別叫 Rgba，裡面放的是預乘的 BGRA。
pub type Bitmap = RgbaImage;

fn size(b: &Bitmap) -> (f32, f32) {
    (b.width() as f32, b.height() as f32)
}

/// 不預乘的 RGBA → 預乘的 BGRA。
fn premultiply(img: &mut RgbaImage) {
    for px in img.pixels_mut() {
        let [r, g, b, a] = px.0;
        let by_alpha = |c: u8| ((c as u32 * a as u32 + 127) / 255) as u8;
        px.0 = [by_alpha(b), by_alpha(g), by_alpha(r), a];
    }
}

/// 預乘的 BGRA → 不預乘的 RGBA（PNG 存的那種）。
fn unpremultiply(img: &mut RgbaImage) {
    for px in img.pixels_mut() {
        let [b, g, r, a] = px.0;
        let whole = |c: u8| (c as u32 * 255).checked_div(a as u32).unwrap_or(0).min(255) as u8;
        px.0 = [whole(r), whole(g), whole(b), a];
    }
}

fn resize(img: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let mut out = imageops::resize(img, w.max(1), h.max(1), FilterType::CatmullRom);
    // 這種縮法在邊緣會讓顏色超過透明度，預乘的顏色不能這樣。
    for px in out.pixels_mut() {
        let a = px.0[3];
        for c in &mut px.0[..3] {
            *c = (*c).min(a);
        }
    }
    out
}

fn load_trimmed(path: &Path) -> Result<Trimmed<Bitmap>, ImageError> {
    let mut img = ImageReader::open(path)?
        .with_guessed_format()?
        .decode()?
        .into_rgba8();
    premultiply(&mut img);
    let (w, h) = img.dimensions();
    let found = clean_and_bound(&mut img, w, h, w * BYTES_PER_PIXEL);
    Ok(Trimmed::new(img, (w, h), found))
}

pub fn load_pet(
    pack: &PetPack,
    base_height: f32,
    dpi: u32,
) -> Result<SpriteSet<Bitmap>, ImageError> {
    SpriteSet::load(pack, base_height, dpi, load_trimmed, |t, w, h| {
        let b = t.bounds;
        let body = imageops::crop_imm(&t.image, b.x, b.y, b.width, b.height).to_image();
        Ok(resize(&body, w, h))
    })
}

/// 解碼編進執行檔的 PNG，縮到長邊 `max_side`。
fn load_embedded(png: &[u8], max_side: f32) -> Result<Bitmap, ImageError> {
    let mut img = ImageReader::with_format(Cursor::new(png), ImageFormat::Png)
        .decode()?
        .into_rgba8();
    premultiply(&mut img);
    let k = max_side / img.width().max(img.height()).max(1) as f32;
    let scaled = |v: u32| (v as f32 * k).round() as u32;
    Ok(resize(&img, scaled(img.width()), scaled(img.height())))
}

pub fn save(picture: Picture, path: &Path) -> Result<(), ImageError> {
    let mut img = RgbaImage::from_raw(picture.width as u32, picture.height as u32, picture.pixels)
        .expect("a picture holds width x height pixels");
    unpremultiply(&mut img);
    img.save_with_format(path, ImageFormat::Png)
}

/// 透明底的畫布。
struct Canvas {
    width: i32,
    height: i32,
    pixels: Vec<u8>,
}

impl Canvas {
    fn new((width, height): (i32, i32)) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width as usize * height as usize * CHANNELS],
        }
    }

    /// 疊上一點：`color` 是預乘的 BGRA（0～255）。
    fn over(&mut self, x: i32, y: i32, color: [f32; CHANNELS]) {
        let i = (y as usize * self.width as usize + x as usize) * CHANNELS;
        let keep = 1.0 - color[3] / 255.0;
        for (c, add) in color.iter().enumerate() {
            let under = self.pixels[i + c] as f32 * keep;
            self.pixels[i + c] = (add + under).round().min(255.0) as u8;
        }
    }

    /// 這個框變形後蓋到的像素範圍（左、上、右、下），四周多留一格給邊緣的漸層。
    fn covered(&self, dest: Rect, transform: &Affine) -> (i32, i32, i32, i32) {
        let corners = [
            (dest.left, dest.top),
            (dest.right, dest.top),
            (dest.left, dest.bottom),
            (dest.right, dest.bottom),
        ]
        .map(|(x, y)| transform.apply(Vec2 { x, y }));
        let (xs, ys) = (corners.map(|p| p.x), corners.map(|p| p.y));
        let low = |v: [f32; 4]| v.into_iter().fold(f32::MAX, f32::min).floor() as i32 - 1;
        let high = |v: [f32; 4]| v.into_iter().fold(f32::MIN, f32::max).ceil() as i32 + 1;
        (
            low(xs).clamp(0, self.width),
            low(ys).clamp(0, self.height),
            high(xs).clamp(0, self.width),
            high(ys).clamp(0, self.height),
        )
    }

    /// 把整張圖畫進 `dest`、再套 `transform`：每個像素反過來找它在圖裡的位置，取周圍四點的平均。
    /// 圖的邊緣照 Direct2D 的做法：顏色取最靠邊的那一點，再照像素被蓋住多少變淡。
    fn draw(
        &mut self,
        bitmap: &Bitmap,
        dest: Rect,
        transform: &Affine,
        alpha: f32,
        clip: Option<Rect>,
    ) {
        let Some(back) = transform.inverse() else {
            return;
        };
        let (w, h) = size(bitmap);
        let (kx, ky) = (w / (dest.right - dest.left), h / (dest.bottom - dest.top));
        // 螢幕上走一個像素，圖的左右、上下方向各走多遠。
        let (step_x, step_y) = (back.m11.hypot(back.m21), back.m12.hypot(back.m22));
        let (x0, y0, x1, y1) = self.covered(dest, transform);
        for y in y0..y1 {
            for x in x0..x1 {
                let center = Vec2 {
                    x: x as f32 + 0.5,
                    y: y as f32 + 0.5,
                };
                let hidden = clip.is_some_and(|c| {
                    center.x < c.left
                        || center.x >= c.right
                        || center.y < c.top
                        || center.y >= c.bottom
                });
                if hidden {
                    continue;
                }
                let p = back.apply(center);
                let shown = overlap(p.x - dest.left, dest.right - p.x, step_x)
                    * overlap(p.y - dest.top, dest.bottom - p.y, step_y);
                if shown <= 0.0 {
                    continue;
                }
                let color = sample(
                    bitmap,
                    (p.x - dest.left) * kx - 0.5,
                    (p.y - dest.top) * ky - 0.5,
                );
                if color[3] > 0.0 {
                    self.over(x, y, color.map(|c| c * alpha * shown));
                }
            }
        }
    }

    /// 黑色橢圓的影子，邊緣漸淡一個像素。
    fn shadow(&mut self, s: &Shadow) {
        let (rx, ry) = (s.radius_x.max(0.5), s.radius_y.max(0.5));
        for y in 0..self.height {
            for x in 0..self.width {
                let dx = (x as f32 + 0.5 - s.center.x) / rx;
                let dy = (y as f32 + 0.5 - s.center.y) / ry;
                let far = dx.hypot(dy);
                // 離邊界幾個像素 = 比例差 ÷ 每走一個像素比例變多少。
                let slope = (dx / rx).hypot(dy / ry) / far.max(f32::EPSILON);
                let inside = (0.5 + (1.0 - far) / slope.max(f32::EPSILON)).clamp(0.0, 1.0);
                if inside > 0.0 {
                    self.over(x, y, [0.0, 0.0, 0.0, 255.0 * SHADOW_ALPHA * inside]);
                }
            }
        }
    }
}

/// 一個像素（寬 `step`）有多少比例落在兩條邊之間；`before`、`after` 是像素中心離兩條邊多遠。
fn overlap(before: f32, after: f32, step: f32) -> f32 {
    let side = |d: f32| (d / step + 0.5).min(1.0);
    (side(before) + side(after) - 1.0).clamp(0.0, 1.0)
}

/// 圖上 `(u, v)`（像素中心是整數）的顏色，超出圖外就取最靠邊的那一點。
fn sample(b: &Bitmap, u: f32, v: f32) -> [f32; CHANNELS] {
    let (u0, v0) = (u.floor(), v.floor());
    let (fu, fv) = (u - u0, v - v0);
    let mut out = [0.0; CHANNELS];
    for (dx, wx) in [(0, 1.0 - fu), (1, fu)] {
        for (dy, wy) in [(0, 1.0 - fv), (1, fv)] {
            let x = (u0 as i64 + dx).clamp(0, b.width() as i64 - 1) as u32;
            let y = (v0 as i64 + dy).clamp(0, b.height() as i64 - 1) as u32;
            for (o, c) in out.iter_mut().zip(b.get_pixel(x, y).0) {
                *o += c as f32 * wx * wy;
            }
        }
    }
    out
}

/// 解碼好的一組特效圖：(哪一組, 解碼時的長邊, 每一張)。
type Decoded = (Sheet, u32, Vec<Bitmap>);

#[derive(Default)]
pub struct SoftPainter {
    sheets: Vec<Decoded>,
    /// 目前這個點心的圖：(哪一種, 直徑, 圖)。
    toy: Option<(ToyKind, u32, Bitmap)>,
    pixels: Vec<u8>,
}

impl SoftPainter {
    fn sheet(&mut self, sheet: Sheet, height: f32) -> Result<&[Bitmap], ImageError> {
        let side = sheet.side(height);
        let found = self.sheets.iter().position(|s| (s.0, s.1) == (sheet, side));
        let at = match found {
            Some(at) => at,
            None => {
                let list = sheet
                    .files()
                    .iter()
                    .map(|png| load_embedded(png, side as f32))
                    .collect::<Result<_, _>>()?;
                self.sheets.push((sheet, side, list));
                self.sheets.len() - 1
            }
        };
        Ok(&self.sheets[at].2)
    }
}

impl Painter for SoftPainter {
    type Bitmap = Bitmap;
    type Error = ImageError;

    fn pet(
        &mut self,
        window: (i32, i32),
        bitmap: &Bitmap,
        ops: &[Op],
        height: f32,
    ) -> Result<&[u8], ImageError> {
        let mut canvas = Canvas::new(window);
        for op in ops {
            match op {
                Op::Pet {
                    dest,
                    transform,
                    alpha,
                    clip,
                } => canvas.draw(bitmap, *dest, transform, *alpha, *clip),
                Op::Stamp(stamp) => {
                    let art = &self.sheet(stamp.sheet, height)?[stamp.index];
                    if let Some((dest, transform)) = stamp.place(size(art)) {
                        canvas.draw(art, dest, &transform, stamp.alpha.clamp(0.0, 1.0), None);
                    }
                }
            }
        }
        self.pixels = canvas.pixels;
        Ok(&self.pixels)
    }

    fn toy(&mut self, toy: &Toy) -> Result<&[u8], ImageError> {
        let key = toy.size.round() as u32;
        let cached = self.toy.as_ref();
        if !cached.is_some_and(|(kind, side, _)| (*kind, *side) == (toy.kind, key)) {
            self.toy = Some((toy.kind, key, load_embedded(toy.kind.art(), toy.size)?));
        }
        let (_, _, art) = self.toy.as_ref().expect("just loaded");
        let side = toy.window().0;
        let layout = toy.layout(size(art));
        let mut canvas = Canvas::new((side, side));
        if let Some(shadow) = &layout.shadow {
            canvas.shadow(shadow);
        }
        canvas.draw(art, layout.dest, &layout.transform, 1.0, None);
        self.pixels = canvas.pixels;
        Ok(&self.pixels)
    }
}
