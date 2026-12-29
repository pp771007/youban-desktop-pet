//! 釘圖怎麼畫：圖、外圍的陰影（作用中的那張是強調色）、細框，滑鼠移上去時圖下緣的一排按鈕，
//! 滾輪縮放或調透明度時正中間浮出的比例。座標是視窗內的實體像素；`scale` 是螢幕縮放比例。

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{HSTRING, Result};
use windows_numerics::{Matrix3x2, Vector2};

use crate::icons::{Icon, Icons};
use crate::snip_io::Image;
use crate::theme::{self, Rgba};

/// 圖外面留多寬畫陰影。
pub const SHADOW_DIP: f32 = 12.0;
/// 陰影一圈一圈往外淡：圈數、貼著圖那圈的深度（作用中／不是）、往下偏多少。
const SHADOW_RINGS: usize = 12;
const SHADOW_ALPHA_FOCUSED: f32 = 0.5;
const SHADOW_ALPHA: f32 = 0.28;
const SHADOW_DROP_DIP: f32 = 2.0;
/// 細框：作用中是強調色，不是的話淡淡一圈暗邊（貼在同色的畫面上也分得出邊）。
const BORDER_ALPHA_FOCUSED: f32 = 0.9;
const BORDER_ALPHA: f32 = 0.25;
/// 按鈕列：離圖下緣多遠、按鈕大小、間距、比例那顆多寬、底的深度。
const BAR_MARGIN_DIP: f32 = 8.0;
const BAR_BUTTON_DIP: f32 = 28.0;
const BAR_PAD_DIP: f32 = 4.0;
const BAR_GAP_DIP: f32 = 2.0;
const BAR_ZOOM_DIP: f32 = 52.0;
const BAR_ALPHA: f32 = 0.72;
const BAR_HOVER_ALPHA: f32 = 0.18;
const ICON_DIP: f32 = 18.0;
/// 浮出的名稱、正中間的比例：底的深度、邊距。
const TIP_ALPHA: f32 = 0.88;
const TIP_GAP_DIP: f32 = 6.0;
const LABEL_PAD_X_DIP: f32 = 8.0;
const LABEL_PAD_Y_DIP: f32 = 4.0;
const FONT_DIP: f32 = 12.0;
const CHIP_FONT_DIP: f32 = 16.0;
const LOCALE: &str = "zh-tw";
/// 按鍵寫在名稱後面，顏色淡一點。
const KEY_GRAY: Rgba = Rgba {
    r: 0.72,
    g: 0.72,
    b: 0.72,
    a: 1.0,
};
const WHITE: Rgba = Rgba {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 1.0,
};
const BLACK: Rgba = Rgba {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 1.0,
};

/// 釘圖下緣的按鈕。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinButton {
    /// 寫著目前的比例，按了回原尺寸、完全不透明。
    Zoom,
    Copy,
    /// 不問存在哪，直接存進快速存檔的資料夾。
    QuickSave,
    Save,
    /// 畫重點。
    Edit,
    /// 縮成小圖。
    Thumb,
    Left,
    Right,
    Mirror,
    Upside,
    /// 讓滑鼠穿過去。
    Through,
    Close,
}

/// 由左到右怎麼排（放得下的才出現）。「收掉」固定在最右邊，按鈕變多也不會換位置。
const BUTTONS: [PinButton; 12] = [
    PinButton::Zoom,
    PinButton::Copy,
    PinButton::QuickSave,
    PinButton::Save,
    PinButton::Edit,
    PinButton::Thumb,
    PinButton::Left,
    PinButton::Right,
    PinButton::Mirror,
    PinButton::Upside,
    PinButton::Through,
    PinButton::Close,
];

/// 圖越寬放越多，常用的先放；同一格的（左右轉、左右上下翻）一起出現。
const GROWTH: [&[PinButton]; 10] = [
    &[PinButton::Copy],
    &[PinButton::Close],
    &[PinButton::QuickSave],
    &[PinButton::Edit],
    &[PinButton::Zoom],
    &[PinButton::Save],
    &[PinButton::Thumb],
    &[PinButton::Left, PinButton::Right],
    &[PinButton::Mirror, PinButton::Upside],
    &[PinButton::Through],
];

impl PinButton {
    fn tip(self) -> (&'static str, Option<&'static str>) {
        match self {
            PinButton::Zoom => ("還原", Some("中鍵")),
            PinButton::Copy => ("複製", Some("Ctrl+C")),
            PinButton::QuickSave => ("快速存檔", Some("Ctrl+Shift+S")),
            PinButton::Save => ("選地方存檔", Some("Ctrl+S")),
            PinButton::Edit => ("畫重點", None),
            PinButton::Thumb => ("縮成小圖", Some("Shift+雙擊")),
            PinButton::Left => ("左轉", None),
            PinButton::Right => ("右轉", None),
            PinButton::Mirror => ("左右翻", None),
            PinButton::Upside => ("上下翻", None),
            PinButton::Through => ("讓滑鼠穿過去", None),
            PinButton::Close => ("收掉", Some("Esc")),
        }
    }

    fn icon(self) -> Option<Icon> {
        Some(match self {
            PinButton::Zoom => return None,
            PinButton::Copy => Icon::Copy,
            PinButton::QuickSave => Icon::Download,
            PinButton::Save => Icon::Save,
            PinButton::Edit => Icon::Pencil,
            PinButton::Thumb => Icon::Minimize,
            PinButton::Left | PinButton::Right => Icon::Rotate,
            PinButton::Mirror | PinButton::Upside => Icon::Flip,
            PinButton::Through => Icon::ClickThrough,
            PinButton::Close => Icon::Close,
        })
    }

    /// 圖示畫在左上角 `(x, y)`、邊長 `size`。圖示畫的是右轉、左右翻：左轉左右對調，上下翻把橫的換成直的。
    fn place(self, x: f32, y: f32, size: f32) -> Matrix3x2 {
        let at = Matrix3x2::translation(x, y);
        match self {
            PinButton::Left => Matrix3x2 {
                M11: -1.0,
                M31: x + size,
                ..at
            },
            PinButton::Upside => Matrix3x2 {
                M11: 0.0,
                M12: 1.0,
                M21: 1.0,
                M22: 0.0,
                ..at
            },
            _ => at,
        }
    }
}

/// 按鈕列：底板與每顆按鈕。
#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub panel: D2D_RECT_F,
    pub buttons: Vec<(PinButton, D2D_RECT_F)>,
}

impl Bar {
    pub fn button_at(&self, x: f32, y: f32) -> Option<PinButton> {
        self.buttons
            .iter()
            .find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|&(b, _)| b)
    }
}

/// 按鈕列排在圖的下緣正中間，照圖的寬度放得下幾顆就放幾顆（`GROWTH`）；連一顆都放不下就不放
/// （右鍵選單照樣能用）。
pub fn bar_layout(image: &D2D_RECT_F, s: f32) -> Option<Bar> {
    let (button, pad, gap, zoom) = (
        BAR_BUTTON_DIP * s,
        BAR_PAD_DIP * s,
        BAR_GAP_DIP * s,
        BAR_ZOOM_DIP * s,
    );
    let margin = BAR_MARGIN_DIP * s;
    let wide = |b: PinButton| if b == PinButton::Zoom { zoom } else { button };
    let height = button + 2.0 * pad;
    let (iw, ih) = (image.right - image.left, image.bottom - image.top);
    let mut shown: Vec<PinButton> = Vec::new();
    let mut width = 2.0 * pad - gap;
    for step in GROWTH {
        let wider = width + step.iter().map(|&b| wide(b) + gap).sum::<f32>();
        if iw < wider + 2.0 * margin {
            break;
        }
        width = wider;
        shown.extend(step);
    }
    if shown.is_empty() || ih < height + 2.0 * margin {
        return None;
    }
    let left = image.left + (iw - width) / 2.0;
    let top = image.bottom - margin - height;
    let mut x = left + pad;
    let buttons = BUTTONS
        .iter()
        .filter(|b| shown.contains(b))
        .map(|&b| {
            let w = wide(b);
            let r = rectf(x, top + pad, x + w, top + pad + button);
            x += w + gap;
            (b, r)
        })
        .collect();
    Some(Bar {
        panel: rectf(left, top, left + width, top + height),
        buttons,
    })
}

pub struct PinScene<'a> {
    pub image: &'a Image,
    /// 圖畫在哪（外面那圈是陰影）。
    pub frame: D2D_RECT_F,
    /// 縮放過才平滑（一比一照原樣）。
    pub smooth: bool,
    pub focused: bool,
    pub bar: Option<&'a Bar>,
    pub hover: Option<PinButton>,
    pub zoom_percent: i32,
    /// 正中間浮出的字（「150%」「不透明 60%」）與它的不透明度（淡出用）。
    pub chip: Option<(&'a str, f32)>,
    pub accent: Rgba,
    pub scale: f32,
}

struct Bound {
    bitmap: ID2D1Bitmap,
    brush: ID2D1SolidColorBrush,
    icons: Icons,
}

pub struct PinPainter {
    dwrite: IDWriteFactory,
    bound: Option<Bound>,
}

impl PinPainter {
    pub fn new(dwrite: &IDWriteFactory) -> Self {
        Self {
            dwrite: dwrite.clone(),
            bound: None,
        }
    }

    /// 畫布換了（顯示卡重設）：綁在舊畫布上的圖、筆刷丟掉。
    pub fn reset(&mut self) {
        self.bound = None;
    }

    /// 畫在已經 `BeginDraw` 的畫布上（底不清：視窗那邊先清成全透明，截圖工具畫在假桌面上）。
    pub fn paint(&mut self, rt: &ID2D1RenderTarget, scene: &PinScene) -> Result<()> {
        if self.bound.is_none() {
            let img = scene.image;
            let format = D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            };
            unsafe {
                let bitmap = rt.CreateBitmap(
                    D2D_SIZE_U {
                        width: img.width as u32,
                        height: img.height as u32,
                    },
                    Some(img.pixels.as_ptr() as *const _),
                    img.width as u32 * 4,
                    &D2D1_BITMAP_PROPERTIES {
                        pixelFormat: format,
                        dpiX: 96.0,
                        dpiY: 96.0,
                    },
                )?;
                self.bound = Some(Bound {
                    bitmap,
                    brush: rt.CreateSolidColorBrush(&BLACK.d2d(), None)?,
                    icons: Icons::new(rt),
                });
            }
        }
        let s = scene.scale;
        let f = scene.frame;
        let tip = scene.hover.map(PinButton::tip);
        let tip_layouts = match tip {
            Some((name, key)) => Some((
                self.text(name, FONT_DIP * s)?,
                key.map(|k| self.text(k, FONT_DIP * s)).transpose()?,
            )),
            None => None,
        };
        let zoom_text = self.text(&format!("{}%", scene.zoom_percent), FONT_DIP * s)?;
        let chip = scene
            .chip
            .map(|(t, a)| Ok::<_, windows::core::Error>((self.text(t, CHIP_FONT_DIP * s)?, a)))
            .transpose()?;
        let bound = self.bound.as_mut().expect("bound above");
        let brush = bound.brush.clone();
        unsafe {
            // 陰影：一圈圈疊上去，越往外越淡；作用中的那張用強調色，一眼看得出是哪張。
            let (color, peak) = if scene.focused {
                (scene.accent, SHADOW_ALPHA_FOCUSED)
            } else {
                (BLACK, SHADOW_ALPHA)
            };
            let reach = SHADOW_DIP * s;
            let drop = if scene.focused {
                0.0
            } else {
                SHADOW_DROP_DIP * s
            };
            for i in 0..SHADOW_RINGS {
                let out = reach * (1.0 - i as f32 / SHADOW_RINGS as f32);
                brush.SetColor(&color.with_alpha(peak / SHADOW_RINGS as f32));
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rectf(
                            f.left - out,
                            f.top - out + drop,
                            f.right + out,
                            f.bottom + out + drop,
                        ),
                        radiusX: out,
                        radiusY: out,
                    },
                    &brush,
                );
            }
            let mode = if scene.smooth {
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR
            } else {
                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR
            };
            rt.DrawBitmap(&bound.bitmap, Some(&f), 1.0, mode, None);
            let border = if scene.focused {
                scene.accent.with_alpha(BORDER_ALPHA_FOCUSED)
            } else {
                BLACK.with_alpha(BORDER_ALPHA)
            };
            brush.SetColor(&border);
            rt.DrawRectangle(
                &rectf(f.left + 0.5, f.top + 0.5, f.right - 0.5, f.bottom - 0.5),
                &brush,
                1.0,
                None,
            );
            if let Some(bar) = scene.bar {
                let round = |rect: D2D_RECT_F, r: f32| D2D1_ROUNDED_RECT {
                    rect,
                    radiusX: r,
                    radiusY: r,
                };
                brush.SetColor(&BLACK.with_alpha(BAR_ALPHA));
                rt.FillRoundedRectangle(&round(bar.panel, theme::RADIUS_MD * s), &brush);
                for &(button, r) in &bar.buttons {
                    if scene.hover == Some(button) {
                        brush.SetColor(&WHITE.with_alpha(BAR_HOVER_ALPHA));
                        rt.FillRoundedRectangle(&round(r, theme::RADIUS_SM * s), &brush);
                    }
                    let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
                    match button.icon() {
                        Some(icon) => {
                            let size = ICON_DIP * s;
                            if let Some(doc) = bound.icons.doc(icon, WHITE, size) {
                                bound.icons.draw(
                                    &doc,
                                    &button.place(
                                        (cx - size / 2.0).round(),
                                        (cy - size / 2.0).round(),
                                        size,
                                    ),
                                );
                            }
                        }
                        None => {
                            let (layout, tw, th) = &zoom_text;
                            brush.SetColor(&WHITE.d2d());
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
                }
                // 滑過的按鈕：名稱浮在按鈕列上面（圖太矮放不下就不浮）。
                if let (Some(button), Some(((name, nw, nh), key))) = (scene.hover, &tip_layouts)
                    && let Some(&(_, r)) = bar.buttons.iter().find(|(b, _)| *b == button)
                {
                    let (px, py) = (LABEL_PAD_X_DIP * s, LABEL_PAD_Y_DIP * s);
                    let gap = TIP_GAP_DIP * s;
                    // 圖窄到連按鍵一起寫不下時只寫名稱（超出圖的會被視窗切掉）。
                    let key = key
                        .as_ref()
                        .filter(|(_, kw, _)| nw + gap + kw + 2.0 * px <= f.right - f.left);
                    let kw = key.map_or(0.0, |(_, kw, _)| gap + kw);
                    let (bw, bh) = (nw + kw + 2.0 * px, nh + 2.0 * py);
                    let top = bar.panel.top - gap - bh;
                    if top >= f.top {
                        let left = ((r.left + r.right) / 2.0 - bw / 2.0)
                            .min(f.right - bw)
                            .max(f.left);
                        brush.SetColor(&BLACK.with_alpha(TIP_ALPHA));
                        rt.FillRoundedRectangle(
                            &round(rectf(left, top, left + bw, top + bh), bh / 4.0),
                            &brush,
                        );
                        brush.SetColor(&WHITE.d2d());
                        rt.DrawTextLayout(
                            Vector2 {
                                X: left + px,
                                Y: top + py,
                            },
                            name,
                            &brush,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                        if let Some((layout, _, kh)) = key {
                            brush.SetColor(&KEY_GRAY.d2d());
                            rt.DrawTextLayout(
                                Vector2 {
                                    X: left + px + nw + gap,
                                    Y: top + py + (nh - kh) / 2.0,
                                },
                                layout,
                                &brush,
                                D2D1_DRAW_TEXT_OPTIONS_NONE,
                            );
                        }
                    }
                }
            }
            if let Some(((layout, tw, th), alpha)) = chip {
                let (px, py) = (LABEL_PAD_X_DIP * 1.5 * s, LABEL_PAD_Y_DIP * 1.5 * s);
                let (bw, bh) = (tw + 2.0 * px, th + 2.0 * py);
                let (cx, cy) = ((f.left + f.right) / 2.0, (f.top + f.bottom) / 2.0);
                let r = rectf(cx - bw / 2.0, cy - bh / 2.0, cx + bw / 2.0, cy + bh / 2.0);
                brush.SetColor(&BLACK.with_alpha(TIP_ALPHA * alpha));
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: r,
                        radiusX: bh / 4.0,
                        radiusY: bh / 4.0,
                    },
                    &brush,
                );
                brush.SetColor(&WHITE.with_alpha(alpha));
                rt.DrawTextLayout(
                    Vector2 {
                        X: r.left + px,
                        Y: r.top + py,
                    },
                    &layout,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
        }
        Ok(())
    }

    fn text(&self, text: &str, size: f32) -> Result<(IDWriteTextLayout, f32, f32)> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let format = self.dwrite.CreateTextFormat(
                &HSTRING::from(theme::FONT_FAMILY),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                &HSTRING::from(LOCALE),
            )?;
            let layout = self
                .dwrite
                .CreateTextLayout(&wide, &format, f32::MAX, f32::MAX)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            Ok((layout, m.width, m.height))
        }
    }
}

pub fn rectf(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_sits_at_the_bottom_of_the_image_or_not_at_all_when_too_small() {
        let big = rectf(0.0, 0.0, 400.0, 300.0);
        let bar = bar_layout(&big, 1.0).expect("fits");
        assert_eq!(bar.panel.bottom, 300.0 - BAR_MARGIN_DIP);
        let center = (bar.panel.left + bar.panel.right) / 2.0;
        assert!((center - 200.0).abs() < 0.01);
        assert_eq!(
            bar.button_at(bar.buttons[1].1.left + 1.0, bar.buttons[1].1.top + 1.0),
            Some(PinButton::Copy)
        );
        assert!(bar_layout(&rectf(0.0, 0.0, 40.0, 300.0), 1.0).is_none());
        assert!(bar_layout(&rectf(0.0, 0.0, 400.0, 40.0), 1.0).is_none());
    }

    #[test]
    fn a_wider_image_adds_buttons_in_order_and_they_always_fit() {
        for s in [1.0, 1.5] {
            let mut before: Vec<PinButton> = Vec::new();
            for width in 1..=600 {
                let image = rectf(0.0, 0.0, width as f32 * s, 200.0 * s);
                let Some(bar) = bar_layout(&image, s) else {
                    assert!(before.is_empty(), "gone again at {width}");
                    continue;
                };
                let now: Vec<PinButton> = bar.buttons.iter().map(|&(b, _)| b).collect();
                assert!(before.iter().all(|b| now.contains(b)), "lost at {width}");
                let steps: Vec<PinButton> = GROWTH.concat();
                assert!(steps[..now.len()].iter().all(|b| now.contains(b)));
                let last = bar.buttons.last().unwrap().1;
                assert!((last.right + BAR_PAD_DIP * s - bar.panel.right).abs() < 0.01);
                assert!(bar.panel.left >= BAR_MARGIN_DIP * s - 0.01);
                if now.len() > 1 {
                    assert_eq!(now.last(), Some(&PinButton::Close));
                }
                before = now;
            }
            assert_eq!(before, BUTTONS);
        }
    }
}
