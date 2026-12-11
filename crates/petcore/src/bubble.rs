//! 桌寵頭上的框：獨立的分層視窗，尾巴指向桌寵。分兩區，從桌寵頭頂往上長（誰放哪裡見 `card_stack`）：
//!
//! - 下面貼著桌寵：要按的框。後面還有別的就露出一兩層邊，右上角「+N」點了攤開成清單。
//! - 上面：會自己消失的框。右上角的 ✕ 外圈是倒數，像時鐘一樣慢慢填滿。
//!
//! 新的東西長在上面，下面那個框的按鈕位置不會跑掉；框剛換上來的一小段時間內按鈕按了不算（防按錯）。
//! 尺寸、顏色、圓角、字級、動畫全部來自設計參數（`theme`）。

use chrono::{NaiveDate, NaiveDateTime};
use petkit::config;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow};
use windows::core::{HSTRING, Result};
use windows_numerics::{Matrix3x2, Vector2};

use crate::icons::{Icon, Icons};
use crate::render::{Canvas, Gfx, TRANSPARENT};
use crate::theme::{self, Palette, Rgba};

pub const CARD_WIDTH_DIP: f32 = 300.0;
/// 左上角圓形圖示底的直徑，與裡面圖示的大小。
const TILE_DIP: f32 = 40.0;
const GLYPH_DIP: f32 = 22.0;
/// 圖示底色：主題色的淡色版（透明度）。
const TILE_TINT_ALPHA: f32 = 0.16;
const BUTTON_HEIGHT_DIP: f32 = 36.0;
/// 次要鈕外框的粗細。
const BUTTON_EDGE_DIP: f32 = 1.5;
/// 框上一排最多幾顆按鈕（「稍後」最多 `config::SNOOZE_MAX` 個，排成兩排）。
const BUTTONS_PER_ROW: usize = 3;
/// 「稍後」展開後回到「完成／稍後」的那個字。
const SNOOZE_BACK: &str = "返回";
/// 尾巴（框和講話泡泡同一種）多寬、多長。
const TAIL_WIDTH_DIP: f32 = 24.0;
const TAIL_HEIGHT_DIP: f32 = 12.0;
/// 尾巴尖端離桌寵頭頂的距離。
const TAIL_GAP_DIP: f32 = 2.0;
const SHADOW_LAYERS: usize = 16;
/// 出現時從這個大小彈到原尺寸。
const APPEAR_FROM_SCALE: f32 = 0.92;
const LOCALE: &str = "zh-tw";
/// 清單型的卡（錯過的提醒、提示清單）最多列幾則，其餘收成「還有 N 則」。
pub const LIST_MAX_ROWS: usize = 4;
/// 講話泡泡：文字最寬多少。
const SPEECH_MAX_TEXT_DIP: f32 = 240.0;
/// 字一律整段排出來、不截斷；整個畫面比桌寵頭上放得下的高時，每塊框裡的內容那段（清單、長標題）
/// 削矮成可以捲動。削到最矮留多高、滾輪一格捲多少、捲軸多寬、離框右邊多遠、捲軸頭最短多長。
const SCROLL_MIN_DIP: f32 = 72.0;
const WHEEL_STEP_DIP: f32 = 48.0;
const SCROLLBAR_DIP: f32 = 4.0;
const SCROLLBAR_INSET_DIP: f32 = 6.0;
const SCROLL_THUMB_MIN_DIP: f32 = 24.0;
/// 頭上能放多高算到這個單位：桌寵走路時頭頂上下晃，不用每一格都重排。
const ROOM_STEP_DIP: f32 = 8.0;
/// 一格滾輪（`WHEEL_DELTA`）。
const WHEEL_NOTCH: f32 = 120.0;
/// 框與講話泡泡的外框（桌寵的強調色）粗細；點得下去的框滑過、按下時加粗。
const OUTLINE_DIP: f32 = 2.0;
const OUTLINE_HOVER_DIP: f32 = 3.0;
/// 排平均時每次縮窄多少。
const SPEECH_BALANCE_STEP_DIP: f32 = 6.0;
const CARD_TIME_FORMAT: &str = "%H:%M";
const CARD_DATE_TIME_FORMAT: &str = "%-m/%-d %H:%M";
/// 上下兩區（與攤開的清單）之間的空隙。
const BLOCK_GAP_DIP: f32 = theme::SPACE_2;
/// 會自己消失的框右上角的 ✕：按鈕大小、離框邊多遠、✕ 本身多大、外圈倒數的線寬。
const CLOSE_DIP: f32 = 24.0;
const CLOSE_INSET_DIP: f32 = theme::SPACE_3;
const CLOSE_GLYPH_DIP: f32 = 14.0;
const RING_WIDTH_DIP: f32 = 2.0;
/// 倒數圈一圈分幾格重畫（一格 1/120 圈，15 秒的框每 0.125 秒畫一次，看起來是連續的）。
const RING_STEPS: f32 = 120.0;
/// 下面那區後面還有框時，露出幾層邊、每層往上多少、左右各縮多少。
const EDGES_MAX: usize = 2;
const EDGE_STEP_DIP: f32 = theme::SPACE_2;
const EDGE_INSET_DIP: f32 = theme::SPACE_3;
/// 「+N」小膠囊的高度（騎在框的上緣，一半在框外）。
const BADGE_HEIGHT_DIP: f32 = 20.0;
/// 攤開的清單：最多列幾則、每列最矮多高、列首圖示多大、列尾 ✓ 多大。
const ROWS_MAX: usize = 5;
const ROW_HEIGHT_DIP: f32 = 32.0;
const ROW_GLYPH_DIP: f32 = 16.0;
/// 小一號的次要鈕（`Look::Chip`）：箭頭多大、跟字隔多遠。左右留 `SPACE_2`、上下留 `SPACE_1`。
const CHIP_GLYPH_DIP: f32 = 14.0;
const CHIP_GAP_DIP: f32 = 2.0;
/// 清單隔一則鋪一層淡底，一則換好幾行時才分得出哪幾行是同一則。
/// 用滑過的底色調淡：深淺兩套都看得出來，又比滑過去的淡。
const STRIPE_ALPHA: f32 = 0.6;
/// 逐小時的降雨條：格子多高、格子間隔、跟標題隔多遠、底下的鐘點標在哪幾點（`HOURS_PER_DAY` 是最右邊）。
const RAIN_CELL_DIP: f32 = 8.0;
const RAIN_GAP_DIP: f32 = 1.5;
/// 格子的圓角：格子跟高差不多寬，圓角太大會變成一排圓點，看不出是一條連續的時間。
const RAIN_RADIUS_DIP: f32 = 1.5;
const RAIN_TOP_DIP: f32 = theme::SPACE_2;
const RAIN_TICKS: [usize; 5] = [0, 6, 12, 18, HOURS_PER_DAY];
pub const HOURS_PER_DAY: usize = 24;
/// 已經過去或沒有預報的鐘點：整格畫淡，條子不縮短，刻度每次都在同一個位置。
const RAIN_PAST_ALPHA: f32 = 0.45;

/// 小一號的次要鈕排得下 `text_w` 寬的字要多寬（含箭頭與左右留白）。
fn chip_width(text_w: f32, s: f32) -> f32 {
    theme::SPACE_2 * s * 2.0 + (CHIP_GLYPH_DIP + CHIP_GAP_DIP) * s + text_w
}
const ROW_DONE_DIP: f32 = 24.0;
/// 框剛換上來多久內按鈕按了不算：滑鼠正移過去、還沒碰到，框就換掉時，不會按到新的那個。
const PRESS_GUARD_SECS: f64 = 0.5;

/// 卡片上「幾點響的」：今天的只寫時間，不是今天的連日期一起寫（卡片放到隔天才看到也分得出來）。
/// 卡片一跨日就重畫一次（核心在換日時把卡交回給丟出它的功能），所以 `today` 要傳顯示當下的日期。
pub fn card_time(at: NaiveDateTime, today: NaiveDate) -> String {
    at.format(if at.date() == today {
        CARD_TIME_FORMAT
    } else {
        CARD_DATE_TIME_FORMAT
    })
    .to_string()
}

/// 鐘點前面的「早上」「下午」（桌寵講幾點時用）。
pub fn hour_word(hour: u32) -> &'static str {
    match hour {
        0..=5 => "凌晨",
        6..=11 => "早上",
        12 => "中午",
        13..=17 => "下午",
        _ => "晚上",
    }
}

/// 要按完成的卡（`needs_done`）由核心存進狀態檔，重開再跳，所以要能存讀。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Card {
    /// 確認框：「完成」「稍後」兩顆鈕。`icon`：左邊那格的圖示（一般提醒是鈴鐺、休息提醒是杯子）。
    /// 使用者的狀態檔裡可能寫的是 `Reminder`：拿掉 `alias` 那張沒按掉的卡重開就不會再跳。
    #[serde(alias = "Reminder")]
    Confirm {
        title: String,
        time: String,
        snooze_open: bool,
        icon: Icon,
        /// 標題底下的逐小時降雨條（天氣框才有）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rain: Option<HourlyRain>,
    },
    /// 提示框：跟確認框同樣子但沒有按鈕，過一會兒自己消失、按 ✕ 也收掉。
    Notice {
        title: String,
        time: String,
        icon: Icon,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rain: Option<HourlyRain>,
    },
    Missed {
        rows: Vec<(String, String)>,
        more: usize,
    },
    /// 提示清單：同時有好幾則提示框就合成一個（`card_stack::CardStack::top_card` 合的），版面同錯過的提醒
    /// 但沒有按鈕，跟提示框一樣自己消失。「還有 N 則」點了原地攤開。
    NoticeList {
        rows: Vec<(String, String)>,
        more: usize,
    },
    Info {
        title: String,
        detail: Option<String>,
        tone: Tone,
        /// 字底下一顆小一號的次要鈕（箭頭在後），點了跟點框本身一樣（`Press::Open`）：
        /// 框點得下去時，讓人看得出來點了會做什麼。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link: Option<String>,
    },
    /// 桌寵講的話：沒有圖示，寬度跟著字數，右邊一顆跟提示框一樣倒數的 ✕；點 ✕ 或框本身都收掉（`Dismiss`）。
    Speech { text: String },
}

/// 一天 0～24 點每小時的降雨機率（%），畫成一排格子：越可能下雨顏色越深。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HourlyRain {
    /// `HOURS_PER_DAY` 格，`None` 是那一小時沒有預報。
    pub chances: Vec<Option<u8>>,
    /// 前幾格已經過去了（講今天的時候）。
    pub past: usize,
}

impl Card {
    /// 要使用者按掉才算數的卡（確認框、錯過的提醒）：沒按就關掉柚伴的話，重開再跳。
    pub fn needs_done(&self) -> bool {
        matches!(self, Card::Confirm { .. } | Card::Missed { .. })
    }

    /// 同樣的內容換成會自己消失的提示框（回答使用者問的，不用按完成）。
    pub fn into_notice(self) -> Card {
        match self {
            Card::Confirm {
                title,
                time,
                icon,
                rain,
                ..
            } => Card::Notice {
                title,
                time,
                icon,
                rain,
            },
            other => other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tone {
    Success,
    Warning,
}

impl Card {
    pub fn success(title: impl Into<String>, detail: Option<String>) -> Self {
        Card::Info {
            title: title.into(),
            detail,
            tone: Tone::Success,
            link: None,
        }
    }

    pub fn warning(title: impl Into<String>, detail: Option<String>) -> Self {
        Card::Info {
            title: title.into(),
            detail,
            tone: Tone::Warning,
            link: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Tint {
    Accent,
    Success,
    Warning,
    /// 降雨條前面的雨滴，跟格子同一個藍。
    Rain,
}

impl Tint {
    fn color(self, p: &Palette) -> Rgba {
        match self {
            Tint::Accent => p.accent,
            Tint::Success => p.success,
            Tint::Warning => p.warning,
            Tint::Rain => p.rain,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardAction {
    Done,
    OpenSnooze,
    /// 「稍後」展開後按「返回」：回到「完成／稍後」。
    CloseSnooze,
    Snooze(u32),
    Dismiss,
}

impl CardAction {
    /// 只是打開／收起「稍後」的選項，框還在、不算按掉。
    pub fn is_snooze_menu(self) -> bool {
        matches!(self, Self::OpenSnooze | Self::CloseSnooze)
    }
}

/// 「稍後」展開後的選項（分鐘），已經照 `Config::snooze_choices` 整理過。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snooze(pub Vec<u32>);

impl Default for Snooze {
    fn default() -> Self {
        Self(config::DEFAULT_SNOOZE_MINUTES.to_vec())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pointer {
    Move,
    Down,
    Up,
    Leave,
    /// 滾輪：往上推是正的，一格 `WHEEL_NOTCH`。
    Wheel(i16),
}

/// 畫面上的一則：`id` 換了 = 換成另一則（重播出場動畫、按鈕先擋一下）。
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub id: u64,
    pub card: Card,
    /// 點框本身（按鈕以外的地方）會打開設定看全部：送 `Press::Open`。
    pub opens: bool,
}

/// 頭上要畫的東西。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Scene {
    /// 上面那區：會自己消失的框。
    pub top: Option<Shown>,
    /// 會自己消失的那則（上面那區的框，或講話泡泡）倒數到哪裡（0～1）。
    pub progress: f32,
    /// 上面那區排在現在這則後面的則數（畫成疊起來的框加「+N」，只給看、點不了）。
    pub top_waiting: usize,
    /// 下面那區最前面那則（沒有框時放講話泡泡）。
    pub front: Option<Shown>,
    /// 疊在最前面那則後面的，照先後；攤開時列出來的就是這些。
    pub behind: Vec<Card>,
    /// 還在功能那邊排隊、沒放上來的則數（算進「+N」）。
    pub waiting: usize,
    pub expanded: bool,
    pub snooze: Snooze,
}

impl Scene {
    fn more(&self) -> usize {
        self.behind.len() + self.waiting
    }

    fn has_stack(&self) -> bool {
        self.front.is_some() && self.more() > 0
    }

    fn is_speech(&self) -> bool {
        matches!(
            self.front,
            Some(Shown {
                card: Card::Speech { .. },
                ..
            })
        )
    }

    /// 除了倒數以外都一樣（只要重畫、不用重排）。
    fn same_layout(&self, other: &Scene) -> bool {
        Scene {
            progress: 0.0,
            ..self.clone()
        } == Scene {
            progress: 0.0,
            ..other.clone()
        }
    }
}

/// 使用者在框上按了什麼。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// 下面那區最前面那則的按鈕（講話泡泡點一下是 `Dismiss`）。
    Front(CardAction),
    /// 上面那區的 ✕。
    Top(CardAction),
    /// 「+N」：攤開／收起。
    Toggle,
    /// 攤開的清單點了第幾則（`Scene::behind` 的位置）：讓它當最前面。
    Pick(usize),
    /// 攤開的清單上第幾則的 ✓。
    Done(usize),
    /// 「還有 N 則」：打開設定看全部。
    More(More),
    /// 點了框本身（`Shown::opens` 的才有）：上面那區或下面那區那則。
    Open { top: bool },
}

/// 「還有 N 則」點了做什麼。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum More {
    /// 提示清單原地攤開，列出全部：裡面可能混著不同功能的，不是每種都有紀錄頁可以看。
    Expand,
    /// 錯過的提醒：打開設定的提醒頁。
    Reminders,
}

/// 三塊各自的出場動畫與防按錯計時。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Zone {
    Top,
    Rows,
    Front,
}

pub const ZONES: usize = 3;

impl Zone {
    fn index(self) -> usize {
        self as usize
    }
}

impl Press {
    fn zone(self) -> Zone {
        match self {
            Press::Top(_) | Press::Open { top: true } => Zone::Top,
            Press::More(More::Expand) => Zone::Top,
            Press::Pick(_) | Press::Done(_) => Zone::Rows,
            Press::Front(_)
            | Press::Toggle
            | Press::More(More::Reminders)
            | Press::Open { top: false } => Zone::Front,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Primary,
    Secondary,
    /// 上面那區的 ✕，外圈是倒數。
    Close,
    /// 清單列尾的 ✓。
    Check,
    /// 清單的一整列（滑過時底色變深）。
    Row,
    /// 小一號的次要鈕：箭頭＋說明文字（「稍後」展開後的「‹ 返回」、清單的「還有 N 則 ›」）。
    /// `trailing`：箭頭在字的後面。
    Chip {
        icon: Icon,
        trailing: bool,
    },
    /// 「+N」。
    Badge,
    /// 整個框（`Shown::opens`）：滑過時框的外框變深。
    Card,
}

struct Button {
    rect: D2D_RECT_F,
    label: String,
    press: Press,
    look: Look,
    /// 在捲動的那段裡：只畫、只點得到這個範圍裡的部分。
    clip: Option<D2D_RECT_F>,
}

struct Formats {
    scale: f32,
    caption: IDWriteTextFormat,
    body: IDWriteTextFormat,
    body_bold: IDWriteTextFormat,
    subtitle: IDWriteTextFormat,
    title: IDWriteTextFormat,
    button: IDWriteTextFormat,
    badge: IDWriteTextFormat,
    /// 講話泡泡：比框裡的內文大一級、不加粗。
    speech: IDWriteTextFormat,
}

#[derive(Clone, Copy)]
enum Ink {
    Text,
    Muted,
}

/// 一塊框（上面那區、攤開的清單、下面那區各一塊）。座標都是視窗裡的實體像素。
struct Block {
    zone: Zone,
    rect: D2D_RECT_F,
    texts: Vec<(IDWriteTextLayout, Vector2, Ink)>,
    tile: Option<(D2D_RECT_F, Icon, Tint)>,
    /// 清單列首的小圖示（左上角位置），以及降雨條前面的雨滴。
    glyphs: Vec<(Vector2, Icon, Tint)>,
    /// 清單隔一則的淡底（都在內容那段裡）。
    stripes: Vec<D2D_RECT_F>,
    /// 逐小時降雨條的格子（在內容那段下面）。
    rain: Vec<RainCell>,
    /// 內容那段（清單、長標題）：太高時只有它削矮、捲動，上面的標題列與下面的按鈕不動。
    region: Option<Region>,
    /// 內容那段被削矮了：露出哪裡、捲到哪。
    scroll: Option<Scroll>,
}

/// 降雨條的一格：位置、降雨機率（0～1，拿來當強調色的濃度）、是不是已經過去或沒有預報。
struct RainCell {
    rect: D2D_RECT_F,
    chance: f32,
    faded: bool,
}

/// 一塊框裡內容那段整段排開時的範圍，與哪幾個字、小圖示屬於它。
#[derive(Clone)]
struct Region {
    top: f32,
    bottom: f32,
    texts: std::ops::Range<usize>,
    glyphs: std::ops::Range<usize>,
}

/// 清單的一則（`pair` 排好的）：名稱、右欄（字、寬、比名稱往下挪多少），整則多高。
struct Pair {
    name: IDWriteTextLayout,
    when: Option<(IDWriteTextLayout, f32, f32)>,
    h: f32,
}

struct Scroll {
    clip: D2D_RECT_F,
    content_h: f32,
    offset: f32,
}

impl Scroll {
    fn max(&self) -> f32 {
        self.content_h - (self.clip.bottom - self.clip.top)
    }
}

impl Block {
    /// 第 `i` 個字在捲動的那段裡：畫的時候只露出這個範圍。
    fn text_clip(&self, i: usize) -> Option<D2D_RECT_F> {
        self.clip_if(|r| r.texts.contains(&i))
    }

    fn glyph_clip(&self, i: usize) -> Option<D2D_RECT_F> {
        self.clip_if(|r| r.glyphs.contains(&i))
    }

    fn clip_if(&self, inside: impl Fn(&Region) -> bool) -> Option<D2D_RECT_F> {
        let scroll = self.scroll.as_ref()?;
        self.region.as_ref().filter(|r| inside(r))?;
        Some(scroll.clip)
    }
}

fn contains(r: &D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

/// 內容那段比 `cap` 高：只露出 `cap` 那麼高、捲到 `offset`，它下面的字與按鈕跟著往上收。
/// `buttons` 是這塊框的按鈕。
fn fit(block: &mut Block, buttons: &mut [Button], cap: Option<f32>, offset: f32) {
    let Some(r) = block.region.clone() else {
        return;
    };
    let h = r.bottom - r.top;
    let Some(cap) = cap.filter(|c| h > *c) else {
        return;
    };
    let cut = h - cap;
    let offset = offset.clamp(0.0, cut);
    let clip = D2D_RECT_F {
        left: block.rect.left,
        top: r.top,
        right: block.rect.right,
        bottom: r.top + cap,
    };
    // 浮點誤差：排在內容那段正下方的東西，起點會跟它的底邊差一點點。
    let below = r.bottom - 0.5;
    for (i, (_, at, _)) in block.texts.iter_mut().enumerate() {
        if r.texts.contains(&i) {
            at.Y -= offset;
        } else if at.Y >= below {
            at.Y -= cut;
        }
    }
    for (i, (at, ..)) in block.glyphs.iter_mut().enumerate() {
        if r.glyphs.contains(&i) {
            at.Y -= offset;
        } else if at.Y >= below {
            at.Y -= cut;
        }
    }
    for stripe in &mut block.stripes {
        stripe.top -= offset;
        stripe.bottom -= offset;
    }
    for cell in &mut block.rain {
        if cell.rect.top >= below {
            cell.rect.top -= cut;
            cell.rect.bottom -= cut;
        }
    }
    for b in buttons {
        let dy = if b.rect.top >= r.top && b.rect.bottom <= r.bottom + 0.5 {
            b.clip = Some(clip);
            offset
        } else if b.rect.top >= below {
            cut
        } else {
            continue;
        };
        b.rect.top -= dy;
        b.rect.bottom -= dy;
    }
    block.rect.bottom -= cut;
    block.scroll = Some(Scroll {
        clip,
        content_h: h,
        offset,
    });
}

/// 整個畫面要再矮 `over`：所有內容那段削成同一個高度上限（最高的先削，削到跟下一段一樣高再一起削），
/// 最矮留 `min`。`heights`：每段整段排開時多高。
fn scroll_cap(heights: &[f32], over: f32, min: f32) -> f32 {
    let mut hs: Vec<f32> = heights.iter().copied().filter(|h| *h > min).collect();
    hs.sort_by(|a, b| b.total_cmp(a));
    let mut sum = 0.0;
    for (i, h) in hs.iter().enumerate() {
        sum += h;
        let cap = (sum - over) / (i + 1) as f32;
        if cap >= hs.get(i + 1).copied().unwrap_or(min) {
            return cap;
        }
    }
    min
}

/// 排版結果（實體像素，座標相對於視窗左上角）。
struct Layout {
    width: i32,
    height: i32,
    /// 由上往下；最後一塊帶尾巴。
    blocks: Vec<Block>,
    /// 疊在框後面露出來的邊（遠的先畫），與它屬於哪一區。
    edges: Vec<(Zone, D2D_RECT_F)>,
    /// 上面那區的「+N」：只給看，不是按鈕。
    counts: Vec<(D2D_RECT_F, String)>,
    tail_x: f32,
    /// 卡片寬度（講話泡泡跟著字數變，其他固定）。
    card_w: f32,
    /// 找按鈕時從前面找起：小按鈕（✕、✓、+N）排在蓋住它的大區塊前面。
    buttons: Vec<Button>,
}

/// 蓋住整個框的那顆：排在框上其他按鈕的後面，按鈕以外的地方才輪到它。
fn card_button(rect: D2D_RECT_F, press: Press) -> Button {
    Button {
        rect,
        label: String::new(),
        press,
        look: Look::Card,
        clip: None,
    }
}

impl Layout {
    fn last(&self) -> &Block {
        self.blocks.last().expect("a layout has at least one block")
    }
}

/// 只管排版與畫，不管視窗；截圖工具也用它。
pub struct CardPainter {
    pub canvas: Canvas,
    gfx: Gfx,
    brush: ID2D1SolidColorBrush,
    formats: Option<Formats>,
    layout: Option<Layout>,
    icons: Icons,
}

impl CardPainter {
    pub fn new(gfx: &Gfx) -> Result<Self> {
        let canvas = Canvas::new(gfx)?;
        let brush = unsafe { canvas.rt.CreateSolidColorBrush(&TRANSPARENT, None)? };
        let icons = Icons::new(&canvas.rt);
        Ok(Self {
            canvas,
            gfx: gfx.clone(),
            brush,
            formats: None,
            layout: None,
            icons,
        })
    }

    fn formats(&mut self, s: f32) -> Result<&Formats> {
        if self.formats.as_ref().is_none_or(|f| f.scale != s) {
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
                    if center {
                        f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    }
                    Ok(f)
                }
            };
            self.formats = Some(Formats {
                scale: s,
                caption: make(theme::FONT_SIZE_CAPTION, false, false)?,
                body: make(theme::FONT_SIZE_BODY, false, false)?,
                body_bold: make(theme::FONT_SIZE_BODY, true, false)?,
                subtitle: make(theme::FONT_SIZE_SUBTITLE, true, false)?,
                title: make(theme::FONT_SIZE_TITLE, true, false)?,
                button: make(theme::FONT_SIZE_BODY, true, true)?,
                badge: make(theme::FONT_SIZE_CAPTION, true, true)?,
                speech: make(theme::FONT_SIZE_SUBTITLE, false, false)?,
            });
        }
        Ok(self.formats.as_ref().expect("just set"))
    }

    fn text(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        max_w: f32,
        max_lines: Option<f32>,
    ) -> Result<(IDWriteTextLayout, f32, f32)> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let line = format.GetFontSize() * 1.4;
            let max_h = max_lines.map_or(f32::MAX, |n| line * n);
            let layout = self
                .gfx
                .dwrite
                .CreateTextLayout(&wide, format, max_w, max_h)?;
            if max_lines.is_some() {
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                let sign = self.gfx.dwrite.CreateEllipsisTrimmingSign(format)?;
                layout.SetTrimming(&trimming, &sign)?;
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            Ok((
                layout,
                m.widthIncludingTrailingWhitespace,
                m.height.min(max_h),
            ))
        }
    }

    /// 清單的一則：名稱用整個寬度排，淡色的時間或來源靠右、接在名稱最後一行的尾巴；
    /// 那行剩下的位置放不下，就自己另起一行靠右。兩邊都不截字，名稱也不會被擠成窄窄一條。
    fn pair(&self, name: &str, when: &str, avail: f32, s: f32) -> Result<Pair> {
        let f = self.formats.as_ref().expect("formats ready");
        let (body, caption) = (f.body.clone(), f.caption.clone());
        let (n_layout, _, n_h) = self.text(name, &body, avail, None)?;
        if when.is_empty() {
            return Ok(Pair {
                name: n_layout,
                when: None,
                h: n_h,
            });
        }
        let gap = theme::SPACE_3 * s;
        let (w_layout, w_w, w_h) = self.text(when, &caption, avail, None)?;
        // 名稱最後一個字的右緣、那一行的上緣與高度。
        let last = name.encode_utf16().count().saturating_sub(1) as u32;
        let (mut end_x, mut end_y) = (0.0f32, 0.0f32);
        let mut m = DWRITE_HIT_TEST_METRICS::default();
        unsafe { n_layout.HitTestTextPosition(last, true, &mut end_x, &mut end_y, &mut m)? };
        let (dy, h) = if end_x + gap + w_w <= avail {
            // 跟最後一行垂直置中（名稱的字比較大，那行比較高）。
            let dy = m.top + ((m.height - w_h) / 2.0).max(0.0);
            (dy, n_h.max(dy + w_h))
        } else {
            (n_h, n_h + w_h)
        };
        Ok(Pair {
            name: n_layout,
            h,
            when: Some((w_layout, w_w, dy)),
        })
    }

    /// 排整個畫面；`tail_frac` 是尾巴在卡片寬度裡的位置（0～1，0.5 = 正中間）。`room`：視窗最高可以多高，
    /// 整段排開比它高的話，各塊框的內容那段削矮成可以捲動；`scroll`：各區內容那段捲到哪。
    /// 回傳整段排開時視窗要多高。
    fn layout_scene(
        &mut self,
        scene: &Scene,
        s: f32,
        tail_frac: f32,
        room: f32,
        scroll: [f32; ZONES],
    ) -> Result<f32> {
        self.build_scene(scene, s, tail_frac, None, scroll)?;
        let l = self.layout.as_ref().expect("just laid out");
        let full = l.height as f32;
        if full > room {
            let heights: Vec<f32> = l
                .blocks
                .iter()
                .filter_map(|b| b.region.as_ref().map(|r| r.bottom - r.top))
                .collect();
            let cap = scroll_cap(&heights, full - room, SCROLL_MIN_DIP * s);
            self.build_scene(scene, s, tail_frac, Some(cap), scroll)?;
        }
        Ok(full)
    }

    /// 排一次；各塊框的內容那段最高 `cap`。
    fn build_scene(
        &mut self,
        scene: &Scene,
        s: f32,
        tail_frac: f32,
        cap: Option<f32>,
        scroll: [f32; ZONES],
    ) -> Result<()> {
        if let Some(Shown {
            card: Card::Speech { text },
            ..
        }) = &scene.front
        {
            return self.layout_speech(text, s, tail_frac, cap, scroll[Zone::Front.index()]);
        }
        self.formats(s)?;
        let margin = (theme::SHADOW_POPUP_BLUR * s).ceil();
        let card_w = CARD_WIDTH_DIP * s;
        let gap = BLOCK_GAP_DIP * s;
        let mut blocks = Vec::new();
        let mut buttons = Vec::new();
        let mut edges = Vec::new();
        let mut counts = Vec::new();
        let mut y = margin;

        if let Some(top) = &scene.top {
            let inset = CLOSE_INSET_DIP * s;
            let close = CLOSE_DIP * s;
            // 標題右邊讓出 ✕ 的位置（框內留白之外還要再讓多少）。
            let reserve = (close + inset - theme::SPACE_4 * s + theme::SPACE_1 * s).max(0.0);
            // 後面還有在排隊的：跟下面那區一樣露出一兩層邊，上緣騎一個「+N」。
            let edge_count = scene.top_waiting.min(EDGES_MAX);
            if scene.top_waiting > 0 {
                y += (edge_count as f32 * EDGE_STEP_DIP * s).max(BADGE_HEIGHT_DIP * s / 2.0);
            }
            let mut own = Vec::new();
            let block = self.card_block(
                &top.card,
                s,
                margin,
                y,
                Zone::Top,
                reserve,
                &scene.snooze,
                &mut own,
                cap,
                scroll[Zone::Top.index()],
            )?;
            for k in (1..=edge_count).rev() {
                let (dy, dx) = (k as f32 * EDGE_STEP_DIP * s, k as f32 * EDGE_INSET_DIP * s);
                edges.push((
                    Zone::Top,
                    D2D_RECT_F {
                        left: block.rect.left + dx,
                        top: block.rect.top - dy,
                        right: block.rect.right - dx,
                        bottom: block.rect.bottom - dy,
                    },
                ));
            }
            if scene.top_waiting > 0 {
                let label = format!("+{}", scene.top_waiting);
                let rect = self.badge_rect(&label, block.rect, s)?;
                counts.push((rect, label));
            }
            buttons.push(Button {
                rect: D2D_RECT_F {
                    left: block.rect.right - inset - close,
                    top: block.rect.top + inset,
                    right: block.rect.right - inset,
                    bottom: block.rect.top + inset + close,
                },
                label: String::new(),
                press: Press::Top(CardAction::Dismiss),
                look: Look::Close,
                clip: None,
            });
            buttons.extend(own);
            if top.opens {
                buttons.push(card_button(block.rect, Press::Open { top: true }));
            }
            y = block.rect.bottom + gap;
            blocks.push(block);
        }

        if let Some(front) = &scene.front {
            let stack = scene.has_stack();
            if stack && scene.expanded {
                let block = self.rows_block(
                    scene,
                    s,
                    margin,
                    y,
                    &mut buttons,
                    cap,
                    scroll[Zone::Rows.index()],
                )?;
                y = block.rect.bottom + gap;
                blocks.push(block);
            }
            let edge_count = if stack && !scene.expanded {
                scene.more().min(EDGES_MAX)
            } else {
                0
            };
            if stack {
                y += (edge_count as f32 * EDGE_STEP_DIP * s).max(BADGE_HEIGHT_DIP * s / 2.0);
            }
            let mut own = Vec::new();
            let block = self.card_block(
                &front.card,
                s,
                margin,
                y,
                Zone::Front,
                0.0,
                &scene.snooze,
                &mut own,
                cap,
                scroll[Zone::Front.index()],
            )?;
            for k in (1..=edge_count).rev() {
                let (dy, dx) = (k as f32 * EDGE_STEP_DIP * s, k as f32 * EDGE_INSET_DIP * s);
                edges.push((
                    Zone::Front,
                    D2D_RECT_F {
                        left: block.rect.left + dx,
                        top: block.rect.top - dy,
                        right: block.rect.right - dx,
                        bottom: block.rect.bottom - dy,
                    },
                ));
            }
            if stack {
                let label = format!("+{}", scene.more());
                buttons.push(Button {
                    rect: self.badge_rect(&label, block.rect, s)?,
                    label,
                    press: Press::Toggle,
                    look: Look::Badge,
                    clip: None,
                });
            }
            buttons.extend(own);
            if front.opens {
                buttons.push(card_button(block.rect, Press::Open { top: false }));
            }
            blocks.push(block);
        }

        let bottom = blocks.last().map_or(margin, |b| b.rect.bottom);
        let corner = theme::RADIUS_LG * s + TAIL_WIDTH_DIP * s / 2.0;
        let tail_x = (margin + card_w * tail_frac).clamp(margin + corner, margin + card_w - corner);
        self.layout = Some(Layout {
            width: (card_w + 2.0 * margin).ceil() as i32,
            height: (bottom + TAIL_HEIGHT_DIP * s + margin).ceil() as i32,
            blocks,
            edges,
            counts,
            tail_x,
            card_w,
            buttons,
        });
        Ok(())
    }

    /// 「+N」的位置：騎在框的上緣、靠右。
    fn badge_rect(&mut self, label: &str, card: D2D_RECT_F, s: f32) -> Result<D2D_RECT_F> {
        let badge_font = self.formats.as_ref().expect("formats ready").badge.clone();
        let (_, text_w, _) = self.text(label, &badge_font, CARD_WIDTH_DIP * s, Some(1.0))?;
        let h = BADGE_HEIGHT_DIP * s;
        let w = (text_w + 2.0 * theme::SPACE_2 * s).max(h * 1.5);
        let right = card.right - theme::SPACE_4 * s;
        Ok(D2D_RECT_F {
            left: right - w,
            top: card.top - h / 2.0,
            right,
            bottom: card.top + h / 2.0,
        })
    }

    /// 逐小時降雨條：從 (`left`, `y`) 排到 `right`，最前面一個雨滴（放進 `glyphs`，看得出是降雨機率），
    /// 底下標鐘點（字放進 `texts`）。回傳格子與排到哪裡。
    #[allow(clippy::too_many_arguments)]
    fn rain_strip(
        &mut self,
        rain: &HourlyRain,
        left: f32,
        right: f32,
        y: f32,
        s: f32,
        texts: &mut Vec<(IDWriteTextLayout, Vector2, Ink)>,
        glyphs: &mut Vec<(Vector2, Icon, Tint)>,
    ) -> Result<(Vec<RainCell>, f32)> {
        let caption = self
            .formats
            .as_ref()
            .expect("formats ready")
            .caption
            .clone();
        let glyph = ROW_GLYPH_DIP * s;
        glyphs.push((
            Vector2 {
                X: left,
                Y: y + (RAIN_CELL_DIP * s - glyph) / 2.0,
            },
            Icon::Droplet,
            Tint::Rain,
        ));
        let left = left + glyph + theme::SPACE_1 * s;
        let gap = RAIN_GAP_DIP * s;
        let cell_w = (right - left - gap * (HOURS_PER_DAY as f32 - 1.0)) / HOURS_PER_DAY as f32;
        let bottom = y + RAIN_CELL_DIP * s;
        let cells = (0..HOURS_PER_DAY)
            .map(|h| {
                let chance = rain.chances.get(h).copied().flatten();
                let x = left + h as f32 * (cell_w + gap);
                RainCell {
                    rect: D2D_RECT_F {
                        left: x,
                        top: y,
                        right: x + cell_w,
                        bottom,
                    },
                    chance: f32::from(chance.unwrap_or(0)) / 100.0,
                    faded: chance.is_none() || h < rain.past,
                }
            })
            .collect();
        let label_y = bottom + theme::SPACE_1 * s;
        let mut label_h: f32 = 0.0;
        for hour in RAIN_TICKS {
            let (t, w, h) = self.text(&hour.to_string(), &caption, right - left, Some(1.0))?;
            // 0 靠左、24 靠右，中間的對準那個鐘點的格線。
            let at = left + (right - left) * hour as f32 / HOURS_PER_DAY as f32;
            let x = if hour == 0 {
                left
            } else if hour == HOURS_PER_DAY {
                right - w
            } else {
                at - w / 2.0
            };
            texts.push((t, Vector2 { X: x, Y: label_y }, Ink::Muted));
            label_h = label_h.max(h);
        }
        Ok((cells, label_y + label_h))
    }

    /// 一個框；左上角在 (`x0`, `y0`)。版型：左上角一個圓形圖示，文字排在它右邊，按鈕橫跨整個框的寬度。
    /// `reserve`：標題右邊再讓出多寬（給 ✕）。`cap`、`offset`：內容那段最高多高、捲到哪（見 `fit`）。
    #[allow(clippy::too_many_arguments)]
    fn card_block(
        &mut self,
        card: &Card,
        s: f32,
        x0: f32,
        y0: f32,
        zone: Zone,
        reserve: f32,
        snooze: &Snooze,
        buttons: &mut Vec<Button>,
        cap: Option<f32>,
        offset: f32,
    ) -> Result<Block> {
        let pad = theme::SPACE_4 * s;
        let card_w = CARD_WIDTH_DIP * s;
        let inner_w = card_w - 2.0 * pad;
        let left = x0 + pad;
        let top = y0 + pad;
        let tile_size = TILE_DIP * s;
        let text_left = left + tile_size + theme::SPACE_3 * s;
        let text_w = inner_w - tile_size - theme::SPACE_3 * s - reserve;
        let tile_rect = D2D_RECT_F {
            left,
            top,
            right: left + tile_size,
            bottom: top + tile_size,
        };
        let mut y = top;
        let mut texts = Vec::new();
        let mut stripes = Vec::new();
        let mut rain_cells = Vec::new();
        let mut rain_glyphs = Vec::new();
        let f = self.formats.as_ref().expect("formats ready");
        let (caption, body_bold, subtitle, title_fmt) = (
            f.caption.clone(),
            f.body_bold.clone(),
            f.subtitle.clone(),
            f.title.clone(),
        );
        let wrap = |action: CardAction| match zone {
            Zone::Top => Press::Top(action),
            _ => Press::Front(action),
        };

        // 一排最多 `BUTTONS_PER_ROW` 個、一樣寬，多的換下一排靠左；回傳排到哪裡。
        let button_row =
            |y: f32, items: Vec<(String, CardAction, bool)>, buttons: &mut Vec<Button>| {
                let gap = theme::SPACE_2 * s;
                let cols = items.len().clamp(1, BUTTONS_PER_ROW) as f32;
                let w = (inner_w - gap * (cols - 1.0)) / cols;
                let row_h = BUTTON_HEIGHT_DIP * s;
                let rows = items.len().div_ceil(BUTTONS_PER_ROW).max(1) as f32;
                for (i, (label, action, primary)) in items.into_iter().enumerate() {
                    let x = left + (i % BUTTONS_PER_ROW) as f32 * (w + gap);
                    let top = y + (i / BUTTONS_PER_ROW) as f32 * (row_h + gap);
                    buttons.push(Button {
                        rect: D2D_RECT_F {
                            left: x,
                            top,
                            right: x + w,
                            bottom: top + row_h,
                        },
                        label,
                        press: wrap(action),
                        look: if primary {
                            Look::Primary
                        } else {
                            Look::Secondary
                        },
                        clip: None,
                    });
                }
                y + rows * row_h + (rows - 1.0) * gap
            };

        // 清單型的卡：一則一列（`pair`），超過的收成「還有 N 則」（點了做 `link`）。回傳排到哪裡。
        // 隔一則鋪淡底（`stripes`）：每則上下各留一點，底色伸進框的左右留白，字不貼著底色的邊。
        let list_rows = |rows: &[(String, String)],
                         more: usize,
                         link: More,
                         mut y: f32,
                         texts: &mut Vec<(IDWriteTextLayout, Vector2, Ink)>,
                         buttons: &mut Vec<Button>,
                         stripes: &mut Vec<D2D_RECT_F>|
         -> Result<f32> {
            let pad_y = theme::SPACE_1 * s;
            for (i, (name, when)) in rows.iter().enumerate() {
                let p = self.pair(name, when, inner_w, s)?;
                let text_y = y + pad_y;
                texts.push((p.name, Vector2 { X: left, Y: text_y }, Ink::Text));
                if let Some((w_layout, w_w, dy)) = p.when {
                    texts.push((
                        w_layout,
                        Vector2 {
                            X: left + inner_w - w_w,
                            Y: text_y + dy,
                        },
                        Ink::Muted,
                    ));
                }
                let bottom = text_y + p.h + pad_y;
                if i % 2 == 1 {
                    let out = theme::SPACE_2 * s;
                    stripes.push(D2D_RECT_F {
                        left: left - out,
                        top: y,
                        right: left + inner_w + out,
                        bottom,
                    });
                }
                y = bottom;
            }
            if more > 0 {
                y += theme::SPACE_1 * s;
            }
            if more > 0 {
                let label = format!("還有 {more} 則");
                let (_, w, h) = self.text(&label, &caption, inner_w, Some(1.0))?;
                let bottom = y + h + theme::SPACE_1 * s * 2.0;
                buttons.push(Button {
                    rect: D2D_RECT_F {
                        left,
                        top: y,
                        right: left + chip_width(w, s),
                        bottom,
                    },
                    label,
                    press: Press::More(link),
                    look: Look::Chip {
                        icon: Icon::ChevronRight,
                        trailing: true,
                    },
                    clip: None,
                });
                y = bottom;
            }
            Ok(y)
        };

        // 內容那段：從 `y` 排到哪，屬於它的字從第幾個開始。
        let mut region = None;
        let mut mark = |top: f32, bottom: f32, from: usize, texts: &Vec<_>| {
            region = Some(Region {
                top,
                bottom,
                texts: from..texts.len(),
                glyphs: 0..0,
            });
        };
        let tile = match card {
            Card::Confirm {
                title,
                time,
                snooze_open,
                icon,
                rain,
            } => {
                // 「稍後」展開時，時間那一行的右邊放「‹ 返回」，按錯了回得去。鈕比字高，上下多出來的伸進框的留白。
                let mut time_w = text_w;
                if *snooze_open {
                    let (_, w, h) = self.text(SNOOZE_BACK, &caption, inner_w, Some(1.0))?;
                    let pad_y = theme::SPACE_1 * s;
                    let width = chip_width(w, s);
                    let right = left + inner_w;
                    buttons.push(Button {
                        rect: D2D_RECT_F {
                            left: right - width,
                            top: y - pad_y,
                            right,
                            bottom: y + h + pad_y,
                        },
                        label: SNOOZE_BACK.to_string(),
                        press: wrap(CardAction::CloseSnooze),
                        look: Look::Chip {
                            icon: Icon::ChevronLeft,
                            trailing: false,
                        },
                        clip: None,
                    });
                    time_w = (text_w - width - theme::SPACE_2 * s).max(0.0);
                }
                let (t, _, h) = self.text(time, &caption, time_w, None)?;
                texts.push((t, Vector2 { X: text_left, Y: y }, Ink::Muted));
                y += h;
                let (t, _, h) = self.text(title, &title_fmt, text_w, None)?;
                texts.push((t, Vector2 { X: text_left, Y: y }, Ink::Text));
                mark(y, y + h, texts.len() - 1, &texts);
                y += h;
                if let Some(r) = rain {
                    let (cells, bottom) = self.rain_strip(
                        r,
                        text_left,
                        left + inner_w,
                        y + RAIN_TOP_DIP * s,
                        s,
                        &mut texts,
                        &mut rain_glyphs,
                    )?;
                    rain_cells = cells;
                    y = bottom;
                }
                y = y.max(tile_rect.bottom) + theme::SPACE_4 * s;
                let items = if *snooze_open {
                    snooze
                        .0
                        .iter()
                        .map(|&m| (config::snooze_label(m), CardAction::Snooze(m), false))
                        .collect()
                } else {
                    vec![
                        ("完成".to_string(), CardAction::Done, true),
                        ("稍後".to_string(), CardAction::OpenSnooze, false),
                    ]
                };
                y = button_row(y, items, buttons);
                (*icon, Tint::Accent)
            }
            Card::Notice {
                title,
                time,
                icon,
                rain,
            } => {
                let (t, _, h) = self.text(time, &caption, text_w, None)?;
                texts.push((t, Vector2 { X: text_left, Y: y }, Ink::Muted));
                y += h;
                let (t, _, h) = self.text(title, &title_fmt, text_w, None)?;
                texts.push((t, Vector2 { X: text_left, Y: y }, Ink::Text));
                mark(y, y + h, texts.len() - 1, &texts);
                y += h;
                if let Some(r) = rain {
                    let (cells, bottom) = self.rain_strip(
                        r,
                        text_left,
                        left + inner_w,
                        y + RAIN_TOP_DIP * s,
                        s,
                        &mut texts,
                        &mut rain_glyphs,
                    )?;
                    rain_cells = cells;
                    y = bottom;
                }
                y = y.max(tile_rect.bottom);
                (*icon, Tint::Accent)
            }
            Card::Missed { rows, more } => {
                let (t, _, h) = self.text("錯過的提醒", &subtitle, text_w, Some(1.0))?;
                texts.push((
                    t,
                    Vector2 {
                        X: text_left,
                        Y: y + (tile_size - h) / 2.0,
                    },
                    Ink::Text,
                ));
                y = tile_rect.bottom + theme::SPACE_3 * s;
                let (from, top) = (texts.len(), y);
                y = list_rows(
                    rows,
                    *more,
                    More::Reminders,
                    y,
                    &mut texts,
                    buttons,
                    &mut stripes,
                )?;
                mark(top, y, from, &texts);
                y += theme::SPACE_3 * s;
                y = button_row(
                    y,
                    vec![("全部完成".to_string(), CardAction::Dismiss, true)],
                    buttons,
                );
                (Icon::History, Tint::Accent)
            }
            Card::NoticeList { rows, more } => {
                let count = rows.len() + more;
                let (t, _, h) = self.text(
                    &format!("有 {count} 件事要跟你說喔～"),
                    &subtitle,
                    text_w,
                    Some(1.0),
                )?;
                texts.push((
                    t,
                    Vector2 {
                        X: text_left,
                        Y: y + (tile_size - h) / 2.0,
                    },
                    Ink::Text,
                ));
                y = tile_rect.bottom + theme::SPACE_3 * s;
                let (from, top) = (texts.len(), y);
                y = list_rows(
                    rows,
                    *more,
                    More::Expand,
                    y,
                    &mut texts,
                    buttons,
                    &mut stripes,
                )?;
                mark(top, y, from, &texts);
                (Icon::MessageDots, Tint::Accent)
            }
            Card::Speech { .. } => unreachable!("laid out by layout_speech"),
            Card::Info {
                title,
                detail,
                tone,
                link,
            } => {
                let (t, _, title_h) = self.text(title, &body_bold, text_w, None)?;
                let detail_layout = match detail {
                    Some(d) => Some(self.text(d, &caption, text_w, None)?),
                    None => None,
                };
                let link_layout = match link {
                    Some(l) => Some((l, self.text(l, &caption, text_w, Some(1.0))?)),
                    None => None,
                };
                let gap = theme::SPACE_1 * s;
                // 鈕是字高加上下各一個 `SPACE_1`，跟上面的字再隔一個 `SPACE_2`。
                let chip_pad = theme::SPACE_1 * s;
                let link_gap = theme::SPACE_2 * s;
                let block_h = title_h
                    + detail_layout.as_ref().map_or(0.0, |(_, _, h)| gap + h)
                    + link_layout
                        .as_ref()
                        .map_or(0.0, |(_, (_, _, h))| link_gap + h + chip_pad * 2.0);
                // 文字比圖示矮時，整塊文字跟圖示垂直置中。
                let mut ty = y + ((tile_size - block_h) / 2.0).max(0.0);
                let (from, top) = (texts.len(), ty);
                texts.push((
                    t,
                    Vector2 {
                        X: text_left,
                        Y: ty,
                    },
                    Ink::Text,
                ));
                ty += title_h;
                if let Some((dl, _, dh)) = detail_layout {
                    ty += gap;
                    texts.push((
                        dl,
                        Vector2 {
                            X: text_left,
                            Y: ty,
                        },
                        Ink::Muted,
                    ));
                    ty += dh;
                }
                if let Some((label, (_, w, h))) = link_layout {
                    ty += link_gap;
                    let bottom = ty + h + chip_pad * 2.0;
                    buttons.push(Button {
                        rect: D2D_RECT_F {
                            left: text_left,
                            top: ty,
                            right: text_left + chip_width(w, s),
                            bottom,
                        },
                        label: label.clone(),
                        press: Press::Open {
                            top: zone == Zone::Top,
                        },
                        look: Look::Chip {
                            icon: Icon::ChevronRight,
                            trailing: true,
                        },
                        clip: None,
                    });
                    ty = bottom;
                }
                mark(top, ty, from, &texts);
                y = ty.max(tile_rect.bottom);
                match tone {
                    Tone::Success => (Icon::Check, Tint::Success),
                    Tone::Warning => (Icon::Alert, Tint::Warning),
                }
            }
        };
        let mut block = Block {
            zone,
            rect: D2D_RECT_F {
                left: x0,
                top: y0,
                right: x0 + card_w,
                bottom: y + pad,
            },
            texts,
            tile: Some((tile_rect, tile.0, tile.1)),
            glyphs: rain_glyphs,
            stripes,
            rain: rain_cells,
            region,
            scroll: None,
        };
        fit(&mut block, buttons, cap, offset);
        Ok(block)
    }

    /// 攤開的清單：疊在後面的每則一列（圖示、標題、時間，確認框列尾有 ✓），點一列讓它當最前面。
    #[allow(clippy::too_many_arguments)]
    fn rows_block(
        &mut self,
        scene: &Scene,
        s: f32,
        x0: f32,
        y0: f32,
        buttons: &mut Vec<Button>,
        cap: Option<f32>,
        offset: f32,
    ) -> Result<Block> {
        let pad = theme::SPACE_2 * s;
        let card_w = CARD_WIDTH_DIP * s;
        let (left, right) = (x0 + pad, x0 + card_w - pad);
        let f = self.formats.as_ref().expect("formats ready");
        let caption = f.caption.clone();
        let row_h = ROW_HEIGHT_DIP * s;
        let glyph = ROW_GLYPH_DIP * s;
        let check = ROW_DONE_DIP * s;
        let inner = theme::SPACE_2 * s;
        let mut texts = Vec::new();
        let mut glyphs = Vec::new();
        let mut y = y0 + pad;
        let shown = scene.behind.len().min(ROWS_MAX);
        let first_button = buttons.len();
        let top = y;
        for (i, card) in scene.behind.iter().take(shown).enumerate() {
            let (icon, title, time, can_done) = row_parts(card);
            let text_left = left + inner + glyph + theme::SPACE_2 * s;
            let text_right = if can_done {
                right - inner / 2.0 - check - theme::SPACE_1 * s
            } else {
                right - inner
            };
            let p = self.pair(&title, &time, (text_right - text_left).max(0.0), s)?;
            let this_h = row_h.max(p.h + 2.0 * theme::SPACE_1 * s);
            let text_top = y + (this_h - p.h) / 2.0;
            if can_done {
                buttons.push(Button {
                    rect: D2D_RECT_F {
                        left: right - inner / 2.0 - check,
                        top: y + (this_h - check) / 2.0,
                        right: right - inner / 2.0,
                        bottom: y + (this_h + check) / 2.0,
                    },
                    label: String::new(),
                    press: Press::Done(i),
                    look: Look::Check,
                    clip: None,
                });
            }
            buttons.push(Button {
                rect: D2D_RECT_F {
                    left,
                    top: y,
                    right,
                    bottom: y + this_h,
                },
                label: String::new(),
                press: Press::Pick(i),
                look: Look::Row,
                clip: None,
            });
            glyphs.push((
                Vector2 {
                    X: left + inner,
                    Y: y + (this_h - glyph) / 2.0,
                },
                icon,
                Tint::Accent,
            ));
            texts.push((
                p.name,
                Vector2 {
                    X: text_left,
                    Y: text_top,
                },
                Ink::Text,
            ));
            if let Some((w_layout, w_w, dy)) = p.when {
                texts.push((
                    w_layout,
                    Vector2 {
                        X: text_right - w_w,
                        Y: text_top + dy,
                    },
                    Ink::Muted,
                ));
            }
            y += this_h;
        }
        let rest = scene.more() - shown;
        if rest > 0 {
            let (t, _, h) = self.text(
                &format!("還有 {rest} 則"),
                &caption,
                right - left - 2.0 * inner,
                None,
            )?;
            y += theme::SPACE_1 * s;
            texts.push((
                t,
                Vector2 {
                    X: left + inner,
                    Y: y,
                },
                Ink::Muted,
            ));
            y += h + theme::SPACE_1 * s;
        }
        let region = Some(Region {
            top,
            bottom: y,
            texts: 0..texts.len(),
            glyphs: 0..glyphs.len(),
        });
        let mut block = Block {
            zone: Zone::Rows,
            rect: D2D_RECT_F {
                left: x0,
                top: y0,
                right: x0 + card_w,
                bottom: y + pad,
            },
            texts,
            tile: None,
            glyphs,
            stripes: Vec::new(),
            rain: Vec::new(),
            region,
            scroll: None,
        };
        fit(&mut block, &mut buttons[first_button..], cap, offset);
        Ok(block)
    }

    /// 講話泡泡：一段字置中，左右留白比上下多一點，寬度貼著字，右邊一顆倒數的 ✕。
    fn layout_speech(
        &mut self,
        text: &str,
        s: f32,
        tail_frac: f32,
        cap: Option<f32>,
        offset: f32,
    ) -> Result<()> {
        let margin = (theme::SHADOW_POPUP_BLUR * s).ceil();
        let (pad_x, pad_y) = (theme::SPACE_4 * s, theme::SPACE_3 * s);
        self.formats(s)?;
        let body = self.formats.as_ref().expect("formats ready").speech.clone();
        let max_w = SPEECH_MAX_TEXT_DIP * s;
        let (mut layout, mut w, mut h) = self.text(text, &body, max_w, None)?;
        // 換行時把每行排平均：一直縮窄到行數會多一行為止，不要第二行只剩兩個字。
        let lines = |l: &IDWriteTextLayout| -> Result<u32> {
            let mut m = DWRITE_TEXT_METRICS::default();
            unsafe { l.GetMetrics(&mut m)? };
            Ok(m.lineCount)
        };
        let n = lines(&layout)?;
        if n > 1 {
            let step = SPEECH_BALANCE_STEP_DIP * s;
            let mut try_w = w - step;
            while try_w > 0.0 {
                let candidate = self.text(text, &body, try_w, None)?;
                if lines(&candidate.0)? > n {
                    break;
                }
                (layout, w, h) = candidate;
                try_w = w - step;
            }
        }
        // 右邊是跟提示框一樣的 ✕（外圈倒數）：離右邊框的距離同提示框，跟字之間空一小格。
        let (close, inset) = (CLOSE_DIP * s, CLOSE_INSET_DIP * s);
        let close_area = theme::SPACE_2 * s + close + inset;
        // 太短的字（「嗯？」）也要寬到放得下兩個圓角和中間的尾巴。
        let min_w = 2.0 * (theme::RADIUS_LG + TAIL_WIDTH_DIP) * s;
        let card_w = (pad_x + w + close_area).max(min_w).ceil();
        let at = Vector2 {
            X: margin + pad_x + (card_w - pad_x - close_area - w) / 2.0,
            Y: margin + pad_y,
        };
        let bottom = margin + pad_y + h + pad_y;
        // 一行字時 ✕ 上下置中；好幾行時跟提示框一樣靠右上角。
        let close_top = margin + inset.min((bottom - margin - close) / 2.0);
        let close_left = margin + card_w - inset - close;
        let close_button = Button {
            rect: D2D_RECT_F {
                left: close_left,
                top: close_top,
                right: close_left + close,
                bottom: close_top + close,
            },
            label: String::new(),
            press: Press::Front(CardAction::Dismiss),
            look: Look::Close,
            clip: None,
        };
        let corner = theme::RADIUS_LG * s + TAIL_WIDTH_DIP * s / 2.0;
        let tail_x = (margin + card_w * tail_frac).clamp(margin + corner, margin + card_w - corner);
        let mut block = Block {
            zone: Zone::Front,
            rect: D2D_RECT_F {
                left: margin,
                top: margin,
                right: margin + card_w,
                bottom,
            },
            texts: vec![(layout, at, Ink::Text)],
            tile: None,
            glyphs: Vec::new(),
            stripes: Vec::new(),
            rain: Vec::new(),
            region: Some(Region {
                top: at.Y,
                bottom: at.Y + h,
                texts: 0..1,
                glyphs: 0..0,
            }),
            scroll: None,
        };
        // ✕ 在右上角、跟字一樣高的地方開始，不跟著捲。
        fit(&mut block, &mut [], cap, offset);
        self.layout = Some(Layout {
            width: (card_w + 2.0 * margin).ceil() as i32,
            height: (block.rect.bottom + TAIL_HEIGHT_DIP * s + margin).ceil() as i32,
            blocks: vec![block],
            edges: Vec::new(),
            counts: Vec::new(),
            tail_x,
            card_w,
            buttons: vec![close_button],
        });
        Ok(())
    }

    /// 尾巴尖端在視窗裡的位置。
    fn tail_tip(&self, s: f32) -> Vector2 {
        let l = self.layout.as_ref().expect("layout first");
        Vector2 {
            X: l.tail_x,
            Y: l.last().rect.bottom + TAIL_HEIGHT_DIP * s,
        }
    }

    fn hit(&self, x: f32, y: f32) -> Option<usize> {
        let l = self.layout.as_ref()?;
        l.buttons
            .iter()
            .position(|b| contains(&b.rect, x, y) && b.clip.is_none_or(|c| contains(&c, x, y)))
    }

    fn inside_card(&self, x: f32, y: f32) -> bool {
        self.layout
            .as_ref()
            .is_some_and(|l| l.blocks.iter().any(|b| contains(&b.rect, x, y)))
    }

    /// `appear`：三塊各自的出場大小（`Zone` 的順序）；`progress`：會自己消失的那則的倒數。
    fn paint(
        &mut self,
        palette: &Palette,
        s: f32,
        hover: Option<usize>,
        pressed: Option<usize>,
        appear: [f32; ZONES],
        progress: f32,
    ) -> Result<()> {
        let tip = self.tail_tip(s);
        let Self {
            canvas,
            gfx,
            brush,
            formats,
            layout,
            icons,
        } = self;
        let l = layout.as_ref().expect("layout first");
        let f = formats.as_ref().expect("formats ready");
        let (button_font, badge_font, caption) =
            (f.button.clone(), f.badge.clone(), f.caption.clone());
        canvas.ensure_size(l.width, l.height)?;
        let rt = &canvas.rt;
        let radius = theme::RADIUS_LG * s;
        let (outline_w, outline_hover_w) = (OUTLINE_DIP * s, OUTLINE_HOVER_DIP * s);
        // 圓角接頭：尾巴尖端是銳角，預設的尖角接頭會在尖端多戳出一截。
        let round = unsafe {
            gfx.d2d.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    ..Default::default()
                },
                None,
            )?
        };
        let last = l.blocks.len() - 1;
        // 每一塊從自己的底邊中間彈出來；帶尾巴的那塊從尾巴尖端。
        let anchor = |b: &Block, i: usize| {
            if i == last {
                tip
            } else {
                Vector2 {
                    X: (b.rect.left + b.rect.right) / 2.0,
                    Y: b.rect.bottom,
                }
            }
        };
        let transform_of = |zone: Zone| -> Matrix3x2 {
            l.blocks
                .iter()
                .enumerate()
                .find(|(_, b)| b.zone == zone)
                .map_or(Matrix3x2::identity(), |(i, b)| {
                    let k = appear[zone.index()];
                    Matrix3x2::scale_around(k, k, anchor(b, i))
                })
        };
        let state = |i: usize| (pressed == Some(i), hover == Some(i));
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&TRANSPARENT));
            for (bi, block) in l.blocks.iter().enumerate() {
                let transform = transform_of(block.zone);
                rt.SetTransform(&transform);
                for (zone, edge) in &l.edges {
                    if *zone == block.zone {
                        popup_shadow(rt, brush, *edge, radius, s, palette);
                        let r = D2D1_ROUNDED_RECT {
                            rect: *edge,
                            radiusX: radius,
                            radiusY: radius,
                        };
                        brush.SetColor(&palette.surface_raised.d2d());
                        rt.FillRoundedRectangle(&r, &*brush);
                        brush.SetColor(&palette.accent.d2d());
                        rt.DrawRoundedRectangle(&r, &*brush, outline_w, None);
                    }
                }
                popup_shadow(rt, brush, block.rect, radius, s, palette);
                // 點得下去的框：滑過時外框加粗，按下時再換深一階的顏色（外框本來就是主題色，只換深淺看不出來）。
                let (outline, outline_w) = l
                    .buttons
                    .iter()
                    .position(|b| b.look == Look::Card && b.press.zone() == block.zone)
                    .map_or((palette.accent, outline_w), |i| match state(i) {
                        (true, _) => (palette.accent_pressed, outline_hover_w),
                        (false, true) => (palette.accent_hover, outline_hover_w),
                        _ => (palette.accent, outline_w),
                    });
                brush.SetColor(&palette.surface_raised.d2d());
                if bi == last {
                    // 本體連尾巴是同一個形狀，外框一筆畫完，接縫不用補。
                    let shape = bubble_path(
                        gfx,
                        block.rect,
                        radius,
                        l.tail_x,
                        TAIL_WIDTH_DIP * s,
                        TAIL_HEIGHT_DIP * s,
                    )?;
                    rt.FillGeometry(&shape, &*brush, None);
                    brush.SetColor(&outline.d2d());
                    rt.DrawGeometry(&shape, &*brush, outline_w, &round);
                } else {
                    let card = D2D1_ROUNDED_RECT {
                        rect: block.rect,
                        radiusX: radius,
                        radiusY: radius,
                    };
                    rt.FillRoundedRectangle(&card, &*brush);
                    brush.SetColor(&outline.d2d());
                    rt.DrawRoundedRectangle(&card, &*brush, outline_w, None);
                }
                if !block.stripes.is_empty() {
                    let r = theme::RADIUS_SM * s;
                    let clip = block.scroll.as_ref().map(|sc| sc.clip);
                    if let Some(c) = &clip {
                        rt.PushAxisAlignedClip(c, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    }
                    brush.SetColor(&palette.hover.with_alpha(STRIPE_ALPHA));
                    for rect in &block.stripes {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: *rect,
                                radiusX: r,
                                radiusY: r,
                            },
                            &*brush,
                        );
                    }
                    if clip.is_some() {
                        rt.PopAxisAlignedClip();
                    }
                }
                // 降雨條：每格先鋪外框色當底（下沉的底色在深色主題跟框底分不出來），再疊一層濃度等於降雨機率的雨色
                // （跟設定頁天氣預報的降雨長條同一個藍色）。
                for cell in &block.rain {
                    let alpha = if cell.faded { RAIN_PAST_ALPHA } else { 1.0 };
                    let r = RAIN_RADIUS_DIP * s;
                    let shape = D2D1_ROUNDED_RECT {
                        rect: cell.rect,
                        radiusX: r,
                        radiusY: r,
                    };
                    brush.SetColor(&palette.border.with_alpha(alpha));
                    rt.FillRoundedRectangle(&shape, &*brush);
                    if cell.chance > 0.0 {
                        brush.SetColor(&palette.rain.with_alpha(cell.chance * alpha));
                        rt.FillRoundedRectangle(&shape, &*brush);
                    }
                }
                // 清單列滑過的底色在字的下面。
                for (i, b) in l.buttons.iter().enumerate() {
                    if b.look != Look::Row || b.press.zone() != block.zone {
                        continue;
                    }
                    let fill = match state(i) {
                        (true, _) => Some(palette.border),
                        (false, true) => Some(palette.hover),
                        _ => None,
                    };
                    if let Some(fill) = fill {
                        let r = theme::RADIUS_SM * s;
                        brush.SetColor(&fill.d2d());
                        if let Some(c) = &b.clip {
                            rt.PushAxisAlignedClip(c, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                        }
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: b.rect,
                                radiusX: r,
                                radiusY: r,
                            },
                            &*brush,
                        );
                        if b.clip.is_some() {
                            rt.PopAxisAlignedClip();
                        }
                    }
                }
                if let Some((rect, glyph, tint)) = block.tile {
                    let r = (rect.right - rect.left) / 2.0;
                    let center = Vector2 {
                        X: rect.left + r,
                        Y: rect.top + r,
                    };
                    brush.SetColor(&tint.color(palette).with_alpha(TILE_TINT_ALPHA));
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: center,
                            radiusX: r,
                            radiusY: r,
                        },
                        &*brush,
                    );
                    let size = GLYPH_DIP * s;
                    if let Some(doc) = icons.doc(glyph, tint.color(palette), size) {
                        let at =
                            Matrix3x2::translation(center.X - size / 2.0, center.Y - size / 2.0);
                        icons.draw(&doc, &(at * transform));
                        rt.SetTransform(&transform);
                    }
                }
                for (gi, (at, glyph, tint)) in block.glyphs.iter().enumerate() {
                    let size = ROW_GLYPH_DIP * s;
                    if let Some(doc) = icons.doc(*glyph, tint.color(palette), size) {
                        let clip = block.glyph_clip(gi);
                        if let Some(c) = &clip {
                            rt.PushAxisAlignedClip(c, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                        }
                        icons.draw(&doc, &(Matrix3x2::translation(at.X, at.Y) * transform));
                        rt.SetTransform(&transform);
                        if clip.is_some() {
                            rt.PopAxisAlignedClip();
                        }
                    }
                }
                for (ti, (layout, at, ink)) in block.texts.iter().enumerate() {
                    brush.SetColor(&match ink {
                        Ink::Text => palette.text.d2d(),
                        Ink::Muted => palette.text_muted.d2d(),
                    });
                    let clip = block.text_clip(ti);
                    if let Some(c) = &clip {
                        rt.PushAxisAlignedClip(c, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    }
                    rt.DrawTextLayout(*at, layout, &*brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
                    if clip.is_some() {
                        rt.PopAxisAlignedClip();
                    }
                }
                // 內容那段削矮了：右邊一條細捲軸，看得出還有多少、捲到哪。
                if let Some(sc) = &block.scroll {
                    let view = sc.clip.bottom - sc.clip.top;
                    let thumb = (view * view / sc.content_h)
                        .max(SCROLL_THUMB_MIN_DIP * s)
                        .min(view);
                    let top = sc.clip.top + (view - thumb) * sc.offset / sc.max();
                    let (w, right) = (
                        SCROLLBAR_DIP * s,
                        block.rect.right - SCROLLBAR_INSET_DIP * s,
                    );
                    brush.SetColor(&palette.border_strong.d2d());
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: right - w,
                                top,
                                right,
                                bottom: top + thumb,
                            },
                            radiusX: w / 2.0,
                            radiusY: w / 2.0,
                        },
                        &*brush,
                    );
                }
            }
            for (i, b) in l.buttons.iter().enumerate() {
                let transform = transform_of(b.press.zone());
                rt.SetTransform(&transform);
                if let Some(c) = &b.clip {
                    rt.PushAxisAlignedClip(c, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                }
                let (down, over) = state(i);
                let center = Vector2 {
                    X: (b.rect.left + b.rect.right) / 2.0,
                    Y: (b.rect.top + b.rect.bottom) / 2.0,
                };
                let r = (b.rect.right - b.rect.left) / 2.0;
                let label: Vec<u16> = b.label.encode_utf16().collect();
                match b.look {
                    Look::Primary | Look::Secondary | Look::Chip { .. } => {
                        let (fill, ink) = match (b.look == Look::Primary, down, over) {
                            (true, true, _) => (palette.accent_pressed, palette.on_accent),
                            (true, false, true) => (palette.accent_hover, palette.on_accent),
                            (true, false, false) => (palette.accent, palette.on_accent),
                            (false, true, _) => (palette.border_strong, palette.text),
                            (false, false, true) => (palette.border, palette.text),
                            (false, false, false) => (palette.button_secondary, palette.text),
                        };
                        let r = theme::RADIUS_SM * s;
                        brush.SetColor(&fill.d2d());
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: b.rect,
                                radiusX: r,
                                radiusY: r,
                            },
                            &*brush,
                        );
                        // 次要鈕平常的外框（深色主題是不填底、只畫框；淺色主題框跟底同色看不出來）。
                        // 滑過、按下時改用填色表示，不畫框。
                        if b.look != Look::Primary && !down && !over {
                            let w = BUTTON_EDGE_DIP * s;
                            brush.SetColor(&palette.button_secondary_edge.d2d());
                            rt.DrawRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F {
                                        left: b.rect.left + w / 2.0,
                                        top: b.rect.top + w / 2.0,
                                        right: b.rect.right - w / 2.0,
                                        bottom: b.rect.bottom - w / 2.0,
                                    },
                                    radiusX: r - w / 2.0,
                                    radiusY: r - w / 2.0,
                                },
                                &*brush,
                                w,
                                None,
                            );
                        }
                        brush.SetColor(&ink.d2d());
                        if let Look::Chip { icon, trailing } = b.look {
                            // 字的格式是靠上對齊，鈕的高度是字高加上下留白，往下移一個留白剛好置中。
                            let (pad_x, pad_y) = (theme::SPACE_2 * s, theme::SPACE_1 * s);
                            let (glyph, gap) = (CHIP_GLYPH_DIP * s, CHIP_GAP_DIP * s);
                            let (text_left, glyph_left) = if trailing {
                                (b.rect.left + pad_x, b.rect.right - pad_x - glyph)
                            } else {
                                (b.rect.left + pad_x + glyph + gap, b.rect.left + pad_x)
                            };
                            rt.DrawText(
                                &label,
                                &caption,
                                &D2D_RECT_F {
                                    left: text_left,
                                    top: b.rect.top + pad_y,
                                    right: b.rect.right,
                                    bottom: b.rect.bottom,
                                },
                                &*brush,
                                D2D1_DRAW_TEXT_OPTIONS_NONE,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            if let Some(doc) = icons.doc(icon, ink, glyph) {
                                let at = Matrix3x2::translation(glyph_left, center.Y - glyph / 2.0);
                                icons.draw(&doc, &(at * transform));
                            }
                        } else {
                            rt.DrawText(
                                &label,
                                &button_font,
                                &b.rect,
                                &*brush,
                                D2D1_DRAW_TEXT_OPTIONS_NONE,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                    Look::Badge => {
                        let fill = match (down, over) {
                            (true, _) => palette.accent_pressed,
                            (false, true) => palette.accent_hover,
                            _ => palette.accent,
                        };
                        draw_badge(rt, brush, b.rect, &label, &badge_font, fill, palette, s);
                    }
                    Look::Close | Look::Check => {
                        let fill = match (down, over) {
                            (true, _) => Some(palette.border),
                            (false, true) => Some(palette.hover),
                            _ => None,
                        };
                        if let Some(fill) = fill {
                            brush.SetColor(&fill.d2d());
                            rt.FillEllipse(
                                &D2D1_ELLIPSE {
                                    point: center,
                                    radiusX: r,
                                    radiusY: r,
                                },
                                &*brush,
                            );
                        }
                        let (glyph, size, color) = if b.look == Look::Close {
                            let ring_r = r - RING_WIDTH_DIP * s / 2.0;
                            brush.SetColor(&palette.border.d2d());
                            rt.DrawEllipse(
                                &D2D1_ELLIPSE {
                                    point: center,
                                    radiusX: ring_r,
                                    radiusY: ring_r,
                                },
                                &*brush,
                                RING_WIDTH_DIP * s,
                                None,
                            );
                            if progress > 0.0 {
                                brush.SetColor(&palette.accent.d2d());
                                let arc = ring_arc(gfx, center, ring_r, progress)?;
                                rt.DrawGeometry(&arc, &*brush, RING_WIDTH_DIP * s, None);
                            }
                            let ink = if over {
                                palette.text
                            } else {
                                palette.text_muted
                            };
                            (Icon::Close, CLOSE_GLYPH_DIP * s, ink)
                        } else {
                            (Icon::Check, ROW_GLYPH_DIP * s, palette.accent)
                        };
                        if let Some(doc) = icons.doc(glyph, color, size) {
                            let at = Matrix3x2::translation(
                                center.X - size / 2.0,
                                center.Y - size / 2.0,
                            );
                            icons.draw(&doc, &(at * transform));
                        }
                    }
                    Look::Row | Look::Card => {}
                }
                if b.clip.is_some() {
                    rt.PopAxisAlignedClip();
                }
            }
            rt.SetTransform(&transform_of(Zone::Top));
            for (rect, text) in &l.counts {
                let label: Vec<u16> = text.encode_utf16().collect();
                draw_badge(
                    rt,
                    brush,
                    *rect,
                    &label,
                    &badge_font,
                    palette.accent,
                    palette,
                    s,
                );
            }
            rt.SetTransform(&Matrix3x2::identity());
            rt.EndDraw(None, None)
        }
    }

    /// 截圖工具用：排版並畫一個畫面（不開視窗）。`hover`：滑過第幾顆按鈕（找按鈕的順序）。
    /// `room`：視窗最高多高（實體像素，超過就削矮內容那段），`scroll`：各區捲到哪。
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        scene: &Scene,
        palette: &Palette,
        s: f32,
        hover: Option<usize>,
        pressed: Option<usize>,
        room: f32,
        scroll: [f32; ZONES],
    ) -> Result<(i32, i32)> {
        self.layout_scene(scene, s, 0.5, room, scroll)?;
        self.paint(palette, s, hover, pressed, [1.0; ZONES], scene.progress)?;
        Ok(self.canvas.size())
    }
}

/// 「+N」小膠囊：底色 `fill`，外面用框的底色描一圈，跟後面露出的邊分開。
#[allow(clippy::too_many_arguments)]
unsafe fn draw_badge(
    rt: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    rect: D2D_RECT_F,
    label: &[u16],
    font: &IDWriteTextFormat,
    fill: Rgba,
    palette: &Palette,
    s: f32,
) {
    let h = rect.bottom - rect.top;
    let pill = D2D1_ROUNDED_RECT {
        rect,
        radiusX: h / 2.0,
        radiusY: h / 2.0,
    };
    unsafe {
        brush.SetColor(&fill.d2d());
        rt.FillRoundedRectangle(&pill, brush);
        brush.SetColor(&palette.surface_raised.d2d());
        rt.DrawRoundedRectangle(&pill, brush, s * 1.5, None);
        brush.SetColor(&palette.on_accent.d2d());
        rt.DrawText(
            label,
            font,
            &rect,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

/// 清單上一列要寫什麼：(圖示, 標題, 時間, 能不能直接按完成)。
fn row_parts(card: &Card) -> (Icon, String, String, bool) {
    match card {
        Card::Confirm {
            title, time, icon, ..
        } => (*icon, title.clone(), time.clone(), true),
        Card::Missed { rows, more } => (
            Icon::History,
            "錯過的提醒".into(),
            format!("{} 則", rows.len() + more),
            false,
        ),
        Card::Notice {
            title, time, icon, ..
        } => (*icon, title.clone(), time.clone(), false),
        Card::NoticeList { rows, more, .. } => (
            Icon::MessageDots,
            format!("有 {} 件事要跟你說喔～", rows.len() + more),
            String::new(),
            false,
        ),
        Card::Info { title, .. } => (Icon::Check, title.clone(), String::new(), false),
        Card::Speech { text } => (Icon::MessageDots, text.clone(), String::new(), false),
    }
}

/// 框與講話泡泡的外形：圓角矩形，底邊 `tail_x` 那裡長出一條往內彎的尾巴（兩側是凹的弧線，
/// 收到尖端），順時針一圈。`tail_x` 要離左右兩端至少「圓角＋半個尾巴寬」（排版時夾好了）。
fn bubble_path(
    gfx: &Gfx,
    rect: D2D_RECT_F,
    radius: f32,
    tail_x: f32,
    tail_w: f32,
    tail_h: f32,
) -> Result<ID2D1PathGeometry> {
    let D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    } = rect;
    let half = tail_w / 2.0;
    let tip_y = bottom + tail_h;
    let p = |x: f32, y: f32| Vector2 { X: x, Y: y };
    let corner = |to: Vector2| D2D1_ARC_SEGMENT {
        point: to,
        size: D2D_SIZE_F {
            width: radius,
            height: radius,
        },
        rotationAngle: 0.0,
        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
        arcSize: D2D1_ARC_SIZE_SMALL,
    };
    // 尾巴兩側的控制點：先貼著底邊往中間走，再往下收到尖端，弧線就是往內凹的。
    let (along, inward, down) = (0.35, 0.15, 0.55);
    unsafe {
        let path = gfx.d2d.CreatePathGeometry()?;
        let sink = path.Open()?;
        sink.BeginFigure(p(left + radius, top), D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLine(p(right - radius, top));
        sink.AddArc(&corner(p(right, top + radius)));
        sink.AddLine(p(right, bottom - radius));
        sink.AddArc(&corner(p(right - radius, bottom)));
        sink.AddLine(p(tail_x + half, bottom));
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: p(tail_x + half * along, bottom),
            point2: p(tail_x + half * inward, bottom + tail_h * down),
            point3: p(tail_x, tip_y),
        });
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: p(tail_x - half * inward, bottom + tail_h * down),
            point2: p(tail_x - half * along, bottom),
            point3: p(tail_x - half, bottom),
        });
        sink.AddLine(p(left + radius, bottom));
        sink.AddArc(&corner(p(left, bottom - radius)));
        sink.AddLine(p(left, top + radius));
        sink.AddArc(&corner(p(left + radius, top)));
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(path)
    }
}

/// 倒數圈：從 12 點鐘方向順時針畫到 `progress`（0～1）那裡。
fn ring_arc(gfx: &Gfx, center: Vector2, r: f32, progress: f32) -> Result<ID2D1PathGeometry> {
    let angle = progress.min(0.9999) * std::f32::consts::TAU;
    unsafe {
        let path = gfx.d2d.CreatePathGeometry()?;
        let sink = path.Open()?;
        sink.BeginFigure(
            Vector2 {
                X: center.X,
                Y: center.Y - r,
            },
            D2D1_FIGURE_BEGIN_HOLLOW,
        );
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: Vector2 {
                X: center.X + r * angle.sin(),
                Y: center.Y - r * angle.cos(),
            },
            size: D2D_SIZE_F {
                width: r,
                height: r,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: if angle > std::f32::consts::PI {
                D2D1_ARC_SIZE_LARGE
            } else {
                D2D1_ARC_SIZE_SMALL
            },
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        Ok(path)
    }
}

/// 浮在桌面上的東西（卡片、右鍵選單）底下的柔和陰影。畫面要先留 `SHADOW_POPUP_BLUR` 的邊。
/// 一層層往外擴的圓角矩形疊出來。每層的透明度算成「離邊緣 d 的地方，
/// 疊起來的濃度 = A × (1 - d/blur)²」，近邊緣濃、往外平滑淡掉，不會出現一圈硬邊。
pub fn popup_shadow(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    rect: D2D_RECT_F,
    radius: f32,
    s: f32,
    palette: &Palette,
) {
    let blur = theme::SHADOW_POPUP_BLUR * s;
    let offset = theme::SHADOW_POPUP_Y * s * 0.5;
    let density = |d: f32| theme::SHADOW_POPUP_ALPHA * (1.0 - d / blur).max(0.0).powi(2);
    for i in (1..=SHADOW_LAYERS).rev() {
        let grow = blur * i as f32 / SHADOW_LAYERS as f32;
        let inner = blur * (i - 1) as f32 / SHADOW_LAYERS as f32;
        let r = D2D_RECT_F {
            left: rect.left - grow,
            top: rect.top - grow * 0.5 + offset,
            right: rect.right + grow,
            bottom: rect.bottom + grow + offset,
        };
        unsafe {
            brush.SetColor(&palette.shadow.with_alpha(density(inner) - density(grow)));
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: radius + grow,
                    radiusY: radius + grow,
                },
                brush,
            );
        }
    }
}

pub struct Bubble {
    hwnd: HWND,
    painter: CardPainter,
    scene: Option<Scene>,
    /// 整個視窗什麼時候出現的（淡入用）。
    shown_at: f64,
    /// 三塊各自換上目前這則的時間（出場動畫、防按錯）。
    since: [f64; ZONES],
    /// 最近一次 `update` 的時間（按鈕放開時判斷防按錯用）。
    now: f64,
    /// 上一次畫的時候，最新的那塊出現了多久（毫秒）。
    painted_age_ms: f32,
    hover: Option<usize>,
    pressed: Option<usize>,
    /// 滑鼠在框上（核心據此停住倒數、不換下面那區的框）。
    inside: bool,
    /// 要重新排版。
    dirty: bool,
    /// 只要重畫（倒數圈走了一格、滑過換了按鈕）。
    repaint: bool,
    ring_step: i32,
    scale: f32,
    last_origin: POINT,
    last_tail_frac: f32,
    /// 收掉前淡出：0～1，乘在整張卡的透明度上。
    fade: f32,
    /// 各區內容那段捲到哪（實體像素）；那區換了一則就回到最上面。
    scroll: [f32; ZONES],
    /// 上一次排版時視窗最高可以多高，與整段排開要多高：兩個都比內容高的話，頭頂上下移動不用重排。
    room: f32,
    full_h: f32,
}

impl Bubble {
    pub fn new(hwnd: HWND, gfx: &Gfx) -> Result<Self> {
        Ok(Self {
            hwnd,
            painter: CardPainter::new(gfx)?,
            scene: None,
            shown_at: 0.0,
            since: [0.0; ZONES],
            now: 0.0,
            painted_age_ms: f32::MAX,
            hover: None,
            pressed: None,
            inside: false,
            dirty: false,
            repaint: false,
            ring_step: -1,
            scale: 1.0,
            last_origin: POINT {
                x: i32::MIN,
                y: i32::MIN,
            },
            last_tail_frac: -1.0,
            fade: 1.0,
            scroll: [0.0; ZONES],
            room: f32::MAX,
            full_h: 0.0,
        })
    }

    /// 淡出進度（1 = 完全不透明）；講話泡泡快到時間時用。
    pub fn set_fade(&mut self, fade: f32) {
        let fade = fade.clamp(0.0, 1.0);
        if (fade - self.fade).abs() > 1e-3 {
            self.fade = fade;
            self.repaint = true;
        }
    }

    /// 滑鼠停在框上。
    pub fn hovered(&self) -> bool {
        self.inside && self.scene.is_some()
    }

    /// 換上新的畫面；跟現在一樣就什麼都不做。
    pub fn set_scene(&mut self, scene: Scene, now: f64) {
        let step = (scene.progress * RING_STEPS).floor() as i32;
        if step != self.ring_step {
            self.ring_step = step;
            self.repaint = true;
        }
        match &self.scene {
            Some(old) if old.same_layout(&scene) => {
                self.scene = Some(scene);
                return;
            }
            Some(old) => {
                let id = |s: &Option<Shown>| s.as_ref().map(|x| x.id);
                let rows = |s: &Scene| s.expanded && s.has_stack();
                let changed = [
                    id(&old.top) != id(&scene.top),
                    rows(old) != rows(&scene),
                    id(&old.front) != id(&scene.front),
                ];
                for (z, c) in changed.into_iter().enumerate() {
                    if c {
                        self.since[z] = now;
                        self.painted_age_ms = 0.0;
                        self.scroll[z] = 0.0;
                    }
                }
                // 講話泡泡淡出到一半換成框：框要完整不透明。
                if !scene.is_speech() {
                    self.fade = 1.0;
                }
            }
            None => {
                self.shown_at = now;
                self.since = [now; ZONES];
                self.painted_age_ms = 0.0;
                self.fade = 1.0;
                self.scroll = [0.0; ZONES];
            }
        }
        self.scene = Some(scene);
        self.hover = None;
        self.pressed = None;
        self.dirty = true;
    }

    pub fn hide(&mut self) {
        self.inside = false;
        if self.scene.take().is_some() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    /// 每一格呼叫：跟著桌寵移動、播出現動畫。`head` 是桌寵頭頂中心（螢幕實體像素）。
    pub fn update(
        &mut self,
        now: f64,
        head: Vector2,
        work: RECT,
        dpi_scale: f32,
        palette: &Palette,
    ) -> Result<()> {
        self.now = now;
        let Some(scene) = self.scene.clone() else {
            return Ok(());
        };
        let s = dpi_scale;
        let newest = self.since.iter().copied().fold(self.shown_at, f64::max);
        let age_ms = ((now - newest) * 1000.0) as f32;
        // 更新得很慢的時候（桌寵躲起來，一秒只更新兩次）出場動畫可能整段被跳過：
        // 動畫結束後一定再畫一次最後那一格，不然會停在剛出現、幾乎全透明的那格。
        let animating = age_ms < theme::MOTION_MEDIUM || self.painted_age_ms < theme::MOTION_MEDIUM;
        let margin = (theme::SHADOW_POPUP_BLUR * s).ceil() as i32;
        let tip_y = head.Y - TAIL_GAP_DIP * s;
        // 視窗上緣最高到工作區頂端（外圍那圈陰影可以超出去）。
        let step = ROOM_STEP_DIP * s;
        let room = ((tip_y - work.top as f32 + 2.0 * margin as f32) / step).floor() * step;
        let room_changed = room != self.room && (self.full_h > room || self.full_h > self.room);
        // 先用正中間排一次拿到寬度，再依螢幕邊緣決定尾巴要偏哪邊。
        if self.dirty || s != self.scale || room_changed {
            self.full_h = self
                .painter
                .layout_scene(&scene, s, 0.5, room, self.scroll)?;
            self.room = room;
        }
        let (w, h, card_w) = {
            let l = self.painter.layout.as_ref().expect("layout");
            (l.width, l.height, l.card_w)
        };
        let x = ((head.X - w as f32 / 2.0).round() as i32).clamp(
            work.left - margin,
            (work.right - w + margin).max(work.left - margin),
        );
        let tail_frac = ((head.X - x as f32 - margin as f32) / card_w).clamp(0.0, 1.0);
        let y = (tip_y - (h - margin) as f32).round() as i32;
        let origin = POINT {
            x,
            y: y.max(work.top - margin),
        };

        let moved = origin.x != self.last_origin.x
            || origin.y != self.last_origin.y
            || (tail_frac - self.last_tail_frac).abs() > 1e-3;
        if !(self.dirty || self.repaint || animating || moved || s != self.scale || room_changed) {
            return Ok(());
        }
        if (tail_frac - 0.5).abs() > 1e-3 || self.dirty || s != self.scale || room_changed {
            self.painter
                .layout_scene(&scene, s, tail_frac, room, self.scroll)?;
        }
        let appear = self.since.map(|since| {
            let p = (((now - since) * 1000.0) as f32 / theme::MOTION_MEDIUM).clamp(0.0, 1.0);
            APPEAR_FROM_SCALE + (1.0 - APPEAR_FROM_SCALE) * theme::ease(theme::MOTION_SPRING, p)
        });
        let opacity = theme::ease(
            theme::MOTION_EASE_OUT,
            (((now - self.shown_at) * 1000.0) as f32 / theme::MOTION_FAST).clamp(0.0, 1.0),
        ) * self.fade;
        self.painter
            .paint(palette, s, self.hover, self.pressed, appear, scene.progress)?;
        self.painter.canvas.present(self.hwnd, origin, opacity)?;
        self.painted_age_ms = age_ms;
        if self.last_origin.x == i32::MIN || self.dirty {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
        self.last_origin = origin;
        self.last_tail_frac = tail_frac;
        self.scale = s;
        self.dirty = false;
        self.repaint = false;
        Ok(())
    }

    /// 卡片視窗的滑鼠事件（視窗內座標）；按下又在同一顆按鈕上放開才算點。
    pub fn pointer(&mut self, kind: Pointer, x: f32, y: f32) -> Option<Press> {
        let scene = self.scene.as_ref()?;
        let hit = self.painter.hit(x, y);
        match kind {
            Pointer::Move => {
                self.inside = true;
                if hit != self.hover {
                    self.hover = hit;
                    self.repaint = true;
                }
                None
            }
            Pointer::Leave => {
                self.inside = false;
                if self.hover.is_some() || self.pressed.is_some() {
                    self.hover = None;
                    self.pressed = None;
                    self.repaint = true;
                }
                None
            }
            Pointer::Down => {
                self.pressed = hit;
                self.repaint = true;
                None
            }
            Pointer::Wheel(delta) => {
                let block = self
                    .painter
                    .layout
                    .as_ref()?
                    .blocks
                    .iter()
                    .find(|b| contains(&b.rect, x, y))?;
                let sc = block.scroll.as_ref()?;
                let step = WHEEL_STEP_DIP * self.scale * delta as f32 / WHEEL_NOTCH;
                let next = (sc.offset - step).clamp(0.0, sc.max());
                if next != sc.offset {
                    self.scroll[block.zone.index()] = next;
                    // 捲動後游標底下換了一顆，等下一次移動再重新找。
                    self.hover = None;
                    self.pressed = None;
                    self.dirty = true;
                }
                None
            }
            Pointer::Up => {
                let pressed = self.pressed.take();
                self.repaint = true;
                if scene.is_speech() && self.painter.inside_card(x, y) {
                    return Some(Press::Front(CardAction::Dismiss));
                }
                let (Some(p), Some(h)) = (pressed, hit) else {
                    return None;
                };
                if p != h {
                    return None;
                }
                let press = self.painter.layout.as_ref()?.buttons[h].press;
                if self.now - self.since[press.zone().index()] < PRESS_GUARD_SECS {
                    return None;
                }
                Some(press)
            }
        }
    }

    pub fn is_over_button(&self, x: f32, y: f32) -> bool {
        self.painter.hit(x, y).is_some()
            || self.scene.as_ref().is_some_and(Scene::is_speech) && self.painter.inside_card(x, y)
    }
}
