//! 框選畫面怎麼畫：凍結的桌面、框外變暗、標註、框線與把手、尺寸、工具列、放大鏡。
//! 座標一律是拍下來那張圖的實體像素；`scale` 是滑鼠所在螢幕的縮放比例，UI 大小乘上它。
//! 標註在畫面上與輸出的圖用同一支 `draw_marks` 畫：看到的就是存下來的。

use std::collections::HashMap;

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
use windows::core::{HSTRING, Result};
use windows_numerics::{Matrix3x2, Vector2};

use crate::icons::{Icon, Icons};
use crate::render::Gfx;
use crate::snip::{Action, color_text};
use crate::snip_io::Image;
use crate::snip_mark::{self, Annotator, COLORS, KINDS, Kind, Mark, SIZES, Shape};
use crate::theme::{self, Palette, Rgba};

/// 框外蓋多深的暗色。
const DIM_ALPHA: f32 = 0.45;
const BORDER_DIP: f32 = 1.5;
const HANDLE_DIP: f32 = 7.0;
/// 尺寸標籤、工具列離框多遠。
const MARGIN_DIP: f32 = 6.0;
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
/// 第二列：粗細是三個大小不同的點，顏色是圓形色塊（選中的外面多一圈）。
const SIZE_DOT_DIP: [f32; SIZES] = [2.5, 4.0, 6.0];
const SWATCH_DIP: f32 = 8.0;
const SWATCH_RING_DIP: f32 = 11.0;
const SWATCH_RING_WIDTH_DIP: f32 = 2.0;
/// 打字中的框：離字多遠、虛線多粗；游標多寬（跟字的大小走）。
const TYPING_PAD_DIP: f32 = 4.0;
const CARET_PER_FONT: f32 = 1.0 / 14.0;
/// 放大鏡：看幾格像素（奇數，正中間那格是滑鼠下的）、一格放多大、離滑鼠多遠。
const MAG_COLS: i32 = 15;
const MAG_ROWS: i32 = 11;
const MAG_ZOOM_DIP: f32 = 8.0;
const MAG_OFFSET_DIP: f32 = 20.0;
const MAG_LINE_DIP: f32 = 20.0;
/// 座標、色碼兩行之後是按鍵提示（顏色淡一點）。
const MAG_HINT_FROM: usize = 2;
const MAG_PAD_DIP: f32 = 6.0;
const MAG_SWATCH_DIP: f32 = 12.0;
/// 放大鏡裡十字的底色。
const CROSS_ALPHA: f32 = 0.35;
/// 放大鏡、尺寸標籤的底：不跟深淺色走，蓋在什麼畫面上都看得清楚（後面的字不能透出來）。
const PANEL_ALPHA: f32 = 0.92;
const FONT_DIP: f32 = 12.0;
const LOCALE: &str = "zh-tw";
const COLOR_HINT: &str = "C 複製色碼";
const RECALL_HINT: &str = ", 叫回上次的範圍";
const LAYERS_HINT: &str = "滾輪 框大一層／小一層";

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
    Mark(Kind),
    Undo,
    Redo,
    Pin,
    Save,
    Cancel,
    Copy,
    /// 第二列：粗細（第幾段）、顏色（`COLORS` 的第幾個）。
    Size(usize),
    Color(usize),
}

impl Tool {
    /// 收尾的按鈕要外面做的事；標註用的按鈕在框選畫面裡就處理掉了。
    pub fn action(self) -> Option<Action> {
        match self {
            Tool::Pin => Some(Action::Pin),
            Tool::Save => Some(Action::Save),
            Tool::Cancel => Some(Action::Cancel),
            Tool::Copy => Some(Action::Copy),
            Tool::Mark(_) | Tool::Undo | Tool::Redo | Tool::Size(_) | Tool::Color(_) => None,
        }
    }

    fn icon(self) -> Option<Icon> {
        Some(match self {
            Tool::Mark(Kind::Rect) => Icon::Square,
            Tool::Mark(Kind::Ellipse) => Icon::Ellipse,
            Tool::Mark(Kind::Arrow) => Icon::Arrow,
            Tool::Mark(Kind::Pen) => Icon::Pencil,
            Tool::Mark(Kind::Marker) => Icon::Highlighter,
            Tool::Mark(Kind::Mosaic) => Icon::Mosaic,
            Tool::Mark(Kind::Text) => Icon::Type,
            Tool::Undo => Icon::Undo,
            Tool::Redo => Icon::Redo,
            Tool::Pin => Icon::Pin,
            Tool::Save => Icon::Save,
            Tool::Cancel => Icon::Close,
            Tool::Copy => Icon::Check,
            Tool::Size(_) | Tool::Color(_) => return None,
        })
    }
}

/// 第一列分三組：標註工具、復原重做、收尾。
fn main_groups() -> Vec<Vec<Tool>> {
    vec![
        KINDS.iter().map(|&k| Tool::Mark(k)).collect(),
        vec![Tool::Undo, Tool::Redo],
        vec![Tool::Pin, Tool::Save, Tool::Cancel, Tool::Copy],
    ]
}

/// 拿著標註工具時的第二列：粗細、顏色（馬賽克沒有顏色）。
fn style_groups(kind: Kind) -> Vec<Vec<Tool>> {
    let mut groups = vec![(0..SIZES).map(Tool::Size).collect()];
    if kind.has_color() {
        groups.push((0..COLORS.len()).map(Tool::Color).collect());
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
    let n: usize = groups.iter().map(Vec::len).sum();
    let width = n as f32 * button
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
            buttons.push((tool, rectf(x, top + pad, x + button, top + pad + button)));
            x += button + gap;
        }
    }
    Row {
        panel: rectf(left, top, left + width, top + button + 2.0 * pad),
        buttons,
        dividers,
    }
}

/// 工具列擺在哪：框的右下方外面；下面放不下就放上面，上面也放不下就放框裡面的右下角。
/// 拿著標註工具時多一列粗細、顏色，排在離框遠的那一邊。
pub fn toolbar_layout(sel: &Area, monitor: &Area, scale: f32, kind: Option<Kind>) -> Vec<Row> {
    let height = BUTTON_DIP * scale + 2.0 * TOOLBAR_PAD_DIP * scale;
    let gap = ROW_GAP_DIP * scale;
    let margin = MARGIN_DIP * scale;
    let rows = if kind.is_some() { 2.0 } else { 1.0 };
    let stack = rows * height + (rows - 1.0) * gap;
    let (mt, mb) = (monitor.top as f32, monitor.bottom as f32);
    let below = sel.bottom as f32 + margin;
    // 第一列的上緣、第二列往哪邊排（1 = 往下）。
    let (top, toward) = if below + stack <= mb {
        (below, 1.0)
    } else if sel.top as f32 - margin - stack >= mt {
        (sel.top as f32 - margin - height, -1.0)
    } else {
        (sel.bottom as f32 - margin - height, -1.0)
    };
    let right = sel.right as f32;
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
    pub toolbar: Vec<Row>,
    pub hover_tool: Option<Tool>,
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

    fn format(&mut self, scale: f32) -> Result<IDWriteTextFormat> {
        let key = (scale * 100.0).round() as u32;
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
                FONT_DIP * scale,
                &HSTRING::from(LOCALE),
            )?
        };
        self.formats.insert(key, format.clone());
        Ok(format)
    }

    fn text(&mut self, text: &str, scale: f32) -> Result<(IDWriteTextLayout, f32, f32)> {
        let format = self.format(scale)?;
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
            self.caret = drawn?;
        }
        if let Some(a) = scene.shown {
            self.frame(rt, &a, scene)?;
        }
        if !scene.toolbar.is_empty() {
            self.toolbar(rt, scene);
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
                let hs = HANDLE_DIP * s / 2.0;
                let (cx, cy) = ((l + r) / 2.0, (t + b) / 2.0);
                for (x, y) in [
                    (l, t),
                    (cx, t),
                    (r, t),
                    (l, cy),
                    (r, cy),
                    (l, b),
                    (cx, b),
                    (r, b),
                ] {
                    let rect = rectf(x - hs, y - hs, x + hs, y + hs);
                    brush.SetColor(&WHITE);
                    rt.FillRectangle(&rect, &brush);
                    brush.SetColor(&accent);
                    rt.DrawRectangle(&rect, &brush, border, None);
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

    fn toolbar(&mut self, rt: &ID2D1RenderTarget, scene: &SnipScene) {
        let s = scene.scale;
        let p = scene.palette;
        let ann = scene.annotator;
        let pad = TOOLBAR_PAD_DIP * s;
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
                    _ => false,
                };
                let active = match tool {
                    Tool::Mark(k) => ann.tool == Some(k),
                    Tool::Size(i) => ann.style.size == i,
                    Tool::Color(i) => ann.style.color == i,
                    _ => false,
                };
                let hovered = scene.hover_tool == Some(tool) && !disabled;
                // 顏色的選中是外面那一圈，不用底色。
                let fill = match tool {
                    Tool::Color(_) => hovered.then_some(p.hover),
                    _ if active => Some(p.accent_soft),
                    _ => hovered.then_some(p.hover),
                };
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
                        Tool::Size(i) => {
                            brush.SetColor(&p.text.d2d());
                            rt.FillEllipse(&circle(SIZE_DOT_DIP[i] * s), &brush);
                        }
                        Tool::Color(i) => {
                            brush.SetColor(&COLORS[i].d2d());
                            rt.FillEllipse(&circle(SWATCH_DIP * s), &brush);
                            // 細框：白色、黃色在淺色底上也看得出來。
                            brush.SetColor(&p.border_strong.d2d());
                            rt.DrawEllipse(&circle(SWATCH_DIP * s), &brush, s, None);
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
                } else if active || tool == Tool::Copy {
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
        let mut texts = vec![
            format!("{}, {}", x + scene.origin.0, y + scene.origin.1),
            color.map(|c| color_text(c, scene.hex)).unwrap_or_default(),
            COLOR_HINT.to_owned(),
        ];
        if scene.layers {
            texts.push(LAYERS_HINT.to_owned());
        }
        if scene.recall {
            texts.push(RECALL_HINT.to_owned());
        }
        let (bw, bh) = (vw + 2.0 * pad, vh + 3.0 * pad + texts.len() as f32 * line);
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
                brush.SetColor(&if i >= MAG_HINT_FROM {
                    D2D1_COLOR_F { a: 0.6, ..WHITE }
                } else {
                    WHITE
                });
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
        }
        Ok(())
    }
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
        for m in annotator.marks() {
            draw_mark(rt, &factory, &brush, &round, dwrite, formats, m)?;
        }
        let (Some(t), Some((accent, s)), Some((color, size))) =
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
        brush.SetColor(&color.d2d());
        rt.DrawTextLayout(point(t.at), &layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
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
            Shape::Mosaic { cells, .. } => {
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
            }
            Shape::Text { at, text } => {
                let format = mark_format(dwrite, formats, w)?;
                let layout = text_layout(dwrite, &format, text)?;
                rt.DrawTextLayout(point(*at), &layout, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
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
