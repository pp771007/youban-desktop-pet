//! 區域截圖的框選畫面：開的那一刻把整個桌面拍下來凍結，蓋一層全螢幕視窗讓使用者框。
//!
//! - 滑鼠移到哪個視窗就框住它，視窗裡的小區塊（按鈕、側欄，`snip_uia` 在背景問到才有）框最裡層的；
//!   滾輪往外一層層換到整個視窗、整個螢幕。點一下選那一塊；也可以自己拖一塊（拖到一半按著空白鍵整塊搬）。
//!   Ctrl+A 選滑鼠所在的整個螢幕，再按一次選全部螢幕。
//! - 選好之後拉八個把手調大小、拖中間移動，方向鍵一次移 1 像素（Shift＋方向鍵改大小）。
//! - 還沒選好時旁邊有放大鏡，看得到座標與那一點的顏色（C 複製色碼、Tab 換寫法）。
//! - Enter／雙擊／Ctrl+C 複製，Ctrl+S 存檔，釘圖快捷鍵把選好的那塊原地釘在螢幕上（`pin`）；
//!   右鍵：選好了是重選，還沒選是取消；Esc 取消。
//! - 選好之後可以在上面標註（`snip_mark`）：Ctrl+Z 復原、Ctrl+Y 重做；複製、存檔、釘起來的都是標註過的圖。
//!
//! 左鍵先在 `Snip::sort_press` 分好是點、拖還是點兩下，後面各功能照分好的處理（加新的滑鼠操作先對這張表）：
//! - 點一下：按下到放開移動不超過 `DRAG_THRESHOLD_PX`；超過是拖。
//! - 點兩下：兩下都是點才算（Windows 第一下拖過也報雙擊，這裡當成再按一次）。工具列上連點是按兩次。
//!   - 文字標註上：回去改字。
//!   - 其他：第一下畫出來的點、編號、剛開始打的字收回去，什麼都不選（不然拿著畫筆每點一下都留下一個
//!     選著的點，永遠在編輯）。再看第一下按下去之前：
//!     - 選著標註或正在打字（在編輯）：到這裡就好，是放開；要再點兩下才複製（手滑連點不會把整個畫面複製掉關了）。
//!     - 不然框裡是複製，拿著工具也一樣。還沒選好時第一下選好視窗，第二下直接複製。
//!   - 畫筆類畫好不選著（`Kind::is_pen`），所以拿著畫筆點兩下就是複製，第一下點出來的點馬上畫、複製前收回。
//!
//! 框選的規則（`Selector`）不碰視窗，可以直接測；畫面在 `snip_paint`。

use petkit::config::Area;
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HWND, POINT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::Ime::{HIMC, IACE_DEFAULT, ImmAssociateContextEx};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, Result, w};

use crate::render::Gfx;
use crate::snip_io::{Image, Shot};
use crate::snip_mark::{Annotator, CUSTOM_COLOR, Handle, Kind, MosaicCache, Style};
use crate::snip_paint::{ROTATE_STEM_DIP, Row, SELECTED_PAD_DIP, SnipPainter, SnipScene, Tool};
use crate::snip_uia::Found;
use crate::theme::Palette;

/// 按下後移動超過這麼多像素才算拖曳（不然算點一下，選滑鼠下的那個視窗）。
const DRAG_THRESHOLD_PX: i32 = 4;
/// 把手抓得到的範圍（DIP，從框線往內外各算這麼多）。
const GRIP_REACH_DIP: f32 = 6.0;
const BASE_DPI: f32 = 96.0;

const VK_BACK: u16 = 0x08;
const VK_TAB: u16 = 0x09;
const VK_DELETE: u16 = 0x2E;
/// 點標註時線條外面多少（DIP）還算點到。
const MARK_SLACK_DIP: f32 = 4.0;
const VK_RETURN: u16 = 0x0D;
const VK_SHIFT: u16 = 0x10;
const VK_A: u16 = 0x41;
const VK_ESCAPE: u16 = 0x1B;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_C: u16 = 0x43;
const VK_S: u16 = 0x53;
const VK_Y: u16 = 0x59;
const VK_Z: u16 = 0x5A;
/// 視窗裡的小區塊至少要這麼大才自動框（更小的多半是一個字、一條線，框起來沒用，還會擋住外層）。
const MIN_ELEMENT_PX: i32 = 8;

/// 框選畫面收到的滑鼠與鍵盤（滑鼠是視窗內座標）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnipInput {
    Down(i32, i32, Held),
    Move(i32, i32, Held),
    Up(i32, i32, Held),
    DoubleClick(i32, i32, Held),
    RightClick,
    Key {
        vk: u16,
        ctrl: bool,
        shift: bool,
        alt: bool,
        /// 按住不放的自動重複。
        repeat: bool,
    },
    /// 視窗要重畫（被蓋住又露出來）。
    Paint,
    /// 滾輪轉了（往前是正的）。
    Wheel(i32),
    /// 背景問到視窗裡的小區塊了（`snip_uia`）。
    Found,
    /// 文字標註打進來的字、輸入法還在組的字、輸入法選定的字。
    Text(String),
    Composing(String),
    Composed(String),
}

/// 滑鼠訊息那一刻按著的鍵。要在視窗程序裡讀：事件排隊處理時再讀，可能已經讀到後面「放開」的訊息了。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Held {
    /// 畫成正方形、正圓、直線。
    pub shift: bool,
    /// 拖曳選範圍時整塊搬。
    pub space: bool,
    /// 拿著標註工具時不選標註，直接在上面畫。
    pub ctrl: bool,
}

/// 框選結束：要做什麼。
pub enum Outcome {
    Copy(Image),
    Save(Image),
    /// 不問存在哪，直接存進快速存檔的資料夾。
    QuickSave(Image),
    /// 釘到螢幕上：`POINT` 是那塊在螢幕上的左上角（原地浮起來）。
    Pin(Image, POINT),
    /// 複製一段字（色碼）。
    Text(String),
    Cancel,
}

/// 框的哪裡被抓住（框選的範圍，或選著的框形標註）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    Move,
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
}

impl Grip {
    pub(crate) fn cursor(self) -> PCWSTR {
        match self {
            Grip::Move => IDC_SIZEALL,
            Grip::N | Grip::S => IDC_SIZENS,
            Grip::E | Grip::W => IDC_SIZEWE,
            Grip::NE | Grip::SW => IDC_SIZENESW,
            Grip::NW | Grip::SE => IDC_SIZENWSE,
        }
    }

    /// 這個把手動到哪幾條邊：(左, 上, 右, 下)。
    pub(crate) fn edges(self) -> (bool, bool, bool, bool) {
        match self {
            Grip::Move => (true, true, true, true),
            Grip::N => (false, true, false, false),
            Grip::S => (false, false, false, true),
            Grip::E => (false, false, true, false),
            Grip::W => (true, false, false, false),
            Grip::NE => (false, true, true, false),
            Grip::NW => (true, true, false, false),
            Grip::SE => (false, false, true, true),
            Grip::SW => (true, false, false, true),
        }
    }
}

/// 轉了 `angle`（弧度）的標註上那個拉點的游標：拉點往外的方向跟著轉，挑最接近的那種雙向箭頭。
fn turned_cursor(grip: Grip, angle: f32) -> PCWSTR {
    let (l, t, r, b) = grip.edges();
    let out = (
        f32::from(u8::from(r)) - f32::from(u8::from(l)),
        f32::from(u8::from(b)) - f32::from(u8::from(t)),
    );
    let (x, y) = crate::snip_mark::turn(out, (0.0, 0.0), angle);
    // 雙向箭頭不分正反：方向收進 0～180 度，每 45 度一種（畫面的 y 往下，所以 45 度是右下）。
    let deg = y.atan2(x).to_degrees().rem_euclid(180.0);
    match ((deg + 22.5) / 45.0) as i32 % 4 {
        0 => IDC_SIZEWE,
        1 => IDC_SIZENWSE,
        2 => IDC_SIZENS,
        _ => IDC_SIZENESW,
    }
}

/// 從 `a` 移到 `b` 算拖了（不然還是點一下）。
fn beyond_drag(a: (i32, i32), b: (i32, i32)) -> bool {
    (b.0 - a.0).abs() > DRAG_THRESHOLD_PX || (b.1 - a.1).abs() > DRAG_THRESHOLD_PX
}

/// 左鍵最近一次按下（見檔頭的點、拖、點兩下）：點兩下時拿來決定第二下算什麼、收回第一下畫的。
#[derive(Debug, Default)]
struct Press {
    at: (i32, i32),
    held: bool,
    dragged: bool,
    /// 按下去之前在編輯（`Annotator::editing`）。
    editing: bool,
    /// 這一下畫出一個標註（畫筆的點、編號）。
    added: bool,
}

/// 點兩下的第二下算什麼（文字上改字另外先看）。
#[derive(Debug, PartialEq, Eq)]
enum Second {
    /// 不算點兩下：當成再按一次。
    Press,
    /// 編輯中：收回第一下畫的就好（結果是放開）。
    Ignore,
    /// 交給框選（框裡是複製）。
    Confirm,
}

impl Press {
    fn down(at: (i32, i32), editing: bool) -> Self {
        Self {
            at,
            held: true,
            dragged: false,
            editing,
            added: false,
        }
    }

    fn moved(&mut self, to: (i32, i32)) {
        if self.held && beyond_drag(self.at, to) {
            self.dragged = true;
        }
    }

    fn second(&self, on_toolbar: bool) -> Second {
        if self.dragged || on_toolbar {
            Second::Press
        } else if self.editing {
            Second::Ignore
        } else {
            Second::Confirm
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// 還沒選：滑鼠下的視窗框起來；`press` = 按下了還沒放開（還不知道是點還是拖）。
    Choosing {
        press: Option<(i32, i32)>,
    },
    /// 自己拖一塊。
    Dragging {
        anchor: (i32, i32),
    },
    Selected,
    /// 抓著把手或框中間在拉。
    Adjusting {
        grip: Grip,
        start: (i32, i32),
        from: Area,
    },
}

/// 框選的規則：座標都是視窗內（拍下來的那張圖）的實體像素。
pub struct Selector {
    /// 可以框的範圍：整張圖。
    bounds: Area,
    /// 滑鼠移過去會自動框起來的視窗，上層的在前面。整塊在畫面外的是空範圍，位置才跟 `elements` 對得上。
    windows: Vec<Area>,
    /// 每個視窗裡的小區塊（背景問到才補上），小的在前面。
    elements: Vec<Vec<Area>>,
    /// 不在任何視窗上時框整個螢幕；也是滾輪往外的最後一層。
    monitors: Vec<Area>,
    /// 滾輪往外跳了幾層。`level_base` 是那時最裡層的框：滑鼠移到別塊就從最裡層重來。
    level: usize,
    level_base: Option<Area>,
    stage: Stage,
    selection: Option<Area>,
    pub cursor: (i32, i32),
    grip_reach: i32,
}

/// 規則層要外面做的事。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Copy,
    Save,
    QuickSave,
    Pin,
    CopyColor,
    Cancel,
    /// 方向鍵移動游標（還沒選好時，對準用）。
    NudgeCursor(i32, i32),
}

impl Selector {
    pub fn new(
        bounds: Area,
        windows: Vec<Area>,
        monitors: Vec<Area>,
        cursor: (i32, i32),
        grip_reach: i32,
    ) -> Self {
        let windows: Vec<Area> = windows
            .iter()
            .map(|w| clip(w, &bounds).unwrap_or(NOWHERE))
            .collect();
        Self {
            bounds,
            elements: vec![Vec::new(); windows.len()],
            windows,
            monitors: monitors.iter().filter_map(|m| clip(m, &bounds)).collect(),
            level: 0,
            level_base: None,
            stage: Stage::Choosing { press: None },
            selection: None,
            cursor,
            grip_reach,
        }
    }

    /// 現在亮著的框：選好的、拖到一半的，或滑鼠下自動框起來的。
    pub fn shown(&self) -> Option<Area> {
        match self.stage {
            Stage::Choosing { .. } => self.hovered(),
            Stage::Dragging { anchor } => Some(span(anchor, self.cursor)),
            Stage::Selected | Stage::Adjusting { .. } => self.selection,
        }
    }

    pub fn is_selected(&self) -> bool {
        matches!(self.stage, Stage::Selected)
    }

    /// 選好了（含正在拉）：畫把手、尺寸。
    pub fn has_selection(&self) -> bool {
        matches!(self.stage, Stage::Selected | Stage::Adjusting { .. })
    }

    /// 放大鏡：在對準位置的時候才有（還沒選、拖曳中、拉邊），整塊移動時不用。
    pub fn wants_magnifier(&self) -> bool {
        match self.stage {
            Stage::Choosing { .. } | Stage::Dragging { .. } => true,
            Stage::Adjusting { grip, .. } => grip != Grip::Move,
            Stage::Selected => false,
        }
    }

    /// 第 `window` 個視窗裡的小區塊問到了。切在視窗裡；太小的、跟視窗一樣大的不算。
    pub fn add_elements(&mut self, window: usize, found: &[Area]) {
        let Some(&w) = self.windows.get(window) else {
            return;
        };
        let mut found: Vec<Area> = found
            .iter()
            .filter_map(|a| clip(a, &w))
            .filter(|a| {
                a.right - a.left >= MIN_ELEMENT_PX && a.bottom - a.top >= MIN_ELEMENT_PX && *a != w
            })
            .collect();
        found.sort_by_key(|a| (size(a), a.left, a.top, a.right, a.bottom));
        found.dedup();
        self.elements[window] = found;
    }

    /// 滑鼠下由內到外的框：視窗裡的小區塊、視窗、螢幕。被上層視窗蓋住的不算。
    fn layers(&self) -> Vec<Area> {
        let (x, y) = self.cursor;
        let mut out: Vec<Area> = Vec::new();
        if let Some(i) = self.windows.iter().position(|w| contains(w, x, y)) {
            out.extend(self.elements[i].iter().filter(|a| contains(a, x, y)));
            out.push(self.windows[i]);
        }
        out.extend(self.monitors.iter().find(|m| contains(m, x, y)));
        out.dedup();
        out
    }

    fn hovered(&self) -> Option<Area> {
        let layers = self.layers();
        // 背景補進小區塊時最裡層會變：那時從最裡層重來。
        let level = if layers.first() == self.level_base.as_ref() {
            self.level.min(layers.len().saturating_sub(1))
        } else {
            0
        };
        layers.get(level).copied()
    }

    /// 滾輪：還沒選的時候，自動框的範圍往外（大一層）或往內跳。
    pub fn wheel(&mut self, outward: bool) {
        if !matches!(self.stage, Stage::Choosing { press: None }) {
            return;
        }
        let layers = self.layers();
        let Some(&base) = layers.first() else {
            return;
        };
        if self.level_base != Some(base) {
            self.level_base = Some(base);
            self.level = 0;
        }
        self.level = if outward {
            (self.level + 1).min(layers.len() - 1)
        } else {
            self.level.saturating_sub(1)
        };
    }

    /// 滑鼠下不只一層可以換（放大鏡提示滾輪）。
    pub fn has_layers(&self) -> bool {
        matches!(self.stage, Stage::Choosing { .. }) && self.layers().len() > 1
    }

    /// 滑鼠在框的哪裡（只有選好了才有）。
    pub fn grip_at(&self, x: i32, y: i32) -> Option<Grip> {
        let s = self.selection?;
        let r = self.grip_reach;
        let near = |a: i32, b: i32| (a - b).abs() <= r;
        let inside_x = x > s.left - r && x < s.right + r;
        let inside_y = y > s.top - r && y < s.bottom + r;
        if !inside_x || !inside_y {
            return None;
        }
        let (l, t, rt, b) = (
            near(x, s.left),
            near(y, s.top),
            near(x, s.right),
            near(y, s.bottom),
        );
        Some(match (l, t, rt, b) {
            (true, true, _, _) => Grip::NW,
            (_, true, true, _) => Grip::NE,
            (true, _, _, true) => Grip::SW,
            (_, _, true, true) => Grip::SE,
            (true, ..) => Grip::W,
            (_, _, true, _) => Grip::E,
            (_, true, ..) => Grip::N,
            (.., true) => Grip::S,
            _ => Grip::Move,
        })
    }

    pub fn cursor_shape(&self) -> PCWSTR {
        match self.stage {
            Stage::Choosing { .. } | Stage::Dragging { .. } => IDC_CROSS,
            Stage::Adjusting { grip, .. } => grip.cursor(),
            Stage::Selected => self
                .grip_at(self.cursor.0, self.cursor.1)
                .map_or(IDC_ARROW, Grip::cursor),
        }
    }

    pub fn down(&mut self, x: i32, y: i32) {
        self.cursor = (x, y);
        match self.stage {
            Stage::Choosing { .. } => {
                self.stage = Stage::Choosing {
                    press: Some((x, y)),
                }
            }
            Stage::Selected => {
                if let (Some(grip), Some(from)) = (self.grip_at(x, y), self.selection) {
                    self.stage = Stage::Adjusting {
                        grip,
                        start: (x, y),
                        from,
                    };
                }
            }
            Stage::Dragging { .. } | Stage::Adjusting { .. } => {}
        }
    }

    pub fn moved(&mut self, x: i32, y: i32) {
        self.cursor = (x, y);
        if self.level_base.is_some() && self.layers().first() != self.level_base.as_ref() {
            self.level_base = None;
            self.level = 0;
        }
        match self.stage {
            Stage::Choosing { press: Some(p) } if beyond_drag(p, (x, y)) => {
                self.stage = Stage::Dragging { anchor: p };
            }
            Stage::Adjusting { grip, start, from } => {
                self.selection = Some(self.adjusted(grip, from, x - start.0, y - start.1));
            }
            _ => {}
        }
    }

    /// 拖曳選範圍的途中按著空白鍵：大小不變、整塊跟著滑鼠走（不出畫面）。其他時候跟 `moved` 一樣。
    pub fn pan(&mut self, x: i32, y: i32) {
        let Stage::Dragging { anchor } = self.stage else {
            return self.moved(x, y);
        };
        let b = &self.bounds;
        let (dx, dy) = (x - self.cursor.0, y - self.cursor.1);
        let dx = dx.clamp(
            b.left - anchor.0.min(x - dx),
            b.right - 1 - anchor.0.max(x - dx),
        );
        let dy = dy.clamp(
            b.top - anchor.1.min(y - dy),
            b.bottom - 1 - anchor.1.max(y - dy),
        );
        self.stage = Stage::Dragging {
            anchor: (anchor.0 + dx, anchor.1 + dy),
        };
        self.cursor = (self.cursor.0 + dx, self.cursor.1 + dy);
    }

    pub fn up(&mut self, x: i32, y: i32) {
        self.moved(x, y);
        match self.stage {
            Stage::Choosing { press: Some(_) } => {
                self.selection = self.hovered();
                self.stage = match self.selection {
                    Some(_) => Stage::Selected,
                    None => Stage::Choosing { press: None },
                };
            }
            Stage::Dragging { anchor } => {
                self.selection = clip(&span(anchor, (x, y)), &self.bounds);
                self.stage = Stage::Selected;
            }
            Stage::Adjusting { .. } => self.stage = Stage::Selected,
            _ => {}
        }
    }

    /// 雙擊：選好的框裡面 = 複製。雙擊的第二下取代了第二次按下，第一下已經選好了視窗。
    pub fn double_click(&mut self, x: i32, y: i32) -> Option<Action> {
        let inside = self.selection.is_some_and(|s| contains(&s, x, y));
        (self.is_selected() && inside).then_some(Action::Copy)
    }

    /// 直接框好 `area`（切到畫面裡；整塊在畫面外就不理）。
    pub fn select(&mut self, area: Area) {
        if let Some(a) = clip(&area, &self.bounds) {
            self.selection = Some(a);
            self.stage = Stage::Selected;
        }
    }

    /// 右鍵：選好了回到重選，還沒選就取消。
    pub fn right_click(&mut self) -> Option<Action> {
        match self.stage {
            Stage::Selected | Stage::Adjusting { .. } => {
                self.selection = None;
                self.stage = Stage::Choosing { press: None };
                None
            }
            Stage::Choosing { .. } | Stage::Dragging { .. } => Some(Action::Cancel),
        }
    }

    pub fn key(&mut self, vk: u16, ctrl: bool, shift: bool) -> Option<Action> {
        let arrow = match vk {
            VK_LEFT => Some((-1, 0)),
            VK_RIGHT => Some((1, 0)),
            VK_UP => Some((0, -1)),
            VK_DOWN => Some((0, 1)),
            _ => None,
        };
        match (vk, ctrl) {
            (VK_ESCAPE, _) => return Some(Action::Cancel),
            (VK_RETURN, _) | (VK_C, true) if self.is_selected() => return Some(Action::Copy),
            (VK_S, true) if self.is_selected() => {
                return Some(if shift {
                    Action::QuickSave
                } else {
                    Action::Save
                });
            }
            (VK_C, false) if self.wants_magnifier() => return Some(Action::CopyColor),
            (VK_BACK, _) => return self.right_click(),
            (VK_A, true) => {
                self.select_screen();
                return None;
            }
            _ => {}
        }
        let (dx, dy) = arrow?;
        match (self.stage, self.selection) {
            (Stage::Selected, Some(s)) => {
                self.selection = Some(if shift {
                    self.resized_by(s, dx, dy)
                } else {
                    self.shifted(s, dx, dy)
                });
                None
            }
            _ => Some(Action::NudgeCursor(dx, dy)),
        }
    }

    /// Ctrl+A：選滑鼠所在的整個螢幕；已經是了就選全部螢幕。
    fn select_screen(&mut self) {
        let (x, y) = self.cursor;
        let screen = self.monitors.iter().find(|m| contains(m, x, y)).copied();
        let pick = match screen {
            Some(m) if self.selection != Some(m) || !self.has_selection() => m,
            _ => self.bounds,
        };
        self.selection = Some(pick);
        self.stage = Stage::Selected;
    }

    /// 從 `from` 拉 (dx, dy)：動到的邊跟著走；拉過對邊就翻過去。整塊移動不出畫面。
    fn adjusted(&self, grip: Grip, from: Area, dx: i32, dy: i32) -> Area {
        if grip == Grip::Move {
            return self.shifted(from, dx, dy);
        }
        let (l, t, r, b) = grip.edges();
        let mut a = from;
        if l {
            a.left += dx;
        }
        if r {
            a.right += dx;
        }
        if t {
            a.top += dy;
        }
        if b {
            a.bottom += dy;
        }
        let a = Area::from_corners((a.left, a.top), (a.right, a.bottom));
        let a = clip(&a, &self.bounds).unwrap_or(from);
        Area {
            right: a.right.max(a.left + 1),
            bottom: a.bottom.max(a.top + 1),
            ..a
        }
    }

    fn shifted(&self, s: Area, dx: i32, dy: i32) -> Area {
        let b = &self.bounds;
        let dx = dx.clamp(b.left - s.left, b.right - s.right);
        let dy = dy.clamp(b.top - s.top, b.bottom - s.bottom);
        Area {
            left: s.left + dx,
            top: s.top + dy,
            right: s.right + dx,
            bottom: s.bottom + dy,
        }
    }

    /// Shift＋方向鍵：右、下兩條邊往外推或往內收（至少留 1 像素）。
    fn resized_by(&self, s: Area, dx: i32, dy: i32) -> Area {
        Area {
            right: (s.right + dx).clamp(s.left + 1, self.bounds.right),
            bottom: (s.bottom + dy).clamp(s.top + 1, self.bounds.bottom),
            ..s
        }
    }
}

fn contains(a: &Area, x: i32, y: i32) -> bool {
    x >= a.left && x < a.right && y >= a.top && y < a.bottom
}

/// 整塊在畫面外的視窗：什麼都框不到。
const NOWHERE: Area = Area {
    left: 0,
    top: 0,
    right: 0,
    bottom: 0,
};

fn size(a: &Area) -> i64 {
    i64::from(a.right - a.left) * i64::from(a.bottom - a.top)
}

/// 從起點拖到終點：兩個端點的像素都算在內。
fn span(a: (i32, i32), b: (i32, i32)) -> Area {
    let r = Area::from_corners(a, b);
    Area {
        right: r.right + 1,
        bottom: r.bottom + 1,
        ..r
    }
}

fn clip(a: &Area, bounds: &Area) -> Option<Area> {
    let r = Area {
        left: a.left.max(bounds.left),
        top: a.top.max(bounds.top),
        right: a.right.min(bounds.right),
        bottom: a.bottom.min(bounds.bottom),
    };
    (r.right > r.left && r.bottom > r.top).then_some(r)
}

/// 框選畫面本身：全螢幕的視窗，畫的時候用顯示卡（每動一下滑鼠都要重畫整個桌面那麼大的圖）。
pub struct Snip {
    hwnd: HWND,
    shot: Shot,
    selector: Selector,
    /// 畫的時候先拿出來（畫面內容要借用其他欄位），畫完放回去。
    painter: Option<SnipPainter>,
    target: Option<ID2D1HwndRenderTarget>,
    palette: Palette,
    /// 螢幕們（視窗內座標）：工具列、放大鏡不跨出滑鼠所在的那個螢幕。
    monitors: Vec<Area>,
    /// 跟 `monitors` 一一對應，扣掉工作列的範圍：工具列排在這裡面。
    works: Vec<Area>,
    /// 色碼寫成 #RRGGBB（`true`）或 RGB(r, g, b)。
    hex: bool,
    hover_tool: Option<Tool>,
    pressed_tool: Option<Tool>,
    press: Press,
    /// 游標停在選著的標註的哪個拉點上。
    hover_grip: Option<Handle>,
    /// 工具列被拖到哪：拖的時候是對哪個框（框改了就回到框旁邊）、平移多少。
    toolbar_moved: Option<(Area, (f32, f32))>,
    /// 正在拖工具列：按下去的位置、那時已經平移多少。
    toolbar_drag: Option<((i32, i32), (f32, f32))>,
    /// 框選好（或改好）時滑鼠在哪：框滿整個螢幕時工具列排在這附近（`toolbar_layout`）。
    toolbar_near: Option<(Area, (i32, i32))>,
    annotator: Annotator,
    mosaic: MosaicCache,
    /// 輸入法開著（只有打字標註時開）。
    ime_on: bool,
    /// 背景問到的視窗小區塊，`SnipInput::Found` 時拿進來。
    found: Found,
    pin_key: Option<String>,
    /// 輸出標註過的圖時用（在記憶體裡畫一張）。
    gfx: Gfx,
    /// 框選畫面自己的繪圖工廠，不用全程式共用那個：工廠會把顯示卡的資源（整個桌面那麼大）一直留著重用，
    /// 共用的話關掉框選畫面之後還佔著上百 MB；自己一個的話關掉時跟著整個丟掉（實測）。
    /// 代價是每次打開都要重建畫布，4K 螢幕上多 40～80 ms（共用的話第二次起只要幾 ms）：寧可慢這一點也不常駐。
    /// 放在最後一個欄位：其他東西先放掉。
    factory: ID2D1Factory,
}

thread_local! {
    /// 框選畫面現在該用的游標（WM_SETCURSOR 讀）。
    static CURSOR: std::cell::Cell<PCWSTR> = const { std::cell::Cell::new(IDC_CROSS) };
    /// 文字標註的游標（視窗座標的左、上、下），視窗程序拿來放輸入法的選字窗。
    static CARET: std::cell::Cell<(i32, i32, i32)> = const { std::cell::Cell::new((0, 0, 0)) };
}

pub fn cursor() -> PCWSTR {
    CURSOR.get()
}

pub fn caret() -> (i32, i32, i32) {
    CARET.get()
}

impl Snip {
    /// `targets`（視窗，上層的在前面）、`screens`（螢幕、扣掉工作列的範圍）是虛擬桌面座標，
    /// 這裡換成視窗內座標。
    /// 視窗裡的小區塊之後由 `snip_uia` 在背景補進來（`found`）。`style` 是上次標註用的顏色粗細。
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        gfx: &Gfx,
        class: PCWSTR,
        shot: Shot,
        targets: Vec<Area>,
        screens: Vec<(Area, Area)>,
        palette: Palette,
        style: Style,
    ) -> Result<Self> {
        let monitors: Vec<Area> = screens.iter().map(|s| s.0).collect();
        let (ox, oy) = (shot.origin.x, shot.origin.y);
        let local = |a: &Area| Area {
            left: a.left - ox,
            top: a.top - oy,
            right: a.right - ox,
            bottom: a.bottom - oy,
        };
        let (w, h) = (shot.image.width, shot.image.height);
        let mut cursor = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut cursor);
        }
        let scale = dpi_scale(cursor);
        let selector = Selector::new(
            Area {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            },
            targets.iter().map(local).collect(),
            monitors.iter().map(local).collect(),
            (cursor.x - ox, cursor.y - oy),
            (GRIP_REACH_DIP * scale).round() as i32,
        );
        let instance = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None)? };
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class,
                w!("柚伴截圖"),
                WS_POPUP,
                ox,
                oy,
                w,
                h,
                None,
                None,
                Some(instance.into()),
                None,
            )?
        };
        let mut snip = Self {
            hwnd,
            painter: Some(SnipPainter::new(gfx)?),
            factory: unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? },
            shot,
            selector,
            target: None,
            palette,
            monitors: monitors.iter().map(local).collect(),
            works: screens.iter().map(|s| local(&s.1)).collect(),
            hex: true,
            hover_tool: None,
            pressed_tool: None,
            press: Press::default(),
            hover_grip: None,
            toolbar_moved: None,
            toolbar_drag: None,
            toolbar_near: None,
            annotator: Annotator::new(style),
            mosaic: MosaicCache::default(),
            ime_on: true,
            found: Found::default(),
            pin_key: None,
            gfx: gfx.clone(),
        };
        // 先藏著畫好第一張再露出來：不然會先閃一下空白的視窗。
        let cloak = |on: bool| unsafe {
            let value = BOOL::from(on);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_CLOAK,
                &value as *const _ as *const _,
                size_of::<BOOL>() as u32,
            );
        };
        cloak(true);
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        take_foreground(hwnd);
        snip.sync_ime();
        snip.update_cursor();
        let drawn = snip.draw();
        cloak(false);
        drawn?;
        Ok(snip)
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// 工具列「釘起來」浮出的按鍵（使用者在設定裡改的釘圖快捷鍵）。
    pub fn set_pin_key(&mut self, key: Option<String>) {
        self.pin_key = key;
    }

    /// 給背景問視窗小區塊的執行緒放結果。
    pub fn found(&self) -> Found {
        self.found.clone()
    }

    /// 直接框好 `area`（虛擬桌面座標）：給釘圖畫重點時用。
    pub fn select(&mut self, area: Area) {
        let (ox, oy) = (self.shot.origin.x, self.shot.origin.y);
        self.selector.select(Area {
            left: area.left - ox,
            top: area.top - oy,
            right: area.right - ox,
            bottom: area.bottom - oy,
        });
        let _ = self.draw();
    }

    /// 標註用的顏色粗細（下次打開時沿用）。
    pub fn style(&self) -> Style {
        self.annotator.style
    }

    /// 選好的範圍（虛擬桌面座標）：複製、存檔、釘起來之後記著，下次可以叫回來。
    pub fn area(&self) -> Option<Area> {
        let a = self
            .selector
            .shown()
            .filter(|_| self.selector.has_selection())?;
        let (ox, oy) = (self.shot.origin.x, self.shot.origin.y);
        Some(Area {
            left: a.left + ox,
            top: a.top + oy,
            right: a.right + ox,
            bottom: a.bottom + oy,
        })
    }

    /// 拿著標註工具、框也選好了：在框上拖曳是畫，不是拉框。
    fn marking(&self) -> bool {
        self.annotator.tool.is_some() && self.selector.is_selected()
    }

    /// 左鍵分成點、拖、點兩下（見檔頭）：不算點兩下的雙擊換成按下，順便記下這次按下。
    fn sort_press(&mut self, input: SnipInput) -> SnipInput {
        let input = match input {
            SnipInput::DoubleClick(x, y, held)
                if self.press.second(self.tool_at(x, y).is_some()) == Second::Press =>
            {
                SnipInput::Down(x, y, held)
            }
            other => other,
        };
        match input {
            SnipInput::Down(x, y, _) => {
                self.press = Press::down((x, y), self.annotator.editing());
            }
            SnipInput::Move(x, y, _) => self.press.moved((x, y)),
            SnipInput::Up(..) => self.press.held = false,
            _ => {}
        }
        input
    }

    pub fn input(&mut self, input: SnipInput) -> Result<Option<Outcome>> {
        let input = self.sort_press(input);
        let marking = self.marking();
        let action = match input {
            SnipInput::Paint => None,
            SnipInput::Found => {
                let found = self.found.lock().map(|mut f| std::mem::take(&mut *f));
                let (ox, oy) = (self.shot.origin.x, self.shot.origin.y);
                for (window, areas) in found.unwrap_or_default() {
                    let local: Vec<Area> = areas
                        .iter()
                        .map(|a| Area {
                            left: a.left - ox,
                            top: a.top - oy,
                            right: a.right - ox,
                            bottom: a.bottom - oy,
                        })
                        .collect();
                    self.selector.add_elements(window, &local);
                }
                None
            }
            // 拿著工具、選著標註（或正在畫、正在打字）時滾：調粗細，跟「− 滑桿 +」一樣。
            SnipInput::Wheel(delta)
                if self.selector.is_selected() && self.annotator.amount().is_some() =>
            {
                self.annotator
                    .step_amount(delta > 0, &self.shot.image, &mut self.mosaic);
                None
            }
            SnipInput::Wheel(delta) if !marking => {
                self.selector.wheel(delta > 0);
                None
            }
            SnipInput::Wheel(_) => None,
            SnipInput::Text(s) => {
                self.annotator.insert(&s);
                None
            }
            SnipInput::Composing(s) => {
                self.annotator.set_comp(&s);
                None
            }
            SnipInput::Composed(s) => {
                self.annotator.set_comp("");
                self.annotator.insert(&s);
                None
            }
            SnipInput::Move(x, y, held) => {
                self.hover_tool = self.tool_at(x, y);
                let busy = self.annotator.grabbing() || self.annotator.drawing();
                self.hover_grip = self.grip_at(x, y).filter(|_| !busy);
                let under = self
                    .mark_at(x, y, held.ctrl)
                    .filter(|_| !busy && self.hover_tool.is_none() && self.hover_grip.is_none());
                self.annotator.hover(under);
                if self.pressed_tool == Some(Tool::Slider) {
                    self.slide_to(x);
                } else if self.pressed_tool == Some(Tool::Move) {
                    self.drag_toolbar(x, y);
                } else if self.annotator.grabbing() {
                    self.annotator.drag_to((x as f32, y as f32), held.shift);
                    self.annotator
                        .refresh_mosaic(&self.shot.image, &mut self.mosaic);
                } else if self.annotator.drawing() {
                    self.selector.cursor = (x, y);
                    self.annotator.moved((x as f32, y as f32), held.shift);
                    self.annotator
                        .refresh_mosaic(&self.shot.image, &mut self.mosaic);
                } else if held.space {
                    self.selector.pan(x, y);
                } else {
                    self.selector.moved(x, y);
                }
                None
            }
            // 按在選著的標註的拉點上：拉它的寬高、頭尾，或轉它。
            SnipInput::Down(x, y, _) if self.grip_at(x, y).is_some() => {
                let grip = self.grip_at(x, y).expect("checked");
                self.annotator.grab_grip(grip, (x as f32, y as f32));
                unsafe {
                    SetCapture(self.hwnd);
                }
                None
            }
            // 點到選得到的標註：選起來搬。
            SnipInput::Down(x, y, held) if self.over_mark_at(x, y, held) => {
                self.grab_mark(x, y);
                None
            }
            SnipInput::Down(x, y, _) if marking && self.tool_at(x, y).is_none() => {
                self.annotator
                    .down((x as f32, y as f32), self.scale_at(x, y));
                unsafe {
                    SetCapture(self.hwnd);
                }
                None
            }
            SnipInput::Down(x, y, _) => {
                self.pressed_tool = self.tool_at(x, y);
                match self.pressed_tool {
                    // 按在滑桿上：跳到那裡，按著拖（拖出滑桿外也跟著）。
                    Some(Tool::Slider) => {
                        self.slide_to(x);
                        unsafe {
                            SetCapture(self.hwnd);
                        }
                    }
                    // 按在把手上：拖著整組工具列走。
                    Some(Tool::Move) => {
                        self.toolbar_drag = Some(((x, y), self.toolbar_offset()));
                        unsafe {
                            SetCapture(self.hwnd);
                        }
                    }
                    Some(_) => {}
                    None => {
                        self.annotator.deselect();
                        self.selector.down(x, y);
                        unsafe {
                            SetCapture(self.hwnd);
                        }
                    }
                }
                None
            }
            SnipInput::Up(x, y, held) => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                match self.pressed_tool.take() {
                    Some(Tool::Slider) => {
                        self.slide_to(x);
                        None
                    }
                    Some(Tool::Move) => {
                        self.drag_toolbar(x, y);
                        self.toolbar_drag = None;
                        None
                    }
                    Some(tool) if self.tool_at(x, y) == Some(tool) => self.press(tool),
                    Some(_) => None,
                    None if self.annotator.grabbing() => {
                        self.annotator.drag_to((x as f32, y as f32), held.shift);
                        self.annotator
                            .refresh_mosaic(&self.shot.image, &mut self.mosaic);
                        self.annotator.release();
                        None
                    }
                    None if self.annotator.drawing() => {
                        let p = (x as f32, y as f32);
                        self.annotator.moved(p, held.shift);
                        self.annotator
                            .refresh_mosaic(&self.shot.image, &mut self.mosaic);
                        self.press.added = self.annotator.up(p, held.shift);
                        None
                    }
                    None => {
                        self.selector.up(x, y);
                        None
                    }
                }
            }
            // 真的點兩下（不算的在 `sort_press` 換成按下了），見檔頭。
            SnipInput::DoubleClick(x, y, held) => {
                let scale = self.scale_at(x, y);
                let on_text = self.over_mark_at(x, y, held)
                    && self.annotator.edit_text_at(
                        (x as f32, y as f32),
                        MARK_SLACK_DIP * scale,
                        scale,
                    );
                if on_text {
                    None
                } else {
                    self.annotator.take_back(self.press.added);
                    match self.press.second(false) {
                        Second::Ignore => None,
                        Second::Confirm | Second::Press => self.selector.double_click(x, y),
                    }
                }
            }
            SnipInput::RightClick => {
                if self.annotator.back() {
                    None
                } else {
                    self.selector.right_click()
                }
            }
            // 打字中：按鍵都是給字的（Enter、Esc 是打完，不是複製、取消）。
            SnipInput::Key { vk, .. } if self.annotator.typing().is_some() => {
                self.annotator.text_key(vk);
                None
            }
            SnipInput::Key {
                vk: VK_DELETE | VK_BACK,
                ..
            } if self.annotator.has_selection() => {
                self.annotator.delete_selected();
                None
            }
            // 選著標註時 Esc 是放開它，不是整個取消。
            SnipInput::Key { vk: VK_ESCAPE, .. } if self.annotator.has_selection() => {
                self.annotator.deselect();
                None
            }
            SnipInput::Key {
                vk: VK_Z,
                ctrl: true,
                shift: false,
                ..
            } => {
                self.annotator.undo();
                None
            }
            SnipInput::Key {
                vk: VK_Y,
                ctrl: true,
                ..
            }
            | SnipInput::Key {
                vk: VK_Z,
                ctrl: true,
                shift: true,
                ..
            } => {
                self.annotator.redo();
                None
            }
            // 畫到一半才按 Shift：不用等滑鼠動就變成正方形、直線。
            SnipInput::Key { vk: VK_SHIFT, .. } if self.annotator.drawing() => {
                let (x, y) = self.selector.cursor;
                self.annotator.moved((x as f32, y as f32), true);
                self.annotator
                    .refresh_mosaic(&self.shot.image, &mut self.mosaic);
                None
            }
            SnipInput::Key {
                vk: VK_TAB,
                repeat: false,
                ..
            } if self.selector.wants_magnifier() => {
                self.hex = !self.hex;
                None
            }
            SnipInput::Key {
                vk,
                ctrl: false,
                alt: false,
                repeat: false,
                ..
            } if self.selector.is_selected() && Kind::for_key(vk).is_some() => {
                self.annotator.pick(Kind::for_key(vk).expect("checked"));
                None
            }
            SnipInput::Key {
                vk, ctrl, shift, ..
            } => self.selector.key(vk, ctrl, shift),
        };
        let outcome = match action {
            None => None,
            Some(Action::NudgeCursor(dx, dy)) => {
                let (x, y) = self.selector.cursor;
                unsafe {
                    let _ = SetCursorPos(x + dx + self.shot.origin.x, y + dy + self.shot.origin.y);
                }
                None
            }
            Some(Action::Cancel) => Some(Outcome::Cancel),
            Some(Action::Copy) => self.output()?.map(Outcome::Copy),
            Some(Action::Save) => self.output()?.map(Outcome::Save),
            Some(Action::QuickSave) => self.output()?.map(Outcome::QuickSave),
            Some(Action::Pin) => self.pinned()?,
            Some(Action::CopyColor) => {
                let (x, y) = self.selector.cursor;
                self.shot
                    .image
                    .rgb(x, y)
                    .map(|c| Outcome::Text(color_text(c, self.hex)))
            }
        };
        if outcome.is_none() {
            // 框一換就記下這時的滑鼠位置（之後滑鼠移開，工具列也不跟著跑）。
            if self.selector.has_selection()
                && let Some(sel) = self.selector.shown()
                && self.toolbar_near.map(|n| n.0) != Some(sel)
            {
                self.toolbar_near = Some((sel, self.selector.cursor));
            }
            self.sync_ime();
            self.update_cursor();
            self.draw()?;
        }
        Ok(outcome)
    }

    /// 輸入法只在打字標註時開：開著的話中文模式會把 C 這些按鍵吃去組字，快捷鍵就按不到了。
    fn sync_ime(&mut self) {
        let want = self.annotator.typing().is_some();
        if want == self.ime_on {
            return;
        }
        self.ime_on = want;
        let flags = if want { IACE_DEFAULT } else { 0 };
        unsafe {
            let _ = ImmAssociateContextEx(self.hwnd, HIMC::default(), flags);
        }
    }

    /// 工具列的標註按鈕在這裡處理；收尾的交給外面。
    fn press(&mut self, tool: Tool) -> Option<Action> {
        let ann = &mut self.annotator;
        match tool {
            Tool::Mark(kind) => ann.pick(kind),
            Tool::Undo => ann.undo(),
            Tool::Redo => ann.redo(),
            Tool::Oval(oval) => {
                ann.style.oval = oval;
                ann.reshape_selected();
            }
            Tool::Less | Tool::More => {
                ann.step_amount(tool == Tool::More, &self.shot.image, &mut self.mosaic);
            }
            Tool::Move | Tool::Amount | Tool::Slider => {}
            Tool::Color(i) => {
                ann.style.color = i;
                ann.recolor_selected();
            }
            Tool::Look(look) => {
                ann.style.look = look;
                ann.relook_selected();
            }
            // 還沒挑過、或已經選著它再點一次：跳出挑顏色的視窗；挑過了就只是選它。
            Tool::Custom if ann.style.custom.is_some() && ann.style.color != CUSTOM_COLOR => {
                ann.style.color = CUSTOM_COLOR;
                ann.recolor_selected();
            }
            Tool::Custom => {
                let now = ann.style.rgba();
                let rgb = |v: f32| (v * 255.0).round() as u8;
                let start = ann
                    .style
                    .custom
                    .unwrap_or([rgb(now.r), rgb(now.g), rgb(now.b)]);
                if let Some(c) = crate::snip_io::pick_color(self.hwnd, start) {
                    ann.style.custom = Some(c);
                    ann.style.color = CUSTOM_COLOR;
                    ann.recolor_selected();
                }
            }
            Tool::Pin | Tool::QuickSave | Tool::Save | Tool::Cancel | Tool::Copy => {
                return tool.action();
            }
        }
        None
    }

    /// 選好的那塊；有標註就畫上去（打到一半的字也算）。
    fn output(&mut self) -> Result<Option<Image>> {
        self.annotator.finish();
        let Some(area) = self.selector.shown() else {
            return Ok(None);
        };
        if self.annotator.is_empty() {
            return Ok(Some(self.shot.image.crop(&area)));
        }
        crate::snip_paint::compose(&self.gfx, &self.shot.image, &area, &self.annotator).map(Some)
    }

    /// 釘圖快捷鍵：選好了就釘，還沒選好不理。
    pub fn pin(&mut self) -> Result<Option<Outcome>> {
        if self.selector.is_selected() {
            self.pinned()
        } else {
            Ok(None)
        }
    }

    fn pinned(&mut self) -> Result<Option<Outcome>> {
        let Some(area) = self.selector.shown() else {
            return Ok(None);
        };
        let at = POINT {
            x: self.shot.origin.x + area.left,
            y: self.shot.origin.y + area.top,
        };
        Ok(self.output()?.map(|image| Outcome::Pin(image, at)))
    }

    /// 框選好了：`(x, y)` 底下選得到的標註（框外面的看不到，不算；拿著工具又按著 Ctrl 是要畫，不選）。
    fn mark_at(&self, x: i32, y: i32, ctrl: bool) -> Option<usize> {
        let area = self.selector.shown()?;
        let drawing_over = ctrl && self.annotator.tool.is_some();
        if drawing_over || !self.selector.is_selected() || !contains(&area, x, y) {
            return None;
        }
        let slack = MARK_SLACK_DIP * self.scale_at(x, y);
        self.annotator.mark_at((x as f32, y as f32), slack)
    }

    /// `(x, y)` 在選著的標註的哪個拉點（或旋轉鈕）上（不是工具列）。
    fn grip_at(&self, x: i32, y: i32) -> Option<Handle> {
        if self.tool_at(x, y).is_some() || !self.selector.is_selected() {
            return None;
        }
        let s = self.scale_at(x, y);
        self.annotator.grip_at(
            (x as f32, y as f32),
            SELECTED_PAD_DIP * s,
            ROTATE_STEM_DIP * s,
            GRIP_REACH_DIP * s,
        )
    }

    /// 按在選得到的標註上（不是工具列）。
    fn over_mark_at(&self, x: i32, y: i32, held: Held) -> bool {
        self.tool_at(x, y).is_none() && self.mark_at(x, y, held.ctrl).is_some()
    }

    /// 把 `(x, y)` 底下的標註選起來、準備搬。
    fn grab_mark(&mut self, x: i32, y: i32) {
        let slack = MARK_SLACK_DIP * self.scale_at(x, y);
        self.annotator.grab_at((x as f32, y as f32), slack);
        unsafe {
            SetCapture(self.hwnd);
        }
    }

    fn update_cursor(&self) {
        let grip = self.annotator.grabbed_grip().or(self.hover_grip);
        let shape = if self.hover_tool == Some(Tool::Amount) {
            // 數字本身不能按，只能滾。
            IDC_ARROW
        } else if self.hover_tool == Some(Tool::Move) || self.pressed_tool == Some(Tool::Move) {
            IDC_SIZEALL
        } else if self.hover_tool.is_some() {
            IDC_HAND
        } else if let Some(g) = grip {
            match g {
                Handle::Edge(g) => turned_cursor(g, self.annotator.selected_angle()),
                Handle::Rotate => IDC_HAND,
                Handle::Move | Handle::End(_) => IDC_SIZEALL,
            }
        } else if self.annotator.hovering() || self.annotator.grabbing() {
            IDC_SIZEALL
        } else if self.marking() {
            if self.annotator.tool == Some(Kind::Text) {
                IDC_IBEAM
            } else {
                IDC_CROSS
            }
        } else {
            self.selector.cursor_shape()
        };
        CURSOR.set(shape);
        unsafe {
            if let Ok(c) = LoadCursorW(None, shape) {
                SetCursor(Some(c));
            }
        }
    }

    fn monitor_of(&self, x: i32, y: i32) -> Area {
        self.monitors
            .iter()
            .copied()
            .find(|m| contains(m, x, y))
            .unwrap_or(self.selector.bounds)
    }

    fn scale_at(&self, x: i32, y: i32) -> f32 {
        dpi_scale(POINT {
            x: x + self.shot.origin.x,
            y: y + self.shot.origin.y,
        })
    }

    /// 工具列擺在哪裡（選好了才有；拖過就照拖到的位置）。
    fn toolbar(&self) -> Vec<Row> {
        let Some((sel, work, mut rows)) = self.toolbar_at_frame() else {
            return Vec::new();
        };
        if let Some((moved_for, offset)) = self.toolbar_moved
            && moved_for == sel
        {
            crate::snip_paint::shift_rows(&mut rows, offset, &work);
        }
        rows
    }

    /// 現在的框拖過工具列的話，平移了多少。
    fn toolbar_offset(&self) -> (f32, f32) {
        match (self.toolbar_moved, self.selector.shown()) {
            (Some((moved_for, offset)), Some(sel)) if moved_for == sel => offset,
            _ => (0.0, 0.0),
        }
    }

    /// 拖著把手到 `(x, y)`：整組工具列跟著走（不出螢幕扣掉工作列的範圍）。
    fn drag_toolbar(&mut self, x: i32, y: i32) {
        let Some(((x0, y0), from)) = self.toolbar_drag else {
            return;
        };
        let Some((sel, work, mut rows)) = self.toolbar_at_frame() else {
            return;
        };
        let want = (from.0 + (x - x0) as f32, from.1 + (y - y0) as f32);
        let got = crate::snip_paint::shift_rows(&mut rows, want, &work);
        self.toolbar_moved = Some((sel, got));
    }

    /// 工具列排在框旁邊的位置（還沒拖過的樣子），連同框與它所在螢幕扣掉工作列的範圍。
    fn toolbar_at_frame(&self) -> Option<(Area, Area, Vec<Row>)> {
        if !self.selector.has_selection() {
            return None;
        }
        let sel = self.selector.shown()?;
        // 排在扣掉工作列的範圍裡：工作列也在最上層，框滿整個螢幕時塞進框裡的工具列會被它蓋住。
        let (x, y) = (sel.right - 1, sel.bottom - 1);
        let work = self
            .monitors
            .iter()
            .position(|m| contains(m, x, y))
            .and_then(|i| self.works.get(i).copied())
            .unwrap_or_else(|| self.monitor_of(x, y));
        let scale = self.scale_at(x, y);
        let near = self
            .toolbar_near
            .filter(|n| n.0 == sel)
            .map(|(_, (x, y))| (x as f32, y as f32));
        let rows = crate::snip_paint::toolbar_layout(
            &sel,
            &work,
            scale,
            self.annotator.style_kind(),
            near,
        );
        Some((sel, work, rows))
    }

    /// 滑桿拖到 `x`：粗細的數字跟著換（工具列的縮放比例照框的右下角，同 `toolbar`）。
    fn slide_to(&mut self, x: i32) {
        let Some(range) = self.annotator.style_kind().map(Kind::amount_range) else {
            return;
        };
        let Some(sel) = self.selector.shown() else {
            return;
        };
        let scale = self.scale_at(sel.right - 1, sel.bottom - 1);
        let Some(track) = self
            .toolbar()
            .into_iter()
            .flat_map(|row| row.buttons)
            .find(|(t, _)| *t == Tool::Slider)
            .map(|(_, r)| r)
        else {
            return;
        };
        let v = crate::snip_paint::slider_value(&track, x as f32, &range, scale);
        self.annotator
            .set_amount_to(v, &self.shot.image, &mut self.mosaic);
    }

    fn tool_at(&self, x: i32, y: i32) -> Option<Tool> {
        let (x, y) = (x as f32, y as f32);
        self.toolbar()
            .into_iter()
            .flat_map(|row| row.buttons)
            .find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|(t, _)| t)
    }

    fn scene(&self) -> SnipScene<'_> {
        let (x, y) = self.selector.cursor;
        SnipScene {
            image: &self.shot.image,
            shown: self.selector.shown(),
            handles: self.selector.has_selection(),
            cursor: (x, y),
            origin: (self.shot.origin.x, self.shot.origin.y),
            magnifier: self.selector.wants_magnifier(),
            hex: self.hex,
            layers: self.selector.has_layers(),
            pin_key: self.pin_key.as_deref(),
            toolbar: self.toolbar(),
            hover_tool: self.hover_tool,
            pressed_tool: self.pressed_tool,
            style_shown: self.annotator.shown_style(),
            annotator: &self.annotator,
            monitor: self.monitor_of(x, y),
            scale: self.scale_at(x, y),
            palette: &self.palette,
        }
    }

    fn draw(&mut self) -> Result<()> {
        if self.target.is_none() {
            let target = create_target(&self.factory, self.hwnd, &self.shot.image)?;
            if let Some(p) = self.painter.as_mut() {
                p.reset();
            }
            self.target = Some(target);
        }
        let target = self.target.clone().expect("just made");
        let rt: ID2D1RenderTarget = windows::core::Interface::cast(&target)?;
        let mut painter = self
            .painter
            .take()
            .expect("painter is put back after each draw");
        let result = painter.paint(&rt, &self.scene());
        if let Some(c) = painter.caret {
            CARET.set((c.left as i32, c.top as i32, c.bottom as i32));
        }
        self.painter = Some(painter);
        // 顯示卡被重設（換驅動、從睡眠醒來）：下一次重做畫布。
        if let Err(e) = &result
            && e.code() == D2DERR_RECREATE_TARGET
        {
            self.target = None;
            return Ok(());
        }
        result
    }
}

impl Drop for Snip {
    fn drop(&mut self) {
        CURSOR.set(IDC_CROSS);
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// 用顯示卡畫；圖比顯示卡能放的最大圖還大（很多螢幕接在一起）就改用處理器畫。
fn create_target(
    factory: &ID2D1Factory,
    hwnd: HWND,
    image: &Image,
) -> Result<ID2D1HwndRenderTarget> {
    let make = |kind: D2D1_RENDER_TARGET_TYPE| unsafe {
        factory.CreateHwndRenderTarget(
            &D2D1_RENDER_TARGET_PROPERTIES {
                r#type: kind,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                // 一個單位 = 一個實體像素：座標直接用拍下來的那張圖的。
                dpiX: BASE_DPI,
                dpiY: BASE_DPI,
                ..Default::default()
            },
            &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U {
                    width: image.width as u32,
                    height: image.height as u32,
                },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            },
        )
    };
    let target = make(D2D1_RENDER_TARGET_TYPE_DEFAULT)?;
    let max = unsafe { target.GetMaximumBitmapSize() };
    if image.width as u32 > max || image.height as u32 > max {
        return make(D2D1_RENDER_TARGET_TYPE_SOFTWARE);
    }
    Ok(target)
}

/// 搶到前景與鍵盤：從快捷鍵、選單打開時系統不一定讓（前景鎖），沒搶到的話按鍵會打進別的視窗，
/// 畫面也可能被別的最上層視窗蓋住。暫時跟現在的前景視窗共用輸入狀態，系統就會讓。
fn take_foreground(hwnd: HWND) {
    unsafe {
        let me = GetCurrentThreadId();
        let fg = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let attached = fg != 0 && fg != me && AttachThreadInput(me, fg, true).as_bool();
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE,
        );
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        if attached {
            let _ = AttachThreadInput(me, fg, false);
        }
        if GetForegroundWindow() != hwnd {
            crate::log!("snip did not get the foreground");
        }
    }
}

fn dpi_scale(p: POINT) -> f32 {
    let (mut x, mut y) = (0, 0);
    unsafe {
        let m = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        if GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_err() {
            return 1.0;
        }
    }
    x as f32 / BASE_DPI
}

pub fn color_text((r, g, b): (u8, u8, u8), hex: bool) -> String {
    if hex {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("RGB({r}, {g}, {b})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_shift_s_saves_without_asking() {
        let mut s = Selector::new(
            Area {
                left: 0,
                top: 0,
                right: 100,
                bottom: 100,
            },
            Vec::new(),
            Vec::new(),
            (50, 50),
            4,
        );
        s.select(Area {
            left: 10,
            top: 10,
            right: 40,
            bottom: 40,
        });
        assert_eq!(s.key(VK_S, true, false), Some(Action::Save));
        assert_eq!(s.key(VK_S, true, true), Some(Action::QuickSave));
    }

    const SCREEN: Area = Area {
        left: 0,
        top: 0,
        right: 1000,
        bottom: 800,
    };
    const WINDOW: Area = Area {
        left: 100,
        top: 100,
        right: 500,
        bottom: 400,
    };

    fn selector() -> Selector {
        Selector::new(SCREEN, vec![WINDOW], vec![SCREEN], (0, 0), 6)
    }

    const BUTTON: Area = Area {
        left: 120,
        top: 120,
        right: 200,
        bottom: 150,
    };
    const SIDEBAR: Area = Area {
        left: 100,
        top: 100,
        right: 250,
        bottom: 400,
    };

    #[test]
    fn the_smallest_block_inside_the_window_is_framed_and_the_wheel_steps_out() {
        let mut s = selector();
        s.add_elements(0, &[SIDEBAR, BUTTON]);
        s.moved(130, 130);
        assert_eq!(s.shown(), Some(BUTTON));
        for expected in [SIDEBAR, WINDOW, SCREEN, SCREEN] {
            s.wheel(true);
            assert_eq!(s.shown(), Some(expected));
        }
        s.wheel(false);
        assert_eq!(s.shown(), Some(WINDOW));
        s.moved(300, 300);
        assert_eq!(
            s.shown(),
            Some(WINDOW),
            "moved off the button: start inside again"
        );
        click(&mut s, 130, 130);
        assert_eq!(s.shown(), Some(BUTTON));
    }

    #[test]
    fn blocks_of_a_covered_window_are_not_framed() {
        let top = Area {
            left: 0,
            top: 0,
            right: 300,
            bottom: 300,
        };
        let mut s = Selector::new(SCREEN, vec![top, WINDOW], vec![SCREEN], (0, 0), 6);
        s.add_elements(1, &[BUTTON]);
        s.moved(130, 130);
        assert_eq!(s.shown(), Some(top));
    }

    fn click(s: &mut Selector, x: i32, y: i32) {
        s.moved(x, y);
        s.down(x, y);
        s.up(x, y);
    }

    fn drag(s: &mut Selector, from: (i32, i32), to: (i32, i32)) {
        s.moved(from.0, from.1);
        s.down(from.0, from.1);
        s.moved(to.0, to.1);
        s.up(to.0, to.1);
    }

    #[test]
    fn clicking_selects_the_window_under_the_mouse_or_the_whole_screen() {
        let mut s = selector();
        click(&mut s, 200, 200);
        assert_eq!(s.shown(), Some(WINDOW));
        let mut s = selector();
        click(&mut s, 700, 700);
        assert_eq!(s.shown(), Some(SCREEN));
    }

    #[test]
    fn dragging_selects_both_end_pixels_in_any_direction() {
        let mut s = selector();
        drag(&mut s, (300, 250), (200, 150));
        assert_eq!(
            s.shown(),
            Some(Area {
                left: 200,
                top: 150,
                right: 301,
                bottom: 251
            })
        );
    }

    #[test]
    fn a_tiny_wobble_while_clicking_still_counts_as_a_click() {
        let mut s = selector();
        drag(&mut s, (200, 200), (202, 201));
        assert_eq!(s.shown(), Some(WINDOW));
    }

    #[test]
    fn corner_and_edge_grips_resize_and_the_middle_moves() {
        let mut s = selector();
        click(&mut s, 200, 200);
        drag(&mut s, (500, 400), (550, 450));
        assert_eq!(s.shown().map(|a| (a.right, a.bottom)), Some((550, 450)));
        drag(&mut s, (300, 100), (300, 50));
        assert_eq!(s.shown().map(|a| a.top), Some(50));
        drag(&mut s, (300, 300), (310, 320));
        assert_eq!(
            s.shown(),
            Some(Area {
                left: 110,
                top: 70,
                right: 560,
                bottom: 470
            })
        );
    }

    #[test]
    fn moving_stops_at_the_screen_edge_without_shrinking() {
        let mut s = selector();
        click(&mut s, 200, 200);
        drag(&mut s, (300, 300), (-500, -500));
        assert_eq!(
            s.shown(),
            Some(Area {
                left: 0,
                top: 0,
                right: 400,
                bottom: 300
            })
        );
    }

    #[test]
    fn space_carries_the_dragged_area_along_and_ctrl_a_takes_the_screen() {
        let mut s = selector();
        s.down(100, 100);
        s.moved(200, 150);
        s.pan(250, 170);
        s.up(250, 170);
        assert_eq!(
            s.shown(),
            Some(Area {
                left: 150,
                top: 120,
                right: 251,
                bottom: 171
            }),
            "same size, moved with the mouse"
        );
        let (left, right) = (
            Area {
                left: 0,
                top: 0,
                right: 1000,
                bottom: 800,
            },
            Area {
                left: 1000,
                top: 0,
                right: 2000,
                bottom: 800,
            },
        );
        let all = Area {
            right: 2000,
            ..left
        };
        let mut two = Selector::new(all, vec![], vec![left, right], (1500, 300), 6);
        two.key(VK_A, true, false);
        assert_eq!(two.shown(), Some(right), "the screen under the mouse");
        two.key(VK_A, true, false);
        assert_eq!(two.shown(), Some(all), "pressed again: every screen");
    }

    #[test]
    fn arrow_keys_move_by_one_pixel_and_shift_resizes() {
        let mut s = selector();
        click(&mut s, 200, 200);
        s.key(VK_RIGHT, false, false);
        s.key(VK_DOWN, false, true);
        assert_eq!(
            s.shown(),
            Some(Area {
                left: 101,
                top: 100,
                right: 501,
                bottom: 401
            })
        );
    }

    #[test]
    fn selecting_an_area_keeps_the_part_still_on_screen() {
        let mut s = selector();
        s.select(Area {
            left: 900,
            top: 700,
            right: 1200,
            bottom: 900,
        });
        assert!(s.is_selected());
        assert_eq!(
            s.shown(),
            Some(Area {
                left: 900,
                top: 700,
                right: 1000,
                bottom: 800
            })
        );
        let mut off = selector();
        off.select(Area {
            left: 2000,
            top: 0,
            right: 2100,
            bottom: 100,
        });
        assert!(!off.is_selected(), "wholly off screen: keep choosing");
    }

    #[test]
    fn right_click_first_goes_back_to_choosing_then_cancels() {
        let mut s = selector();
        click(&mut s, 200, 200);
        assert_eq!(s.right_click(), None);
        assert!(!s.has_selection());
        assert_eq!(s.right_click(), Some(Action::Cancel));
    }

    #[test]
    fn enter_and_double_click_copy_only_once_something_is_selected() {
        let mut s = selector();
        assert_eq!(s.key(VK_RETURN, false, false), None);
        click(&mut s, 200, 200);
        assert_eq!(s.double_click(200, 200), Some(Action::Copy));
        assert_eq!(s.key(VK_RETURN, false, false), Some(Action::Copy));
        assert_eq!(s.key(VK_S, true, false), Some(Action::Save));
    }

    /// 點一下再點：`Press` 記下第一下，回傳第二下算什麼。
    fn second_after(editing: bool, wobble: i32, on_toolbar: bool) -> Second {
        let mut p = Press::down((100, 100), editing);
        p.moved((100 + wobble, 100));
        p.held = false;
        p.second(on_toolbar)
    }

    #[test]
    fn double_clicking_copies_unless_editing_and_never_draws_twice() {
        assert_eq!(second_after(true, 2, false), Second::Ignore);
        assert_eq!(second_after(false, 2, false), Second::Confirm);
    }

    #[test]
    fn a_drag_then_a_quick_press_or_two_clicks_on_the_toolbar_are_two_presses() {
        assert_eq!(second_after(false, 30, false), Second::Press);
        assert_eq!(second_after(true, 0, true), Second::Press);
    }
}
