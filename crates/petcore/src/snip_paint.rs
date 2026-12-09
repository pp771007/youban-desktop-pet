//! 框選畫面怎麼畫：凍結的桌面、框外變暗、框線與把手、尺寸、工具列、放大鏡。
//! 座標一律是拍下來那張圖的實體像素；`scale` 是滑鼠所在螢幕的縮放比例，UI 大小乘上它。

use std::collections::HashMap;

use petkit::config::Area;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{HSTRING, Result};
use windows_numerics::{Matrix3x2, Vector2};

use crate::icons::{Icon, Icons};
use crate::render::Gfx;
use crate::snip::{Action, color_text};
use crate::snip_io::Image;
use crate::theme::{self, Palette};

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
const ICON_DIP: f32 = 18.0;
/// 放大鏡：看幾格像素（奇數，正中間那格是滑鼠下的）、一格放多大、離滑鼠多遠。
const MAG_COLS: i32 = 15;
const MAG_ROWS: i32 = 11;
const MAG_ZOOM_DIP: f32 = 8.0;
const MAG_OFFSET_DIP: f32 = 20.0;
const MAG_LINE_DIP: f32 = 20.0;
const MAG_INFO_LINES: f32 = 3.0;
const MAG_PAD_DIP: f32 = 6.0;
const MAG_SWATCH_DIP: f32 = 12.0;
/// 放大鏡裡十字的底色。
const CROSS_ALPHA: f32 = 0.35;
/// 放大鏡、尺寸標籤的底：不跟深淺色走，蓋在什麼畫面上都看得清楚（後面的字不能透出來）。
const PANEL_ALPHA: f32 = 0.92;
const FONT_DIP: f32 = 12.0;
const LOCALE: &str = "zh-tw";
const COLOR_HINT: &str = "C 複製色碼";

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

/// 工具列上的按鈕（由左到右）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tool {
    Pin,
    Save,
    Cancel,
    Copy,
}

const TOOLS: [Tool; 4] = [Tool::Pin, Tool::Save, Tool::Cancel, Tool::Copy];

impl Tool {
    pub fn action(self) -> Action {
        match self {
            Tool::Pin => Action::Pin,
            Tool::Save => Action::Save,
            Tool::Cancel => Action::Cancel,
            Tool::Copy => Action::Copy,
        }
    }

    fn icon(self) -> Icon {
        match self {
            Tool::Pin => Icon::Pin,
            Tool::Save => Icon::Save,
            Tool::Cancel => Icon::Close,
            Tool::Copy => Icon::Check,
        }
    }
}

/// 工具列的按鈕擺在哪：框的右下方外面；下面放不下就放上面，上面也放不下就放框裡面的右下角。
pub fn toolbar_layout(sel: &Area, monitor: &Area, scale: f32) -> Vec<(Tool, D2D_RECT_F)> {
    let button = BUTTON_DIP * scale;
    let gap = BUTTON_GAP_DIP * scale;
    let pad = TOOLBAR_PAD_DIP * scale;
    let margin = MARGIN_DIP * scale;
    let n = TOOLS.len() as f32;
    let width = n * button + (n - 1.0) * gap + 2.0 * pad;
    let height = button + 2.0 * pad;
    let (mt, mb) = (monitor.top as f32, monitor.bottom as f32);
    let below = sel.bottom as f32 + margin;
    let above = sel.top as f32 - margin - height;
    let top = if below + height <= mb {
        below
    } else if above >= mt {
        above
    } else {
        sel.bottom as f32 - margin - height
    };
    let left = (sel.right as f32 - width)
        .min(monitor.right as f32 - width)
        .max(monitor.left as f32);
    TOOLS
        .iter()
        .enumerate()
        .map(|(i, &tool)| {
            let x = left + pad + i as f32 * (button + gap);
            let y = top + pad;
            (
                tool,
                D2D_RECT_F {
                    left: x,
                    top: y,
                    right: x + button,
                    bottom: y + button,
                },
            )
        })
        .collect()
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
    pub toolbar: Vec<(Tool, D2D_RECT_F)>,
    pub hover_tool: Option<Tool>,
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
}

impl SnipPainter {
    pub fn new(gfx: &Gfx) -> Result<Self> {
        Ok(Self {
            gfx: gfx.clone(),
            bound: None,
            formats: HashMap::new(),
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
        let pad = TOOLBAR_PAD_DIP * s;
        let first = scene.toolbar.first().expect("not empty").1;
        let last = scene.toolbar.last().expect("not empty").1;
        let panel = rectf(
            first.left - pad,
            first.top - pad,
            last.right + pad,
            last.bottom + pad,
        );
        let radius = theme::RADIUS_MD * s;
        let bound = self.bound.as_mut().expect("bound");
        let brush = bound.brush.clone();
        unsafe {
            brush.SetColor(&p.surface.d2d());
            let rounded = D2D1_ROUNDED_RECT {
                rect: panel,
                radiusX: radius,
                radiusY: radius,
            };
            rt.FillRoundedRectangle(&rounded, &brush);
            brush.SetColor(&p.border.d2d());
            rt.DrawRoundedRectangle(&rounded, &brush, s, None);
            for &(tool, r) in &scene.toolbar {
                if scene.hover_tool == Some(tool) {
                    brush.SetColor(&p.hover.d2d());
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: r,
                            radiusX: theme::RADIUS_SM * s,
                            radiusY: theme::RADIUS_SM * s,
                        },
                        &brush,
                    );
                }
                let color = if tool == Tool::Copy { p.accent } else { p.text };
                let size = ICON_DIP * s;
                if let Some(doc) = bound.icons.doc(tool.icon(), color, size) {
                    let x = (r.left + r.right - size) / 2.0;
                    let y = (r.top + r.bottom - size) / 2.0;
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
        let (bw, bh) = (vw + 2.0 * pad, vh + 3.0 * pad + MAG_INFO_LINES * line);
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
        let (x, y) = scene.cursor;
        let color = scene.image.rgb(x, y);
        let texts = [
            format!("{}, {}", x + scene.origin.0, y + scene.origin.1),
            color.map(|c| color_text(c, scene.hex)).unwrap_or_default(),
            COLOR_HINT.to_owned(),
        ];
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
                brush.SetColor(&if i + 1 == layouts.len() {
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

fn rectf(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}
