//! 幫我決定的便條紙：一行寫一個選項，按 Enter 就變成一張紙條掉到牠腳邊；空著按 Enter 或按「我來抽～」開始抽。
//! 空著按退格收回上一張（字回到便條紙上）。最近用過的幾組列在上面，點一下整組叫回來。
//! 寫好的選項排成兩欄列在輸入框上面（地上的紙條是折起來的，看不到字），太長的自己佔一整列；點 ✕ 拿掉那一張。
//!
//! 自己畫的分層視窗（跟提醒框同一套長相）。要能打中文：輸入法組字中的字畫在框裡（加底線），
//! 選字窗由主程式放到 `caret` 的位置。游標只在一行裡左右移，沒有選取 —— 一個選項就幾個字。

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{HSTRING, Result};
use windows_numerics::{Matrix3x2, Vector2};

use crate::bubble::popup_shadow;
use crate::decide::{MAX_CHARS, MAX_SLIPS};
use crate::icons::{Icon, Icons};
use crate::render::{Canvas, Gfx, TRANSPARENT};
use crate::theme::{self, Palette, Rgba};

const WIDTH_DIP: f32 = 260.0;
const PAD_DIP: f32 = theme::SPACE_4;
const TITLE_DIP: f32 = 24.0;
const CLOSE_DIP: f32 = 24.0;
const CLOSE_GLYPH_DIP: f32 = 14.0;
const CHIP_DIP: f32 = 28.0;
const CHIP_ICON_DIP: f32 = 14.0;
/// 寫好的選項排幾欄（固定欄數：視窗高度只看張數，不用先量字寬）。
const OPTION_COLS: usize = 2;
const INPUT_DIP: f32 = 36.0;
const BUTTON_DIP: f32 = 36.0;
/// 寬到放得下「我來抽～」加上 Enter 鍵帽（有沒有鍵帽都一樣寬，按鈕才不會一下長一下短）。
const BUTTON_WIDTH_DIP: f32 = 160.0;
const CARET_WIDTH_DIP: f32 = 1.5;
/// 最近用過那一列右邊的 ✕。
const FORGET_GLYPH_DIP: f32 = 12.0;
/// Enter 鍵帽：標在「現在按 Enter 會做的事」上 —— 輸入框有字時在框的右邊（放進去），
/// 框空了、地上有紙條時在「我來抽～」上（開始抽）。
const KEY_WIDTH_DIP: f32 = 58.0;
const KEY_HEIGHT_DIP: f32 = 20.0;
const KEY_PAD_DIP: f32 = 5.0;
const KEY_GLYPH_DIP: f32 = 12.0;
/// 鍵帽的厚度（底下那條邊）：按下去時鍵面沉這麼多、邊不見。
const KEY_DEPTH_DIP: f32 = 2.0;
/// 底邊比鍵面的外框深多少（往黑混）。
const KEY_EDGE_ALPHA: f32 = 0.55;
const KEY_LABEL: &str = "Enter";
/// 最近用過的那幾組，選項之間用這個隔開。
const CHIP_JOIN: &str = "・";
const LOCALE: &str = "zh-tw";

/// 一行字與游標（以字元計，不是位元組）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NoteText {
    chars: Vec<char>,
    caret: usize,
    /// 輸入法還在組的字（還沒選定），畫在游標的位置。
    comp: String,
}

impl NoteText {
    /// 打進來的字：控制字元不要，超過 `MAX_CHARS` 的丟掉。
    pub fn insert(&mut self, s: &str) {
        for c in s.chars().filter(|c| !c.is_control()) {
            if self.chars.len() >= MAX_CHARS {
                break;
            }
            self.chars.insert(self.caret, c);
            self.caret += 1;
        }
    }

    /// 刪游標前一個字；已經空了回傳 `false`（主程式拿來收回上一張紙條）。
    pub fn backspace(&mut self) -> bool {
        if self.caret == 0 {
            return !self.chars.is_empty();
        }
        self.caret -= 1;
        self.chars.remove(self.caret);
        true
    }

    pub fn delete(&mut self) {
        if self.caret < self.chars.len() {
            self.chars.remove(self.caret);
        }
    }

    pub fn left(&mut self) {
        self.caret = self.caret.saturating_sub(1);
    }

    pub fn right(&mut self) {
        self.caret = (self.caret + 1).min(self.chars.len());
    }

    pub fn home(&mut self) {
        self.caret = 0;
    }

    pub fn end(&mut self) {
        self.caret = self.chars.len();
    }

    /// 換成這段字，游標放最後（收回的紙條字還回來）。
    pub fn set(&mut self, s: &str) {
        self.chars.clear();
        self.caret = 0;
        self.insert(s);
    }

    /// 拿走整行（變成一張紙條）。
    pub fn take(&mut self) -> String {
        self.caret = 0;
        std::mem::take(&mut self.chars).into_iter().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty() && self.comp.is_empty()
    }

    pub fn composing(&self) -> bool {
        !self.comp.is_empty()
    }

    pub fn set_comp(&mut self, s: &str) {
        self.comp = s.to_owned();
    }

    /// 要畫的整行（組字中的字插在游標處）、組字的範圍與游標的位置（UTF-16 單位，給 DirectWrite）。
    fn display(&self) -> (String, Option<DWRITE_TEXT_RANGE>, u32) {
        let before: String = self.chars[..self.caret].iter().collect();
        let after: String = self.chars[self.caret..].iter().collect();
        let start = before.encode_utf16().count() as u32;
        let comp_len = self.comp.encode_utf16().count() as u32;
        let range = (comp_len > 0).then_some(DWRITE_TEXT_RANGE {
            startPosition: start,
            length: comp_len,
        });
        (
            format!("{before}{}{after}", self.comp),
            range,
            start + comp_len,
        )
    }
}

/// 便條紙上可以點的地方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteHit {
    /// 最近用過的第幾組（整組叫回來）。
    Recent(usize),
    /// 那一組右邊的 ✕（從紀錄裡拿掉）。
    Forget(usize),
    /// 寫好的第幾個選項右邊的 ✕（拿掉那一張）。
    Remove(usize),
    Close,
    Start,
}

pub struct NoteScene<'a> {
    pub text: &'a NoteText,
    pub recent: &'a [Vec<String>],
    /// 已經寫好、掉下去的選項（一張都沒有時「我來抽～」按不了）。
    pub options: &'a [String],
    pub full: bool,
    pub hover: Option<NoteHit>,
    pub pressed: Option<NoteHit>,
    /// 游標這一格亮著（閃爍）。
    pub caret_on: bool,
    /// Enter 正被按著：鍵帽沉下去。
    pub enter_down: bool,
    pub palette: &'a Palette,
    pub s: f32,
}

struct Formats {
    scale: f32,
    title: IDWriteTextFormat,
    body: IDWriteTextFormat,
    chip: IDWriteTextFormat,
    /// 最近用過的那幾組：整組接成一串，長的換行。
    chip_wrap: IDWriteTextFormat,
    button: IDWriteTextFormat,
    key: IDWriteTextFormat,
}

pub struct NotePainter {
    pub canvas: Canvas,
    gfx: Gfx,
    brush: ID2D1SolidColorBrush,
    icons: Icons,
    formats: Option<Formats>,
    /// 上一次畫的可點範圍（視窗座標）。
    hits: Vec<(NoteHit, D2D_RECT_F)>,
    /// 游標在視窗裡的位置（上一次畫的），給輸入法放選字窗。
    pub caret: D2D_RECT_F,
}

impl NotePainter {
    pub fn new(gfx: &Gfx) -> Result<Self> {
        let canvas = Canvas::new(gfx)?;
        let brush = unsafe { canvas.rt.CreateSolidColorBrush(&TRANSPARENT, None)? };
        let icons = Icons::new(&canvas.rt);
        Ok(Self {
            canvas,
            gfx: gfx.clone(),
            brush,
            icons,
            formats: None,
            hits: Vec::new(),
            caret: D2D_RECT_F::default(),
        })
    }

    /// 視窗多大（卡片加上四周的陰影）：最近用過的那幾組多長、寫好的選項排了幾列決定高度。
    pub fn size(
        &mut self,
        recent: &[Vec<String>],
        option_rows: usize,
        s: f32,
    ) -> Result<(i32, i32)> {
        let heights = self.recent_heights(recent, s)?;
        Ok(window_size(&heights, option_rows, s))
    }

    /// 最近用過的每一組那條多高（DIP）：一行是 `CHIP_DIP`，換行的每多一行加一行字高。
    fn recent_heights(&mut self, recent: &[Vec<String>], s: f32) -> Result<Vec<f32>> {
        self.ensure_formats(s)?;
        let format = &self.formats.as_ref().expect("formats ready").chip_wrap;
        let label_w = (WIDTH_DIP - 2.0 * PAD_DIP - recent_label_inset()) * s;
        recent
            .iter()
            .map(|set| {
                let wide: Vec<u16> = set.join(CHIP_JOIN).encode_utf16().collect();
                let mut m = DWRITE_TEXT_METRICS::default();
                unsafe {
                    let layout = self.gfx.dwrite.CreateTextLayout(
                        &wide,
                        format,
                        label_w.max(1.0),
                        f32::MAX,
                    )?;
                    layout.GetMetrics(&mut m)?;
                }
                let lines = m.lineCount.max(1) as f32;
                Ok(CHIP_DIP + (lines - 1.0) * m.height / lines / s)
            })
            .collect()
    }

    /// 某個可點的地方在哪（測試指令拿來模擬點它）。
    pub fn rect_of(&self, hit: NoteHit) -> Option<D2D_RECT_F> {
        self.hits.iter().find(|(h, _)| *h == hit).map(|(_, r)| *r)
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<NoteHit> {
        self.hits
            .iter()
            .find(|(_, r)| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom)
            .map(|(h, _)| *h)
    }

    fn ensure_formats(&mut self, s: f32) -> Result<()> {
        if self.formats.as_ref().is_some_and(|f| f.scale == s) {
            return Ok(());
        }
        self.icons.clear();
        let make = |size: f32, bold: bool, center: bool| -> Result<IDWriteTextFormat> {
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
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                if center {
                    f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                }
                Ok(f)
            }
        };
        self.formats = Some(Formats {
            scale: s,
            title: make(theme::FONT_SIZE_SUBTITLE, true, false)?,
            body: make(theme::FONT_SIZE_BODY, false, false)?,
            chip: make(theme::FONT_SIZE_CAPTION, false, false)?,
            chip_wrap: {
                let f = make(theme::FONT_SIZE_CAPTION, false, false)?;
                unsafe { f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)? };
                f
            },
            button: make(theme::FONT_SIZE_BODY, true, true)?,
            key: make(theme::FONT_SIZE_CAPTION, true, true)?,
        });
        Ok(())
    }

    pub fn draw(&mut self, sc: &NoteScene) -> Result<()> {
        let s = sc.s;
        let p = sc.palette;
        self.ensure_formats(s)?;
        let gap = theme::SPACE_1 * s;
        let col_w = option_col_width() * s;
        // 半欄放不下的選項自己佔一整列（量真正的字寬：中文、英數一個字寬度不一樣）。
        let half_label = col_w - (theme::SPACE_2 + CHIP_DIP) * s;
        let chip_format = &self.formats.as_ref().expect("formats ready").chip;
        let wide = sc
            .options
            .iter()
            .map(|o| Ok(text_width(&self.gfx, o, chip_format)? > half_label))
            .collect::<Result<Vec<bool>>>()?;
        let cells = option_cells(&wide);
        let rows = option_rows(&cells);
        let recent_h = self.recent_heights(sc.recent, s)?;
        let (w, h) = window_size(&recent_h, rows, s);
        self.canvas.ensure_size(w, h)?;
        let margin = theme::SHADOW_POPUP_BLUR * s;
        let (cw, ch) = card_size(&recent_h, rows);
        let card = D2D_RECT_F {
            left: margin,
            top: margin,
            right: margin + cw * s,
            bottom: margin + ch * s,
        };
        let pad = PAD_DIP * s;
        let close_doc = self
            .icons
            .doc(Icon::Close, p.text_muted, CLOSE_GLYPH_DIP * s);
        let recent_doc = self.icons.doc(Icon::History, p.accent, CHIP_ICON_DIP * s);
        let forget_doc = self
            .icons
            .doc(Icon::Close, p.text_muted, FORGET_GLYPH_DIP * s);
        // ↵：輸入框裡的用淡色，按鈕上的用按鈕字的顏色。
        let enter_docs = [p.text_muted, p.on_accent]
            .map(|c| self.icons.doc(Icon::EnterKey, c, KEY_GLYPH_DIP * s));
        let mut enter_at: Vec<(D2D_RECT_F, usize)> = Vec::new();
        self.hits.clear();
        let f = self.formats.as_ref().expect("formats ready");
        let rt = &self.canvas.rt;
        let b = &self.brush;
        let state = |hit: NoteHit| {
            if sc.pressed == Some(hit) {
                2
            } else if sc.hover == Some(hit) {
                1
            } else {
                0
            }
        };
        let round = |r: D2D_RECT_F, radius: f32| D2D1_ROUNDED_RECT {
            rect: r,
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&TRANSPARENT));
            let radius = theme::RADIUS_LG * s;
            popup_shadow(rt, b, card, radius, s, p);
            b.SetColor(&p.surface_raised.d2d());
            rt.FillRoundedRectangle(&round(card, radius), b);
            b.SetColor(&p.border.d2d());
            rt.DrawRoundedRectangle(&round(card, radius), b, s, None);

            // 標題與 ✕。
            let mut y = card.top + pad;
            let close = D2D_RECT_F {
                left: card.right - pad - CLOSE_DIP * s + theme::SPACE_1 * s,
                top: y,
                right: card.right - pad + theme::SPACE_1 * s,
                bottom: y + CLOSE_DIP * s,
            };
            let title = D2D_RECT_F {
                left: card.left + pad,
                top: y,
                right: close.left,
                bottom: y + TITLE_DIP * s,
            };
            b.SetColor(&p.text.d2d());
            text(rt, "有哪些選項呢～", &f.title, title, b)?;
            let close_state = state(NoteHit::Close);
            if close_state > 0 {
                b.SetColor(&[p.surface_sunken, p.border, p.border_strong][close_state].d2d());
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: center(close),
                        radiusX: CLOSE_DIP * s / 2.0,
                        radiusY: CLOSE_DIP * s / 2.0,
                    },
                    b,
                );
            }
            self.hits.push((NoteHit::Close, close));
            y += TITLE_DIP * s + theme::SPACE_2 * s;

            // 最近用過的幾組。
            let mut top = y;
            for (i, (set, chip_h)) in sc.recent.iter().zip(&recent_h).enumerate() {
                let chip = D2D_RECT_F {
                    left: card.left + pad,
                    top,
                    right: card.right - pad,
                    bottom: top + chip_h * s,
                };
                top = chip.bottom + theme::SPACE_1 * s;
                let st = state(NoteHit::Recent(i));
                b.SetColor(&[p.surface_sunken, p.border, p.border_strong][st].d2d());
                rt.FillRoundedRectangle(&round(chip, theme::RADIUS_SM * s), b);
                let forget = D2D_RECT_F {
                    left: chip.right - CHIP_DIP * s,
                    ..chip
                };
                let fst = state(NoteHit::Forget(i));
                if fst > 0 {
                    b.SetColor(&[p.border, p.border, p.border_strong][fst].d2d());
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: center(forget),
                            radiusX: CHIP_DIP * s * 0.38,
                            radiusY: CHIP_DIP * s * 0.38,
                        },
                        b,
                    );
                }
                let label = D2D_RECT_F {
                    left: chip.left + (theme::SPACE_2 + CHIP_ICON_DIP + theme::SPACE_2) * s,
                    right: forget.left,
                    ..chip
                };
                b.SetColor(&p.text.d2d());
                text_trimmed(rt, &self.gfx, &set.join(CHIP_JOIN), &f.chip_wrap, label, b)?;
                // ✕ 排前面：點的判斷先找到它，才不會被整列吃掉。
                self.hits.push((NoteHit::Forget(i), forget));
                self.hits.push((NoteHit::Recent(i), chip));
            }
            y += recent_height(&recent_h) * s;

            // 寫好的選項。
            for (i, (option, &(row, col, span))) in sc.options.iter().zip(&cells).enumerate() {
                let left = card.left + pad + col as f32 * (col_w + gap);
                let top = y + row as f32 * (CHIP_DIP * s + gap);
                let tag = D2D_RECT_F {
                    left,
                    top,
                    right: left + span as f32 * col_w + (span - 1) as f32 * gap,
                    bottom: top + CHIP_DIP * s,
                };
                b.SetColor(&p.accent_soft.d2d());
                rt.FillRoundedRectangle(&round(tag, theme::RADIUS_SM * s), b);
                let remove = D2D_RECT_F {
                    left: tag.right - CHIP_DIP * s,
                    ..tag
                };
                let st = state(NoteHit::Remove(i));
                if st > 0 {
                    b.SetColor(&[p.border, p.border, p.border_strong][st].d2d());
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: center(remove),
                            radiusX: CHIP_DIP * s * 0.38,
                            radiusY: CHIP_DIP * s * 0.38,
                        },
                        b,
                    );
                }
                let label = D2D_RECT_F {
                    left: tag.left + theme::SPACE_2 * s,
                    right: remove.left,
                    ..tag
                };
                b.SetColor(&p.text.d2d());
                text_trimmed(rt, &self.gfx, option, &f.chip, label, b)?;
                self.hits.push((NoteHit::Remove(i), remove));
            }
            y += rows_height(rows) * s;

            // 輸入框。
            let input = D2D_RECT_F {
                left: card.left + pad,
                top: y,
                right: card.right - pad,
                bottom: y + INPUT_DIP * s,
            };
            let r = theme::RADIUS_SM * s;
            b.SetColor(&p.surface_sunken.d2d());
            rt.FillRoundedRectangle(&round(input, r), b);
            b.SetColor(&if sc.full { p.border } else { p.focus }.d2d());
            rt.DrawRoundedRectangle(&round(input, r), b, if sc.full { s } else { 2.0 * s }, None);
            let (line, comp, caret_at) = sc.text.display();
            let enter_adds = !line.is_empty() && !sc.full;
            let key_room = if enter_adds {
                (KEY_WIDTH_DIP + theme::SPACE_2) * s
            } else {
                0.0
            };
            let inner = D2D_RECT_F {
                left: input.left + theme::SPACE_3 * s,
                right: input.right - theme::SPACE_3 * s - key_room,
                ..input
            };
            if enter_adds {
                let key = key_rect(input.right - theme::SPACE_2 * s, center(input).Y, s);
                let look = KeyLook {
                    edge: p.border_strong,
                    face: p.surface_sunken,
                    ink: p.text_muted,
                };
                let glyph = keycap(rt, &f.key, key, look, sc.enter_down, s, b);
                enter_at.push((glyph, 0));
            }
            let wide: Vec<u16> = line.encode_utf16().collect();
            let layout = self.gfx.dwrite.CreateTextLayout(
                &wide,
                &f.body,
                f32::MAX / 4.0,
                inner.bottom - inner.top,
            )?;
            if let Some(range) = comp {
                layout.SetUnderline(true, range)?;
            }
            let (mut cx, mut cy) = (0.0f32, 0.0f32);
            let mut m = DWRITE_HIT_TEST_METRICS::default();
            layout.HitTestTextPosition(caret_at, false, &mut cx, &mut cy, &mut m)?;
            // 字比框長：往左捲，游標留在框裡。
            let visible = inner.right - inner.left;
            let scroll = (cx - visible + CARET_WIDTH_DIP * s).max(0.0);
            rt.PushAxisAlignedClip(&inner, D2D1_ANTIALIAS_MODE_ALIASED);
            if line.is_empty() {
                b.SetColor(&p.text_muted.d2d());
                let hint = if sc.full {
                    format!("最多 {MAX_SLIPS} 張囉～")
                } else {
                    "例如：拉麵".to_owned()
                };
                // 灰字讓出游標的位置，不要疊在一起。
                let after_caret = D2D_RECT_F {
                    left: inner.left + CARET_WIDTH_DIP * 3.0 * s,
                    ..inner
                };
                text(rt, &hint, &f.body, after_caret, b)?;
            } else {
                b.SetColor(&p.text.d2d());
                rt.DrawTextLayout(
                    Vector2 {
                        X: inner.left - scroll,
                        Y: inner.top,
                    },
                    &layout,
                    b,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
            let caret_h = theme::FONT_SIZE_BODY * 1.4 * s;
            self.caret = D2D_RECT_F {
                left: inner.left - scroll + cx,
                top: (input.top + input.bottom - caret_h) / 2.0,
                right: inner.left - scroll + cx + CARET_WIDTH_DIP * s,
                bottom: (input.top + input.bottom + caret_h) / 2.0,
            };
            if sc.caret_on && !sc.full {
                b.SetColor(&p.text.d2d());
                rt.FillRectangle(&self.caret, b);
            }
            rt.PopAxisAlignedClip();
            y += INPUT_DIP * s + theme::SPACE_3 * s;

            // 我來抽～
            let start = D2D_RECT_F {
                left: card.right - pad - BUTTON_WIDTH_DIP * s,
                top: y,
                right: card.right - pad,
                bottom: y + BUTTON_DIP * s,
            };
            let ready = !sc.options.is_empty();
            let (fill, ink) = if ready {
                (
                    [p.accent, p.accent_hover, p.accent_pressed][state(NoteHit::Start)],
                    p.on_accent,
                )
            } else {
                (p.surface_sunken, p.text_disabled)
            };
            b.SetColor(&fill.d2d());
            rt.FillRoundedRectangle(&round(start, r), b);
            let enter_starts = ready && sc.text.is_empty();
            let label = if enter_starts {
                let key = key_rect(start.right - theme::SPACE_2 * s, center(start).Y, s);
                let look = KeyLook {
                    edge: ink,
                    face: fill,
                    ink,
                };
                let glyph = keycap(rt, &f.key, key, look, sc.enter_down, s, b);
                enter_at.push((glyph, 1));
                D2D_RECT_F {
                    right: key.left,
                    ..start
                }
            } else {
                start
            };
            b.SetColor(&ink.d2d());
            text(rt, "我來抽～", &f.button, label, b)?;
            if ready {
                self.hits.push((NoteHit::Start, start));
                // 按鈕左邊：寫了幾張（打完按 Enter 字就不見了，紙條掉在牠腳邊，看這裡最快）。
                let count = D2D_RECT_F {
                    left: card.left + pad,
                    right: start.left - theme::SPACE_2 * s,
                    ..start
                };
                b.SetColor(&p.text_muted.d2d());
                text(
                    rt,
                    &format!("{} / {MAX_SLIPS} 張", sc.options.len()),
                    &f.body,
                    count,
                    b,
                )?;
            }

            // 圖示最後畫（會改掉畫布的 transform）。
            if let Some(doc) = &close_doc {
                let g = CLOSE_GLYPH_DIP * s;
                let c = center(close);
                self.icons
                    .draw(doc, &Matrix3x2::translation(c.X - g / 2.0, c.Y - g / 2.0));
            }
            for (hit, rect) in &self.hits {
                match (hit, &recent_doc, &forget_doc) {
                    (NoteHit::Recent(_), Some(doc), _) => {
                        let g = CHIP_ICON_DIP * s;
                        self.icons.draw(
                            doc,
                            &Matrix3x2::translation(
                                rect.left + theme::SPACE_2 * s,
                                (rect.top + rect.bottom - g) / 2.0,
                            ),
                        );
                    }
                    (NoteHit::Forget(_) | NoteHit::Remove(_), _, Some(doc)) => {
                        let g = FORGET_GLYPH_DIP * s;
                        let c = center(*rect);
                        self.icons
                            .draw(doc, &Matrix3x2::translation(c.X - g / 2.0, c.Y - g / 2.0));
                    }
                    _ => {}
                }
            }
            for (glyph, which) in enter_at {
                if let Some(doc) = &enter_docs[which] {
                    self.icons
                        .draw(doc, &Matrix3x2::translation(glyph.left, glyph.top));
                }
            }
            rt.SetTransform(&Matrix3x2::identity());
            rt.EndDraw(None, None)
        }
    }
}

/// 視窗大小（實體像素，卡片加上四周的陰影）。
fn window_size(recent: &[f32], option_rows: usize, s: f32) -> (i32, i32) {
    let margin = theme::SHADOW_POPUP_BLUR * s;
    let (w, h) = card_size(recent, option_rows);
    (
        (w * s + 2.0 * margin).ceil() as i32,
        (h * s + 2.0 * margin).ceil() as i32,
    )
}

/// 最近用過那條的字離左右兩邊多遠（DIP）：左邊留圖示，右邊留 ✕。
fn recent_label_inset() -> f32 {
    theme::SPACE_2 + CHIP_ICON_DIP + theme::SPACE_2 + CHIP_DIP
}

/// 最近用過的那幾組佔多高（DIP，含底下多空的一點）；沒有就不佔。`heights`：每組那條多高。
fn recent_height(heights: &[f32]) -> f32 {
    if heights.is_empty() {
        0.0
    } else {
        heights.iter().map(|h| h + theme::SPACE_1).sum::<f32>() + theme::SPACE_1
    }
}

/// 卡片大小（DIP）。`recent`：最近用過的每一組那條多高。
fn card_size(recent: &[f32], option_rows: usize) -> (f32, f32) {
    let h = PAD_DIP
        + TITLE_DIP
        + theme::SPACE_2
        + recent_height(recent)
        + rows_height(option_rows)
        + INPUT_DIP
        + theme::SPACE_3
        + BUTTON_DIP
        + PAD_DIP;
    (WIDTH_DIP, h)
}

/// 選項一欄多寬（DIP）。
fn option_col_width() -> f32 {
    (WIDTH_DIP - 2.0 * PAD_DIP - theme::SPACE_1 * (OPTION_COLS - 1) as f32) / OPTION_COLS as f32
}

/// 每個選項排在（第幾列, 第幾欄, 佔幾欄）：照寫的順序排，`wide` 的自己佔一整列。
fn option_cells(wide: &[bool]) -> Vec<(usize, usize, usize)> {
    let mut cells = Vec::with_capacity(wide.len());
    let (mut row, mut col) = (0, 0);
    for &w in wide {
        if w && col > 0 {
            row += 1;
            col = 0;
        }
        let span = if w { OPTION_COLS } else { 1 };
        cells.push((row, col, span));
        col += span;
        if col >= OPTION_COLS {
            row += 1;
            col = 0;
        }
    }
    cells
}

fn option_rows(cells: &[(usize, usize, usize)]) -> usize {
    cells.last().map_or(0, |&(row, ..)| row + 1)
}

fn text_width(gfx: &Gfx, s: &str, format: &IDWriteTextFormat) -> Result<f32> {
    let wide: Vec<u16> = s.encode_utf16().collect();
    let mut m = DWRITE_TEXT_METRICS::default();
    unsafe {
        gfx.dwrite
            .CreateTextLayout(&wide, format, f32::MAX / 4.0, f32::MAX / 4.0)?
            .GetMetrics(&mut m)?;
    }
    Ok(m.widthIncludingTrailingWhitespace)
}

/// 幾列小標籤佔多高（DIP，含底下多空的一點）；沒有就不佔。
fn rows_height(rows: usize) -> f32 {
    if rows == 0 {
        0.0
    } else {
        rows as f32 * (CHIP_DIP + theme::SPACE_1) + theme::SPACE_1
    }
}

/// Enter 鍵帽的位置：右邊貼著 `right`，上下以 `mid_y` 置中。
fn key_rect(right: f32, mid_y: f32, s: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: right - KEY_WIDTH_DIP * s,
        top: mid_y - KEY_HEIGHT_DIP * s / 2.0,
        right,
        bottom: mid_y + KEY_HEIGHT_DIP * s / 2.0,
    }
}

/// Enter 鍵帽的長相：外框、鍵面（跟底下同色，蓋住厚度那條邊）、字與 ↵ 的顏色。
struct KeyLook {
    edge: Rgba,
    face: Rgba,
    ink: Rgba,
}

/// 畫一個有厚度的 Enter 鍵帽（鍵面＋底下一條深色的邊），`down` = 按下去（鍵面沉到底、邊不見）。
/// 回傳 ↵ 要畫在哪（圖示會改掉畫布的 transform，由呼叫端最後一起畫）。
fn keycap(
    rt: &ID2D1DCRenderTarget,
    format: &IDWriteTextFormat,
    rect: D2D_RECT_F,
    look: KeyLook,
    down: bool,
    s: f32,
    brush: &ID2D1SolidColorBrush,
) -> D2D_RECT_F {
    let depth = KEY_DEPTH_DIP * s;
    let sink = if down { depth } else { 0.0 };
    let face = D2D_RECT_F {
        top: rect.top + sink,
        bottom: rect.bottom - depth + sink,
        ..rect
    };
    let pad = KEY_PAD_DIP * s;
    let g = KEY_GLYPH_DIP * s;
    let glyph = D2D_RECT_F {
        left: face.right - pad - g,
        top: center(face).Y - g / 2.0,
        right: face.right - pad,
        bottom: center(face).Y + g / 2.0,
    };
    let label = D2D_RECT_F {
        left: face.left + pad,
        right: glyph.left,
        ..face
    };
    let r = theme::RADIUS_SM * s * 0.5;
    let round = |rect: D2D_RECT_F| D2D1_ROUNDED_RECT {
        rect,
        radiusX: r,
        radiusY: r,
    };
    unsafe {
        if !down {
            // 厚度：鍵面往下錯開一點的深色底，露出底下那條邊。
            let base = D2D_RECT_F {
                top: rect.top + depth,
                ..rect
            };
            brush.SetColor(&look.edge.with_alpha(KEY_EDGE_ALPHA));
            rt.FillRoundedRectangle(&round(base), brush);
        }
        brush.SetColor(&look.face.d2d());
        rt.FillRoundedRectangle(&round(face), brush);
        brush.SetColor(&look.edge.d2d());
        rt.DrawRoundedRectangle(&round(face), brush, s, None);
        brush.SetColor(&look.ink.d2d());
    }
    let _ = text(rt, KEY_LABEL, format, label, brush);
    glyph
}

fn center(r: D2D_RECT_F) -> Vector2 {
    Vector2 {
        X: (r.left + r.right) / 2.0,
        Y: (r.top + r.bottom) / 2.0,
    }
}

fn text(
    rt: &ID2D1DCRenderTarget,
    s: &str,
    format: &IDWriteTextFormat,
    rect: D2D_RECT_F,
    brush: &ID2D1SolidColorBrush,
) -> Result<()> {
    let wide: Vec<u16> = s.encode_utf16().collect();
    unsafe {
        rt.DrawText(
            &wide,
            format,
            &rect,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
    Ok(())
}

/// 放不下就截掉加「…」。
fn text_trimmed(
    rt: &ID2D1DCRenderTarget,
    gfx: &Gfx,
    s: &str,
    format: &IDWriteTextFormat,
    rect: D2D_RECT_F,
    brush: &ID2D1SolidColorBrush,
) -> Result<()> {
    let wide: Vec<u16> = s.encode_utf16().collect();
    unsafe {
        let layout = gfx.dwrite.CreateTextLayout(
            &wide,
            format,
            rect.right - rect.left,
            rect.bottom - rect.top,
        )?;
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        let sign = gfx.dwrite.CreateEllipsisTrimmingSign(format)?;
        layout.SetTrimming(&trimming, &sign)?;
        rt.DrawTextLayout(
            Vector2 {
                X: rect.left,
                Y: rect.top,
            },
            &layout,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_options_take_a_whole_row_in_order() {
        let cells = option_cells(&[false, true, false, false, false]);
        assert_eq!(
            cells,
            [(0, 0, 1), (1, 0, 2), (2, 0, 1), (2, 1, 1), (3, 0, 1)]
        );
        assert_eq!(option_rows(&cells), 4);
    }

    #[test]
    fn typing_moving_and_deleting_in_one_line() {
        let mut t = NoteText::default();
        t.insert("拉麵");
        t.left();
        t.insert("味噌");
        assert_eq!(t.display().0, "拉味噌麵");
        t.end();
        assert!(t.backspace());
        t.home();
        t.delete();
        assert_eq!(t.take(), "味噌");
        assert!(!t.backspace(), "empty: the app takes back the last slip");
    }

    #[test]
    fn the_word_being_composed_shows_at_the_caret_and_is_underlined() {
        let mut t = NoteText::default();
        t.insert("吃麵");
        t.left();
        t.set_comp("ㄌㄚ");
        let (line, comp, caret) = t.display();
        assert_eq!(line, "吃ㄌㄚ麵");
        let comp = comp.expect("composing");
        assert_eq!((comp.startPosition, comp.length), (1, 2));
        assert_eq!(caret, 3);
    }

    #[test]
    fn stops_at_the_length_limit_and_drops_control_characters() {
        let mut t = NoteText::default();
        t.insert(&format!("a\tb{}", "字".repeat(40)));
        let line = t.display().0;
        assert!(line.starts_with("ab"));
        assert_eq!(line.chars().count(), MAX_CHARS);
    }
}
