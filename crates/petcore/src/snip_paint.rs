//! 框選畫面怎麼畫：凍結的桌面、框外變暗、標註、框線與把手、尺寸、工具列、放大鏡。
//! 座標一律是拍下來那張圖的實體像素；`scale` 是滑鼠所在螢幕的縮放比例，UI 大小乘上它。
//! 標註在畫面上與輸出的圖用同一支 `draw_marks` 畫：看到的就是存下來的。

use std::collections::HashMap;
use std::ops::RangeInclusive;

use petkit::config::Area;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapCacheOnLoad,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{HSTRING, Interface, Result};
use windows_numerics::{Matrix3x2, Vector2};

use crate::icons::{Icon, Icons};
use crate::render::Gfx;
use crate::snip::{Action, color_text};
use crate::snip_io::Image;
use crate::snip_mark::{
    self, Annotator, COLOR_NAMES, COLORS, CUSTOM_COLOR, KINDS, Kind, Mark, Patch, SIZES, Shape,
    Shown, TEXT_LOOKS, TextLook,
};
use crate::theme::{self, Palette, Rgba};

/// 框外蓋多深的暗色。
const DIM_ALPHA: f32 = 0.45;
const BORDER_DIP: f32 = 1.5;
const HANDLE_DIP: f32 = 9.0;
/// 把手外圍一圈淡淡的暗邊：白色畫面上也找得到。
const HANDLE_HALO_ALPHA: f32 = 0.3;
/// 尺寸標籤、工具列離框多遠。
const MARGIN_DIP: f32 = 6.0;
/// 排在滑鼠旁邊的工具列離滑鼠多遠：游標箭頭往下長約 20，太近會蓋住按鈕。
const NEAR_CURSOR_DIP: f32 = 28.0;
const LABEL_PAD_X_DIP: f32 = 6.0;
const LABEL_PAD_Y_DIP: f32 = 3.0;
const BUTTON_DIP: f32 = 32.0;
const BUTTON_GAP_DIP: f32 = 2.0;
const TOOLBAR_PAD_DIP: f32 = 4.0;
/// 組跟組之間多空這麼多，中間畫一條分隔線。
const GROUP_GAP_DIP: f32 = 9.0;
/// 工具列第一列與第二列（粗細、顏色）之間。
const ROW_GAP_DIP: f32 = 4.0;
const ICON_DIP: f32 = 18.0;
/// 第二列的粗細照工具畫最粗那段的大小（其他段照比例縮）：線、字。
const PREVIEW_LINE_DIP: f32 = 8.0;
const PREVIEW_LINE_LEN_DIP: f32 = 16.0;
const PREVIEW_TEXT_DIP: f32 = 20.0;
/// 馬賽克、模糊的「− 滑桿 + 數字」：減號、加號的半長與線寬；滑桿多長、軌道多粗、圓鈕的半徑與外圈。
const STEPPER_SIGN_DIP: f32 = 5.0;
const STEPPER_SIGN_WIDTH_DIP: f32 = 1.5;
const SLIDER_DIP: f32 = 128.0;
const SLIDER_TRACK_DIP: f32 = 4.0;
const SLIDER_KNOB_DIP: f32 = 7.0;
const SLIDER_KNOB_RING_DIP: f32 = 2.0;
/// 移動工具列的把手：多寬；上面兩直排、三橫排的小點的半徑與間距。
const MOVE_DIP: f32 = 16.0;
const MOVE_DOT_DIP: f32 = 1.5;
const MOVE_DOT_GAP_DIP: f32 = 5.0;
/// 軌道沒填色那段：同色塊外框，跟工具列底色至少 3:1（不然淺色主題上看不出滑桿有多長）。
const SLIDER_TRACK_ALPHA: f32 = SWATCH_EDGE_ALPHA;
/// 顏色是圓形色塊（選中的外面多一圈）；細框讓白色、黑色在哪種底上都看得出來。
const SWATCH_DIP: f32 = 8.0;
/// 外框跟工具列底色的對比至少 3:1（白色色塊在淺色、黑色色塊在深色時就靠它看出邊）。
const SWATCH_EDGE_ALPHA: f32 = 0.75;
const SWATCH_RING_DIP: f32 = 11.0;
const SWATCH_RING_WIDTH_DIP: f32 = 2.0;
/// 還沒挑過自訂顏色：虛線圈裡一個加號。
const CUSTOM_PLUS_DIP: f32 = 4.0;
/// 打字中的框：離字多遠、虛線多粗；游標多寬（跟字的大小走）。
const TYPING_PAD_DIP: f32 = 4.0;
/// 選起來的標註，虛線框離它多遠（框形的拉點也在這條虛線上）、多粗。
pub const SELECTED_PAD_DIP: f32 = 4.0;
const SELECTED_LINE_DIP: f32 = 2.0;
/// 游標停著、還沒選的標註：虛線框細一點、淡一點。
const HOVERED_LINE_DIP: f32 = 1.0;
const HOVERED_ALPHA: f32 = 0.7;
const CARET_PER_FONT: f32 = 1.0 / 14.0;
/// 放大鏡：看幾格像素（奇數，正中間那格是滑鼠下的）、一格放多大、離滑鼠多遠。
const MAG_COLS: i32 = 15;
const MAG_ROWS: i32 = 11;
const MAG_ZOOM_DIP: f32 = 8.0;
const MAG_OFFSET_DIP: f32 = 20.0;
const MAG_LINE_DIP: f32 = 20.0;
const MAG_PAD_DIP: f32 = 6.0;
const MAG_SWATCH_DIP: f32 = 12.0;
/// 放大鏡裡十字的底色。
const CROSS_ALPHA: f32 = 0.35;
/// 放大鏡、尺寸標籤的底：不跟深淺色走，蓋在什麼畫面上都看得清楚（後面的字不能透出來）。
const PANEL_ALPHA: f32 = 0.92;
const FONT_DIP: f32 = 12.0;
const LOCALE: &str = "zh-tw";
/// 放大鏡底下的提示：按鍵畫成鍵帽（滾輪畫成滑鼠），後面跟著做什麼。
const COLOR_HINT: (Cue, &str) = (Cue::Key("C"), "複製色碼");
const FORMAT_HINT: (Cue, &str) = (Cue::Key("Shift"), "換寫法");
const LAYERS_HINT: (Cue, &str) = (Cue::Wheel, "大一層／小一層");
const RECALL_HINT: (Cue, &str) = (Cue::Key(","), "之前的範圍");
/// 提示的字與鍵帽外框用淺灰：跟座標、色碼分得出主次。圖示上色只吃 RGB，所以不用透明度做淡。
const HINT_GRAY: Rgba = Rgba {
    r: 0.72,
    g: 0.72,
    b: 0.72,
    a: 1.0,
};
const KEY_FONT_DIP: f32 = 10.5;
const KEYCAP_PAD_X_DIP: f32 = 4.0;
const KEYCAP_PAD_Y_DIP: f32 = 1.0;
const KEYCAP_RADIUS_DIP: f32 = 3.0;
/// 鍵帽（或滾輪圖示）和後面的字之間。
const CUE_GAP_DIP: f32 = 5.0;
const HINT_ICON_DIP: f32 = 16.0;
/// 工具列按鈕滑過去浮出的名稱：離按鈕多遠、字與鍵帽之間多寬。
const TIP_GAP_DIP: f32 = 6.0;
/// 粗細的名稱：文字、編號是大小，聚光燈是暗的程度，放大鏡是倍數，其他是線的粗細。
const SIZE_NAMES: [&str; SIZES] = ["細", "中", "粗"];
const TEXT_SIZE_NAMES: [&str; SIZES] = ["小", "中", "大"];
const SPOTLIGHT_SIZE_NAMES: [&str; SIZES] = ["淡", "中", "深"];
/// 跟 `snip_mark::MAGNIFY_ZOOM` 同順序。
const MAGNIFY_SIZE_NAMES: [&str; SIZES] = ["1.5 倍", "2 倍", "3 倍"];
const MAGNIFY_PREVIEWS: [&str; SIZES] = ["1.5×", "2×", "3×"];
const PREVIEW_MAGNIFY_DIP: f32 = 12.0;
/// 文字樣子按鈕裡那個「A」的字級。
const PREVIEW_LOOK_DIP: f32 = 15.0;
/// 編號的預覽：最大那顆的直徑；聚光燈的預覽：外框邊長、中間亮的那格邊長。
const PREVIEW_STEP_DIP: f32 = 18.0;
const PREVIEW_SPOT_DIP: f32 = 18.0;
const PREVIEW_SPOT_HOLE_DIP: f32 = 8.0;
/// 編號的數字佔直徑多少。
const STEP_FONT_PER_DIAMETER: f32 = 0.58;
/// 底色比這亮就配深色的字（編號、有底色的文字、描邊）。
const LIGHT_ABOVE: f32 = 0.6;
/// 有底色的文字：底比字多出多少（字級的幾倍）、圓角。
const TEXT_BOX_PAD_PER_FONT: f32 = 0.2;
const TEXT_BOX_RADIUS_PER_FONT: f32 = 0.2;
/// 描邊的粗細（字級的幾倍，至少 1 像素）：字往八個方向各挪這麼多先畫一遍。
const TEXT_OUTLINE_PER_FONT: f32 = 0.07;
const OUTLINE_DIRECTIONS: [(f32, f32); 8] = [
    (1.0, 0.0),
    (-1.0, 0.0),
    (0.0, 1.0),
    (0.0, -1.0),
    (0.7, 0.7),
    (-0.7, 0.7),
    (0.7, -0.7),
    (-0.7, -0.7),
];
const LOOK_NAMES: [&str; 3] = ["不加底", "底色", "描邊"];
/// 聚光燈的暗是一整片挖掉框的形狀：先鋪這麼大，畫布外面的會被切掉。
const SPOTLIGHT_REACH: f32 = 1.0e5;

/// 提示前面畫的是什麼。
#[derive(Clone, Copy)]
enum Cue {
    Key(&'static str),
    Wheel,
}

const BLACK: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 1.0,
};
const WHITE: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 1.0,
};

/// 工具列上的按鈕。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tool {
    /// 第一列最左邊的把手：拖著整組工具列搬走（不是按鈕，按了沒事）。
    Move,
    Mark(Kind),
    Undo,
    Redo,
    Pin,
    /// 不問存在哪，直接存進快速存檔的資料夾。
    QuickSave,
    /// 跳出存檔視窗選地方。
    Save,
    Cancel,
    Copy,
    /// 第二列：粗細（第幾段）、顏色（`COLORS` 的第幾個）、自訂顏色、文字的樣子。
    Size(usize),
    Color(usize),
    Custom,
    Look(TextLook),
    /// 第二列（馬賽克、模糊）：方的（`false`）或橢圓（`true`）；調小、滑桿、調大、現在的數字（只能滾滾輪）。
    Oval(bool),
    Less,
    Slider,
    More,
    Amount,
}

impl Tool {
    /// 收尾的按鈕要外面做的事；標註用的按鈕在框選畫面裡就處理掉了。
    pub fn action(self) -> Option<Action> {
        match self {
            Tool::Pin => Some(Action::Pin),
            Tool::QuickSave => Some(Action::QuickSave),
            Tool::Save => Some(Action::Save),
            Tool::Cancel => Some(Action::Cancel),
            Tool::Copy => Some(Action::Copy),
            Tool::Move
            | Tool::Mark(_)
            | Tool::Undo
            | Tool::Redo
            | Tool::Size(_)
            | Tool::Color(_)
            | Tool::Custom
            | Tool::Look(_)
            | Tool::Oval(_)
            | Tool::Less
            | Tool::Slider
            | Tool::More
            | Tool::Amount => None,
        }
    }

    /// 滑過去浮出的名稱與按鍵（沒有按鍵就只有名稱）。`kind` 是手上的工具（粗細的名稱跟著它）。
    fn tip(self, pin_key: Option<&str>, kind: Option<Kind>) -> (&'static str, Option<String>) {
        match self {
            Tool::Move => ("拖著移動工具列", None),
            Tool::Mark(k) => (kind_name(k), Some(k.key().to_string())),
            Tool::Undo => ("復原", Some("Ctrl+Z".into())),
            Tool::Redo => ("重做", Some("Ctrl+Y".into())),
            Tool::Pin => ("釘在螢幕上", pin_key.map(str::to_owned)),
            Tool::QuickSave => ("快速存檔", Some("Ctrl+Shift+S".into())),
            Tool::Save => ("選地方存檔", Some("Ctrl+S".into())),
            Tool::Cancel => ("取消", Some("Esc".into())),
            Tool::Copy => ("複製", Some("Enter".into())),
            Tool::Size(i) if matches!(kind, Some(Kind::Text | Kind::Step)) => {
                (TEXT_SIZE_NAMES[i], None)
            }
            Tool::Size(i) if kind == Some(Kind::Spotlight) => (SPOTLIGHT_SIZE_NAMES[i], None),
            Tool::Size(i) if kind == Some(Kind::Magnify) => (MAGNIFY_SIZE_NAMES[i], None),
            Tool::Size(i) => (SIZE_NAMES[i], None),
            Tool::Oval(false) => ("方形", None),
            Tool::Oval(true) => ("橢圓", None),
            Tool::Less if kind == Some(Kind::Blur) => ("淡一點", None),
            Tool::Less => ("格子小一點", None),
            Tool::More if kind == Some(Kind::Blur) => ("糊一點", None),
            Tool::More => ("格子大一點", None),
            Tool::Slider if kind == Some(Kind::Blur) => ("模糊程度", None),
            Tool::Slider => ("格子大小", None),
            Tool::Amount if kind == Some(Kind::Blur) => ("滾輪調整模糊程度", None),
            Tool::Amount => ("滾輪調整格子大小", None),
            Tool::Color(i) => (COLOR_NAMES[i], None),
            Tool::Custom => ("自訂顏色", None),
            Tool::Look(l) => (
                LOOK_NAMES[TEXT_LOOKS.iter().position(|&x| x == l).unwrap_or(0)],
                None,
            ),
        }
    }

    fn icon(self) -> Option<Icon> {
        Some(match self {
            Tool::Mark(Kind::Rect) => Icon::Square,
            Tool::Mark(Kind::Ellipse) => Icon::Ellipse,
            Tool::Mark(Kind::Line) => Icon::Line,
            Tool::Mark(Kind::Arrow) => Icon::Arrow,
            Tool::Mark(Kind::Pen) => Icon::Pencil,
            Tool::Mark(Kind::Marker) => Icon::Highlighter,
            Tool::Mark(Kind::Mosaic) => Icon::Mosaic,
            Tool::Mark(Kind::Blur) => Icon::Blur,
            Tool::Mark(Kind::Spotlight) => Icon::Spotlight,
            Tool::Mark(Kind::Magnify) => Icon::Magnify,
            Tool::Mark(Kind::Step) => Icon::Step,
            Tool::Mark(Kind::Text) => Icon::Type,
            Tool::Undo => Icon::Undo,
            Tool::Redo => Icon::Redo,
            Tool::Pin => Icon::Pin,
            Tool::QuickSave => Icon::Download,
            Tool::Save => Icon::Save,
            Tool::Cancel => Icon::Close,
            Tool::Copy => Icon::Check,
            Tool::Oval(false) => Icon::Square,
            Tool::Oval(true) => Icon::Ellipse,
            Tool::Move
            | Tool::Size(_)
            | Tool::Color(_)
            | Tool::Custom
            | Tool::Look(_)
            | Tool::Less
            | Tool::Slider
            | Tool::More
            | Tool::Amount => return None,
        })
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Rect => "框框",
        Kind::Ellipse => "圓圈",
        Kind::Line => "直線",
        Kind::Arrow => "箭頭",
        Kind::Pen => "畫筆",
        Kind::Marker => "螢光筆",
        Kind::Mosaic => "馬賽克",
        Kind::Blur => "模糊",
        Kind::Spotlight => "聚光燈",
        Kind::Magnify => "放大鏡",
        Kind::Step => "步驟編號",
        Kind::Text => "文字",
    }
}

/// 第一列分三組：標註工具、復原重做、收尾。
fn main_groups() -> Vec<Vec<Tool>> {
    vec![
        vec![Tool::Move],
        KINDS.iter().map(|&k| Tool::Mark(k)).collect(),
        vec![Tool::Undo, Tool::Redo],
        vec![
            Tool::Pin,
            Tool::QuickSave,
            Tool::Save,
            Tool::Cancel,
            Tool::Copy,
        ],
    ]
}

/// 拿著標註工具時的第二列：粗細、顏色（聚光燈沒有顏色）；文字多一組樣子。
/// 馬賽克、模糊是「− 滑桿 + 數字」與方的／橢圓（沒有顏色）。
fn style_groups(kind: Kind) -> Vec<Vec<Tool>> {
    if kind.amount_range().is_some() {
        return vec![
            vec![Tool::Less, Tool::Slider, Tool::More, Tool::Amount],
            vec![Tool::Oval(false), Tool::Oval(true)],
        ];
    }
    let mut groups = vec![(0..SIZES).map(Tool::Size).collect()];
    if kind == Kind::Text {
        groups.push(TEXT_LOOKS.iter().map(|&l| Tool::Look(l)).collect());
    }
    if kind.has_color() {
        let mut colors: Vec<Tool> = (0..COLORS.len()).map(Tool::Color).collect();
        colors.push(Tool::Custom);
        groups.push(colors);
    }
    groups
}

/// 工具列的一列：底板、按鈕、組跟組之間的分隔線（x）。
pub struct Row {
    pub panel: D2D_RECT_F,
    pub buttons: Vec<(Tool, D2D_RECT_F)>,
    pub dividers: Vec<f32>,
}

/// 一列排在 `top`，右邊對齊 `right`（不出螢幕）。
fn row(groups: &[Vec<Tool>], right: f32, top: f32, monitor: &Area, s: f32) -> Row {
    let (button, gap, pad) = (BUTTON_DIP * s, BUTTON_GAP_DIP * s, TOOLBAR_PAD_DIP * s);
    let group_gap = GROUP_GAP_DIP * s;
    // 滑桿比按鈕長、把手比按鈕窄，其他都一樣寬。
    let wide = |tool: Tool| match tool {
        Tool::Slider => SLIDER_DIP * s,
        Tool::Move => MOVE_DIP * s,
        _ => button,
    };
    let n: usize = groups.iter().map(Vec::len).sum();
    let width = groups.iter().flatten().map(|&t| wide(t)).sum::<f32>()
        + (n - groups.len()) as f32 * gap
        + (groups.len() - 1) as f32 * group_gap
        + 2.0 * pad;
    let left = (right - width)
        .min(monitor.right as f32 - width)
        .max(monitor.left as f32);
    let mut buttons = Vec::with_capacity(n);
    let mut dividers = Vec::new();
    let mut x = left + pad;
    for (gi, group) in groups.iter().enumerate() {
        if gi > 0 {
            dividers.push(x - gap + group_gap / 2.0);
            x += group_gap - gap;
        }
        for &tool in group {
            buttons.push((
                tool,
                rectf(x, top + pad, x + wide(tool), top + pad + button),
            ));
            x += wide(tool) + gap;
        }
    }
    Row {
        panel: rectf(left, top, left + width, top + button + 2.0 * pad),
        buttons,
        dividers,
    }
}

/// 拖過的工具列：整組平移 `(dx, dy)`，但不出 `work`；回傳實際移了多少。
pub fn shift_rows(rows: &mut [Row], (dx, dy): (f32, f32), work: &Area) -> (f32, f32) {
    let Some(first) = rows.first() else {
        return (0.0, 0.0);
    };
    let mut b = first.panel;
    for r in &rows[1..] {
        b.left = b.left.min(r.panel.left);
        b.top = b.top.min(r.panel.top);
        b.right = b.right.max(r.panel.right);
        b.bottom = b.bottom.max(r.panel.bottom);
    }
    let fit = |d: f32, lo: f32, hi: f32| d.min(hi).max(lo);
    let dx = fit(dx, work.left as f32 - b.left, work.right as f32 - b.right);
    let dy = fit(dy, work.top as f32 - b.top, work.bottom as f32 - b.bottom);
    let shift = |r: &mut D2D_RECT_F| {
        r.left += dx;
        r.right += dx;
        r.top += dy;
        r.bottom += dy;
    };
    for row in rows {
        shift(&mut row.panel);
        for (_, r) in &mut row.buttons {
            shift(r);
        }
        for x in &mut row.dividers {
            *x += dx;
        }
    }
    (dx, dy)
}

/// 工具列擺在哪：框的右下方外面；下面放不下就放上面。上下都放不下（框滿整個螢幕、最大化的視窗）
/// 就放進框裡：有 `near`（選好框時滑鼠在哪）排在它正下方、放不下就正上方，使用者不用找；
/// 沒有就放框裡面的右下角。拿著標註工具時多一列粗細、顏色，排在離框（滑鼠）遠的那一邊。
pub fn toolbar_layout(
    sel: &Area,
    monitor: &Area,
    scale: f32,
    kind: Option<Kind>,
    near: Option<(f32, f32)>,
) -> Vec<Row> {
    let height = BUTTON_DIP * scale + 2.0 * TOOLBAR_PAD_DIP * scale;
    let gap = ROW_GAP_DIP * scale;
    let margin = MARGIN_DIP * scale;
    let rows = if kind.is_some() { 2.0 } else { 1.0 };
    let stack = rows * height + (rows - 1.0) * gap;
    let (mt, mb) = (monitor.top as f32, monitor.bottom as f32);
    let below = sel.bottom as f32 + margin;
    // 第一列的上緣、第二列往哪邊排（1 = 往下）。
    let inside = below + stack > mb && sel.top as f32 - margin - stack < mt;
    let (top, toward) = match near {
        Some((_, y)) if inside => {
            let gap = NEAR_CURSOR_DIP * scale;
            if y + gap + stack <= mb {
                (y + gap, 1.0)
            } else {
                (y - margin - height, -1.0)
            }
        }
        _ if below + stack <= mb => (below, 1.0),
        _ if !inside => (sel.top as f32 - margin - height, -1.0),
        _ => (sel.bottom as f32 - margin - height, -1.0),
    };
    let right = match near {
        // 第一列的中間對著滑鼠。
        Some((x, _)) if inside => {
            let r = row(&main_groups(), x, top, monitor, scale).panel;
            x + (r.right - r.left) / 2.0
        }
        _ => sel.right as f32,
    };
    let mut out = vec![row(&main_groups(), right, top, monitor, scale)];
    if let Some(k) = kind {
        let second = top + toward * (height + gap);
        out.push(row(&style_groups(k), right, second, monitor, scale));
    }
    out
}

pub struct SnipScene<'a> {
    pub image: &'a Image,
    /// 亮著的框（選好的、拖到一半的、滑鼠下自動框起來的）。
    pub shown: Option<Area>,
    pub handles: bool,
    pub cursor: (i32, i32),
    /// 顯示座標用：拍下來那張圖的左上角在虛擬桌面的哪裡。
    pub origin: (i32, i32),
    pub magnifier: bool,
    pub hex: bool,
    /// 有上次的範圍可以叫回來（放大鏡多一行提示）。
    pub recall: bool,
    /// 滑鼠下有好幾層框可以用滾輪換（放大鏡多一行提示）。
    pub layers: bool,
    /// 「釘起來」按鈕浮出的按鍵（設定裡的釘圖快捷鍵，沒設就不寫）。
    pub pin_key: Option<&'a str>,
    pub toolbar: Vec<Row>,
    pub hover_tool: Option<Tool>,
    /// 按下去還沒放開的按鈕（滑鼠還在它上面才畫成按下去的樣子）。
    pub pressed_tool: Option<Tool>,
    /// 工具列第二排亮哪幾格（選著標註時照它本身）。
    pub style_shown: Shown,
    pub annotator: &'a Annotator,
    pub monitor: Area,
    pub scale: f32,
    pub palette: &'a Palette,
}

/// 綁在某一張畫布上的東西：畫布換了（顯示卡重設）要整組重做。
struct Bound {
    bitmap: ID2D1Bitmap,
    brush: ID2D1SolidColorBrush,
    icons: Icons,
}

pub struct SnipPainter {
    gfx: Gfx,
    bound: Option<Bound>,
    /// 字的大小跟著縮放比例：(放大 100 倍的比例, 字型)。
    formats: HashMap<u32, IDWriteTextFormat>,
    /// 文字標註的字型：(放大 100 倍的字級, 字型)。
    mark_formats: HashMap<u32, IDWriteTextFormat>,
    /// 打字中的游標（視窗座標）：輸入法的選字窗放它旁邊。
    pub caret: Option<D2D_RECT_F>,
}

impl SnipPainter {
    pub fn new(gfx: &Gfx) -> Result<Self> {
        Ok(Self {
            gfx: gfx.clone(),
            bound: None,
            formats: HashMap::new(),
            mark_formats: HashMap::new(),
            caret: None,
        })
    }

    /// 畫布要換了：綁在舊畫布上的圖、筆刷丟掉。
    pub fn reset(&mut self) {
        self.bound = None;
    }

    /// `size` 是實際字級（已經乘上縮放比例）。
    fn format(&mut self, size: f32) -> Result<IDWriteTextFormat> {
        let key = (size * 100.0).round() as u32;
        if let Some(f) = self.formats.get(&key) {
            return Ok(f.clone());
        }
        let format = unsafe {
            self.gfx.dwrite.CreateTextFormat(
                &HSTRING::from(theme::FONT_FAMILY),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                &HSTRING::from(LOCALE),
            )?
        };
        self.formats.insert(key, format.clone());
        Ok(format)
    }

    fn text(&mut self, text: &str, scale: f32) -> Result<(IDWriteTextLayout, f32, f32)> {
        self.text_sized(text, FONT_DIP * scale)
    }

    /// 鍵帽裡的按鍵名稱：小一號，框才塞得進一行。
    fn key_text(&mut self, text: &str, scale: f32) -> Result<(IDWriteTextLayout, f32, f32)> {
        self.text_sized(text, KEY_FONT_DIP * scale)
    }

    fn text_sized(&mut self, text: &str, size: f32) -> Result<(IDWriteTextLayout, f32, f32)> {
        let format = self.format(size)?;
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let layout = self
                .gfx
                .dwrite
                .CreateTextLayout(&wide, &format, f32::MAX, f32::MAX)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            Ok((layout, m.width, m.height))
        }
    }

    pub fn paint(&mut self, rt: &ID2D1RenderTarget, scene: &SnipScene) -> Result<()> {
        if self.bound.is_none() {
            let img = scene.image;
            let bitmap = unsafe {
                rt.CreateBitmap(
                    D2D_SIZE_U {
                        width: img.width as u32,
                        height: img.height as u32,
                    },
                    Some(img.pixels.as_ptr() as *const _),
                    img.width as u32 * 4,
                    &D2D1_BITMAP_PROPERTIES {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format:
                                windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        dpiX: 96.0,
                        dpiY: 96.0,
                    },
                )?
            };
            let brush = unsafe { rt.CreateSolidColorBrush(&BLACK, None)? };
            self.bound = Some(Bound {
                bitmap,
                brush,
                icons: Icons::new(rt),
            });
        }
        unsafe {
            rt.BeginDraw();
            let drawn = self.paint_inner(rt, scene);
            let ended = rt.EndDraw(None, None);
            drawn.and(ended)
        }
    }

    unsafe fn paint_inner(&mut self, rt: &ID2D1RenderTarget, scene: &SnipScene) -> Result<()> {
        let (w, h) = (scene.image.width as f32, scene.image.height as f32);
        let bound = self.bound.as_ref().expect("made in paint");
        let (bitmap, brush) = (bound.bitmap.clone(), bound.brush.clone());
        unsafe {
            rt.SetTransform(&Matrix3x2::identity());
            rt.DrawBitmap(
                &bitmap,
                Some(&rectf(0.0, 0.0, w, h)),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                None,
            );
            brush.SetColor(&D2D1_COLOR_F {
                a: DIM_ALPHA,
                ..BLACK
            });
            match scene.shown {
                None => rt.FillRectangle(&rectf(0.0, 0.0, w, h), &brush),
                Some(a) => {
                    let (l, t, r, b) =
                        (a.left as f32, a.top as f32, a.right as f32, a.bottom as f32);
                    for dim in [
                        rectf(0.0, 0.0, w, t),
                        rectf(0.0, b, w, h),
                        rectf(0.0, t, l, b),
                        rectf(r, t, w, b),
                    ] {
                        rt.FillRectangle(&dim, &brush);
                    }
                }
            }
        }
        self.caret = None;
        if scene.handles
            && let Some(a) = scene.shown
        {
            let clip = rectf(a.left as f32, a.top as f32, a.right as f32, a.bottom as f32);
            unsafe {
                rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
            }
            let drawn = draw_marks(
                rt,
                &self.gfx.dwrite,
                &mut self.mark_formats,
                scene.annotator,
                Some((scene.palette.accent, scene.scale)),
            );
            unsafe {
                rt.PopAxisAlignedClip();
            }
            // 選著的標註的拉點畫在裁切外面：標註貼著框邊時才不會被切掉一半。
            let accent = scene.palette.accent.d2d();
            for (_, at) in scene.annotator.grips(SELECTED_PAD_DIP * scene.scale) {
                unsafe { grip_handle(rt, &brush, at, scene.scale, accent) };
            }
            self.caret = drawn?;
        }
        if let Some(a) = scene.shown {
            self.frame(rt, &a, scene)?;
        }
        if !scene.toolbar.is_empty() {
            self.toolbar(rt, scene)?;
            self.tooltip(rt, scene)?;
        }
        if scene.magnifier {
            self.magnifier(rt, scene)?;
        }
        Ok(())
    }

    /// 框線（畫在框外面，不蓋到選到的像素）、把手、尺寸。
    fn frame(&mut self, rt: &ID2D1RenderTarget, a: &Area, scene: &SnipScene) -> Result<()> {
        let s = scene.scale;
        let border = BORDER_DIP * s;
        let accent = scene.palette.accent.d2d();
        let (l, t, r, b) = (a.left as f32, a.top as f32, a.right as f32, a.bottom as f32);
        let brush = self.bound.as_ref().expect("bound").brush.clone();
        unsafe {
            brush.SetColor(&accent);
            rt.DrawRectangle(
                &rectf(
                    l - border / 2.0,
                    t - border / 2.0,
                    r + border / 2.0,
                    b + border / 2.0,
                ),
                &brush,
                border,
                None,
            );
            if scene.handles {
                let (cx, cy) = ((l + r) / 2.0, (t + b) / 2.0);
                for at in [
                    (l, t),
                    (cx, t),
                    (r, t),
                    (l, cy),
                    (r, cy),
                    (l, b),
                    (cx, b),
                    (r, b),
                ] {
                    grip_handle(rt, &brush, at, s, accent);
                }
            }
        }
        // 尺寸放在框的左上角外面，上面沒位置就放進框裡。
        let (layout, tw, th) = self.text(&format!("{} × {}", a.width(), a.height()), s)?;
        let (px, py) = (LABEL_PAD_X_DIP * s, LABEL_PAD_Y_DIP * s);
        let (bw, bh) = (tw + 2.0 * px, th + 2.0 * py);
        let margin = MARGIN_DIP * s;
        let mut top = t - margin - bh;
        if top < scene.monitor.top as f32 {
            top = t + margin;
        }
        let left = l.max(scene.monitor.left as f32);
        unsafe {
            self.panel(rt, &rectf(left, top, left + bw, top + bh), bh / 4.0);
            brush.SetColor(&WHITE);
            rt.DrawTextLayout(
                Vector2 {
                    X: left + px,
                    Y: top + py,
                },
                &layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }

    unsafe fn panel(&self, rt: &ID2D1RenderTarget, r: &D2D_RECT_F, radius: f32) {
        let brush = &self.bound.as_ref().expect("bound").brush;
        unsafe {
            brush.SetColor(&D2D1_COLOR_F {
                a: PANEL_ALPHA,
                ..BLACK
            });
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: *r,
                    radiusX: radius,
                    radiusY: radius,
                },
                brush,
            );
        }
    }

    fn toolbar(&mut self, rt: &ID2D1RenderTarget, scene: &SnipScene) -> Result<()> {
        let s = scene.scale;
        let p = scene.palette;
        let ann = scene.annotator;
        let pad = TOOLBAR_PAD_DIP * s;
        let kind = ann.style_kind().unwrap_or(Kind::Pen);
        // 第 i 段是最粗那段的幾成（預覽照這個縮）；只有分段的工具才會問。
        let size_frac = |i: usize| kind.width_dip(i) / kind.width_dip(SIZES - 1);
        let amount = ann
            .amount()
            .map(|v| self.text(&v.to_string(), s))
            .transpose()?;
        let range = kind.amount_range();
        // 文字工具的粗細畫成三個大小不同的「A」，放大鏡寫倍數。
        let previews = if matches!(kind, Kind::Text | Kind::Magnify) {
            (0..SIZES)
                .map(|i| {
                    let (size, label) = if kind == Kind::Text {
                        (PREVIEW_TEXT_DIP * size_frac(i) * s, "A")
                    } else {
                        (PREVIEW_MAGNIFY_DIP * s, MAGNIFY_PREVIEWS[i])
                    };
                    let format = mark_format(&self.gfx.dwrite, &mut self.mark_formats, size)?;
                    let layout = text_layout(&self.gfx.dwrite, &format, label)?;
                    let mut m = DWRITE_TEXT_METRICS::default();
                    unsafe { layout.GetMetrics(&mut m)? };
                    Ok(Some((layout, m.width, m.height)))
                })
                .collect::<Result<Vec<_>>>()?
        } else {
            vec![None; SIZES]
        };
        // 文字樣子的按鈕：一個「A」照那個樣子畫。
        let look_glyph = if kind == Kind::Text {
            let format = mark_format(
                &self.gfx.dwrite,
                &mut self.mark_formats,
                PREVIEW_LOOK_DIP * s,
            )?;
            Some(text_layout(&self.gfx.dwrite, &format, "A")?)
        } else {
            None
        };
        let radius = theme::RADIUS_MD * s;
        let bound = self.bound.as_mut().expect("bound");
        let brush = bound.brush.clone();
        let round = |rect: D2D_RECT_F, r: f32| D2D1_ROUNDED_RECT {
            rect,
            radiusX: r,
            radiusY: r,
        };
        for row in &scene.toolbar {
            unsafe {
                brush.SetColor(&p.surface.d2d());
                rt.FillRoundedRectangle(&round(row.panel, radius), &brush);
                brush.SetColor(&p.border.d2d());
                rt.DrawRoundedRectangle(&round(row.panel, radius), &brush, s, None);
                for &x in &row.dividers {
                    rt.DrawLine(
                        Vector2 {
                            X: x,
                            Y: row.panel.top + 2.0 * pad,
                        },
                        Vector2 {
                            X: x,
                            Y: row.panel.bottom - 2.0 * pad,
                        },
                        &brush,
                        s,
                        None,
                    );
                }
            }
            for &(tool, r) in &row.buttons {
                let disabled = match tool {
                    Tool::Undo => !ann.can_undo(),
                    Tool::Redo => !ann.can_redo(),
                    Tool::Less => range
                        .as_ref()
                        .zip(ann.amount())
                        .is_some_and(|(r, v)| v <= *r.start()),
                    Tool::More => range
                        .as_ref()
                        .zip(ann.amount())
                        .is_some_and(|(r, v)| v >= *r.end()),
                    _ => false,
                };
                let shown = &scene.style_shown;
                let active = match tool {
                    Tool::Mark(k) => ann.tool == Some(k),
                    Tool::Size(i) => shown.size == i,
                    Tool::Look(l) => shown.look == l,
                    Tool::Oval(o) => shown.oval == o,
                    Tool::Color(i) => shown.color == Some(i),
                    Tool::Custom => shown.color == Some(CUSTOM_COLOR),
                    _ => false,
                };
                let hovered = scene.hover_tool == Some(tool) && !disabled;
                let pressed = hovered && scene.pressed_tool == Some(tool);
                // 拿著的工具、選中的粗細是實心強調色（跟滑過去的淡底分得開）；顏色的選中是外面那一圈。
                // 按下去比滑過更深一階（強調色的跟著用強調色的那一組）。
                let fill = match tool {
                    // 數字不是按鈕：滑過、按下都不變色。滑桿自己畫圓鈕的滑過、按下。
                    Tool::Amount | Tool::Slider => None,
                    _ if active && !matches!(tool, Tool::Color(_) | Tool::Custom) => {
                        Some(if pressed {
                            p.accent_pressed
                        } else if hovered {
                            p.accent_hover
                        } else {
                            p.accent
                        })
                    }
                    _ if pressed => Some(p.border_strong),
                    _ => hovered.then_some(p.hover),
                };
                let ink = if active { p.on_accent } else { p.text };
                let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
                let center = Vector2 { X: cx, Y: cy };
                let circle = |radius: f32| D2D1_ELLIPSE {
                    point: center,
                    radiusX: radius,
                    radiusY: radius,
                };
                unsafe {
                    if let Some(c) = fill {
                        brush.SetColor(&c.d2d());
                        rt.FillRoundedRectangle(&round(r, theme::RADIUS_SM * s), &brush);
                    }
                    match tool {
                        Tool::Move => {
                            brush.SetColor(&p.text_muted.d2d());
                            let g = MOVE_DOT_GAP_DIP * s;
                            for i in [-0.5, 0.5] {
                                for j in [-1.0, 0.0, 1.0] {
                                    rt.FillEllipse(
                                        &D2D1_ELLIPSE {
                                            point: Vector2 {
                                                X: cx + i * g,
                                                Y: cy + j * g,
                                            },
                                            radiusX: MOVE_DOT_DIP * s,
                                            radiusY: MOVE_DOT_DIP * s,
                                        },
                                        &brush,
                                    );
                                }
                            }
                        }
                        Tool::Less | Tool::More => {
                            let color = if disabled { p.text_disabled } else { ink };
                            brush.SetColor(&color.d2d());
                            let (k, w) = (STEPPER_SIGN_DIP * s, STEPPER_SIGN_WIDTH_DIP * s);
                            rt.DrawLine(
                                Vector2 { X: cx - k, Y: cy },
                                Vector2 { X: cx + k, Y: cy },
                                &brush,
                                w,
                                None,
                            );
                            if tool == Tool::More {
                                rt.DrawLine(
                                    Vector2 { X: cx, Y: cy - k },
                                    Vector2 { X: cx, Y: cy + k },
                                    &brush,
                                    w,
                                    None,
                                );
                            }
                        }
                        Tool::Slider => {
                            if let (Some(range), Some(v)) = (&range, ann.amount()) {
                                let (x0, x1) = slider_track(&r, s);
                                let span = (range.end() - range.start()).max(1) as f32;
                                let kx = x0 + (v - range.start()) as f32 / span * (x1 - x0);
                                let half = SLIDER_TRACK_DIP * s / 2.0;
                                brush.SetColor(&p.text.with_alpha(SLIDER_TRACK_ALPHA));
                                rt.FillRoundedRectangle(
                                    &round(rectf(x0, cy - half, x1, cy + half), half),
                                    &brush,
                                );
                                brush.SetColor(&p.accent.d2d());
                                rt.FillRoundedRectangle(
                                    &round(rectf(x0, cy - half, kx, cy + half), half),
                                    &brush,
                                );
                                // 圓鈕：拖著（游標拖出滑桿外也算）比滑過深一階。
                                let knob = if scene.pressed_tool == Some(Tool::Slider) {
                                    p.accent_pressed
                                } else if hovered {
                                    p.accent_hover
                                } else {
                                    p.accent
                                };
                                let at = D2D1_ELLIPSE {
                                    point: Vector2 { X: kx, Y: cy },
                                    radiusX: SLIDER_KNOB_DIP * s,
                                    radiusY: SLIDER_KNOB_DIP * s,
                                };
                                brush.SetColor(&knob.d2d());
                                rt.FillEllipse(&at, &brush);
                                brush.SetColor(&p.surface.d2d());
                                rt.DrawEllipse(&at, &brush, SLIDER_KNOB_RING_DIP * s, None);
                            }
                        }
                        Tool::Amount => {
                            if let Some((layout, tw, th)) = &amount {
                                brush.SetColor(&p.text.d2d());
                                rt.DrawTextLayout(
                                    Vector2 {
                                        X: cx - tw / 2.0,
                                        Y: cy - th / 2.0,
                                    },
                                    layout,
                                    &brush,
                                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                                );
                            }
                        }
                        Tool::Size(i) => {
                            let frac = size_frac(i);
                            brush.SetColor(&ink.d2d());
                            match (kind, &previews[i]) {
                                (Kind::Text | Kind::Magnify, Some((layout, tw, th))) => rt
                                    .DrawTextLayout(
                                        Vector2 {
                                            X: cx - tw / 2.0,
                                            Y: cy - th / 2.0,
                                        },
                                        layout,
                                        &brush,
                                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                                    ),
                                (Kind::Step, _) => {
                                    rt.FillEllipse(
                                        &circle(PREVIEW_STEP_DIP * frac * s / 2.0),
                                        &brush,
                                    );
                                }
                                (Kind::Spotlight, _) => {
                                    // 一圈暗（越深越不透明），中間亮的一格。
                                    let (half, hole) = (
                                        PREVIEW_SPOT_DIP * s / 2.0,
                                        PREVIEW_SPOT_HOLE_DIP * s / 2.0,
                                    );
                                    brush.SetColor(&ink.with_alpha(kind.width_dip(i)));
                                    for band in [
                                        rectf(cx - half, cy - half, cx + half, cy - hole),
                                        rectf(cx - half, cy + hole, cx + half, cy + half),
                                        rectf(cx - half, cy - hole, cx - hole, cy + hole),
                                        rectf(cx + hole, cy - hole, cx + half, cy + hole),
                                    ] {
                                        rt.FillRectangle(&band, &brush);
                                    }
                                }
                                _ => {
                                    let w = (PREVIEW_LINE_DIP * frac * s).max(s);
                                    let half = PREVIEW_LINE_LEN_DIP * s / 2.0;
                                    rt.FillRoundedRectangle(
                                        &round(
                                            rectf(cx - half, cy - w / 2.0, cx + half, cy + w / 2.0),
                                            w / 2.0,
                                        ),
                                        &brush,
                                    );
                                }
                            }
                        }
                        Tool::Look(look) => {
                            if let Some(layout) = &look_glyph {
                                let mut m = DWRITE_TEXT_METRICS::default();
                                layout.GetMetrics(&mut m)?;
                                let at = (cx - m.width / 2.0, cy - m.height / 2.0);
                                // 預覽不管選了什麼顏色：底、描邊用字的顏色，字挖成按鈕底下的顏色。
                                let hole = fill.unwrap_or(p.surface);
                                let (color, other) = match look {
                                    TextLook::Plain => (ink, ink),
                                    TextLook::Boxed => (ink, hole),
                                    TextLook::Outlined => (hole, ink),
                                };
                                styled_text(
                                    rt,
                                    &brush,
                                    layout,
                                    at,
                                    PREVIEW_LOOK_DIP * s,
                                    look,
                                    color,
                                    other,
                                )?;
                            }
                        }
                        Tool::Color(_) | Tool::Custom => {
                            let swatch = match tool {
                                Tool::Color(i) => Some(COLORS[i]),
                                _ => ann.style.custom.map(|_| {
                                    // 自訂色塊永遠畫使用者挑的那個顏色（不是選著的標註的）。
                                    snip_mark::Style {
                                        color: CUSTOM_COLOR,
                                        ..ann.style
                                    }
                                    .rgba()
                                }),
                            };
                            if let Some(c) = swatch {
                                brush.SetColor(&c.d2d());
                                rt.FillEllipse(&circle(SWATCH_DIP * s), &brush);
                                brush.SetColor(&p.text.with_alpha(SWATCH_EDGE_ALPHA));
                                rt.DrawEllipse(&circle(SWATCH_DIP * s), &brush, s, None);
                            } else {
                                let dashed = rt.GetFactory()?.CreateStrokeStyle(
                                    &D2D1_STROKE_STYLE_PROPERTIES {
                                        dashStyle: D2D1_DASH_STYLE_DASH,
                                        ..Default::default()
                                    },
                                    None,
                                )?;
                                brush.SetColor(&ink.d2d());
                                rt.DrawEllipse(&circle(SWATCH_DIP * s), &brush, 1.5 * s, &dashed);
                                let k = CUSTOM_PLUS_DIP * s;
                                rt.DrawLine(
                                    Vector2 { X: cx - k, Y: cy },
                                    Vector2 { X: cx + k, Y: cy },
                                    &brush,
                                    1.5 * s,
                                    None,
                                );
                                rt.DrawLine(
                                    Vector2 { X: cx, Y: cy - k },
                                    Vector2 { X: cx, Y: cy + k },
                                    &brush,
                                    1.5 * s,
                                    None,
                                );
                            }
                            if active {
                                brush.SetColor(&p.accent.d2d());
                                rt.DrawEllipse(
                                    &circle(SWATCH_RING_DIP * s),
                                    &brush,
                                    SWATCH_RING_WIDTH_DIP * s,
                                    None,
                                );
                            }
                        }
                        _ => {}
                    }
                }
                let Some(icon) = tool.icon() else {
                    continue;
                };
                let color = if disabled {
                    p.text_disabled
                } else if active {
                    p.on_accent
                } else if tool == Tool::Copy {
                    p.accent
                } else {
                    p.text
                };
                let size = ICON_DIP * s;
                if let Some(doc) = bound.icons.doc(icon, color, size) {
                    let x = cx - size / 2.0;
                    let y = cy - size / 2.0;
                    bound
                        .icons
                        .draw(&doc, &Matrix3x2::translation(x.round(), y.round()));
                }
            }
        }
        Ok(())
    }

    /// 滑過工具列的按鈕：浮出名稱（和按鍵的鍵帽）。放在離另一列遠的那邊，螢幕邊放不下就換邊。
    fn tooltip(&mut self, rt: &ID2D1RenderTarget, scene: &SnipScene) -> Result<()> {
        let Some(tool) = scene.hover_tool else {
            return Ok(());
        };
        let Some((ri, button)) = scene.toolbar.iter().enumerate().find_map(|(ri, row)| {
            row.buttons
                .iter()
                .find(|(t, _)| *t == tool)
                .map(|&(_, r)| (ri, r))
        }) else {
            return Ok(());
        };
        let s = scene.scale;
        let (name, key) = tool.tip(scene.pin_key, scene.annotator.style_kind());
        let (name_layout, nw, nh) = self.text(name, s)?;
        let key_layout = key.map(|k| self.key_text(&k, s)).transpose()?;
        let (px, py) = (LABEL_PAD_X_DIP * s, LABEL_PAD_Y_DIP * s);
        let key_w = key_layout.as_ref().map_or(0.0, |(_, kw, kh)| {
            CUE_GAP_DIP * s + keycap_size(*kw, *kh, s).0
        });
        let line = nh + 2.0 * KEYCAP_PAD_Y_DIP * s;
        let (bw, bh) = (nw + key_w + 2.0 * px, line + 2.0 * py);
        let row = &scene.toolbar[ri];
        let other_above = scene
            .toolbar
            .iter()
            .enumerate()
            .any(|(i, r)| i != ri && r.panel.top < row.panel.top);
        let gap = TIP_GAP_DIP * s;
        let m = &scene.monitor;
        let above = row.panel.top - gap - bh;
        let below = row.panel.bottom + gap;
        let top = if (other_above || above < m.top as f32) && below + bh <= m.bottom as f32 {
            below
        } else {
            above
        };
        let left = ((button.left + button.right) / 2.0 - bw / 2.0)
            .min(m.right as f32 - bw)
            .max(m.left as f32);
        let brush = self.bound.as_ref().expect("bound").brush.clone();
        unsafe {
            self.panel(rt, &rectf(left, top, left + bw, top + bh), bh / 4.0);
            brush.SetColor(&WHITE);
            let cy = top + bh / 2.0;
            rt.DrawTextLayout(
                Vector2 {
                    X: left + px,
                    Y: cy - nh / 2.0,
                },
                &name_layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            if let Some((layout, kw, kh)) = &key_layout {
                let x = left + px + nw + CUE_GAP_DIP * s;
                self.keycap(rt, layout, *kw, *kh, x, cy, s, WHITE);
            }
        }
        Ok(())
    }

    /// 鍵帽：圓角外框裡寫按鍵名稱，垂直置中在 `cy`。回傳整顆的寬度。
    #[allow(clippy::too_many_arguments)]
    unsafe fn keycap(
        &self,
        rt: &ID2D1RenderTarget,
        layout: &IDWriteTextLayout,
        tw: f32,
        th: f32,
        x: f32,
        cy: f32,
        s: f32,
        color: D2D1_COLOR_F,
    ) -> f32 {
        let brush = &self.bound.as_ref().expect("bound").brush;
        let (w, h) = keycap_size(tw, th, s);
        let r = rectf(x, cy - h / 2.0, x + w, cy + h / 2.0);
        unsafe {
            brush.SetColor(&color);
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rectf(
                        r.left + s / 2.0,
                        r.top + s / 2.0,
                        r.right - s / 2.0,
                        r.bottom - s / 2.0,
                    ),
                    radiusX: KEYCAP_RADIUS_DIP * s,
                    radiusY: KEYCAP_RADIUS_DIP * s,
                },
                brush,
                s,
                None,
            );
            rt.DrawTextLayout(
                Vector2 {
                    X: x + (w - tw) / 2.0,
                    Y: cy - th / 2.0,
                },
                layout,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        w
    }

    /// 放大鏡：滑鼠右下方（放不下就換邊），上面是放大的像素，下面是座標、色碼。
    fn magnifier(&mut self, rt: &ID2D1RenderTarget, scene: &SnipScene) -> Result<()> {
        let s = scene.scale;
        let zoom = (MAG_ZOOM_DIP * s).round();
        let (vw, vh) = (MAG_COLS as f32 * zoom, MAG_ROWS as f32 * zoom);
        let pad = MAG_PAD_DIP * s;
        let line = MAG_LINE_DIP * s;
        let (x, y) = scene.cursor;
        let color = scene.image.rgb(x, y);
        let texts = [
            format!("{}, {}", x + scene.origin.0, y + scene.origin.1),
            color.map(|c| color_text(c, scene.hex)).unwrap_or_default(),
        ];
        let mut hints = vec![COLOR_HINT, FORMAT_HINT];
        if scene.layers {
            hints.push(LAYERS_HINT);
        }
        if scene.recall {
            hints.push(RECALL_HINT);
        }
        let rows = texts.len() + hints.len();
        let (bw, bh) = (vw + 2.0 * pad, vh + 3.0 * pad + rows as f32 * line);
        let offset = MAG_OFFSET_DIP * s;
        let (cx, cy) = (scene.cursor.0 as f32, scene.cursor.1 as f32);
        let m = &scene.monitor;
        let mut left = cx + offset;
        if left + bw > m.right as f32 {
            left = cx - offset - bw;
        }
        let mut top = cy + offset;
        if top + bh > m.bottom as f32 {
            top = cy - offset - bh;
        }
        let (vx, vy) = (left + pad, top + pad);
        let layouts = texts
            .iter()
            .map(|t| self.text(t, s))
            .collect::<Result<Vec<_>>>()?;
        let hint_layouts = hints
            .iter()
            .map(|&(cue, label)| {
                let key = match cue {
                    Cue::Key(k) => Some(self.key_text(k, s)?),
                    Cue::Wheel => None,
                };
                Ok((key, self.text(label, s)?))
            })
            .collect::<Result<Vec<_>>>()?;
        let wheel = self.bound.as_mut().expect("bound").icons.doc(
            Icon::MouseScroll,
            HINT_GRAY,
            HINT_ICON_DIP * s,
        );
        let bound = self.bound.as_ref().expect("bound");
        let (bitmap, brush) = (bound.bitmap.clone(), bound.brush.clone());
        unsafe {
            self.panel(
                rt,
                &rectf(left, top, left + bw, top + bh),
                theme::RADIUS_SM * s,
            );
            brush.SetColor(&BLACK);
            rt.FillRectangle(&rectf(vx, vy, vx + vw, vy + vh), &brush);
            // 只取圖裡有的那部分：靠近螢幕邊緣時，超出去的格子留黑。
            let (sx0, sy0) = (x - MAG_COLS / 2, y - MAG_ROWS / 2);
            let (cl, ct) = (sx0.max(0), sy0.max(0));
            let cr = (sx0 + MAG_COLS).min(scene.image.width);
            let cb = (sy0 + MAG_ROWS).min(scene.image.height);
            if cr > cl && cb > ct {
                let dest = rectf(
                    vx + (cl - sx0) as f32 * zoom,
                    vy + (ct - sy0) as f32 * zoom,
                    vx + (cr - sx0) as f32 * zoom,
                    vy + (cb - sy0) as f32 * zoom,
                );
                rt.DrawBitmap(
                    &bitmap,
                    Some(&dest),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                    Some(&rectf(cl as f32, ct as f32, cr as f32, cb as f32)),
                );
            }
            let (mx, my) = (
                vx + (MAG_COLS / 2) as f32 * zoom,
                vy + (MAG_ROWS / 2) as f32 * zoom,
            );
            brush.SetColor(&scene.palette.accent.with_alpha(CROSS_ALPHA));
            rt.FillRectangle(&rectf(vx, my, mx, my + zoom), &brush);
            rt.FillRectangle(&rectf(mx + zoom, my, vx + vw, my + zoom), &brush);
            rt.FillRectangle(&rectf(mx, vy, mx + zoom, my), &brush);
            rt.FillRectangle(&rectf(mx, my + zoom, mx + zoom, vy + vh), &brush);
            brush.SetColor(&WHITE);
            rt.DrawRectangle(&rectf(mx, my, mx + zoom, my + zoom), &brush, s, None);
            let mut ty = vy + vh + pad;
            for (i, (layout, _, th)) in layouts.iter().enumerate() {
                let mut tx = vx;
                if i == 1
                    && let Some((r, g, b)) = color
                {
                    let sw = MAG_SWATCH_DIP * s;
                    let sy = ty + (line - sw) / 2.0;
                    brush.SetColor(&D2D1_COLOR_F {
                        r: f32::from(r) / 255.0,
                        g: f32::from(g) / 255.0,
                        b: f32::from(b) / 255.0,
                        a: 1.0,
                    });
                    rt.FillRectangle(&rectf(tx, sy, tx + sw, sy + sw), &brush);
                    brush.SetColor(&WHITE);
                    rt.DrawRectangle(&rectf(tx, sy, tx + sw, sy + sw), &brush, s, None);
                    tx += sw + pad;
                }
                brush.SetColor(&WHITE);
                rt.DrawTextLayout(
                    Vector2 {
                        X: tx,
                        Y: ty + (line - th) / 2.0,
                    },
                    layout,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
                ty += line;
            }
            let gray = HINT_GRAY.d2d();
            // 鍵帽、滾輪排成一欄置中，後面的字對齊在同一條線上。
            let icon = HINT_ICON_DIP * s;
            let cue_col = hint_layouts
                .iter()
                .map(|(key, _)| {
                    key.as_ref()
                        .map_or(icon, |(_, kw, kh)| keycap_size(*kw, *kh, s).0)
                })
                .fold(0.0, f32::max);
            for (key, (label, _, lh)) in &hint_layouts {
                let cy = ty + line / 2.0;
                match key {
                    Some((layout, kw, kh)) => {
                        let x = vx + (cue_col - keycap_size(*kw, *kh, s).0) / 2.0;
                        self.keycap(rt, layout, *kw, *kh, x, cy, s, gray);
                    }
                    None => {
                        if let Some(doc) = &wheel {
                            let x = vx + (cue_col - icon) / 2.0;
                            self.bound.as_ref().expect("bound").icons.draw(
                                doc,
                                &Matrix3x2::translation(x.round(), (cy - icon / 2.0).round()),
                            );
                        }
                    }
                }
                brush.SetColor(&gray);
                rt.DrawTextLayout(
                    Vector2 {
                        X: vx + cue_col + CUE_GAP_DIP * s,
                        Y: cy - lh / 2.0,
                    },
                    label,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
                ty += line;
            }
        }
        Ok(())
    }
}

/// 鍵帽的寬高：字加上邊距，至少是正方形（逗號這種窄字也看得出是一顆鍵）。
fn keycap_size(tw: f32, th: f32, s: f32) -> (f32, f32) {
    let h = th + 2.0 * KEYCAP_PAD_Y_DIP * s;
    ((tw + 2.0 * KEYCAP_PAD_X_DIP * s).max(h), h)
}

fn point((x, y): snip_mark::Point) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn corners(a: snip_mark::Point, b: snip_mark::Point) -> D2D_RECT_F {
    rectf(a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))
}

fn mark_format(
    dwrite: &IDWriteFactory,
    formats: &mut HashMap<u32, IDWriteTextFormat>,
    size: f32,
) -> Result<IDWriteTextFormat> {
    let key = (size * 100.0).round() as u32;
    if let Some(f) = formats.get(&key) {
        return Ok(f.clone());
    }
    let format = unsafe {
        dwrite.CreateTextFormat(
            &HSTRING::from(theme::FONT_FAMILY),
            None,
            DWRITE_FONT_WEIGHT_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            &HSTRING::from(LOCALE),
        )?
    };
    formats.insert(key, format.clone());
    Ok(format)
}

fn text_layout(
    dwrite: &IDWriteFactory,
    format: &IDWriteTextFormat,
    text: &str,
) -> Result<IDWriteTextLayout> {
    let wide: Vec<u16> = text.encode_utf16().collect();
    unsafe { dwrite.CreateTextLayout(&wide, format, f32::MAX / 4.0, f32::MAX / 4.0) }
}

/// 畫標註。`editing` 是畫面上才有的（強調色、縮放比例）：打字中的字加上虛線框與游標，
/// 回傳游標的位置。輸出的圖不給，只畫打完的。
pub fn draw_marks(
    rt: &ID2D1RenderTarget,
    dwrite: &IDWriteFactory,
    formats: &mut HashMap<u32, IDWriteTextFormat>,
    annotator: &Annotator,
    editing: Option<(Rgba, f32)>,
) -> Result<Option<D2D_RECT_F>> {
    unsafe {
        // 幾何形狀要跟畫布同一個工廠做（截圖畫面的畫布有自己的工廠）。
        let factory = rt.GetFactory()?;
        let brush = rt.CreateSolidColorBrush(&BLACK, None)?;
        let round = factory.CreateStrokeStyle(
            &D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            },
            None,
        )?;
        spotlight(rt, &factory, &brush, annotator)?;
        for m in annotator.marks() {
            draw_mark(rt, &factory, &brush, &round, dwrite, formats, m)?;
        }
        // 選起來的標註：外面一圈強調色的虛線；游標停著的（可以點起來）細一點、淡一點。
        if let Some((accent, s)) = editing {
            let dashed = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    dashStyle: D2D1_DASH_STYLE_DASH,
                    ..Default::default()
                },
                None,
            )?;
            let pad = SELECTED_PAD_DIP * s;
            for (bounds, width, alpha) in [
                (annotator.hovered_bounds(), HOVERED_LINE_DIP, HOVERED_ALPHA),
                (annotator.selected_bounds(), SELECTED_LINE_DIP, 1.0),
            ] {
                let Some((a, b)) = bounds else {
                    continue;
                };
                brush.SetColor(&accent.with_alpha(alpha));
                rt.DrawRectangle(
                    &rectf(a.0 - pad, a.1 - pad, b.0 + pad, b.1 + pad),
                    &brush,
                    width * s,
                    &dashed,
                );
            }
        }
        let (Some(t), Some((accent, s)), Some((color, size, look))) =
            (annotator.typing(), editing, annotator.typing_style())
        else {
            return Ok(None);
        };
        let (line, comp, caret_at) = t.line.display();
        let format = mark_format(dwrite, formats, size)?;
        let layout = text_layout(dwrite, &format, &line)?;
        if let Some(range) = comp {
            layout.SetUnderline(true, range)?;
        }
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics)?;
        let pad = TYPING_PAD_DIP * s;
        let (x, y) = t.at;
        let frame = rectf(
            x - pad,
            y - pad,
            x + metrics.width.max(size) + pad,
            y + metrics.height + pad,
        );
        let dashed = factory.CreateStrokeStyle(
            &D2D1_STROKE_STYLE_PROPERTIES {
                dashStyle: D2D1_DASH_STYLE_DASH,
                ..Default::default()
            },
            None,
        )?;
        brush.SetColor(&accent.d2d());
        rt.DrawRectangle(&frame, &brush, s, &dashed);
        styled_text(
            rt,
            &brush,
            &layout,
            t.at,
            size,
            look,
            color,
            contrast(color),
        )?;
        brush.SetColor(&color.d2d());
        let (mut cx, mut cy) = (0.0f32, 0.0f32);
        let mut hit = DWRITE_HIT_TEST_METRICS::default();
        layout.HitTestTextPosition(caret_at, false, &mut cx, &mut cy, &mut hit)?;
        let caret = rectf(
            x + cx,
            y + cy,
            x + cx + (size * CARET_PER_FONT).max(1.0),
            y + cy + hit.height,
        );
        rt.FillRectangle(&caret, &brush);
        Ok(Some(caret))
    }
}

/// 配在 `c` 上面讀得清楚的字色：亮的配深色，暗的配白色。
fn contrast(c: Rgba) -> Rgba {
    if 0.299 * c.r + 0.587 * c.g + 0.114 * c.b > LIGHT_ABOVE {
        COLORS[4]
    } else {
        Rgba {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        }
    }
}

/// 照樣子畫一段字：`color` 是選的顏色，`other` 是配它的（底色版的字、描邊版的邊）。
#[allow(clippy::too_many_arguments)]
unsafe fn styled_text(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    layout: &IDWriteTextLayout,
    at: snip_mark::Point,
    size: f32,
    look: TextLook,
    color: Rgba,
    other: Rgba,
) -> Result<()> {
    unsafe {
        let ink = match look {
            TextLook::Plain | TextLook::Outlined => color,
            TextLook::Boxed => {
                let mut m = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut m)?;
                let pad = size * TEXT_BOX_PAD_PER_FONT;
                let r = size * TEXT_BOX_RADIUS_PER_FONT;
                brush.SetColor(&color.d2d());
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rectf(
                            at.0 + m.left - pad,
                            at.1 + m.top - pad / 2.0,
                            at.0 + m.left + m.width + pad,
                            at.1 + m.top + m.height + pad / 2.0,
                        ),
                        radiusX: r,
                        radiusY: r,
                    },
                    brush,
                );
                other
            }
        };
        if look == TextLook::Outlined {
            let k = (size * TEXT_OUTLINE_PER_FONT).max(1.0);
            brush.SetColor(&other.d2d());
            for (dx, dy) in OUTLINE_DIRECTIONS {
                rt.DrawTextLayout(
                    point((at.0 + dx * k, at.1 + dy * k)),
                    layout,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
        }
        brush.SetColor(&ink.d2d());
        rt.DrawTextLayout(point(at), layout, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
    }
    Ok(())
}

/// 聚光燈：所有框以外蓋一片黑（暗的程度照最後拉的那個），畫在其他標註底下。
unsafe fn spotlight(
    rt: &ID2D1RenderTarget,
    factory: &ID2D1Factory,
    brush: &ID2D1SolidColorBrush,
    annotator: &Annotator,
) -> Result<()> {
    let spots: Vec<(D2D_RECT_F, Rgba)> = annotator
        .marks()
        .filter_map(|m| match m.shape {
            Shape::Spotlight { a, b } => Some((corners(a, b), m.color)),
            _ => None,
        })
        .collect();
    let Some(&(_, color)) = spots.last() else {
        return Ok(());
    };
    unsafe {
        let r = SPOTLIGHT_REACH;
        let mut dark: ID2D1Geometry = factory
            .CreateRectangleGeometry(&rectf(-r, -r, r, r))?
            .cast()?;
        for (hole, _) in &spots {
            let hole = factory.CreateRectangleGeometry(hole)?;
            let path = factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            dark.CombineWithGeometry(
                &hole,
                D2D1_COMBINE_MODE_EXCLUDE,
                None,
                D2D1_DEFAULT_FLATTENING_TOLERANCE,
                &sink,
            )?;
            sink.Close()?;
            dark = path.cast()?;
        }
        brush.SetColor(&color.d2d());
        rt.FillGeometry(&dark, brush, None);
    }
    Ok(())
}

/// 小圖貼成畫布上的圖。
unsafe fn patch_bitmap(rt: &ID2D1RenderTarget, patch: &Patch) -> Result<ID2D1Bitmap> {
    unsafe {
        rt.CreateBitmap(
            D2D_SIZE_U {
                width: patch.cols as u32,
                height: patch.rows as u32,
            },
            Some(patch.pixels.as_ptr() as *const _),
            patch.cols as u32 * 4,
            &D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            },
        )
    }
}

unsafe fn draw_mark(
    rt: &ID2D1RenderTarget,
    factory: &ID2D1Factory,
    brush: &ID2D1SolidColorBrush,
    round: &ID2D1StrokeStyle,
    dwrite: &IDWriteFactory,
    formats: &mut HashMap<u32, IDWriteTextFormat>,
    m: &Mark,
) -> Result<()> {
    let w = m.width;
    unsafe {
        brush.SetColor(&m.color.d2d());
        match &m.shape {
            Shape::Rect { a, b } => rt.DrawRectangle(&corners(*a, *b), brush, w, round),
            Shape::Line { from, to } => rt.DrawLine(point(*from), point(*to), brush, w, round),
            Shape::Ellipse { a, b } => {
                let r = corners(*a, *b);
                rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: (r.left + r.right) / 2.0,
                            Y: (r.top + r.bottom) / 2.0,
                        },
                        radiusX: (r.right - r.left) / 2.0,
                        radiusY: (r.bottom - r.top) / 2.0,
                    },
                    brush,
                    w,
                    round,
                );
            }
            Shape::Arrow { from, to } => {
                let Some([tip, l, r]) = snip_mark::arrow_head(*from, *to, w) else {
                    return Ok(());
                };
                // 線畫到頭的底邊為止：圓頭不會從尖端戳出去。
                let base = ((l.0 + r.0) / 2.0, (l.1 + r.1) / 2.0);
                rt.DrawLine(point(*from), point(base), brush, w, round);
                let head = factory.CreatePathGeometry()?;
                let sink = head.Open()?;
                sink.BeginFigure(point(tip), D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLine(point(l));
                sink.AddLine(point(r));
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
                rt.FillGeometry(&head, brush, None);
            }
            Shape::Stroke { points, marker } => {
                if *marker {
                    brush.SetColor(&m.color.with_alpha(snip_mark::MARKER_ALPHA));
                }
                if let [only] = points.as_slice() {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: point(*only),
                            radiusX: w / 2.0,
                            radiusY: w / 2.0,
                        },
                        brush,
                    );
                    return Ok(());
                }
                // 整條一個形狀：螢光筆自己疊到的地方不會變深。
                let path = factory.CreatePathGeometry()?;
                let sink = path.Open()?;
                sink.BeginFigure(point(points[0]), D2D1_FIGURE_BEGIN_HOLLOW);
                for &p in &points[1..] {
                    sink.AddLine(point(p));
                }
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                rt.DrawGeometry(&path, brush, w, round);
            }
            Shape::Mosaic {
                a, b, cells, oval, ..
            } => {
                let layer = oval_layer(rt, factory, *a, *b, *oval)?;
                for (a, (r, g, b)) in cells {
                    brush.SetColor(&D2D1_COLOR_F {
                        r: f32::from(*r) / 255.0,
                        g: f32::from(*g) / 255.0,
                        b: f32::from(*b) / 255.0,
                        a: 1.0,
                    });
                    rt.FillRectangle(
                        &rectf(a.left as f32, a.top as f32, a.right as f32, a.bottom as f32),
                        brush,
                    );
                }
                if layer {
                    rt.PopLayer();
                }
            }
            Shape::Blur {
                a, b, grid, oval, ..
            } => {
                if grid.cols <= 0 || grid.rows <= 0 {
                    return Ok(());
                }
                let small = patch_bitmap(rt, grid)?;
                let layer = oval_layer(rt, factory, *a, *b, *oval)?;
                let clip = Area::from_corners(*a, *b);
                let k = grid.block as f32;
                rt.PushAxisAlignedClip(
                    &rectf(
                        clip.left as f32,
                        clip.top as f32,
                        clip.right as f32,
                        clip.bottom as f32,
                    ),
                    D2D1_ANTIALIAS_MODE_ALIASED,
                );
                // 一格的顏色在格子正中間，平滑放大：格子之間漸層過去，就是糊掉的樣子。
                rt.DrawBitmap(
                    &small,
                    Some(&rectf(
                        grid.left as f32 * k,
                        grid.top as f32 * k,
                        (grid.left + grid.cols) as f32 * k,
                        (grid.top + grid.rows) as f32 * k,
                    )),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
                rt.PopAxisAlignedClip();
                if layer {
                    rt.PopLayer();
                }
            }
            Shape::Text { at, text, look } => {
                let format = mark_format(dwrite, formats, w)?;
                let layout = text_layout(dwrite, &format, text)?;
                styled_text(
                    rt,
                    brush,
                    &layout,
                    *at,
                    w,
                    *look,
                    m.color,
                    contrast(m.color),
                )?;
            }
            // 在 `spotlight` 一起畫。
            Shape::Spotlight { .. } => {}
            Shape::Magnify { a, b, zoom, patch } => {
                if patch.cols <= 0 || patch.rows <= 0 {
                    return Ok(());
                }
                let lens = Area::from_corners(*a, *b);
                let (cx, cy) = (
                    (lens.left + lens.right) as f32 / 2.0,
                    (lens.top + lens.bottom) as f32 / 2.0,
                );
                let ellipse = D2D1_ELLIPSE {
                    point: Vector2 { X: cx, Y: cy },
                    radiusX: (lens.right - lens.left) as f32 / 2.0,
                    radiusY: (lens.bottom - lens.top) as f32 / 2.0,
                };
                let small = patch_bitmap(rt, patch)?;
                let fill = rt.CreateBitmapBrush(
                    &small,
                    Some(&D2D1_BITMAP_BRUSH_PROPERTIES {
                        extendModeX: D2D1_EXTEND_MODE_CLAMP,
                        extendModeY: D2D1_EXTEND_MODE_CLAMP,
                        interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    }),
                    None,
                )?;
                // 小圖的 (0, 0) 在整張圖的 (left, top)；以圓心為中心放大 `zoom` 倍。
                let z = *zoom;
                fill.SetTransform(&Matrix3x2 {
                    M11: z,
                    M12: 0.0,
                    M21: 0.0,
                    M22: z,
                    M31: z * patch.left as f32 + cx * (1.0 - z),
                    M32: z * patch.top as f32 + cy * (1.0 - z),
                });
                rt.FillEllipse(&ellipse, &fill);
                rt.DrawEllipse(&ellipse, brush, w, None);
            }
            Shape::Step { at, n } => {
                let r = w / 2.0;
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: point(*at),
                        radiusX: r,
                        radiusY: r,
                    },
                    brush,
                );
                brush.SetColor(&contrast(m.color).d2d());
                let format = mark_format(dwrite, formats, w * STEP_FONT_PER_DIAMETER)?;
                let wide: Vec<u16> = n.to_string().encode_utf16().collect();
                let layout = dwrite.CreateTextLayout(&wide, &format, w, w)?;
                layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                rt.DrawTextLayout(
                    point((at.0 - r, at.1 - r)),
                    &layout,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
        }
    }
    Ok(())
}

/// 選好的那塊加上標註畫成一張圖（複製、存檔、釘圖用）。
pub fn compose(gfx: &Gfx, image: &Image, area: &Area, annotator: &Annotator) -> Result<Image> {
    let crop = image.crop(area);
    let (w, h) = (crop.width as u32, crop.height as u32);
    let format = D2D1_PIXEL_FORMAT {
        format: DXGI_FORMAT_B8G8R8A8_UNORM,
        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
    };
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bitmap =
            wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        let rt = gfx.d2d.CreateWicBitmapRenderTarget(
            &bitmap,
            &D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: format,
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            },
        )?;
        let source = rt.CreateBitmap(
            D2D_SIZE_U {
                width: w,
                height: h,
            },
            Some(crop.pixels.as_ptr() as *const _),
            w * 4,
            &D2D1_BITMAP_PROPERTIES {
                pixelFormat: format,
                dpiX: 96.0,
                dpiY: 96.0,
            },
        )?;
        rt.BeginDraw();
        rt.DrawBitmap(
            &source,
            Some(&rectf(0.0, 0.0, w as f32, h as f32)),
            1.0,
            D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            None,
        );
        // 標註的座標是整張桌面的：挪到這塊的左上角。
        rt.SetTransform(&Matrix3x2::translation(
            -(area.left.max(0) as f32),
            -(area.top.max(0) as f32),
        ));
        let drawn = draw_marks(&rt, &gfx.dwrite, &mut HashMap::new(), annotator, None);
        rt.EndDraw(None, None)?;
        drawn?;
        let mut pixels = vec![0u8; w as usize * h as usize * 4];
        bitmap.CopyPixels(std::ptr::null(), w * 4, &mut pixels)?;
        // 底圖是不透明的，畫上去的東西蓋在它上面，整張還是不透明。
        for px in pixels.chunks_exact_mut(4) {
            px[3] = u8::MAX;
        }
        Ok(Image {
            width: w as i32,
            height: h as i32,
            pixels,
        })
    }
}

fn rectf(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

/// 橢圓的馬賽克、模糊：接下來畫的只留 `a`、`b` 框裡的橢圓（邊緣平滑）。`oval` 是 `false` 什麼都不做；
/// 回傳有沒有推一層，有的話畫完要 `PopLayer`。遮罩要跟畫布同一個工廠做。
unsafe fn oval_layer(
    rt: &ID2D1RenderTarget,
    factory: &ID2D1Factory,
    a: (i32, i32),
    b: (i32, i32),
    oval: bool,
) -> Result<bool> {
    if !oval {
        return Ok(false);
    }
    let r = Area::from_corners(a, b);
    unsafe {
        let mask: ID2D1Geometry = factory
            .CreateEllipseGeometry(&D2D1_ELLIPSE {
                point: Vector2 {
                    X: (r.left + r.right) as f32 / 2.0,
                    Y: (r.top + r.bottom) as f32 / 2.0,
                },
                radiusX: (r.right - r.left) as f32 / 2.0,
                radiusY: (r.bottom - r.top) as f32 / 2.0,
            })?
            .cast()?;
        let layer = rt.CreateLayer(None)?;
        let params = D2D1_LAYER_PARAMETERS {
            contentBounds: rectf(-f32::MAX, -f32::MAX, f32::MAX, f32::MAX),
            geometricMask: std::mem::ManuallyDrop::new(Some(mask)),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: std::mem::ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS_NONE,
        };
        rt.PushLayer(&params, &layer);
        drop(std::mem::ManuallyDrop::into_inner(params.geometricMask));
    }
    Ok(true)
}

/// 滑桿軌道的兩端（x）：按鈕範圍左右各內縮一個圓鈕半徑，圓鈕走到底也不出界。
fn slider_track(r: &D2D_RECT_F, s: f32) -> (f32, f32) {
    (r.left + SLIDER_KNOB_DIP * s, r.right - SLIDER_KNOB_DIP * s)
}

/// 在滑桿（`r`）的 `x` 按下或拖到那裡：對到 `range` 裡的哪個數字（軌道外的夾到兩端）。
pub fn slider_value(r: &D2D_RECT_F, x: f32, range: &RangeInclusive<i32>, s: f32) -> i32 {
    let (x0, x1) = slider_track(r, s);
    let frac = ((x - x0) / (x1 - x0)).clamp(0.0, 1.0);
    range.start() + (frac * (range.end() - range.start()) as f32).round() as i32
}

/// 拉點：白色小方塊、強調色外框，外圍一圈淡淡的暗邊（白色畫面上也找得到）。框選的範圍和選著的標註都用它。
unsafe fn grip_handle(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    (x, y): (f32, f32),
    s: f32,
    accent: D2D1_COLOR_F,
) {
    let hs = HANDLE_DIP * s / 2.0;
    let rect = rectf(x - hs, y - hs, x + hs, y + hs);
    unsafe {
        brush.SetColor(&D2D1_COLOR_F {
            a: HANDLE_HALO_ALPHA,
            ..BLACK
        });
        rt.FillRectangle(
            &rectf(rect.left - s, rect.top - s, rect.right + s, rect.bottom + s),
            brush,
        );
        brush.SetColor(&WHITE);
        rt.FillRectangle(&rect, brush);
        brush.SetColor(&accent);
        rt.DrawRectangle(&rect, brush, BORDER_DIP * s, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_screen_frame_puts_the_toolbar_under_the_mouse_and_a_region_keeps_it_by_the_frame() {
        let work = Area {
            left: 0,
            top: 0,
            right: 1600,
            bottom: 900,
        };
        let center = |r: &Row| (r.panel.left + r.panel.right) / 2.0;
        let rows = toolbar_layout(&work, &work, 1.0, Some(Kind::Rect), Some((800.0, 300.0)));
        assert!((center(&rows[0]) - 800.0).abs() < 1.0);
        assert!(rows[0].panel.top > 300.0 && rows[1].panel.top > rows[0].panel.top);
        // 滑鼠在最下面：排到它上面。
        let rows = toolbar_layout(&work, &work, 1.0, None, Some((800.0, 890.0)));
        assert!(rows[0].panel.bottom < 890.0);
        let region = Area {
            left: 200,
            top: 200,
            right: 900,
            bottom: 500,
        };
        let rows = toolbar_layout(&region, &work, 1.0, None, Some((800.0, 300.0)));
        assert_eq!(rows[0].panel.right, 900.0);
        assert!(rows[0].panel.top > 500.0);
    }

    #[test]
    fn a_dragged_toolbar_moves_as_a_whole_and_stays_on_the_screen() {
        let work = Area {
            left: 0,
            top: 0,
            right: 1600,
            bottom: 900,
        };
        let sel = Area {
            left: 200,
            top: 200,
            right: 900,
            bottom: 500,
        };
        let mut rows = toolbar_layout(&sel, &work, 1.0, Some(Kind::Rect), None);
        let before: Vec<f32> = rows.iter().map(|r| r.panel.left).collect();
        assert_eq!(shift_rows(&mut rows, (50.0, -30.0), &work), (50.0, -30.0));
        let after: Vec<f32> = rows.iter().map(|r| r.panel.left).collect();
        assert_eq!(after, before.iter().map(|x| x + 50.0).collect::<Vec<_>>());
        let (dx, dy) = shift_rows(&mut rows, (-5000.0, 5000.0), &work);
        assert!(dx < 0.0 && dy > 0.0);
        for r in &rows {
            assert!(r.panel.left >= 0.0 && r.panel.bottom <= 900.0);
        }
        assert!(rows.iter().any(|r| r.panel.left == 0.0));
        assert!(rows.iter().any(|r| r.panel.bottom == 900.0));
    }

    #[test]
    fn the_slider_spans_the_whole_range_and_clamps_outside_the_track() {
        let s = 1.5;
        let r = rectf(100.0, 0.0, 100.0 + SLIDER_DIP * s, BUTTON_DIP * s);
        let (x0, x1) = slider_track(&r, s);
        let range = 2..=64;
        assert_eq!(slider_value(&r, x0, &range, s), 2);
        assert_eq!(slider_value(&r, x1, &range, s), 64);
        assert_eq!(slider_value(&r, (x0 + x1) / 2.0, &range, s), 33);
        assert_eq!(slider_value(&r, r.left - 50.0, &range, s), 2);
        assert_eq!(slider_value(&r, r.right + 50.0, &range, s), 64);
    }
}
