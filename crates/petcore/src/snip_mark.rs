//! 截圖的標註：矩形、橢圓、直線、箭頭、畫筆、螢光筆、馬賽克、模糊、聚光燈、放大鏡、步驟編號、文字；
//! 顏色與粗細；復原、重做。
//! 座標都是拍下來那張圖的實體像素（跟框選一樣），畫的時候只露出框選的那塊。
//!
//! 選了工具之後在框裡拖曳就是畫（框不能再拉）；再點一次同一個工具或按右鍵放下工具，回到調整框。
//! 按著 Shift：框、圈、馬賽克、模糊、聚光燈、放大鏡是正方形、正圓；直線、箭頭鎖在 45 度的倍數；
//! 畫筆、螢光筆按著的那段畫成直線。
//! 聚光燈：框起來的地方以外整片變暗（好幾個框共用同一片暗，標註畫在暗的上面）。
//! 放大鏡：拉出一個圓，裡面是圓心附近放大的樣子。步驟編號：點一下放一個 1、2、3…（拖著可以挪位置）。
//! 文字：點一下開始打（輸入法組字中的字畫在原地），Enter、Esc 或點別的地方打完；只有一行。
//!
//! 剛畫好的標註直接是選著的；之前畫的點一下選起來（游標停上去先圍一圈虛線）。
//! 選著的：拖著搬、Delete 刪、點粗細、顏色（文字還有樣子）就改它；
//! 框形的（框、圈、馬賽克、模糊、聚光燈、放大鏡）四角四邊有拉點，拖著改寬高。
//! Esc、右鍵、點別處放開（在別處按下去就是畫下一筆）。在文字上連點兩下回去改字。
//! 馬賽克的格子、模糊的程度不分三段，用數字調（工具列的「− 滑桿 + 數字」）；這兩個可以是方的或橢圓的。
//! 沒拿工具時什麼標註都選得到；拿著工具時只選得到同一個工具畫的（拿箭頭從框邊開始畫不會抓到框），
//! 筆和螢光筆不選（筆畫很密，一選就畫不下去）；按著 Ctrl 不選，直接在上面畫。
//! 搬、刪、改跟畫一樣可以復原（復原記的是整份標註的前一個樣子）。
//!
//! 規則不碰視窗，可以直接測；怎麼畫在 `snip_paint`。

use std::collections::HashMap;
use std::ops::RangeInclusive;

use petkit::config::Area;

use crate::snip::Grip;
use crate::snip_io::Image;
use crate::text_line::TextLine;
use crate::theme::Rgba;

/// 工具列上的標註工具（由左到右）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Rect,
    Ellipse,
    Line,
    Arrow,
    Pen,
    Marker,
    Mosaic,
    Blur,
    Spotlight,
    Magnify,
    Step,
    Text,
}

pub const KINDS: [Kind; 12] = [
    Kind::Rect,
    Kind::Ellipse,
    Kind::Line,
    Kind::Arrow,
    Kind::Pen,
    Kind::Marker,
    Kind::Mosaic,
    Kind::Blur,
    Kind::Spotlight,
    Kind::Magnify,
    Kind::Step,
    Kind::Text,
];

impl Kind {
    /// 有顏色可以選（馬賽克、模糊的顏色來自底下的畫面，聚光燈是變暗）。
    pub fn has_color(self) -> bool {
        !matches!(self, Kind::Mosaic | Kind::Blur | Kind::Spotlight)
    }

    /// 選好之後按這個字母換到這個工具（工具列浮出的提示也寫它）。
    pub fn key(self) -> char {
        match self {
            Kind::Rect => 'R',
            Kind::Ellipse => 'E',
            Kind::Line => 'L',
            Kind::Arrow => 'A',
            Kind::Pen => 'P',
            Kind::Marker => 'M',
            Kind::Mosaic => 'X',
            Kind::Blur => 'B',
            Kind::Spotlight => 'S',
            Kind::Magnify => 'G',
            Kind::Step => 'N',
            Kind::Text => 'T',
        }
    }

    /// 按鍵（虛擬鍵碼）對到的工具。字母的虛擬鍵碼就是大寫字母。
    pub fn for_key(vk: u16) -> Option<Kind> {
        KINDS.iter().copied().find(|k| k.key() as u16 == vk)
    }

    /// 馬賽克的格子、模糊的程度用數字調（實體像素），範圍是這個；其他工具分三段粗細。
    pub fn amount_range(self) -> Option<RangeInclusive<i32>> {
        match self {
            Kind::Mosaic => Some(MOSAIC_PX),
            Kind::Blur => Some(BLUR_PX),
            _ => None,
        }
    }

    /// 分三段粗細（`width_dip`）。
    pub fn has_sizes(self) -> bool {
        self.amount_range().is_none()
    }

    /// 第 `size` 段粗細的大小（DIP）：線寬、螢光筆寬、字級、編號的直徑；
    /// 聚光燈是暗的程度、放大鏡是倍數（不是 DIP，工具列的預覽拿來比大小）。
    pub fn width_dip(self, size: usize) -> f32 {
        match self {
            Kind::Rect | Kind::Ellipse | Kind::Line | Kind::Arrow | Kind::Pen => STROKE_DIP[size],
            Kind::Marker => MARKER_DIP[size],
            Kind::Mosaic | Kind::Blur => unreachable!("{self:?} is adjusted by amount, not sizes"),
            Kind::Spotlight => SPOTLIGHT_DIM[size],
            Kind::Magnify => MAGNIFY_ZOOM[size],
            Kind::Step => STEP_DIP[size],
            Kind::Text => TEXT_DIP[size],
        }
    }
}

const fn rgb(hex: u32) -> Rgba {
    Rgba {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a: 1.0,
    }
}

/// 標註的顏色：截圖上什麼底色都要有一個跳得出來的，不跟深淺色主題走。
const COLOR_COUNT: usize = 6;
pub const COLORS: [Rgba; COLOR_COUNT] = [
    rgb(0xE53935),
    rgb(0xFDD835),
    rgb(0x43A047),
    rgb(0x1E88E5),
    rgb(0x212121),
    rgb(0xFFFFFF),
];
/// 跟 `COLORS` 同順序（工具列滑過色塊浮出的名稱）。
pub const COLOR_NAMES: [&str; COLOR_COUNT] = ["紅", "黃", "綠", "藍", "黑", "白"];
/// `Style::color` 是這個 = 用自訂的顏色（`Style::custom`）。
pub const CUSTOM_COLOR: usize = COLOR_COUNT;
/// 粗細三段（小、中、大），各工具的實際大小（DIP，乘上螢幕縮放比例）。
pub const SIZES: usize = 3;
const STROKE_DIP: [f32; SIZES] = [2.0, 4.0, 7.0];
const MARKER_DIP: [f32; SIZES] = [10.0, 18.0, 28.0];
const TEXT_DIP: [f32; SIZES] = [16.0, 22.0, 32.0];
/// 馬賽克的格子邊長（實體像素）：小到還認得出輪廓，大到整片只剩幾塊顏色。格子至少 2（再小就跟原圖一樣）。
const MOSAIC_PX: RangeInclusive<i32> = 2..=64;
const MOSAIC_DEFAULT_PX: i32 = 10;
/// 模糊：先縮成這麼大一格的小圖、抹勻，再平滑地放大回去（格子越大越糊）。
/// 最小那格字還勉強認得出來，最大整片糊成色塊。
const BLUR_PX: RangeInclusive<i32> = 2..=48;
const BLUR_DEFAULT_PX: i32 = 10;
/// − / + 或滾輪一次調多少：現在的數字除以這個、無條件進位（大約一成五）。
/// 一次只跳 1 的話 12 變 13 肉眼看不出來，按了像沒反應；照比例跳，每一下都看得出變了。
const AMOUNT_STEP_EVERY: i32 = 6;
/// 模糊的小圖往框外多取幾格：邊緣跟外面接得起來，不會在框邊出現一圈深色。
const BLUR_PAD_CELLS: i32 = 2;
/// 小圖抹勻幾次（每次是 3×3 平均）。
const BLUR_PASSES: usize = 2;
/// 聚光燈框外面蓋上去的黑有多不透明。
pub const SPOTLIGHT_DIM: [f32; SIZES] = [0.35, 0.55, 0.75];
/// 放大鏡放大幾倍；外框的粗細（DIP）。
pub const MAGNIFY_ZOOM: [f32; SIZES] = [1.5, 2.0, 3.0];
const MAGNIFY_RIM_DIP: f32 = 3.0;
/// 步驟編號的圓的直徑。
const STEP_DIP: [f32; SIZES] = [22.0, 30.0, 40.0];
/// 螢光筆蓋上去的透明度：底下的字還看得到。
pub const MARKER_ALPHA: f32 = 0.4;
/// 拖不到這麼大的矩形、橢圓、箭頭、馬賽克當成手滑，不留。
const MIN_SHAPE_PX: f32 = 3.0;
/// 一段文字最多幾個字。
const TEXT_MAX_CHARS: usize = 100;
/// 文字標註的大概範圍（選取用，不量字型）：一個字多寬、一行多高，都是字級的幾倍。
const TEXT_WIDE_CHAR: f32 = 1.0;
const TEXT_NARROW_CHAR: f32 = 0.55;
const TEXT_LINE: f32 = 1.35;
/// 箭頭的頭：長度是線寬的幾倍再加多少、寬度是長度的幾倍。
const ARROW_HEAD_PER_WIDTH: f32 = 3.0;
const ARROW_HEAD_MIN_PX: f32 = 8.0;
const ARROW_HEAD_SPREAD: f32 = 0.6;

/// 文字的樣子：直接寫、選的顏色當底（字配深色或白色）、描一圈相反的顏色（什麼底上都讀得到）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextLook {
    #[default]
    Plain,
    Boxed,
    Outlined,
}

pub const TEXT_LOOKS: [TextLook; 3] = [TextLook::Plain, TextLook::Boxed, TextLook::Outlined];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    /// `COLORS` 的第幾個，或 `CUSTOM_COLOR`。
    pub color: usize,
    /// 小、中、大的第幾段。
    pub size: usize,
    /// 使用者自己挑的顏色（RGB）；還沒挑過是 `None`。
    pub custom: Option<[u8; 3]>,
    pub look: TextLook,
    /// 馬賽克的格子、模糊的程度（實體像素，`Kind::amount_range`）。
    pub mosaic: i32,
    pub blur: i32,
    /// 馬賽克、模糊畫成橢圓（不然是方的）。
    pub oval: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            color: 0,
            size: 1,
            custom: None,
            look: TextLook::Plain,
            mosaic: MOSAIC_DEFAULT_PX,
            blur: BLUR_DEFAULT_PX,
            oval: false,
        }
    }
}

impl Style {
    /// 這個工具用數字調的那個量（馬賽克、模糊）。
    pub fn amount(&self, kind: Kind) -> Option<i32> {
        match kind {
            Kind::Mosaic => Some(self.mosaic),
            Kind::Blur => Some(self.blur),
            _ => None,
        }
    }

    fn amount_mut(&mut self, kind: Kind) -> Option<&mut i32> {
        match kind {
            Kind::Mosaic => Some(&mut self.mosaic),
            Kind::Blur => Some(&mut self.blur),
            _ => None,
        }
    }

    /// 現在選的顏色。
    pub fn rgba(&self) -> Rgba {
        match (self.color, self.custom) {
            (CUSTOM_COLOR, Some([r, g, b])) => Rgba {
                r: f32::from(r) / 255.0,
                g: f32::from(g) / 255.0,
                b: f32::from(b) / 255.0,
                a: 1.0,
            },
            (i, _) => COLORS[i.min(COLOR_COUNT - 1)],
        }
    }
}

pub type Point = (f32, f32);

/// 馬賽克的一格：範圍（已經切到馬賽克的框裡）與那一格的平均顏色。
pub type Cell = (Area, (u8, u8, u8));

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Rect {
        a: Point,
        b: Point,
    },
    Ellipse {
        a: Point,
        b: Point,
    },
    Line {
        from: Point,
        to: Point,
    },
    Arrow {
        from: Point,
        to: Point,
    },
    /// 畫筆、螢光筆走過的點。
    Stroke {
        points: Vec<Point>,
        marker: bool,
    },
    /// `oval`：只留 `a`、`b` 框裡的橢圓那塊（格子照樣算整個框）。
    Mosaic {
        a: (i32, i32),
        b: (i32, i32),
        block: i32,
        cells: Vec<Cell>,
        oval: bool,
    },
    /// 只畫在 `a`、`b` 框起來的地方（`oval` 是框裡的橢圓）；`grid` 比框大一圈。
    Blur {
        a: (i32, i32),
        b: (i32, i32),
        block: i32,
        grid: Patch,
        oval: bool,
    },
    /// 顏色是蓋上去的黑（透明度 = 暗的程度）。
    Spotlight {
        a: Point,
        b: Point,
    },
    /// `patch` 是圓心附近原本的樣子（還沒放大）。
    Magnify {
        a: (i32, i32),
        b: (i32, i32),
        zoom: f32,
        patch: Patch,
    },
    /// 圓心與第幾號；線寬是直徑。
    Step {
        at: Point,
        n: u32,
    },
    Text {
        at: Point,
        text: String,
        look: TextLook,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub shape: Shape,
    pub color: Rgba,
    /// 線寬；文字是字的大小。
    pub width: f32,
}

/// 從拍下來的圖取的一小張，BGRA：一個像素是一格（`block`×`block`）。
/// 左上角那格是整張圖的第 (`left`, `top`) 格。模糊是每格抹勻後的顏色，放大鏡是原樣（`block` = 1）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Patch {
    pub left: i32,
    pub top: i32,
    pub cols: i32,
    pub rows: i32,
    pub block: i32,
    pub pixels: Vec<u8>,
}

/// 正在打的字：點下去的位置（字的左上角）與那一行。
#[derive(Debug, Clone, PartialEq)]
pub struct Typing {
    pub at: Point,
    pub line: TextLine,
    scale: f32,
    /// 回去改的那段字（`marks` 的第幾個）：打的時候先不畫它，打完換掉它。
    replaces: Option<usize>,
}

pub struct Annotator {
    pub tool: Option<Kind>,
    pub style: Style,
    marks: Vec<Mark>,
    /// 每次改動前的整份標註（復原一次拿回一份），與復原掉的（重做用）。
    past: Vec<Vec<Mark>>,
    future: Vec<Vec<Mark>>,
    drawing: Option<Mark>,
    /// 選起來的標註、游標停著的標註（`marks` 的第幾個）。
    selected: Option<usize>,
    hovered: Option<usize>,
    grab: Option<Grab>,
    /// 上一次用 − / + 調的是哪一塊、調完時 `past` 有多長：之後沒有別的改動又調同一塊，併成同一次改動。
    amount_edit: Option<(usize, usize)>,
    /// 畫筆按著 Shift 的那段直線從第幾個點拉出去（放開 Shift 就接著隨手畫）。
    straight_from: Option<usize>,
    typing: Option<Typing>,
}

impl Annotator {
    pub fn new(style: Style) -> Self {
        Self {
            tool: None,
            style,
            marks: Vec::new(),
            past: Vec::new(),
            future: Vec::new(),
            drawing: None,
            selected: None,
            hovered: None,
            grab: None,
            amount_edit: None,
            straight_from: None,
            typing: None,
        }
    }

    /// 要畫的標註：畫好的加上正在畫的。
    pub fn marks(&self) -> impl Iterator<Item = &Mark> {
        let hidden = self.typing.as_ref().and_then(|t| t.replaces);
        self.marks
            .iter()
            .enumerate()
            .filter(move |&(i, _)| Some(i) != hidden)
            .map(|(_, m)| m)
            .chain(&self.drawing)
    }

    pub fn typing(&self) -> Option<&Typing> {
        self.typing.as_ref()
    }

    /// 正在打字的話，字的顏色、大小、樣子（跟著現在選的走：打到一半換顏色也算數）。
    pub fn typing_style(&self) -> Option<(Rgba, f32, TextLook)> {
        self.typing.as_ref().map(|t| {
            (
                self.style.rgba(),
                Kind::Text.width_dip(self.style.size) * t.scale,
                self.style.look,
            )
        })
    }

    pub fn drawing(&self) -> bool {
        self.drawing.is_some()
    }

    /// 什麼都沒畫：輸出時直接切原圖。
    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
            && self.drawing.is_none()
            && self.typing.as_ref().is_none_or(|t| t.line.is_empty())
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty() || self.typing.is_some()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    /// 點工具列上的標註工具：同一個再點一次是放下。
    pub fn pick(&mut self, kind: Kind) {
        self.finish_text();
        self.selected = None;
        self.tool = if self.tool == Some(kind) {
            None
        } else {
            Some(kind)
        };
    }

    /// 右鍵：打字中是打完，選著標註是放開，拿著工具是放下；都不是回傳 `false`（交給框選）。
    pub fn back(&mut self) -> bool {
        if self.typing.is_some() {
            self.finish_text();
        } else if self.selected.is_some() {
            self.selected = None;
        } else if self.tool.is_some() {
            self.tool = None;
        } else {
            return false;
        }
        true
    }

    pub fn down(&mut self, (x, y): Point, scale: f32) {
        self.finish_text();
        self.selected = None;
        self.straight_from = None;
        let Some(kind) = self.tool else {
            return;
        };
        let color = if kind == Kind::Spotlight {
            BLACK
        } else {
            self.style.rgba()
        };
        let p = (x, y);
        let at = (x as i32, y as i32);
        let shape = match kind {
            Kind::Rect => Shape::Rect { a: p, b: p },
            Kind::Ellipse => Shape::Ellipse { a: p, b: p },
            Kind::Line => Shape::Line { from: p, to: p },
            Kind::Arrow => Shape::Arrow { from: p, to: p },
            Kind::Pen | Kind::Marker => Shape::Stroke {
                points: vec![p],
                marker: kind == Kind::Marker,
            },
            Kind::Mosaic => Shape::Mosaic {
                a: at,
                b: at,
                block: 0,
                cells: Vec::new(),
                oval: self.style.oval,
            },
            Kind::Blur => Shape::Blur {
                a: at,
                b: at,
                block: 0,
                grid: Patch::default(),
                oval: self.style.oval,
            },
            Kind::Spotlight => Shape::Spotlight { a: p, b: p },
            Kind::Magnify => Shape::Magnify {
                a: at,
                b: at,
                zoom: 0.0,
                patch: Patch::default(),
            },
            Kind::Step => {
                let placed = self
                    .marks
                    .iter()
                    .filter(|m| matches!(m.shape, Shape::Step { .. }))
                    .count();
                Shape::Step {
                    at: p,
                    n: placed as u32 + 1,
                }
            }
            Kind::Text => {
                self.typing = Some(Typing {
                    at: p,
                    line: TextLine::new(TEXT_MAX_CHARS),
                    scale,
                    replaces: None,
                });
                return;
            }
        };
        let width = if kind == Kind::Magnify {
            MAGNIFY_RIM_DIP * scale
        } else {
            0.0
        };
        let mut m = Mark {
            shape,
            color,
            width,
        };
        m.set_size(self.style.size, scale);
        if let Some(v) = self.style.amount(kind) {
            m.set_amount(v);
        }
        self.drawing = Some(m);
    }

    /// 拖到 `p`；`shift` = 按著 Shift（見檔頭）。
    pub fn moved(&mut self, p: Point, shift: bool) {
        let Some(m) = self.drawing.as_mut() else {
            return;
        };
        match &mut m.shape {
            Shape::Rect { a, b } | Shape::Ellipse { a, b } | Shape::Spotlight { a, b } => {
                *b = if shift { square(*a, p) } else { p };
            }
            Shape::Step { at, .. } => *at = p,
            Shape::Arrow { from, to } | Shape::Line { from, to } => {
                *to = if shift { snap_45(*from, p) } else { p };
            }
            Shape::Stroke { points, .. } if shift => {
                let from = *self.straight_from.get_or_insert(points.len() - 1);
                points.truncate(from + 1);
                let end = snap_45(points[from], p);
                points.push(end);
            }
            Shape::Stroke { points, .. } => {
                self.straight_from = None;
                let last = *points.last().expect("starts with one point");
                if (p.0 - last.0).abs() >= 1.0 || (p.1 - last.1).abs() >= 1.0 {
                    points.push(p);
                }
            }
            Shape::Mosaic { a, b, .. } | Shape::Blur { a, b, .. } | Shape::Magnify { a, b, .. } => {
                let start = (a.0 as f32, a.1 as f32);
                let end = if shift { square(start, p) } else { p };
                *b = (end.0 as i32, end.1 as i32);
            }
            Shape::Text { .. } => {}
        }
    }

    /// 放開：夠大的留下來（畫筆點一下也算，是一個點）。
    pub fn up(&mut self, p: Point, shift: bool) {
        self.moved(p, shift);
        let Some(m) = self.drawing.take() else {
            return;
        };
        let big = |a: Point, b: Point| {
            (a.0 - b.0).abs() >= MIN_SHAPE_PX && (a.1 - b.1).abs() >= MIN_SHAPE_PX
        };
        let keep = match &m.shape {
            Shape::Rect { a, b } | Shape::Ellipse { a, b } | Shape::Spotlight { a, b } => {
                big(*a, *b)
            }
            Shape::Arrow { from, to } | Shape::Line { from, to } => {
                length(*from, *to) >= MIN_SHAPE_PX
            }
            Shape::Mosaic { a, b, .. } | Shape::Blur { a, b, .. } | Shape::Magnify { a, b, .. } => {
                big((a.0 as f32, a.1 as f32), (b.0 as f32, b.1 as f32))
            }
            Shape::Stroke { .. } | Shape::Text { .. } | Shape::Step { .. } => true,
        };
        if keep {
            self.add(m);
        }
    }

    /// 正在拉（或正在搬）的馬賽克、模糊、放大鏡照新的位置重算。
    pub fn refresh_mosaic(&mut self, image: &Image, cache: &mut MosaicCache) {
        if let Some(m) = self.drawing.as_mut() {
            refresh(&mut m.shape, image, cache);
        }
        if self.grab.is_some()
            && let Some(m) = self.selected.and_then(|i| self.marks.get_mut(i))
        {
            refresh(&mut m.shape, image, cache);
        }
    }

    /// 在 `p` 按下：點到選得到的標註（見檔頭）就選起來、準備搬，回傳 `true`；沒點到就放開選取。
    /// `slack` 是線條外面還算點到的距離。
    pub fn grab_at(&mut self, p: Point, slack: f32) -> bool {
        self.finish_text();
        self.selected = self.mark_at(p, slack);
        if self.selected.is_some() {
            self.grab = Some(Grab {
                from: p,
                grip: Grip::Move,
                before: self.marks.clone(),
            });
        }
        self.selected.is_some()
    }

    /// 選著的框形標註四角四邊的拉點中心：在選取的虛線框上（範圍往外 `pad`）。不是框形的沒有拉點。
    pub fn grips(&self, pad: f32) -> Vec<(Grip, Point)> {
        let Some(m) = self.selected_mark().filter(|m| m.shape.is_box()) else {
            return Vec::new();
        };
        let ((l, t), (r, b)) = bounds(m);
        let (l, t, r, b) = (l - pad, t - pad, r + pad, b + pad);
        let (cx, cy) = ((l + r) / 2.0, (t + b) / 2.0);
        vec![
            (Grip::NW, (l, t)),
            (Grip::N, (cx, t)),
            (Grip::NE, (r, t)),
            (Grip::W, (l, cy)),
            (Grip::E, (r, cy)),
            (Grip::SW, (l, b)),
            (Grip::S, (cx, b)),
            (Grip::SE, (r, b)),
        ]
    }

    /// `p` 在哪個拉點上（離中心 `reach` 內）；`pad` 同 `grips`。
    pub fn grip_at(&self, p: Point, pad: f32, reach: f32) -> Option<Grip> {
        self.grips(pad)
            .into_iter()
            .find(|(_, c)| (p.0 - c.0).abs() <= reach && (p.1 - c.1).abs() <= reach)
            .map(|(g, _)| g)
    }

    /// 在選著的標註的拉點上按下：開始拉它的寬高（跟搬一樣，放開時真的變了才算一次改動）。
    pub fn grab_grip(&mut self, grip: Grip, p: Point) {
        if self.selected.is_some() {
            self.grab = Some(Grab {
                from: p,
                grip,
                before: self.marks.clone(),
            });
        }
    }

    /// 正在拉的拉點（游標換成那個方向的箭頭）；整個搬不算。
    pub fn grabbed_grip(&self) -> Option<Grip> {
        self.grab
            .as_ref()
            .map(|g| g.grip)
            .filter(|&g| g != Grip::Move)
    }

    /// `p` 底下最上面那個選得到的標註（見檔頭；游標變成可以搬的樣子）。
    pub fn mark_at(&self, p: Point, slack: f32) -> Option<usize> {
        // 聚光燈不管先後都墊在最底下畫（`snip_paint`），所以最後才找。
        let spot = |m: &Mark| matches!(m.shape, Shape::Spotlight { .. });
        let found = |want_spot: bool| {
            self.marks
                .iter()
                .rposition(|m| spot(m) == want_spot && self.grabbable(m) && hit(m, p, slack))
        };
        found(false).or_else(|| found(true))
    }

    /// 拿著的工具選得到這個標註嗎（見檔頭）。
    fn grabbable(&self, m: &Mark) -> bool {
        match self.tool {
            None => true,
            Some(Kind::Pen | Kind::Marker) => false,
            Some(k) => m.kind() == k,
        }
    }

    /// 游標停在哪個標註上（`mark_at` 找到的）：外面圍一圈淡一點的虛線。
    pub fn hover(&mut self, i: Option<usize>) {
        self.hovered = i;
    }

    pub fn hovering(&self) -> bool {
        self.hovered.is_some()
    }

    /// 游標停著的標註的範圍；就是選著的那個時不另外畫。
    pub fn hovered_bounds(&self) -> Option<(Point, Point)> {
        self.hovered
            .filter(|&i| Some(i) != self.selected)
            .and_then(|i| self.marks.get(i))
            .map(bounds)
    }

    /// 在 `p` 連點兩下：是文字（選得到的）就回去改，回傳 `true`。字的顏色、大小、樣子換成那段字的，
    /// 打完換掉它（算一次改動）；打到一半復原就原樣留著。`scale` 是那裡的螢幕縮放比例。
    pub fn edit_text_at(&mut self, p: Point, slack: f32, scale: f32) -> bool {
        self.finish_text();
        let Some(i) = self.mark_at(p, slack) else {
            return false;
        };
        let m = &self.marks[i];
        let Shape::Text { at, text, look } = &m.shape else {
            return false;
        };
        let shown = self.shown_style_of(m, scale);
        self.style.size = shown.size;
        self.style.look = *look;
        match shown.color {
            Some(c) => self.style.color = c,
            None => {
                let byte = |v: f32| (v * 255.0).round() as u8;
                self.style.custom = Some([byte(m.color.r), byte(m.color.g), byte(m.color.b)]);
                self.style.color = CUSTOM_COLOR;
            }
        }
        let mut line = TextLine::new(TEXT_MAX_CHARS);
        line.insert(text);
        self.typing = Some(Typing {
            at: *at,
            line,
            scale,
            replaces: Some(i),
        });
        self.selected = None;
        self.grab = None;
        true
    }

    pub fn grabbing(&self) -> bool {
        self.grab.is_some()
    }

    /// 搬（或拉拉點）到 `p`：從按下去的點算總位移。
    pub fn drag_to(&mut self, p: Point) {
        let (Some(g), Some(i)) = (&self.grab, self.selected) else {
            return;
        };
        let mut moved = g.before[i].clone();
        let (dx, dy) = (p.0 - g.from.0, p.1 - g.from.1);
        match g.grip {
            Grip::Move => moved.shape.offset(dx, dy),
            grip => moved.shape.resize(grip, dx, dy),
        }
        self.marks[i] = moved;
    }

    /// 放開：真的搬了（拉了）才記一次改動。
    pub fn release(&mut self) {
        if let Some(g) = self.grab.take()
            && g.before != self.marks
        {
            self.past.push(g.before);
            self.future.clear();
        }
    }

    /// 工具列「− 數字 +」的數字：選著的馬賽克、模糊照它本身，不然照現在的樣式。別的工具沒有。
    pub fn amount(&self) -> Option<i32> {
        let kind = self.style_kind()?;
        match self.selected_mark() {
            Some(m) if m.kind() == kind => m.amount(),
            _ => self.style.amount(kind),
        }
    }

    /// 點了 − / +（或在數字、滑桿上滾滾輪）：調一格（數字越大一格跳越多，見 `AMOUNT_STEP_EVERY`）。
    pub fn step_amount(&mut self, up: bool, image: &Image, cache: &mut MosaicCache) {
        let Some(now) = self.amount() else {
            return;
        };
        let step = (now + AMOUNT_STEP_EVERY - 1) / AMOUNT_STEP_EVERY;
        let next = if up { now + step } else { now - step };
        self.set_amount_to(next, image, cache);
    }

    /// 調成 `v`（超出範圍的夾回來；拖滑桿直接給值），選著的那塊跟著重算。
    /// 連著調同一塊只算一次改動：滾了十格、拖了一路，復原一次就回到調之前。
    pub fn set_amount_to(&mut self, v: i32, image: &Image, cache: &mut MosaicCache) {
        let Some(kind) = self.style_kind() else {
            return;
        };
        let Some(range) = kind.amount_range() else {
            return;
        };
        let next = v.clamp(*range.start(), *range.end());
        if let Some(v) = self.style.amount_mut(kind) {
            *v = next;
        }
        let Some(i) = self.selected.filter(|&i| self.marks[i].kind() == kind) else {
            return;
        };
        let mut m = self.marks[i].clone();
        m.set_amount(next);
        refresh(&mut m.shape, image, cache);
        if m == self.marks[i] {
            return;
        }
        if self.amount_edit == Some((i, self.past.len())) {
            self.marks[i] = m;
        } else {
            self.change(|marks| marks[i] = m);
            self.amount_edit = Some((i, self.past.len()));
        }
    }

    /// 選起來的標註的範圍（畫虛線框）。
    pub fn selected_bounds(&self) -> Option<(Point, Point)> {
        self.selected.and_then(|i| self.marks.get(i)).map(bounds)
    }

    pub fn has_selection(&self) -> bool {
        self.selected.is_some()
    }

    pub fn deselect(&mut self) {
        self.selected = None;
    }

    pub fn delete_selected(&mut self) {
        if let Some(i) = self.selected.take() {
            self.change(|marks| {
                marks.remove(i);
            });
        }
    }

    /// 工具列第二排給哪種標註的選項：拿著的工具；沒拿就是選起來的標註。
    pub fn style_kind(&self) -> Option<Kind> {
        self.tool.or_else(|| self.selected_mark().map(Mark::kind))
    }

    fn selected_mark(&self) -> Option<&Mark> {
        self.selected.and_then(|i| self.marks.get(i))
    }

    /// 工具列第二排亮哪幾格：選著標註時照它本身（粗細用 `scale` 換算回第幾段），不然照現在的樣式。
    pub fn shown_style(&self, scale: f32) -> Shown {
        match self.selected_mark() {
            Some(m) => self.shown_style_of(m, scale),
            None => Shown {
                size: self.style.size,
                color: Some(self.style.color),
                look: self.style.look,
                oval: self.style.oval,
            },
        }
    }

    fn shown_style_of(&self, m: &Mark, scale: f32) -> Shown {
        let custom = Style {
            color: CUSTOM_COLOR,
            ..self.style
        };
        let color = COLORS
            .iter()
            .position(|&c| c == m.color)
            .or((self.style.custom.is_some() && custom.rgba() == m.color).then_some(CUSTOM_COLOR));
        let look = match &m.shape {
            Shape::Text { look, .. } => *look,
            _ => self.style.look,
        };
        let oval = match &m.shape {
            Shape::Mosaic { oval, .. } | Shape::Blur { oval, .. } => *oval,
            _ => self.style.oval,
        };
        Shown {
            size: m.size_index(scale),
            color,
            look,
            oval,
        }
    }

    /// 點了顏色：選著的標註跟著換（馬賽克、模糊、聚光燈沒有顏色，不動）。
    pub fn recolor_selected(&mut self) {
        let color = self.style.rgba();
        self.edit_selected(|m| {
            if m.kind().has_color() {
                m.color = color;
            }
        });
    }

    /// 點了文字的樣子：選著的是文字就跟著換。
    pub fn relook_selected(&mut self) {
        let look = self.style.look;
        self.edit_selected(|m| {
            if let Shape::Text { look: l, .. } = &mut m.shape {
                *l = look;
            }
        });
    }

    /// 點了方的／橢圓：選著的是馬賽克、模糊就跟著換。
    pub fn reshape_selected(&mut self) {
        let oval = self.style.oval;
        self.edit_selected(|m| {
            if let Shape::Mosaic { oval: o, .. } | Shape::Blur { oval: o, .. } = &mut m.shape {
                *o = oval;
            }
        });
    }

    /// 點了粗細：選著的標註換成那一段（`scale` 是它所在螢幕的縮放比例），馬賽克、模糊、放大鏡重算內容。
    pub fn resize_selected(&mut self, scale: f32, image: &Image, cache: &mut MosaicCache) {
        let size = self.style.size;
        self.edit_selected(|m| {
            m.set_size(size, scale);
            refresh(&mut m.shape, image, cache);
        });
    }

    /// 改選著的標註；真的變了才記一次改動。
    fn edit_selected(&mut self, f: impl FnOnce(&mut Mark)) {
        let Some(i) = self.selected else {
            return;
        };
        let mut m = self.marks[i].clone();
        f(&mut m);
        if m != self.marks[i] {
            self.change(|marks| marks[i] = m);
        }
    }

    /// 改動一次（記下改之前的樣子，重做的清掉）。
    fn change(&mut self, f: impl FnOnce(&mut Vec<Mark>)) {
        self.past.push(self.marks.clone());
        self.future.clear();
        self.hovered = None;
        f(&mut self.marks);
    }

    pub fn insert(&mut self, s: &str) {
        if let Some(t) = self.typing.as_mut() {
            t.line.insert(s);
        }
    }

    pub fn set_comp(&mut self, s: &str) {
        if let Some(t) = self.typing.as_mut() {
            t.line.set_comp(s);
        }
    }

    /// 打字中的按鍵（字本身從 WM_CHAR 進來）：Enter、Esc 打完。
    pub fn text_key(&mut self, vk: u16) {
        let Some(t) = self.typing.as_mut() else {
            return;
        };
        match vk {
            VK_BACK => {
                t.line.backspace();
            }
            VK_DELETE => t.line.delete(),
            VK_LEFT => t.line.left(),
            VK_RIGHT => t.line.right(),
            VK_HOME => t.line.home(),
            VK_END => t.line.end(),
            VK_RETURN | VK_ESCAPE => self.finish_text(),
            _ => {}
        }
    }

    /// 打完：有字就變成一個標註。
    pub fn finish_text(&mut self) {
        let Some(mut t) = self.typing.take() else {
            return;
        };
        t.line.set_comp("");
        let text = t.line.take();
        let empty = text.is_empty();
        let mut mark = Mark {
            shape: Shape::Text {
                at: t.at,
                text,
                look: self.style.look,
            },
            color: self.style.rgba(),
            width: 0.0,
        };
        mark.set_size(self.style.size, t.scale);
        match t.replaces {
            // 改字時刪光：那段字整個拿掉。
            Some(i) if empty => self.change(|marks| {
                marks.remove(i);
            }),
            Some(i) if mark != self.marks[i] => self.change(|marks| marks[i] = mark),
            Some(_) => {}
            None if empty => {}
            None => self.add(mark),
        }
    }

    /// 復原：打到一半的字整段不要；不然回到上一次改動之前。
    pub fn undo(&mut self) {
        if self.typing.take().is_some() {
            return;
        }
        self.selected = None;
        self.hovered = None;
        self.amount_edit = None;
        if let Some(prev) = self.past.pop() {
            self.future.push(std::mem::replace(&mut self.marks, prev));
        }
    }

    pub fn redo(&mut self) {
        self.finish_text();
        self.selected = None;
        self.hovered = None;
        self.amount_edit = None;
        if let Some(next) = self.future.pop() {
            self.past.push(std::mem::replace(&mut self.marks, next));
        }
    }

    /// 要輸出了：打到一半的字算數，拖到一半的不算。
    pub fn finish(&mut self) {
        self.finish_text();
        self.drawing = None;
    }

    /// 畫好一筆：留下來並選著它，工具列第二排、拉點馬上對著它（不用再點一下才能調）。
    fn add(&mut self, m: Mark) {
        self.change(|marks| marks.push(m));
        self.selected = Some(self.marks.len() - 1);
    }
}

/// 正在搬或拉寬高：按下去的點、抓著哪裡（`Grip::Move` 是整個搬）與按下去之前的整份標註
/// （照總位移重算，不會越搬越歪；放開時沒動就不算一次改動）。
struct Grab {
    from: Point,
    grip: Grip,
    before: Vec<Mark>,
}

/// 工具列第二排亮哪幾格（`Annotator::shown_style`）。標註的顏色不在色塊裡是 `None`，一格都不亮。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    pub size: usize,
    pub color: Option<usize>,
    pub look: TextLook,
    /// 馬賽克、模糊是橢圓的。
    pub oval: bool,
}

/// 聚光燈的顏色：黑色，暗的程度在透明度（`Mark::set_size`）。
const BLACK: Rgba = Rgba {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.0,
};

impl Mark {
    /// 粗細那一格對應的量，跟 `Kind::width_dip` 同單位。
    fn size_value(&self, scale: f32) -> f32 {
        match &self.shape {
            Shape::Spotlight { .. } => self.color.a,
            Shape::Magnify { zoom, .. } => *zoom,
            _ => self.width / scale,
        }
    }

    /// 換成第 `size` 段（`scale` 是螢幕縮放比例）。放大鏡換完要重算內容。馬賽克、模糊不分段（`set_amount`）。
    fn set_size(&mut self, size: usize, scale: f32) {
        if !self.kind().has_sizes() {
            return;
        }
        let v = self.kind().width_dip(size);
        match &mut self.shape {
            Shape::Spotlight { .. } => self.color.a = v,
            Shape::Magnify { zoom, .. } => *zoom = v,
            _ => self.width = v * scale,
        }
    }

    /// 馬賽克的格子、模糊的程度（實體像素）。換完要重算內容。
    fn amount(&self) -> Option<i32> {
        match &self.shape {
            Shape::Mosaic { block, .. } | Shape::Blur { block, .. } => Some(*block),
            _ => None,
        }
    }

    fn set_amount(&mut self, v: i32) {
        if let Shape::Mosaic { block, .. } | Shape::Blur { block, .. } = &mut self.shape {
            *block = v;
        }
    }

    /// 是第幾段粗細（最接近的那段）。馬賽克、模糊不分段，回第 0 段（工具列不顯示粗細）。
    fn size_index(&self, scale: f32) -> usize {
        if !self.kind().has_sizes() {
            return 0;
        }
        let have = self.size_value(scale);
        let off = |i: usize| (self.kind().width_dip(i) - have).abs();
        (0..SIZES)
            .min_by(|&a, &b| off(a).total_cmp(&off(b)))
            .unwrap_or(0)
    }

    /// 是哪個工具畫的（顏色能不能換）。
    fn kind(&self) -> Kind {
        match &self.shape {
            Shape::Rect { .. } => Kind::Rect,
            Shape::Ellipse { .. } => Kind::Ellipse,
            Shape::Line { .. } => Kind::Line,
            Shape::Arrow { .. } => Kind::Arrow,
            Shape::Stroke { marker: true, .. } => Kind::Marker,
            Shape::Stroke { .. } => Kind::Pen,
            Shape::Mosaic { .. } => Kind::Mosaic,
            Shape::Blur { .. } => Kind::Blur,
            Shape::Spotlight { .. } => Kind::Spotlight,
            Shape::Magnify { .. } => Kind::Magnify,
            Shape::Step { .. } => Kind::Step,
            Shape::Text { .. } => Kind::Text,
        }
    }
}

impl Shape {
    /// 整個挪 (`dx`, `dy`)；整數座標的（馬賽克、模糊、放大鏡）四捨五入，搬完要重算內容。
    fn offset(&mut self, dx: f32, dy: f32) {
        let f = |p: &mut Point| *p = (p.0 + dx, p.1 + dy);
        let (ix, iy) = (dx.round() as i32, dy.round() as i32);
        let i = |p: &mut (i32, i32)| *p = (p.0 + ix, p.1 + iy);
        match self {
            Shape::Rect { a, b } | Shape::Ellipse { a, b } | Shape::Spotlight { a, b } => {
                f(a);
                f(b);
            }
            Shape::Line { from, to } | Shape::Arrow { from, to } => {
                f(from);
                f(to);
            }
            Shape::Stroke { points, .. } => points.iter_mut().for_each(f),
            Shape::Mosaic { a, b, .. } | Shape::Blur { a, b, .. } | Shape::Magnify { a, b, .. } => {
                i(a);
                i(b);
            }
            Shape::Step { at, .. } | Shape::Text { at, .. } => f(at),
        }
    }

    /// 框形的（有四角四邊可以拉）：框、圈、馬賽克、模糊、聚光燈、放大鏡。
    fn is_box(&self) -> bool {
        matches!(
            self,
            Shape::Rect { .. }
                | Shape::Ellipse { .. }
                | Shape::Spotlight { .. }
                | Shape::Mosaic { .. }
                | Shape::Blur { .. }
                | Shape::Magnify { .. }
        )
    }

    /// 拉 `grip` 動到的那幾條邊 (`dx`, `dy`)：拉到離對邊 `MIN_SHAPE_PX` 就停（不翻過去）。
    /// 整數座標的（馬賽克、模糊、放大鏡）四捨五入，拉完要重算內容。
    fn resize(&mut self, grip: Grip, dx: f32, dy: f32) {
        let (gl, gt, gr, gb) = grip.edges();
        let fit = |a: Point, b: Point| {
            let (mut l, mut t, mut r, mut bt) =
                (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1));
            if gl {
                l = (l + dx).min(r - MIN_SHAPE_PX);
            }
            if gr {
                r = (r + dx).max(l + MIN_SHAPE_PX);
            }
            if gt {
                t = (t + dy).min(bt - MIN_SHAPE_PX);
            }
            if gb {
                bt = (bt + dy).max(t + MIN_SHAPE_PX);
            }
            ((l, t), (r, bt))
        };
        match self {
            Shape::Rect { a, b } | Shape::Ellipse { a, b } | Shape::Spotlight { a, b } => {
                (*a, *b) = fit(*a, *b);
            }
            Shape::Mosaic { a, b, .. } | Shape::Blur { a, b, .. } | Shape::Magnify { a, b, .. } => {
                let float = |p: (i32, i32)| (p.0 as f32, p.1 as f32);
                let int = |p: Point| (p.0.round() as i32, p.1.round() as i32);
                let (na, nb) = fit(float(*a), float(*b));
                (*a, *b) = (int(na), int(nb));
            }
            _ => {}
        }
    }
}

/// 馬賽克、模糊、放大鏡照現在的位置重算內容。
fn refresh(shape: &mut Shape, image: &Image, cache: &mut MosaicCache) {
    match shape {
        Shape::Mosaic {
            a, b, block, cells, ..
        } => {
            *cells = cache.cells(image, &Area::from_corners(*a, *b), *block);
        }
        Shape::Blur {
            a, b, block, grid, ..
        } => {
            *grid = cache.blur(image, &Area::from_corners(*a, *b), *block);
        }
        Shape::Magnify { a, b, zoom, patch } => {
            *patch = magnify_patch(image, &Area::from_corners(*a, *b), *zoom);
        }
        _ => {}
    }
}

/// 標註佔的範圍（左上、右下），含線寬的一半。文字是估的（不量字型）。
fn bounds(m: &Mark) -> (Point, Point) {
    let pad = m.width / 2.0;
    let around = |ps: &mut dyn Iterator<Item = Point>| {
        let (mut l, mut t, mut r, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (x, y) in ps {
            (l, t, r, b) = (l.min(x), t.min(y), r.max(x), b.max(y));
        }
        ((l - pad, t - pad), (r + pad, b + pad))
    };
    let int = |p: (i32, i32)| (p.0 as f32, p.1 as f32);
    match &m.shape {
        Shape::Rect { a, b } | Shape::Ellipse { a, b } | Shape::Spotlight { a, b } => {
            around(&mut [*a, *b].into_iter())
        }
        Shape::Line { from, to } | Shape::Arrow { from, to } => {
            around(&mut [*from, *to].into_iter())
        }
        Shape::Stroke { points, .. } => around(&mut points.iter().copied()),
        Shape::Mosaic { a, b, .. } | Shape::Blur { a, b, .. } | Shape::Magnify { a, b, .. } => {
            around(&mut [int(*a), int(*b)].into_iter())
        }
        Shape::Step { at, .. } => around(&mut [*at].into_iter()),
        Shape::Text { at, text, .. } => {
            let size = m.width;
            let wide: f32 = text
                .chars()
                .map(|c| {
                    if c.is_ascii() {
                        TEXT_NARROW_CHAR
                    } else {
                        TEXT_WIDE_CHAR
                    }
                })
                .sum();
            (*at, (at.0 + wide * size, at.1 + TEXT_LINE * size))
        }
    }
}

/// `p` 有沒有點到這個標註：線條要點在線上（`slack` 內），填滿的（字、編號、馬賽克…）點在裡面就算。
fn hit(m: &Mark, p: Point, slack: f32) -> bool {
    let reach = m.width / 2.0 + slack;
    let inside = |(a, b): (Point, Point)| {
        p.0 >= a.0.min(b.0) && p.0 <= a.0.max(b.0) && p.1 >= a.1.min(b.1) && p.1 <= a.1.max(b.1)
    };
    match &m.shape {
        Shape::Rect { a, b } => {
            let (l, t, r, bt) = (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1));
            let outer = inside(((l - reach, t - reach), (r + reach, bt + reach)));
            let inner = r - l > 2.0 * reach
                && bt - t > 2.0 * reach
                && inside(((l + reach, t + reach), (r - reach, bt - reach)));
            outer && !inner
        }
        Shape::Ellipse { a, b } => {
            let (cx, cy) = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            let (rx, ry) = (((b.0 - a.0) / 2.0).abs(), ((b.1 - a.1) / 2.0).abs());
            if rx < f32::EPSILON || ry < f32::EPSILON {
                return false;
            }
            let d = (((p.0 - cx) / rx).powi(2) + ((p.1 - cy) / ry).powi(2)).sqrt();
            (d - 1.0).abs() * rx.min(ry) <= reach
        }
        Shape::Line { from, to } | Shape::Arrow { from, to } => {
            segment_distance(p, *from, *to) <= reach
        }
        Shape::Stroke { points, .. } => match points.as_slice() {
            [only] => length(p, *only) <= reach,
            ps => ps
                .windows(2)
                .any(|w| segment_distance(p, w[0], w[1]) <= reach),
        },
        Shape::Step { at, .. } => length(p, *at) <= reach,
        Shape::Mosaic {
            a, b, oval: true, ..
        }
        | Shape::Blur {
            a, b, oval: true, ..
        } => {
            let (a, b) = ((a.0 as f32, a.1 as f32), (b.0 as f32, b.1 as f32));
            let (cx, cy) = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            let (rx, ry) = (((b.0 - a.0) / 2.0).abs(), ((b.1 - a.1) / 2.0).abs());
            rx > f32::EPSILON
                && ry > f32::EPSILON
                && ((p.0 - cx) / rx).powi(2) + ((p.1 - cy) / ry).powi(2) <= 1.0
        }
        _ => inside(bounds(m)),
    }
}

fn segment_distance(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    if len2 < f32::EPSILON {
        return length(p, a);
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0);
    length(p, (a.0 + t * dx, a.1 + t * dy))
}

const VK_BACK: u16 = 0x08;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_RIGHT: u16 = 0x27;
const VK_DELETE: u16 = 0x2E;

fn length(a: Point, b: Point) -> f32 {
    ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt()
}

/// 放大鏡要放大的那一小塊：圓心附近、圓的大小除以倍數，四周多取一格（平滑放大時邊緣才接得上）。
fn magnify_patch(image: &Image, lens: &Area, zoom: f32) -> Patch {
    let (cx, cy) = (
        (lens.left + lens.right) as f32 / 2.0,
        (lens.top + lens.bottom) as f32 / 2.0,
    );
    let (hw, hh) = (
        (lens.right - lens.left) as f32 / 2.0 / zoom,
        (lens.bottom - lens.top) as f32 / 2.0 / zoom,
    );
    let src = Area {
        left: (cx - hw).floor() as i32 - 1,
        top: (cy - hh).floor() as i32 - 1,
        right: (cx + hw).ceil() as i32 + 1,
        bottom: (cy + hh).ceil() as i32 + 1,
    };
    let crop = image.crop(&src);
    Patch {
        left: src.left.clamp(0, image.width),
        top: src.top.clamp(0, image.height),
        cols: crop.width,
        rows: crop.height,
        block: 1,
        pixels: crop.pixels,
    }
}

/// 從 `a` 拉到 `p` 的正方形：邊長取比較長的那邊，往 `p` 那一側長。
fn square(a: Point, p: Point) -> Point {
    let (dx, dy) = (p.0 - a.0, p.1 - a.1);
    let side = dx.abs().max(dy.abs());
    let toward = |d: f32| if d < 0.0 { -side } else { side };
    (a.0 + toward(dx), a.1 + toward(dy))
}

/// 從 `a` 往 `p` 的方向，轉到最近的 45 度倍數（長度不變）。
fn snap_45(a: Point, p: Point) -> Point {
    let (dx, dy) = (p.0 - a.0, p.1 - a.1);
    let len = length(a, p);
    let step = std::f32::consts::FRAC_PI_4;
    let angle = (dy.atan2(dx) / step).round() * step;
    // 水平、垂直的要剛好（sin、cos 算出來會差一點點）。
    let (c, s) = (angle.cos(), angle.sin());
    let snap = |v: f32| if v.abs() < 1e-4 { 0.0 } else { v };
    (a.0 + len * snap(c), a.1 + len * snap(s))
}

/// 箭頭的頭：尖端、左右兩個角。線寬越粗頭越大，但不會比整支箭頭長。
pub fn arrow_head(from: Point, to: Point, width: f32) -> Option<[Point; 3]> {
    let len = length(from, to);
    if len < f32::EPSILON {
        return None;
    }
    let head = (width * ARROW_HEAD_PER_WIDTH + ARROW_HEAD_MIN_PX).min(len);
    let (dx, dy) = ((to.0 - from.0) / len, (to.1 - from.1) / len);
    let base = (to.0 - dx * head, to.1 - dy * head);
    let half = head * ARROW_HEAD_SPREAD;
    Some([
        to,
        (base.0 - dy * half, base.1 + dx * half),
        (base.0 + dy * half, base.1 - dx * half),
    ])
}

/// 馬賽克每一格的平均顏色：格子對齊整張圖（拉大拉小時已經算過的格子不用重算，看起來也不會跳）。
#[derive(Default)]
pub struct MosaicCache {
    averages: HashMap<(i32, i32, i32), (u8, u8, u8)>,
}

impl MosaicCache {
    pub fn cells(&mut self, image: &Image, area: &Area, block: i32) -> Vec<Cell> {
        let area = Area {
            left: area.left.max(0),
            top: area.top.max(0),
            right: area.right.min(image.width),
            bottom: area.bottom.min(image.height),
        };
        let mut cells = Vec::new();
        if area.right <= area.left || area.bottom <= area.top {
            return cells;
        }
        for by in area.top.div_euclid(block)..=(area.bottom - 1).div_euclid(block) {
            for bx in area.left.div_euclid(block)..=(area.right - 1).div_euclid(block) {
                let color = *self
                    .averages
                    .entry((block, bx, by))
                    .or_insert_with(|| average(image, bx * block, by * block, block));
                let cell = Area {
                    left: (bx * block).max(area.left),
                    top: (by * block).max(area.top),
                    right: ((bx + 1) * block).min(area.right),
                    bottom: ((by + 1) * block).min(area.bottom),
                };
                cells.push((cell, color));
            }
        }
        cells
    }

    /// 模糊的小圖：框內每一格的平均顏色（往外多取 `BLUR_PAD_CELLS` 格，超出圖的取最邊那格），
    /// 再抹勻 `BLUR_PASSES` 次。
    pub fn blur(&mut self, image: &Image, area: &Area, block: i32) -> Patch {
        let (max_x, max_y) = (
            (image.width - 1).div_euclid(block),
            (image.height - 1).div_euclid(block),
        );
        let left = area.left.max(0).div_euclid(block) - BLUR_PAD_CELLS;
        let top = area.top.max(0).div_euclid(block) - BLUR_PAD_CELLS;
        let right = (area.right - 1).min(image.width - 1).div_euclid(block) + BLUR_PAD_CELLS;
        let bottom = (area.bottom - 1).min(image.height - 1).div_euclid(block) + BLUR_PAD_CELLS;
        let (cols, rows) = (right - left + 1, bottom - top + 1);
        if cols <= 0 || rows <= 0 {
            return Patch::default();
        }
        let mut rgb = Vec::with_capacity((cols * rows) as usize);
        for gy in top..=bottom {
            for gx in left..=right {
                let (bx, by) = (gx.clamp(0, max_x), gy.clamp(0, max_y));
                let c = *self
                    .averages
                    .entry((block, bx, by))
                    .or_insert_with(|| average(image, bx * block, by * block, block));
                rgb.push([f32::from(c.0), f32::from(c.1), f32::from(c.2)]);
            }
        }
        for _ in 0..BLUR_PASSES {
            rgb = box_3x3(&rgb, cols as usize, rows as usize);
        }
        let pixels = rgb
            .iter()
            .flat_map(|c| [c[2] as u8, c[1] as u8, c[0] as u8, u8::MAX])
            .collect();
        Patch {
            left,
            top,
            cols,
            rows,
            block,
            pixels,
        }
    }
}

/// 每格換成自己與周圍八格的平均（邊上的只算圖裡面的）。
fn box_3x3(src: &[[f32; 3]], cols: usize, rows: usize) -> Vec<[f32; 3]> {
    let mut out = Vec::with_capacity(src.len());
    for y in 0..rows {
        for x in 0..cols {
            let mut sum = [0.0f32; 3];
            let mut n = 0.0;
            for ny in y.saturating_sub(1)..=(y + 1).min(rows - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(cols - 1) {
                    let c = src[ny * cols + nx];
                    sum[0] += c[0];
                    sum[1] += c[1];
                    sum[2] += c[2];
                    n += 1.0;
                }
            }
            out.push([sum[0] / n, sum[1] / n, sum[2] / n]);
        }
    }
    out
}

/// 一整格（切到圖的範圍）的平均顏色。
fn average(image: &Image, left: i32, top: i32, block: i32) -> (u8, u8, u8) {
    let (right, bottom) = (
        (left + block).min(image.width),
        (top + block).min(image.height),
    );
    let mut sum = [0u64; 3];
    let mut n = 0u64;
    for y in top.max(0)..bottom {
        let row = y as usize * image.width as usize;
        for x in left.max(0)..right {
            let i = (row + x as usize) * 4;
            sum[0] += u64::from(image.pixels[i + 2]);
            sum[1] += u64::from(image.pixels[i + 1]);
            sum[2] += u64::from(image.pixels[i]);
            n += 1;
        }
    }
    let n = n.max(1);
    ((sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(ann: &Annotator) -> Vec<u32> {
        ann.marks()
            .filter_map(|m| match m.shape {
                Shape::Step { n, .. } => Some(n),
                _ => None,
            })
            .collect()
    }

    fn first_rect(a: &Annotator) -> Option<(Point, Point)> {
        a.marks().find_map(|m| match m.shape {
            Shape::Rect { a, b } => Some((a, b)),
            _ => None,
        })
    }

    #[test]
    fn an_oval_mosaic_is_picked_only_inside_and_its_shape_can_be_switched_back() {
        let mut a = picked(Kind::Mosaic);
        a.style.oval = true;
        drag(&mut a, (0.0, 0.0), (100.0, 100.0));
        a.pick(Kind::Mosaic);
        assert_eq!(a.mark_at((5.0, 5.0), 2.0), None, "the corner is outside");
        assert!(a.grab_at((50.0, 50.0), 2.0));
        a.release();
        assert!(a.shown_style(1.0).oval);
        a.style.oval = false;
        a.reshape_selected();
        assert!(!a.shown_style(1.0).oval);
        assert_eq!(a.mark_at((5.0, 5.0), 2.0), Some(0), "square again");
        a.undo();
        assert_eq!(a.mark_at((5.0, 5.0), 2.0), None);
    }

    #[test]
    fn a_mark_just_drawn_is_picked_so_the_style_row_changes_it() {
        let image = Image {
            width: 64,
            height: 64,
            pixels: vec![0; 64 * 64 * 4],
        };
        let mut a = picked(Kind::Mosaic);
        drag(&mut a, (0.0, 0.0), (40.0, 40.0));
        assert!(a.has_selection());
        a.set_amount_to(2, &image, &mut MosaicCache::default());
        let block = a.marks().find_map(|m| match &m.shape {
            Shape::Mosaic { block, .. } => Some(*block),
            _ => None,
        });
        assert_eq!(block, Some(2));
        a.down((50.0, 50.0), 1.0);
        assert!(!a.has_selection(), "drawing the next one lets it go");
    }

    #[test]
    fn dragging_a_grip_of_the_picked_box_resizes_it_in_one_undo_step() {
        let mut a = picked(Kind::Rect);
        drag(&mut a, (10.0, 10.0), (110.0, 110.0));
        a.pick(Kind::Rect);
        assert!(a.grab_at((10.0, 50.0), 2.0));
        a.release();
        // 縮放 1、線寬 4：範圍是 (8, 8)～(112, 112)，拉點在它外面再 2。
        let pad = 2.0;
        assert_eq!(a.grip_at((114.0, 114.0), pad, 3.0), Some(Grip::SE));
        assert_eq!(a.grip_at((6.0, 60.0), pad, 3.0), Some(Grip::W));
        assert_eq!(a.grip_at((60.0, 60.0), pad, 3.0), None);
        a.grab_grip(Grip::SE, (114.0, 114.0));
        a.drag_to((154.0, 134.0));
        a.release();
        assert_eq!(first_rect(&a), Some(((10.0, 10.0), (150.0, 130.0))));
        a.grab_grip(Grip::W, (6.0, 60.0));
        a.drag_to((500.0, 60.0));
        a.release();
        assert_eq!(
            first_rect(&a),
            Some(((150.0 - MIN_SHAPE_PX, 10.0), (150.0, 130.0))),
            "an edge stops short of the opposite one"
        );
        a.undo();
        a.undo();
        assert_eq!(first_rect(&a), Some(((10.0, 10.0), (110.0, 110.0))));
    }

    #[test]
    fn stepping_the_amount_changes_the_picked_mosaic_in_one_undo_step_and_stays_in_range() {
        let image = Image {
            width: 64,
            height: 64,
            pixels: vec![0; 64 * 64 * 4],
        };
        let mut cache = MosaicCache::default();
        let blocks = |a: &Annotator| {
            a.marks()
                .filter_map(|m| match &m.shape {
                    Shape::Mosaic { block, cells, .. } => Some((*block, cells.len())),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let mut a = picked(Kind::Mosaic);
        drag(&mut a, (0.0, 0.0), (40.0, 40.0));
        a.refresh_mosaic(&image, &mut cache);
        assert_eq!(a.amount(), Some(MOSAIC_DEFAULT_PX));
        assert!(a.grab_at((5.0, 5.0), 2.0));
        a.release();
        a.step_amount(true, &image, &mut cache);
        let bigger =
            MOSAIC_DEFAULT_PX + (MOSAIC_DEFAULT_PX + AMOUNT_STEP_EVERY - 1) / AMOUNT_STEP_EVERY;
        assert_eq!(a.amount(), Some(bigger));
        assert_eq!(blocks(&a)[0].0, bigger);
        assert!(blocks(&a)[0].1 > 0, "the cells are worked out again");
        for _ in 0..100 {
            a.step_amount(true, &image, &mut cache);
        }
        assert_eq!(a.amount(), Some(*MOSAIC_PX.end()));
        assert_eq!(
            a.style.mosaic,
            *MOSAIC_PX.end(),
            "the next mosaic uses it too"
        );
        a.undo();
        assert_eq!(blocks(&a)[0].0, MOSAIC_DEFAULT_PX);
        a.redo();
        assert!(a.grab_at((5.0, 5.0), 2.0));
        a.release();
        a.step_amount(false, &image, &mut cache);
        a.undo();
        assert_eq!(
            blocks(&a)[0].0,
            *MOSAIC_PX.end(),
            "stepping after an undo is a new change"
        );
    }

    #[test]
    fn a_mark_is_picked_by_its_line_and_moving_it_can_be_undone() {
        let mut a = picked(Kind::Rect);
        drag(&mut a, (10.0, 10.0), (110.0, 110.0));
        a.pick(Kind::Rect);
        assert!(
            !a.grab_at((60.0, 60.0), 2.0),
            "the hollow middle is not the box"
        );
        assert!(a.grab_at((11.0, 60.0), 2.0), "the left edge is");
        a.drag_to((31.0, 70.0));
        a.release();
        assert_eq!(first_rect(&a), Some(((30.0, 20.0), (130.0, 120.0))));
        a.undo();
        assert_eq!(first_rect(&a), Some(((10.0, 10.0), (110.0, 110.0))));
        a.redo();
        assert_eq!(first_rect(&a), Some(((30.0, 20.0), (130.0, 120.0))));
    }

    #[test]
    fn a_spotlight_drawn_later_does_not_cover_the_marks_inside_it() {
        let mut a = picked(Kind::Rect);
        drag(&mut a, (10.0, 10.0), (110.0, 110.0));
        a.pick(Kind::Spotlight);
        drag(&mut a, (0.0, 0.0), (200.0, 200.0));
        a.pick(Kind::Spotlight);
        assert!(a.grab_at((11.0, 60.0), 2.0));
        a.drag_to((31.0, 60.0));
        a.release();
        assert_eq!(first_rect(&a), Some(((30.0, 10.0), (130.0, 110.0))));
    }

    #[test]
    fn the_style_row_shows_the_picked_mark_and_resizes_it() {
        let mut a = picked(Kind::Rect);
        a.style.size = 0;
        a.style.color = 3;
        drag(&mut a, (10.0, 10.0), (110.0, 110.0));
        a.pick(Kind::Rect);
        a.style.size = 2;
        a.style.color = 0;
        assert_eq!(a.style_kind(), None);
        assert!(a.grab_at((10.0, 50.0), 2.0));
        a.release();
        assert_eq!(a.style_kind(), Some(Kind::Rect));
        // `drag` 畫在縮放 1 的螢幕上。
        let shown = a.shown_style(1.0);
        assert_eq!((shown.size, shown.color), (0, Some(3)));
        let image = Image {
            width: 4,
            height: 4,
            pixels: vec![0; 4 * 4 * 4],
        };
        a.style.size = 1;
        a.resize_selected(1.0, &image, &mut MosaicCache::default());
        assert_eq!(a.shown_style(1.0).size, 1);
        a.undo();
        assert_eq!(a.marks().next().map(|m| m.width), Some(STROKE_DIP[0]));
    }

    #[test]
    fn a_held_tool_picks_only_its_own_marks_and_pens_pick_none() {
        let mut a = picked(Kind::Rect);
        drag(&mut a, (10.0, 10.0), (110.0, 110.0));
        a.pick(Kind::Arrow);
        drag(&mut a, (200.0, 10.0), (300.0, 10.0));
        assert_eq!(
            a.mark_at((10.0, 50.0), 2.0),
            None,
            "the arrow tool draws from a box edge"
        );
        assert_eq!(a.mark_at((250.0, 10.0), 2.0), Some(1));
        a.pick(Kind::Rect);
        assert_eq!(a.mark_at((10.0, 50.0), 2.0), Some(0));
        a.pick(Kind::Pen);
        drag(&mut a, (0.0, 300.0), (100.0, 300.0));
        assert_eq!(a.mark_at((50.0, 300.0), 2.0), None);
        a.pick(Kind::Pen);
        assert_eq!(
            a.mark_at((50.0, 300.0), 2.0),
            Some(2),
            "with no tool anything is picked"
        );
    }

    #[test]
    fn double_clicking_a_text_edits_it_in_one_undo_step() {
        let mut a = picked(Kind::Text);
        a.style.look = TextLook::Boxed;
        a.down((10.0, 10.0), 1.0);
        a.insert("重點");
        a.finish_text();
        a.pick(Kind::Text);
        a.style.look = TextLook::Plain;
        assert!(a.edit_text_at((12.0, 15.0), 2.0, 1.0));
        assert_eq!(
            a.marks().count(),
            0,
            "the old text hides while it is retyped"
        );
        a.insert("！");
        a.finish_text();
        let texts = |a: &Annotator| {
            a.marks()
                .filter_map(|m| match &m.shape {
                    Shape::Text { text, look, .. } => Some((text.clone(), *look)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(texts(&a), [("重點！".to_string(), TextLook::Boxed)]);
        a.undo();
        assert_eq!(texts(&a), [("重點".to_string(), TextLook::Boxed)]);
    }

    #[test]
    fn grabbing_without_moving_is_not_a_change() {
        let mut a = picked(Kind::Rect);
        drag(&mut a, (10.0, 10.0), (110.0, 110.0));
        a.pick(Kind::Rect);
        assert!(a.grab_at((10.0, 50.0), 2.0));
        a.release();
        a.undo();
        assert!(
            a.is_empty(),
            "one undo takes back the drawing, not an empty move"
        );
    }

    #[test]
    fn deleting_and_recolouring_the_picked_mark() {
        let mut a = picked(Kind::Mosaic);
        drag(&mut a, (0.0, 0.0), (40.0, 40.0));
        a.pick(Kind::Step);
        a.down((100.0, 100.0), 1.0);
        a.up((100.0, 100.0), false);
        a.pick(Kind::Step);
        a.style.color = 3;
        assert!(a.grab_at((5.0, 5.0), 2.0));
        a.release();
        a.recolor_selected();
        assert!(!a.can_redo() && a.marks().next().map(|m| m.color) != Some(COLORS[3]));
        assert!(a.grab_at((101.0, 99.0), 2.0));
        a.release();
        a.recolor_selected();
        assert_eq!(a.marks().nth(1).map(|m| m.color), Some(COLORS[3]));
        a.delete_selected();
        assert_eq!(a.marks().count(), 1);
        a.undo();
        assert_eq!(a.marks().count(), 2);
        assert_eq!(a.marks().nth(1).map(|m| m.color), Some(COLORS[3]));
    }

    #[test]
    fn finished_text_keeps_the_look_picked_while_typing() {
        let mut ann = Annotator::new(Style::default());
        ann.pick(Kind::Text);
        ann.down((10.0, 10.0), 1.0);
        ann.insert("好");
        ann.style.look = TextLook::Outlined;
        assert_eq!(ann.typing_style().map(|t| t.2), Some(TextLook::Outlined));
        ann.finish_text();
        ann.style.look = TextLook::Plain;
        assert!(matches!(
            ann.marks().next().map(|m| &m.shape),
            Some(Shape::Text {
                look: TextLook::Outlined,
                ..
            })
        ));
    }

    #[test]
    fn step_numbers_count_up_and_take_back_an_undone_number() {
        let mut ann = Annotator::new(Style::default());
        ann.pick(Kind::Step);
        for x in [10.0, 50.0, 90.0] {
            ann.down((x, 10.0), 1.0);
            ann.up((x, 10.0), false);
        }
        assert_eq!(steps(&ann), [1, 2, 3]);
        ann.undo();
        ann.down((90.0, 40.0), 1.0);
        ann.up((90.0, 40.0), false);
        assert_eq!(steps(&ann), [1, 2, 3]);
    }

    #[test]
    fn the_magnifier_takes_the_middle_of_the_lens() {
        let image = Image {
            width: 100,
            height: 100,
            pixels: vec![0; 100 * 100 * 4],
        };
        let lens = Area {
            left: 20,
            top: 20,
            right: 60,
            bottom: 60,
        };
        // 圓心 (40, 40)、放大兩倍：取 30～50，四周多一格。
        let patch = magnify_patch(&image, &lens, 2.0);
        assert_eq!(
            (patch.left, patch.top, patch.cols, patch.rows),
            (29, 29, 22, 22)
        );
    }

    #[test]
    fn the_custom_colour_is_used_once_picked() {
        let mut style = Style {
            color: CUSTOM_COLOR,
            ..Style::default()
        };
        assert_eq!(style.rgba(), COLORS[COLOR_COUNT - 1], "nothing picked yet");
        style.custom = Some([255, 0, 51]);
        assert_eq!(
            style.rgba(),
            Rgba {
                r: 1.0,
                g: 0.0,
                b: 0.2,
                a: 1.0
            }
        );
    }

    #[test]
    fn a_line_snaps_to_45_degrees_and_a_tiny_one_is_dropped() {
        let mut a = Annotator::new(Style::default());
        a.pick(Kind::Line);
        a.down((10.0, 10.0), 1.0);
        a.up((60.0, 14.0), true);
        a.down((100.0, 100.0), 1.0);
        a.up((101.0, 101.0), false);
        let shapes: Vec<_> = a.marks().map(|m| m.shape.clone()).collect();
        assert_eq!(
            shapes,
            [Shape::Line {
                from: (10.0, 10.0),
                to: (10.0 + (50.0f32.powi(2) + 16.0).sqrt(), 10.0),
            }]
        );
    }

    #[test]
    fn the_blur_grid_reaches_past_the_box_and_keeps_a_flat_colour_flat() {
        let image = Image {
            width: 40,
            height: 30,
            pixels: [10u8, 20, 30, 255].repeat(40 * 30),
        };
        let area = Area {
            left: 8,
            top: 8,
            right: 20,
            bottom: 12,
        };
        let g = MosaicCache::default().blur(&image, &area, 4);
        assert_eq!((g.left, g.top, g.cols, g.rows), (0, 0, 7, 5));
        assert!(g.pixels.chunks_exact(4).all(|p| p == [10, 20, 30, 255]));
    }

    fn drag(a: &mut Annotator, from: Point, to: Point) {
        a.down(from, 1.0);
        a.moved(((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0), false);
        a.up(to, false);
    }

    #[test]
    fn shift_makes_squares_and_snaps_arrows_to_45_degrees() {
        let mut a = picked(Kind::Rect);
        a.down((10.0, 10.0), 1.0);
        a.up((50.0, 30.0), true);
        a.pick(Kind::Arrow);
        a.down((0.0, 0.0), 1.0);
        a.up((100.0, 8.0), true);
        let marks: Vec<_> = a.marks().map(|m| m.shape.clone()).collect();
        assert_eq!(
            marks[0],
            Shape::Rect {
                a: (10.0, 10.0),
                b: (50.0, 50.0)
            }
        );
        let Shape::Arrow { to, .. } = marks[1] else {
            panic!("an arrow");
        };
        assert_eq!(to.1, 0.0, "nearly flat snaps to exactly horizontal");
    }

    #[test]
    fn the_pen_draws_a_straight_line_while_shift_is_held_then_goes_on_freehand() {
        let mut a = picked(Kind::Pen);
        a.down((0.0, 0.0), 1.0);
        a.moved((5.0, 3.0), false);
        a.moved((20.0, 4.0), true);
        a.moved((40.0, 6.0), true);
        a.moved((45.0, 20.0), false);
        a.up((45.0, 20.0), false);
        let Some(Shape::Stroke { points, .. }) = a.marks().next().map(|m| m.shape.clone()) else {
            panic!("a stroke");
        };
        assert_eq!(points[1], (5.0, 3.0));
        assert_eq!(
            points[2].1, 3.0,
            "the straight part stays on the row it started from"
        );
        assert_eq!(points.len(), 4, "the straight part is one segment");
    }

    fn picked(kind: Kind) -> Annotator {
        let mut a = Annotator::new(Style::default());
        a.pick(kind);
        a
    }

    #[test]
    fn drawing_undo_and_redo_and_a_new_mark_forgets_the_redo() {
        let mut a = picked(Kind::Rect);
        drag(&mut a, (10.0, 10.0), (50.0, 40.0));
        drag(&mut a, (60.0, 60.0), (90.0, 90.0));
        assert_eq!(a.marks().count(), 2);
        a.undo();
        assert_eq!(a.marks().count(), 1);
        assert!(a.can_redo());
        a.redo();
        assert_eq!(a.marks().count(), 2);
        a.undo();
        drag(&mut a, (5.0, 5.0), (30.0, 30.0));
        assert!(!a.can_redo(), "a new mark replaces what was undone");
        assert_eq!(a.marks().count(), 2);
    }

    #[test]
    fn a_click_with_a_shape_tool_leaves_nothing_but_the_pen_leaves_a_dot() {
        let mut a = picked(Kind::Arrow);
        drag(&mut a, (10.0, 10.0), (11.0, 10.0));
        assert!(a.is_empty());
        a.pick(Kind::Pen);
        a.down((10.0, 10.0), 1.0);
        a.up((10.0, 10.0), false);
        assert_eq!(a.marks().count(), 1);
    }

    #[test]
    fn the_same_tool_twice_puts_it_down_and_right_click_does_too() {
        let mut a = picked(Kind::Ellipse);
        a.pick(Kind::Ellipse);
        assert_eq!(a.tool, None);
        a.pick(Kind::Pen);
        assert!(a.back());
        assert_eq!(a.tool, None);
        assert!(
            !a.back(),
            "nothing left to put down: the selection handles it"
        );
    }

    #[test]
    fn typing_becomes_a_mark_when_finished_and_empty_text_is_dropped() {
        let mut a = picked(Kind::Text);
        a.down((20.0, 30.0), 1.5);
        a.insert("重點");
        a.set_comp("ㄓ");
        // 點別的地方：打完，在新的位置開始打。
        a.down((100.0, 100.0), 1.5);
        let texts: Vec<_> = a.marks().map(|m| (m.shape.clone(), m.width)).collect();
        assert_eq!(
            texts,
            [(
                Shape::Text {
                    at: (20.0, 30.0),
                    text: "重點".into(),
                    look: TextLook::Plain,
                },
                TEXT_DIP[1] * 1.5
            )]
        );
        a.text_key(VK_ESCAPE);
        assert_eq!(a.marks().count(), 1, "nothing typed at the second spot");
        assert!(a.typing().is_none());
    }

    #[test]
    fn undo_while_typing_throws_away_only_the_text_in_progress() {
        let mut a = picked(Kind::Rect);
        drag(&mut a, (10.0, 10.0), (50.0, 40.0));
        a.pick(Kind::Text);
        a.down((5.0, 5.0), 1.0);
        a.insert("abc");
        a.undo();
        assert!(a.typing().is_none());
        assert_eq!(a.marks().count(), 1);
    }

    #[test]
    fn the_arrow_head_points_at_the_end_and_never_outgrows_the_arrow() {
        let [tip, l, r] = arrow_head((0.0, 0.0), (100.0, 0.0), 4.0).expect("long enough");
        assert_eq!(tip, (100.0, 0.0));
        let head = 4.0 * ARROW_HEAD_PER_WIDTH + ARROW_HEAD_MIN_PX;
        assert_eq!(l, (100.0 - head, head * ARROW_HEAD_SPREAD));
        assert_eq!(r, (100.0 - head, -head * ARROW_HEAD_SPREAD));
        let [_, l, _] = arrow_head((0.0, 0.0), (5.0, 0.0), 4.0).expect("short");
        assert_eq!(l.0, 0.0);
        assert!(arrow_head((3.0, 3.0), (3.0, 3.0), 4.0).is_none());
    }

    #[test]
    fn mosaic_cells_are_block_averages_clipped_to_the_box() {
        // 4×2 的圖：左邊兩格黑、右邊兩格白。
        let px = |v: u8| [v, v, v, 255];
        let row = [px(0), px(0), px(255), px(255)].concat();
        let image = Image {
            width: 4,
            height: 2,
            pixels: [row.clone(), row].concat(),
        };
        let mut cache = MosaicCache::default();
        let area = Area {
            left: 1,
            top: 0,
            right: 4,
            bottom: 2,
        };
        let cells = cache.cells(&image, &area, 2);
        assert_eq!(
            cells,
            [
                (
                    Area {
                        left: 1,
                        top: 0,
                        right: 2,
                        bottom: 2
                    },
                    (0, 0, 0)
                ),
                (
                    Area {
                        left: 2,
                        top: 0,
                        right: 4,
                        bottom: 2
                    },
                    (255, 255, 255)
                ),
            ]
        );
        // 一格跨黑白：平均成灰。
        let mixed = cache.cells(&image, &area, 4);
        assert_eq!(mixed[0].1, (127, 127, 127));
    }
}
