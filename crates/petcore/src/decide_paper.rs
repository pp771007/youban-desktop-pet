//! 幫我決定：抽到的紙條在牠嘴邊打開、升到頭上給你看。紙上寫牠講的一句話、答案，底下兩顆按鈕。
//!
//! 紙是 AI 出的圖（`assets/life/slip_open.png`），永遠是米白色：上面的字與按鈕不跟著深淺色模式換，
//! 一律用淺色那組（強調色照這隻桌寵的）。

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{HSTRING, Result};
use windows_numerics::Vector2;

use crate::render::{Canvas, Gfx, TRANSPARENT};
use crate::sprites::Wic;
use crate::theme::{self, Palette, Rgba};

/// 打開的紙多寬（DIP）。
pub const PAPER_DIP: f32 = 200.0;
const OPEN_ART: &[u8] = include_bytes!("../assets/life/slip_open.png");
const FOLDED_ART: &[u8] = include_bytes!("../assets/life/slip_folded.png");
/// 紙上能寫字的範圍（佔紙寬／紙高的幾成）：避開外框與右上角的折角。
const CONTENT_SIDE: f32 = 0.13;
const CONTENT_TOP: f32 = 0.15;
const CONTENT_BOTTOM: f32 = 0.1;
const BUTTON_HEIGHT_DIP: f32 = 30.0;
const BUTTON_GAP_DIP: f32 = theme::SPACE_2;
/// 答案幾個字以內用大字，超過改小一號（16 個字的上限要放得進三行）。
const BIG_ANSWER_MAX_CHARS: usize = 5;
const ANSWER_MAX_LINES: f32 = 3.0;
/// 紙上的字：跟圖的外框同一個深咖啡；上面那句淡一點。
const INK: Rgba = Rgba {
    r: 0.243,
    g: 0.106,
    b: 0.078,
    a: 1.0,
};
const CAPTION_ALPHA: f32 = 0.72;
/// 「再抽一次」按鈕的底：深咖啡疊在紙上的濃度（平常、滑過、按下）。
const SOFT_ALPHA: [f32; 3] = [0.1, 0.16, 0.24];
/// 攤開的後半段才淡入打開的紙（前半段還看得到折起來的那張）、字和按鈕最後才出來。
const CROSSFADE_FROM: f32 = 0.3;
const WORDS_FROM: f32 = 0.85;
const LOCALE: &str = "zh-tw";

/// 打開的紙底邊在牠腳底往上幾個身高（頭頂再上去一點）。
const ABOVE_HEIGHTS: f32 = 1.05;

/// 打開的紙條擺在哪：視窗的位置與大小、紙在視窗裡的範圍、從哪裡打開（都是實體像素）。
pub struct Place {
    pub origin: (i32, i32),
    pub width: i32,
    pub height: i32,
    /// 紙在視窗裡的範圍。
    pub to: D2D_RECT_F,
    /// 嘴邊（視窗座標）。
    pub from: Vector2,
    /// 紙在螢幕上的範圍（判斷滑鼠在不在上面）。
    pub screen: D2D_RECT_F,
}

/// 紙在牠頭頂上置中（靠到螢幕邊就往內收），視窗從嘴邊包到紙（攤開的動畫從嘴邊開始）。
/// `work` 是工作區域（左、上、右、下），`folded` 是折起來那張的寬度。
pub fn place(
    pet: (f32, f32),
    pet_height: f32,
    s: f32,
    mouth: (f32, f32),
    folded: f32,
    work: (f32, f32, f32, f32),
) -> Place {
    let pw = PAPER_DIP * s;
    let ph = pw * open_aspect();
    let cx = pet.0.clamp(work.0 + pw / 2.0, work.2 - pw / 2.0);
    let bottom = (pet.1 - ABOVE_HEIGHTS * pet_height).max(work.1 + ph);
    let (fx, fy) = mouth;
    let left = (cx - pw / 2.0).min(fx - folded).floor();
    let top = (bottom - ph).min(fy - folded).floor();
    let right = (cx + pw / 2.0).max(fx + folded).ceil();
    let low = bottom.max(fy + folded).ceil();
    let screen = D2D_RECT_F {
        left: cx - pw / 2.0,
        top: bottom - ph,
        right: cx + pw / 2.0,
        bottom,
    };
    Place {
        origin: (left as i32, top as i32),
        width: (right - left) as i32,
        height: (low - top) as i32,
        to: D2D_RECT_F {
            left: screen.left - left,
            top: screen.top - top,
            right: screen.right - left,
            bottom: screen.bottom - top,
        },
        from: Vector2 {
            X: fx - left,
            Y: fy - top,
        },
        screen,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaperButton {
    Accept,
    Reroll,
}

pub struct PaperScene<'a> {
    /// 視窗大小（實體像素）。
    pub width: i32,
    pub height: i32,
    /// 從哪裡打開（嘴邊，視窗座標）與折起來時多寬。
    pub from: Vector2,
    pub folded_size: f32,
    /// 打開後的紙在視窗裡的範圍。
    pub to: D2D_RECT_F,
    /// 攤開到哪裡（0～1）。
    pub unfold: f32,
    pub caption: &'a str,
    pub answer: &'a str,
    pub hover: Option<PaperButton>,
    pub pressed: Option<PaperButton>,
    pub palette: &'a Palette,
    pub s: f32,
}

struct Art {
    /// 打開的紙照哪個寬度解碼的（換大小才重讀）。
    width: u32,
    open: ID2D1Bitmap,
    folded: ID2D1Bitmap,
    folded_aspect: f32,
}

struct Formats {
    scale: f32,
    caption: IDWriteTextFormat,
    big: IDWriteTextFormat,
    small: IDWriteTextFormat,
    button: IDWriteTextFormat,
}

pub struct PaperPainter {
    pub canvas: Canvas,
    gfx: Gfx,
    wic: Wic,
    brush: ID2D1SolidColorBrush,
    art: Option<Art>,
    formats: Option<Formats>,
    /// 上一次畫的按鈕位置（視窗座標），點擊判斷用；還沒攤開完是空的。
    buttons: Vec<(PaperButton, D2D_RECT_F)>,
}

/// 打開的紙的高寬比：直接讀 PNG 檔頭（IHDR 的寬、高在第 16～23 位元組），換圖不用跟著改。
pub fn open_aspect() -> f32 {
    let be = |at: usize| {
        u32::from_be_bytes([
            OPEN_ART[at],
            OPEN_ART[at + 1],
            OPEN_ART[at + 2],
            OPEN_ART[at + 3],
        ])
    };
    be(20) as f32 / be(16) as f32
}

impl PaperPainter {
    pub fn new(gfx: &Gfx) -> Result<Self> {
        let canvas = Canvas::new(gfx)?;
        let brush = unsafe { canvas.rt.CreateSolidColorBrush(&TRANSPARENT, None)? };
        Ok(Self {
            canvas,
            gfx: gfx.clone(),
            wic: Wic::new()?,
            brush,
            art: None,
            formats: None,
            buttons: Vec::new(),
        })
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<PaperButton> {
        self.buttons
            .iter()
            .find(|(_, r)| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom)
            .map(|(b, _)| *b)
    }

    fn ensure_art(&mut self, width: f32, folded: f32) -> Result<()> {
        let key = width.round() as u32;
        if self.art.as_ref().is_some_and(|a| a.width == key) {
            return Ok(());
        }
        let rt = self.canvas.target();
        let (open, _, _) = self
            .wic
            .load_embedded(OPEN_ART, &rt, width * open_aspect())?;
        let (folded_bmp, fw, fh) = self.wic.load_embedded(FOLDED_ART, &rt, folded.max(1.0))?;
        self.art = Some(Art {
            width: key,
            open,
            folded: folded_bmp,
            folded_aspect: fh / fw.max(1.0),
        });
        Ok(())
    }

    fn ensure_formats(&mut self, s: f32) -> Result<()> {
        if self.formats.as_ref().is_some_and(|f| f.scale == s) {
            return Ok(());
        }
        let make = |size: f32, bold: bool, wrap: bool| -> Result<IDWriteTextFormat> {
            unsafe {
                let f = self.gfx.dwrite.CreateTextFormat(
                    &HSTRING::from(theme::FONT_FAMILY),
                    None,
                    if bold {
                        DWRITE_FONT_WEIGHT_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_NORMAL
                    },
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size * s,
                    &HSTRING::from(LOCALE),
                )?;
                f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                if !wrap {
                    f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                }
                Ok(f)
            }
        };
        self.formats = Some(Formats {
            scale: s,
            caption: make(theme::FONT_SIZE_BODY, false, true)?,
            big: make(theme::FONT_SIZE_DISPLAY, true, true)?,
            small: make(theme::FONT_SIZE_TITLE, true, true)?,
            button: make(theme::FONT_SIZE_BODY, true, false)?,
        });
        Ok(())
    }

    pub fn draw(&mut self, sc: &PaperScene) -> Result<()> {
        let s = sc.s;
        let full_w = sc.to.right - sc.to.left;
        self.canvas.ensure_size(sc.width, sc.height)?;
        self.ensure_art(full_w, sc.folded_size)?;
        self.ensure_formats(s)?;
        self.buttons.clear();
        let art = self.art.as_ref().expect("art loaded");
        let f = self.formats.as_ref().expect("formats ready");
        let rt = &self.canvas.rt;
        let b = &self.brush;
        let u = sc.unfold.clamp(0.0, 1.0);
        let ease = theme::ease(theme::MOTION_EASE_OUT, u);
        let fh = sc.folded_size * art.folded_aspect;
        let start = D2D_RECT_F {
            left: sc.from.X - sc.folded_size / 2.0,
            top: sc.from.Y - fh / 2.0,
            right: sc.from.X + sc.folded_size / 2.0,
            bottom: sc.from.Y + fh / 2.0,
        };
        let lerp = |a: f32, b: f32| a + (b - a) * ease;
        let now_rect = D2D_RECT_F {
            left: lerp(start.left, sc.to.left),
            top: lerp(start.top, sc.to.top),
            right: lerp(start.right, sc.to.right),
            bottom: lerp(start.bottom, sc.to.bottom),
        };
        let open_alpha = ((u - CROSSFADE_FROM) / (1.0 - CROSSFADE_FROM)).clamp(0.0, 1.0);
        let words = ((u - WORDS_FROM) / (1.0 - WORDS_FROM)).clamp(0.0, 1.0);
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&TRANSPARENT));
            if open_alpha < 1.0 {
                rt.DrawBitmap(
                    &art.folded,
                    Some(&now_rect),
                    1.0 - open_alpha,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
            if open_alpha > 0.0 {
                rt.DrawBitmap(
                    &art.open,
                    Some(&now_rect),
                    open_alpha,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
            if words > 0.0 {
                let r = sc.to;
                let (w, h) = (r.right - r.left, r.bottom - r.top);
                let content = D2D_RECT_F {
                    left: r.left + CONTENT_SIDE * w,
                    top: r.top + CONTENT_TOP * h,
                    right: r.right - CONTENT_SIDE * w,
                    bottom: r.bottom - CONTENT_BOTTOM * h,
                };
                // 「要不要」的題目是使用者寫的，長的話換到第二行（這時答案只是「要！」這種短句，讓得出位置）。
                let caption_h = (theme::FONT_SIZE_BODY * 1.6 * s).max(text_height(
                    &self.gfx,
                    sc.caption,
                    &f.caption,
                    content.right - content.left,
                )?);
                let button_h = BUTTON_HEIGHT_DIP * s;
                let caption_rect = D2D_RECT_F {
                    bottom: content.top + caption_h,
                    ..content
                };
                b.SetColor(&INK.with_alpha(CAPTION_ALPHA * words));
                draw_text(rt, &self.gfx, sc.caption, &f.caption, caption_rect, b, None)?;
                let answer_rect = D2D_RECT_F {
                    top: caption_rect.bottom,
                    bottom: content.bottom - button_h - theme::SPACE_2 * s,
                    ..content
                };
                let format = if sc.answer.chars().count() <= BIG_ANSWER_MAX_CHARS {
                    &f.big
                } else {
                    &f.small
                };
                b.SetColor(&INK.with_alpha(words));
                draw_text(
                    rt,
                    &self.gfx,
                    sc.answer,
                    format,
                    answer_rect,
                    b,
                    Some(ANSWER_MAX_LINES),
                )?;
                let gap = BUTTON_GAP_DIP * s;
                let half = (content.right - content.left - gap) / 2.0;
                let row_top = content.bottom - button_h;
                let accept = D2D_RECT_F {
                    left: content.left,
                    top: row_top,
                    right: content.left + half,
                    bottom: content.bottom,
                };
                let reroll = D2D_RECT_F {
                    left: accept.right + gap,
                    right: content.right,
                    ..accept
                };
                for (kind, rect, label) in [
                    (PaperButton::Accept, accept, "就這個"),
                    (PaperButton::Reroll, reroll, "再抽一次"),
                ] {
                    let state = if sc.pressed == Some(kind) {
                        2
                    } else if sc.hover == Some(kind) {
                        1
                    } else {
                        0
                    };
                    let (fill, ink) = match kind {
                        PaperButton::Accept => (
                            [
                                sc.palette.accent,
                                sc.palette.accent_hover,
                                sc.palette.accent_pressed,
                            ][state]
                                .with_alpha(words),
                            sc.palette.on_accent.with_alpha(words),
                        ),
                        PaperButton::Reroll => (
                            INK.with_alpha(SOFT_ALPHA[state] * words),
                            INK.with_alpha(words),
                        ),
                    };
                    let radius = theme::RADIUS_SM * s;
                    b.SetColor(&fill);
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect,
                            radiusX: radius,
                            radiusY: radius,
                        },
                        b,
                    );
                    b.SetColor(&ink);
                    draw_text(rt, &self.gfx, label, &f.button, rect, b, None)?;
                    if words >= 1.0 {
                        self.buttons.push((kind, rect));
                    }
                }
            }
            rt.EndDraw(None, None)
        }
    }
}

/// 一段字排在 `w` 寬裡（會換行）有多高。
fn text_height(gfx: &Gfx, text: &str, format: &IDWriteTextFormat, w: f32) -> Result<f32> {
    let wide: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        let layout = gfx
            .dwrite
            .CreateTextLayout(&wide, format, w.max(1.0), f32::MAX)?;
        let mut m = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut m)?;
        Ok(m.height)
    }
}

/// 在 `rect` 裡置中寫字；`max_lines` 有給的話超過就截掉加「…」。
fn draw_text(
    rt: &ID2D1DCRenderTarget,
    gfx: &Gfx,
    text: &str,
    format: &IDWriteTextFormat,
    rect: D2D_RECT_F,
    brush: &ID2D1SolidColorBrush,
    max_lines: Option<f32>,
) -> Result<()> {
    let wide: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        let layout = gfx
            .dwrite
            .CreateTextLayout(&wide, format, w.max(1.0), h.max(1.0))?;
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        let sign = gfx.dwrite.CreateEllipsisTrimmingSign(format)?;
        layout.SetTrimming(&trimming, &sign)?;
        if let Some(lines) = max_lines {
            // 只留得下 `lines` 行高的框，在 `rect` 裡置中（字在框裡本來就上下置中）。
            let box_h = (format.GetFontSize() * 1.35 * lines).min(h);
            layout.SetMaxHeight(box_h)?;
            let top = rect.top + (h - box_h) / 2.0;
            rt.DrawTextLayout(
                Vector2 {
                    X: rect.left,
                    Y: top,
                },
                &layout,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        } else {
            rt.DrawTextLayout(
                Vector2 {
                    X: rect.left,
                    Y: rect.top,
                },
                &layout,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
    }
    Ok(())
}
