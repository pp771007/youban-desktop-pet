//! 功能小圖示：`crates/petsettings/ui/icons/` 的 SVG（跟設定程式共用同一份），換上顏色、拉成指定大小畫在 Direct2D 上。
//! 提醒卡與右鍵選單共用。

use std::collections::HashMap;

use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_F;
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext5, ID2D1RenderTarget, ID2D1SvgDocument,
};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::Interface;
use windows_numerics::Matrix3x2;

use crate::log;
use crate::theme::Rgba;

/// 每隻桌寵的強調色不同，換來換去會一直多出新顏色的圖示：滿了就整個重來。
const CACHE_MAX: usize = 32;

/// 會跟著卡片存進狀態檔（重開再跳），所以要能存讀。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Icon {
    BellRing,
    Bell,
    History,
    Alert,
    Download,
    Heart,
    PawPrint,
    Cookie,
    Ball,
    Settings,
    Power,
    /// 使用者的狀態檔裡可能寫的是 `CircleCheck`（跟打勾合併前的圓框打勾）：拿掉 `alias` 那張卡重開就讀不回來。
    #[serde(alias = "CircleCheck")]
    Check,
    ChevronRight,
    ChevronLeft,
    Clock,
    Stop,
    Tomato,
    Cup,
    Cake,
    MessageDots,
    Close,
    Eye,
    EyeOff,
    Sun,
    CloudSun,
    Cloud,
    CloudRain,
    CloudLightning,
    CloudFog,
    Snowflake,
    Yarn,
    Dice,
    EnterKey,
    AppWindow,
    LayoutGrid,
    WindowPin,
    WindowReturn,
    Droplet,
    MouseClick,
    Save,
    Screenshot,
    Pin,
    Copy,
    Square,
    Ellipse,
    Arrow,
    Pencil,
    Highlighter,
    Mosaic,
    Type,
    Undo,
    Redo,
    MouseScroll,
    Minimize,
    Maximize,
    Line,
    Blur,
    Rotate,
    Flip,
    ClickThrough,
    Step,
    Spotlight,
    Magnify,
    Plus,
    Book,
}

impl Icon {
    fn svg(self) -> &'static str {
        match self {
            Icon::BellRing => include_str!("../../petsettings/ui/icons/bell-ring.svg"),
            Icon::Bell => include_str!("../../petsettings/ui/icons/bell.svg"),
            Icon::History => include_str!("../../petsettings/ui/icons/history.svg"),
            Icon::Alert => include_str!("../../petsettings/ui/icons/triangle-alert.svg"),
            Icon::Download => include_str!("../../petsettings/ui/icons/download.svg"),
            Icon::Eye => include_str!("../../petsettings/ui/icons/eye.svg"),
            Icon::EyeOff => include_str!("../../petsettings/ui/icons/eye-off.svg"),
            Icon::Heart => include_str!("../../petsettings/ui/icons/heart.svg"),
            Icon::PawPrint => include_str!("../../petsettings/ui/icons/paw-print.svg"),
            Icon::Cookie => include_str!("../../petsettings/ui/icons/cookie.svg"),
            Icon::Ball => include_str!("../../petsettings/ui/icons/ball.svg"),
            Icon::Settings => include_str!("../../petsettings/ui/icons/settings.svg"),
            Icon::Power => include_str!("../../petsettings/ui/icons/power.svg"),
            Icon::Check => include_str!("../../petsettings/ui/icons/check.svg"),
            Icon::ChevronRight => include_str!("../../petsettings/ui/icons/chevron-right.svg"),
            Icon::ChevronLeft => include_str!("../../petsettings/ui/icons/chevron-left.svg"),
            Icon::Clock => include_str!("../../petsettings/ui/icons/clock.svg"),
            Icon::Stop => include_str!("../../petsettings/ui/icons/x.svg"),
            Icon::Tomato => include_str!("../../petsettings/ui/icons/tomato.svg"),
            Icon::Cup => include_str!("../../petsettings/ui/icons/cup.svg"),
            Icon::Cake => include_str!("../../petsettings/ui/icons/cake.svg"),
            Icon::MessageDots => include_str!("../../petsettings/ui/icons/message-dots.svg"),
            Icon::Close => include_str!("../../petsettings/ui/icons/x.svg"),
            Icon::Sun => include_str!("../../petsettings/ui/icons/sun.svg"),
            Icon::CloudSun => include_str!("../../petsettings/ui/icons/cloud-sun.svg"),
            Icon::Cloud => include_str!("../../petsettings/ui/icons/cloud.svg"),
            Icon::CloudRain => include_str!("../../petsettings/ui/icons/cloud-rain.svg"),
            Icon::CloudLightning => include_str!("../../petsettings/ui/icons/cloud-lightning.svg"),
            Icon::CloudFog => include_str!("../../petsettings/ui/icons/cloud-fog.svg"),
            Icon::Snowflake => include_str!("../../petsettings/ui/icons/snowflake.svg"),
            Icon::Yarn => include_str!("../../petsettings/ui/icons/yarn.svg"),
            Icon::Dice => include_str!("../../petsettings/ui/icons/dice.svg"),
            Icon::EnterKey => include_str!("../../petsettings/ui/icons/enter-key.svg"),
            Icon::AppWindow => include_str!("../../petsettings/ui/icons/app-window.svg"),
            Icon::LayoutGrid => include_str!("../../petsettings/ui/icons/layout-grid.svg"),
            Icon::WindowPin => include_str!("../../petsettings/ui/icons/window-pin.svg"),
            Icon::WindowReturn => include_str!("../../petsettings/ui/icons/window-return.svg"),
            Icon::Droplet => include_str!("../../petsettings/ui/icons/droplet.svg"),
            Icon::MouseClick => include_str!("../../petsettings/ui/icons/mouse-click.svg"),
            Icon::Save => include_str!("../../petsettings/ui/icons/save.svg"),
            Icon::Screenshot => include_str!("../../petsettings/ui/icons/screenshot.svg"),
            Icon::Pin => include_str!("../../petsettings/ui/icons/pin.svg"),
            Icon::Copy => include_str!("../../petsettings/ui/icons/copy.svg"),
            Icon::Square => include_str!("../../petsettings/ui/icons/square.svg"),
            Icon::Ellipse => include_str!("../../petsettings/ui/icons/ellipse.svg"),
            Icon::Arrow => include_str!("../../petsettings/ui/icons/arrow-up-right.svg"),
            Icon::Pencil => include_str!("../../petsettings/ui/icons/pencil.svg"),
            Icon::Highlighter => include_str!("../../petsettings/ui/icons/highlighter.svg"),
            Icon::Mosaic => include_str!("../../petsettings/ui/icons/mosaic.svg"),
            Icon::Type => include_str!("../../petsettings/ui/icons/type.svg"),
            Icon::Undo => include_str!("../../petsettings/ui/icons/undo.svg"),
            Icon::Redo => include_str!("../../petsettings/ui/icons/redo.svg"),
            Icon::MouseScroll => include_str!("../../petsettings/ui/icons/mouse-scroll.svg"),
            Icon::Minimize => include_str!("../../petsettings/ui/icons/minimize.svg"),
            Icon::Maximize => include_str!("../../petsettings/ui/icons/maximize.svg"),
            Icon::Line => include_str!("../../petsettings/ui/icons/line.svg"),
            Icon::Blur => include_str!("../../petsettings/ui/icons/blur.svg"),
            Icon::Rotate => include_str!("../../petsettings/ui/icons/rotate.svg"),
            Icon::Flip => include_str!("../../petsettings/ui/icons/flip.svg"),
            Icon::ClickThrough => include_str!("../../petsettings/ui/icons/click-through.svg"),
            Icon::Step => include_str!("../../petsettings/ui/icons/step.svg"),
            Icon::Spotlight => include_str!("../../petsettings/ui/icons/spotlight.svg"),
            Icon::Magnify => include_str!("../../petsettings/ui/icons/magnify.svg"),
            Icon::Plus => include_str!("../../petsettings/ui/icons/plus.svg"),
            Icon::Book => include_str!("../../petsettings/ui/icons/book.svg"),
        }
    }
}

pub struct Icons {
    /// 畫 SVG 要 Direct2D 1.5 的介面；拿不到（舊版 Windows）就不畫圖示，其他照常。
    target: Option<ID2D1DeviceContext5>,
    /// (圖示, 顏色, 像素大小) → 已解析的 SVG。
    docs: HashMap<(Icon, u32, u32), ID2D1SvgDocument>,
}

impl Icons {
    pub fn new(rt: &ID2D1RenderTarget) -> Self {
        let target = rt.cast::<ID2D1DeviceContext5>().ok();
        if target.is_none() {
            log!("Direct2D SVG unavailable; icons disabled");
        }
        Self {
            target,
            docs: HashMap::new(),
        }
    }

    /// 換縮放比例時呼叫（舊大小的不會再用到）。
    pub fn clear(&mut self) {
        self.docs.clear();
    }

    pub fn doc(&mut self, icon: Icon, color: Rgba, size: f32) -> Option<ID2D1SvgDocument> {
        let target = self.target.as_ref()?;
        let to_byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u32;
        let rgb = (to_byte(color.r) << 16) | (to_byte(color.g) << 8) | to_byte(color.b);
        let key = (icon, rgb, size.round() as u32);
        if let Some(doc) = self.docs.get(&key) {
            return Some(doc.clone());
        }
        if self.docs.len() >= CACHE_MAX {
            self.docs.clear();
        }
        // 原檔寫死 24×24 並用 currentColor 上色：改成填滿畫布、換成實際顏色。
        let text = icon
            .svg()
            .replace("currentColor", &format!("#{rgb:06x}"))
            .replace("width=\"24\"", "width=\"100%\"")
            .replace("height=\"24\"", "height=\"100%\"");
        let doc = unsafe {
            let stream = SHCreateMemStream(Some(text.as_bytes()))?;
            target.CreateSvgDocument(
                &stream,
                D2D_SIZE_F {
                    width: size,
                    height: size,
                },
            )
        };
        match doc {
            Ok(doc) => {
                self.docs.insert(key, doc.clone());
                Some(doc)
            }
            Err(e) => {
                log!("svg {icon:?} failed: {e}");
                None
            }
        }
    }

    /// 畫在 `transform` 的位置（左上角）。會改掉畫布的 transform，呼叫端畫別的之前要自己設回去。
    /// 畫完把畫布原本的座標位移換回去：同一張畫布接著畫的字、框才不會跟著跑掉。
    pub fn draw(&self, doc: &ID2D1SvgDocument, transform: &Matrix3x2) {
        if let Some(target) = &self.target {
            unsafe {
                let mut before = Matrix3x2::default();
                target.GetTransform(&mut before);
                target.SetTransform(transform);
                target.DrawSvgDocument(doc);
                target.SetTransform(&before);
            }
        }
    }
}
