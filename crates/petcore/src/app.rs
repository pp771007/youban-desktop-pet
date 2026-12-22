//! 主程式：桌寵視窗、提醒卡視窗、訊息迴圈，把行為層、功能模組與繪圖層接起來。

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Instant, SystemTime};

use petkit::companion::{self, CompanionFile};
use petkit::config::{
    ACTIVITY_LABEL, Activity, Area, CLICK_THROUGH_HINT, CLICK_THROUGH_LABEL, Config,
    Countdown as CountdownMode, OPACITY_LABEL, PET_OPACITY_CHOICES, Roam, Talk, UNBLOCK_TITLE,
    load_json, write_atomic,
};
use petkit::focus_status::FocusStatus;
use petkit::ipc;
use petkit::pack::{self, PetPack};
use petkit::pet_download;
use petkit::reminders::Style;
use petkit::states;
use petkit::update_status::UpdateStatus;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint, ScreenToClient,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, INFINITE, SetWaitableTimer,
    TIMER_ALL_ACCESS,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, GetLastInputInfo, LASTINPUTINFO, ReleaseCapture, SetCapture,
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_LBUTTON,
    VK_MBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error, HSTRING, PCWSTR, Result, w};
use windows_numerics::Vector2;

use crate::area_editor::{AreaEditor, AreaInput, AreaKind, AreaPreview, Outcome};
use crate::behavior::{self, Demo, Emote, Env, Happening, Input, ItemView, Pet, Platform, Rect};
use crate::bubble::{
    self, Bubble, Card, CardAction, More, Pointer, Press, Scene as CardScene, Shown, Snooze,
};
use crate::card_stack::{self, CardStack, Showing};
use crate::chatter::{self, Chatter, ChatterSaved, Moment, Say};
use crate::countdown::{self, Countdown};
use crate::critter::{Critter, CritterKind, CritterPainter, Sky};
use crate::effects::{Effects, GroundPuff, WeatherFx};
use crate::focus_module::{self, FocusModule};
use crate::glow::{GlowPainter, GlowStyle};
use crate::holiday_sync::{self, WM_HOLIDAYS_UPDATED};
use crate::icons::Icon;
use crate::log;
use crate::memwatch::{self, MemWatch};
use crate::modules::{MenuRow, ModuleEvent, ModuleHost, Request, SubItem, Upcoming, UpcomingKind};
use crate::paths;
use crate::pet_fetch::{self, WM_PET_DOWNLOADED};
use crate::platforms;
use crate::popup_menu::{Entry, Item, MenuInput, Outcome as MenuOutcome, PopupMenu};
use crate::relay_module::{self, RelayModule};
use crate::reminder_module::{self, ReminderModule};
use crate::render::{self, Gfx, PetRenderer, Scene};
use crate::shots;
use crate::shows::{Show, Shows};
use crate::soak::{Action, Soak};
use crate::sprites::{SpriteSet, Wic};
use crate::sysload::SysLoad;
use crate::theme::{self, Palette};
use crate::toy::{self, Toy, ToyKind, ToyPainter};
use crate::tray::{self, Tray};
use crate::updater::{self, WM_UPDATE_READY};
use crate::weather_module::{self, WeatherModule};
use crate::weather_sync::{self, WM_WEATHER_UPDATED};
use crate::window_restore::{self, WindowRestore};
use crate::workspace_module::{self, WorkspaceModule};

mod clicker_glue;
mod decide_glue;
mod eat_glue;
mod ime;
mod pin_glue;
mod redraw_glue;
mod snip_glue;
use crate::snip::{Snip, SnipInput};
use decide_glue::{DecideSlot, NoteInput, PaperInput};
use petkit::relay_log::RelayLog;
use redraw_glue::{Painters, Redraw};
pub use snip_glue::{hotkey_taken_card, snip_saved_card};

/// 休息提醒的框：照設定跳確認框或提示框，圖示是杯子。
pub fn rest_card(title: String, time: String, style: Style) -> Card {
    match style {
        Style::Confirm => Card::Confirm {
            title,
            time,
            snooze_open: false,
            icon: REST_CARD_ICON,
            rain: None,
        },
        Style::Notice => Card::Notice {
            title,
            time,
            icon: REST_CARD_ICON,
            rain: None,
        },
    }
}

/// 換桌寵時那隻讀不進來。
pub fn pack_failed_card(e: &pack::PackError) -> Card {
    Card::warning("這隻桌寵讀不進來", Some(e.to_string()))
}

/// 設定程式靠這個類別名稱找到核心（`petkit::ipc::PET_WINDOW_CLASS`）。
static PET_CLASS_NAME: LazyLock<HSTRING> = LazyLock::new(|| HSTRING::from(ipc::PET_WINDOW_CLASS));
const CARD_CLASS: PCWSTR = w!("YoubanDesktopPet.Card");
const TOY_CLASS: PCWSTR = w!("YoubanDesktopPet.Toy");
const GLOW_CLASS: PCWSTR = w!("YoubanDesktopPet.Glow");
const AREA_CLASS: PCWSTR = w!("YoubanDesktopPet.Area");
const MENU_CLASS: PCWSTR = w!("YoubanDesktopPet.Menu");
/// 畫範圍時，框要至少這麼大才算：禁止範圍（DIP）、活動範圍（站姿寬的幾倍 × 身高的幾倍，要能在裡面走動）。
const MIN_FORBIDDEN_DIP: f32 = 16.0;
/// 範圍預覽最多留多久：設定程式沒機會叫收掉（當掉、被強制關掉）時自己收。
const AREA_PREVIEW_MAX_SECS: f64 = 15.0;
const MIN_ALLOWED_WIDTHS: f32 = 2.0;
const MIN_ALLOWED_HEIGHTS: f32 = 1.5;
/// 畫好範圍後桌寵說的話。
const SAY_ALLOWED_SET: &str = "這裡就是我的地盤了～";
const SAY_FORBIDDEN_SET: &str = "知道了，那裡我不去～";
const SAY_AREA_SECS: f32 = 3.0;
/// 桌寵躲起來時，提醒卡離螢幕右下角多遠（DIP）。
const HIDDEN_CARD_INSET_DIP: f32 = 24.0;
/// 每隔多久把自己的視窗重新放回最上層。建立時就是最上層，但躲起來再出現之類的時候會掉到一般視窗後面
///（實際看過被一般的終端機、聊天軟體視窗蓋住）；定時放回去，不搶焦點。
const TOPMOST_REASSERT_SECS: f64 = 2.0;

pub fn pet_class() -> PCWSTR {
    PCWSTR(PET_CLASS_NAME.as_ptr())
}
const BASE_DPI: u32 = 96;
/// 腳底離視窗底邊留幾個像素，避免最底下一排像素被裁掉。
const FOOT_PAD: f32 = 2.0;
/// 視窗要比桌寵大一圈：被拎起來會左右擺、開心會跳起來、睡覺有 Zzz。
const WINDOW_WIDTH_PER_HEIGHT: f32 = 1.35;
const WINDOW_HEIGHT_PER_HEIGHT: f32 = 1.9;
const CLIMB_MIN_WIDTH_PER_HEIGHT: f32 = 2.2;
/// 有特效或過場在播時一律用這個更新率。
const FPS_ANIMATING: u32 = 60;
/// 全螢幕程式在前面、桌寵躲起來時，只需要偶爾醒來看一下。
const FPS_HIDDEN: u32 = 2;
/// 「已複製」留多久（之後淡出）：簡單的確認 1～2 秒就夠（Shopify POS Toast API 的建議；Android 短提示也是 2 秒）。
const COPIED_SECS: f64 = 2.0;
/// 滑鼠穿透時多久看一次 Ctrl：0.1 秒內有反應就像是馬上（Nielsen, Response Times: The 3 Important Limits）。
const CTRL_POLL_MS: u32 = 50;
/// 這幾顆按著時穿透不切換（`wants_through`）。
const MOUSE_BUTTONS: [VIRTUAL_KEY; 3] = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON];

/// 桌寵這一刻該不該讓滑鼠穿過（`setting` = 設定開著，`now` = 現在是不是穿透）。
/// 滑鼠鍵按著時兩個方向都不切：拖到一半放開 Ctrl，放開那一下會落到後面的視窗；
/// 從別處拖檔案過來時按 Ctrl（複製），牠會突然接得住、把檔案吃掉。
fn wants_through(setting: bool, ctrl: bool, button: bool, now: bool) -> bool {
    if !setting {
        false
    } else if button {
        now
    } else {
        !ctrl
    }
}
/// 多久重新找一次可以站的視窗頂端、多久看一次有沒有全螢幕程式。
const PLATFORM_SCAN_SECS: f64 = 0.25;
const BUSY_CHECK_SECS: f64 = 0.5;
/// 視窗頂端露出來的部分要至少這麼寬（站姿寬度的倍數）才站得上去。
const PLATFORM_MIN_WIDTH_RATIO: f32 = 0.8;
/// 一格最多推進多久；電腦睡眠醒來時不要一口氣算幾小時的物理。
const MAX_DT: f32 = 0.1;
/// 預設位置：主螢幕右下角往左幾個桌寵身高。
const DEFAULT_OFFSET_HEIGHTS: f32 = 1.5;
const HUNDRED_NS_PER_SEC: f32 = 10_000_000.0;
/// 功能模組、設定檔變動檢查的頻率。
const MODULE_TICK_SECS: f64 = 1.0;
/// 滑鼠鍵盤多久沒動算「人不在」：會自己消失的框停止倒數，等人回來。
/// 不用設定裡的「多久睡著」：那個通常設好幾分鐘，人早就錯過了。
const AWAY_SECS: f32 = 60.0;
/// 倒數一格最多推進多久：躲起來（全螢幕）那段沒在畫，回來時不要一口氣算掉。
const MAX_CARD_DT: f64 = 0.25;
/// 提示音的最短間隔：一陣子連續來好幾則只響一聲。
const CHIME_GAP_SECS: f64 = 3.0;
/// 多久看一次要不要下載新的辦公日曆（真的下載還要看上次是何時）。
const HOLIDAY_CHECK_SECS: f64 = 3600.0;
const UPDATE_CHECK_SECS: f64 = 3600.0;
/// 自動更新挑的空檔（`quiet_for_update`）：剛打開後多久內、離開電腦多久以上（跟預設睡著的時間一樣）。
const UPDATE_AT_START_SECS: f64 = 60.0;
const UPDATE_AWAY_SECS: f32 = petkit::config::DEFAULT_SLEEP_AFTER_SECS as f32;
/// 換新版前講完那句話之後，桌寵花多久慢慢淡出。
const UPDATE_FADE_SECS: f64 = 1.5;
/// 休息提醒的卡（核心自己的，按「稍後」時核心自己處理）。
const REST_CARD_KEY: &str = "rest";
/// 休息提醒卡左邊的圖示：跟專注休息時的倒數同一個杯子（一般提醒是鈴鐺）。
const REST_CARD_ICON: Icon = Icon::Cup;
/// 點桌寵問「等一下有什麼事」時回答的那張框（核心的，一次只留一張，點下一下換成下一件）。
const ASK_CARD_KEY: &str = "ask";
/// 點完隔這麼久沒再點，下次點就重新從頭講（連著點才是一件一件往下講）。
const ASK_ROUND_GAP_SECS: f64 = 10.0;
/// 自己消失的提示框多久以內算「剛剛」，點桌寵時會再講一次；最多記幾則。
const RECENT_NOTICE_WINDOW: chrono::TimeDelta = chrono::TimeDelta::minutes(15);
const RECENT_NOTICE_MAX: usize = 5;
/// 換桌寵：舊的縮小消失、新的彈出來。
const SWITCH_OUT_SECS: f64 = 0.18;
const SWITCH_IN_SECS: f64 = 0.36;
/// 講話泡泡最後這段時間淡出。
const SPEECH_FADE_SECS: f64 = 0.25;
/// 點心／球從桌寵旁邊幾個身高的地方、頭上幾個身高的高度掉下來。
const TOY_DROP_SIDE_HEIGHTS: f32 = 1.8;
const TOY_DROP_HEIGHTS: f32 = 2.5;
/// 丟球的初速（DIP/秒）：往旁邊、往上。
const BALL_THROW_X_DIP: f32 = 260.0;
const BALL_THROW_UP_DIP: f32 = 320.0;
/// 球踢這麼多次就玩夠了；玩夠了停穩後再擺這麼久才淡出收掉。
const BALL_MAX_KICKS: u32 = 4;
const TOY_LINGER_SECS: f64 = 4.0;
/// 點心／球這麼久沒人碰（牠搆不到、或沒興趣）就收掉，不會永遠躺在桌面上。
const TOY_UNTOUCHED_MAX_SECS: f64 = 60.0;
const TOY_FADE_SECS: f64 = 0.6;
/// 牠自己的便當：每天這段時間裡拿出來吃一次（使用者定的時間）；條件都符合時每秒有多少機率拿出來。
const BENTO_FROM: (u32, u32) = (11, 30);
const BENTO_UNTIL: (u32, u32) = (11, 50);
const BENTO_CHANCE_PER_SEC: f32 = 1.0 / 90.0;
/// 鑽進紙箱待多久（秒，隨機範圍）；多久鑽一次由 `shows` 排。
const BOX_STAY_SECS: (f32, f32) = (6.0, 10.0);
/// 下雨、打雷、下雪、很熱時，多久在頭上演一次天氣（秒，隨機範圍）。
const WEATHER_FX_EVERY_SECS: (f32, f32) = (10.0 * 60.0, 20.0 * 60.0);
/// 站著的視窗剛被拖動過：這段時間內用高更新率，跟得才順。
const RIDE_SMOOTH_SECS: f64 = 0.5;
/// 「今天有見到」：使用者這麼久以內碰過滑鼠鍵盤、桌寵在桌面上。
const PRESENT_IDLE_SECS: f32 = 60.0;
/// 第一天、紀念日的話：開機後至少等這麼久（先讓牠打完招呼），泡泡顯示久一點。
const MILESTONE_AFTER_SECS: f64 = 10.0;
const MILESTONE_SAY_SECS: f32 = 6.0;
/// 狀態檔固定多久存一次（連續使用時間一直在走；存的時間也拿來判斷關了多久）。
const STATE_SAVE_SECS: f64 = 60.0;
/// 剛被取名字時那句話顯示幾秒。
const NAMED_SAY_SECS: f32 = 5.0;
/// 功能模組請桌寵講的話（例如記住了新視窗）顯示幾秒。
const MODULE_SAY_SECS: f32 = 4.0;

/// `windows` crate 把它放在 Controls 功能底下（為了一個常數不值得開那整包）。
const WM_MOUSELEAVE: u32 = 0x02A3;

const MENU_EXIT: u32 = 1;
const MENU_ADD_REMINDER: u32 = 10;
const MENU_SETTINGS: u32 = 11;
const MENU_FEED: u32 = 13;
const MENU_BALL: u32 = 14;
/// 打開桌寵清單那一層（本身不會被選到）。
const MENU_SWITCH_PET: u32 = 15;
const MENU_RELAY_LOG: u32 = 16;
const MENU_HIDE_PET: u32 = 17;
const MENU_SHOW_PET: u32 = 18;
/// 桌寵清單最底下：開設定的桌寵頁（下載、新增桌寵）。
const MENU_PET_SETTINGS: u32 = 19;
/// 打開點心、球那一層（本身不會被選到）。
const MENU_PLAY: u32 = 20;
const MENU_DECIDE: u32 = 21;
const MENU_SNIP: u32 = 22;
/// 釘圖的右鍵選單（對著哪一張記在 `App::menu_pin`）。
const MENU_PIN_COPY: u32 = 23;
const MENU_PIN_SAVE: u32 = 24;
const MENU_PIN_CLOSE: u32 = 25;
const MENU_PIN_CLOSE_ALL: u32 = 26;
const MENU_PIN_THUMB: u32 = 27;
const MENU_PIN_HIDE_ALL: u32 = 28;
/// 桌寵選單：釘圖被全部藏起來時，叫回來。
const MENU_SHOW_PINS: u32 = 29;
/// 桌寵選單：過幾秒才截圖（要先把選單、下拉清單打開的畫面）。
const MENU_SNIP_LATER: u32 = 30;
const MENU_PIN_LEFT: u32 = 31;
const MENU_PIN_RIGHT: u32 = 32;
const MENU_PIN_MIRROR: u32 = 33;
const MENU_PIN_UPSIDE: u32 = 34;
const MENU_PIN_THROUGH: u32 = 35;
/// 桌寵選單：有釘圖讓滑鼠穿過去時，讓它們再接得住滑鼠（穿過去的釘圖自己點不到）。
const MENU_PINS_CLICKABLE: u32 = 36;
const MENU_PIN_EDIT: u32 = 37;
/// 桌寵選單：「截圖」那幾個字，打開截圖的設定頁（馬上截、晚點截是右邊的小按鈕）。
const MENU_SNIP_SETTINGS: u32 = 38;
/// 桌寵選單：「提醒」那幾個字，打開提醒頁（新增是右邊的小按鈕 `MENU_ADD_REMINDER`）。
const MENU_REMINDERS: u32 = 39;
/// 桌寵選單：「不擋路」那一層（本身點不了，滑上去展開隱藏、穿透、透明度）。
const MENU_UNBLOCK: u32 = 40;
const MENU_CLICK_THROUGH: u32 = 41;
/// 透明度那幾檔：`MENU_OPACITY_BASE` 加上在 `PET_OPACITY_CHOICES` 的位置。
const MENU_OPACITY_BASE: u32 = 42;
/// 活潑程度那幾檔：`MENU_ACTIVITY_BASE` 加上在 `Activity::CHOICES` 的位置。
const MENU_ACTIVITY_BASE: u32 = MENU_OPACITY_BASE + PET_OPACITY_CHOICES.len() as u32;
/// 「隱藏桌寵」右邊寫的：藏起來之後去哪叫回來（托盤圖示的選單第一格是「顯示桌寵」）。
const SHOW_PET_HINT: &str = "從右下角圖示叫回來";
/// 從選單打開滑鼠穿透時講的話留多久。
const CLICK_THROUGH_SAY_SECS: f32 = 6.0;
const SNIP_DELAY_SECS: u32 = 3;
const MENU_PET_BASE: u32 = 100;
const SETTINGS_PAGE_REMINDERS: &str = "reminders";
/// 提醒頁，並打開新增提醒的編輯框（`ui/app.js` 的 `ADD_REMINDER_PAGE`）。
const SETTINGS_PAGE_ADD_REMINDER: &str = "add-reminder";
const SETTINGS_PAGE_PETS: &str = "pets";
const SETTINGS_PAGE_RELAY: &str = "relay";
const SETTINGS_PAGE_SNIP: &str = "snip";
const SETTINGS_PAGE_CLICKER: &str = "clicker";

/// 截圖快速存檔後「存好囉」那個框的 key：點它打開存的那張（`App::snip_saved`）。
const SNIP_SAVED_KEY: &str = "snip-saved";

/// 點框本身（`Shown::opens`）做什麼。
#[derive(Debug, Clone, PartialEq)]
enum CardClick {
    /// 打開設定的這一頁。
    Settings(&'static str),
    /// 在檔案總管裡打開這個檔案所在的資料夾、選好它。
    Reveal(PathBuf),
    /// 用系統管理員身分重開柚伴（連點點不到系統管理員開的視窗時）。
    Elevate,
    /// 吃檔案的框：做框上那一步（`eat::Step` 的 key）。
    Eat(String),
}

/// 點這一則的框會做什麼：傳話的框打開傳話紀錄、天氣的框打開天氣頁（停在框講的那一天）、
/// 截圖存好的框打開存的那張（`snip_saved`）、連點點不到的框用系統管理員身分重開、
/// 快捷鍵被佔走的框打開那個功能的設定頁，其他的點了沒反應。
fn card_click(q: &card_stack::Item, snip_saved: Option<&Path>) -> Option<CardClick> {
    match q.owner {
        relay_module::ID => Some(CardClick::Settings(SETTINGS_PAGE_RELAY)),
        weather_module::ID => Some(CardClick::Settings(weather_module::settings_page(&q.key))),
        "core" if q.key == SNIP_SAVED_KEY => snip_saved.map(|p| CardClick::Reveal(p.to_owned())),
        "core" if q.key == clicker_glue::CLICKER_ELEVATE_KEY => Some(CardClick::Elevate),
        "core" => [SETTINGS_PAGE_SNIP, SETTINGS_PAGE_CLICKER]
            .into_iter()
            .find(|&page| q.key == snip_glue::hotkey_taken_key(page))
            .map(CardClick::Settings),
        crate::eat::ID => crate::eat::Step::from_key(&q.key).map(|_| CardClick::Eat(q.key.clone())),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Event {
    PointerDown,
    PointerMove,
    PointerUp,
    /// 滑鼠在桌寵身上移動、沒按著（摸摸頭）。
    Hover,
    Menu,
    TaskbarCreated,
    DisplayChanged,
    SettingChanged,
    HolidaysUpdated,
    /// 背景抓天氣抓完了（成功失敗都算）。
    WeatherUpdated,
    /// 新版下載解好了，等空檔換上。
    UpdateReady,
    /// 背景下載的桌寵動作圖好了。
    PetDownloaded,
    /// 送來的指令與它的號碼（做完要記到 `COMMANDS_DONE`，送的一方在等）。
    Command(u64, String),
    Card(Pointer, f32, f32),
    /// 在桌面上的點心／球上按下、放開左鍵（拖動算抓起來，沒拖算點一下）、按右鍵（收掉）。
    ToyDown,
    ToyUp,
    /// 拖著檔案經過桌寵（`true`）、離開了（`false`）。
    DropHover(bool),
    /// 檔案、資料夾拖到桌寵身上放開了。
    Dropped(Vec<PathBuf>),
    /// 吃檔案的背景執行緒有新消息。
    EatUpdate,
    ToyRemove,
    /// 畫範圍的畫面上的滑鼠與鍵盤。
    Area(AreaInput),
    /// 右鍵選單上的滑鼠與鍵盤。
    MenuInput(isize, MenuInput),
    /// 幫我決定的便條紙、打開的紙條上的輸入。
    Note(NoteInput),
    Paper(PaperInput),
    /// 截圖框選畫面上的滑鼠與鍵盤。
    Snip(SnipInput),
    /// 按了柚伴註冊的全域快捷鍵（編號）。
    Hotkey(i32),
    /// 鎖定螢幕了：正在連點的停下來，解鎖後不會在原地接著亂點。
    SessionLocked,
    /// 釘圖視窗（視窗代號）上的輸入。
    Pin(isize, crate::pin::PinInput),
}

/// 頭上那塊給誰（`App::overhead`），排前面的先。輸了的：框留在佇列裡等（計時也停）、
/// 閒聊直接不講（排到後來才講已經不合時宜）、專注倒數先藏起來。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Overhead {
    /// 便條紙開著、或抽到的紙條打開著：使用者正在用，最優先。打開的紙條最多 20 秒就自己收。
    Decide,
    Cards,
    Speech,
    /// 空著：專注倒數這時才出來。
    Free,
}

/// 桌面上的點心或球，與它自己的視窗。
struct ToySlot {
    toy: Toy,
    /// 上次有人碰它（丟出來、被踢、被點）。
    touched: f64,
    /// 開始淡出的時間。
    fading: Option<f64>,
    /// 玩夠了、停穩的時間（過一陣子淡出）。
    done_at: Option<f64>,
    /// 搆不到放棄時講過話了：同一份之後再放棄只冒 ❓。
    complained: bool,
    /// 正被叼著吃：叼起來那一刻的底部中心與直徑（從那裡飛到嘴邊、照它一口一口變小）。
    carried_from: Option<toy::CarryStart>,
}

thread_local! {
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    /// 收到第幾個指令、做完到第幾個（`ipc::send` 靠它等到核心真的做完）。
    static COMMANDS_RECEIVED: Cell<u64> = const { Cell::new(0) };
    static COMMANDS_DONE: Cell<u64> = const { Cell::new(0) };
    /// 滑鼠在卡片按鈕上（給 WM_SETCURSOR 換成手指游標）。
    static OVER_BUTTON: Cell<bool> = const { Cell::new(false) };
    /// 滑鼠在右鍵選單點得下去的地方（項目、小按鈕、叉叉）上：同上，換成手指。
    static OVER_MENU_ITEM: Cell<bool> = const { Cell::new(false) };
}

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

fn push(event: Event) {
    EVENTS.with_borrow_mut(|q| {
        // 連續的滑鼠移動只留最後一筆，佇列不會因為滑鼠狂動而長大。
        let is_move = |e: &Event| {
            matches!(
                e,
                Event::PointerMove
                    | Event::Hover
                    | Event::Card(Pointer::Move, ..)
                    | Event::Area(AreaInput::Move(..))
                    | Event::Snip(SnipInput::Move(..))
                    | Event::Pin(_, crate::pin::PinInput::Hover(..))
                    | Event::MenuInput(_, MenuInput::Move(..))
            )
        };
        if is_move(&event)
            && q.last().is_some_and(|last| {
                std::mem::discriminant(last) == std::mem::discriminant(&event) && is_move(last)
            })
        {
            q.pop();
        }
        q.push(event);
    });
}

/// 核心自己的執行狀態（設定程式不碰）：重開柚伴之後還要記得的都放這裡，`save_state` 一個地方存。
/// 新增會跨時間的狀態（等待中、今天做過、累計多久）先想：重開之後該不該還在？該 → 放這裡。
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct RuntimeState {
    position: Option<(i32, i32)>,
    /// 講話那邊的（打招呼、今天講過的時間點、連續使用時間）；攤平是為了沿用舊檔的 `greeted_on`。
    #[serde(flatten)]
    chatter: ChatterSaved,
    /// 今天的陪伴紀念日還沒慶祝（在等桌寵有空）：當天重開也要補上。
    milestone: Option<(chrono::NaiveDate, u32)>,
    /// 還沒按掉的卡（`Card::needs_done`）：重開時交回給丟出它的功能決定要不要再跳（`Module::restore_card`）。
    cards: Vec<SavedCard>,
    /// 休息提醒卡是幾點跳的（卡上的時間放到隔天要補日期）。
    rest_at: Option<chrono::NaiveDateTime>,
    /// 使用者從選單把桌寵藏起來了：自動更新重開之後也要維持，不然一更新就跑出來。
    pet_hidden: bool,
    /// 哪一天吃過自己的便當了：同一天重開不再吃一次。
    bento_on: Option<chrono::NaiveDate>,
    /// 上一隻飛來的小蟲：重開之後下一隻也不跟牠一樣。
    last_critter: Option<CritterKind>,
    /// 隨機節目還剩多久輪到下一齣、上一齣是什麼：重開接著倒數，不從頭等。
    show_in_secs: Option<f32>,
    last_show: Option<Show>,
    /// 截圖標註自己挑的顏色（RGB）：特地挑的，重開也要留著。
    snip_color: Option<[u8; 3]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedCard {
    owner: String,
    key: String,
    card: Card,
}

/// 狀態檔裡一變就要馬上存的部分；連續使用時間這種一直在走的照 `STATE_SAVE_SECS` 存。
#[derive(PartialEq)]
struct StateMarks {
    cards: Vec<SavedCard>,
    greeted_on: Option<chrono::NaiveDate>,
    moments_day: Option<chrono::NaiveDate>,
    moments_done: Vec<Moment>,
    milestone: Option<(chrono::NaiveDate, u32)>,
}

/// 核心自己丟的卡，卡片的主人寫這個（模組的卡寫模組代號）。
const CORE_OWNER: &str = "core";

/// 核心自己丟的卡重開（或換日）後要不要再跳：休息提醒要（跟一般提醒一樣，沒按掉不會因為重開就不見），
/// 時間照 `now` 那天重寫；「看看樣子」的範例卡不用。
fn restore_core_card(
    key: &str,
    mut card: Card,
    rest_at: Option<chrono::NaiveDateTime>,
    now: chrono::NaiveDateTime,
) -> Option<Card> {
    if key != REST_CARD_KEY {
        return None;
    }
    if let (Card::Confirm { time, .. }, Some(at)) = (&mut card, rest_at) {
        *time = bubble::card_time(at, now.date());
    }
    Some(card)
}

/// 正在講的話。倒數用「還剩幾秒」而不是幾點收：滑鼠停在泡泡上時要停住。
struct Speech {
    text: String,
    secs: f64,
    left: f64,
}

impl Speech {
    /// 跟提示框一樣，滑鼠停在上面就不倒數（停在快淡掉的時候，拉回完整不透明）；
    /// 差別是人不在照樣倒數：閒聊沒有要人看到的必要。
    fn tick(&mut self, dt: f64, hovered: bool) {
        if hovered {
            self.left = self.left.max(SPEECH_FADE_SECS);
        } else {
            self.left -= dt;
        }
    }
}

/// 正在播的動畫：哪個狀態、哪個變化款、第幾張。
struct Anim {
    state: &'static str,
    source: String,
    own: bool,
    variant: usize,
    frame: usize,
    elapsed_ms: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Out,
    In,
}

struct Transition {
    phase: Phase,
    start: f64,
    target: String,
    save: bool,
    /// 換上的是另一隻（不是同一隻重新縮圖、也不是新的讀不進來退回舊的）：彈出來後打聲招呼。
    arrived: bool,
}

/// 某一天在辦公日曆上的樣子（講話系統用）。
struct DayInfo {
    date: chrono::NaiveDate,
    workday: bool,
    /// 國定假日的名稱（中秋節、春節……），補假不算。
    festival: Option<String>,
}

struct App {
    hwnd: HWND,
    config: Config,
    config_stamp: Option<SystemTime>,
    pets_dir: PathBuf,
    pack: PetPack,
    wic: Wic,
    renderer: PetRenderer,
    sprites: SpriteSet,
    window_size: (i32, i32),
    pet: Pet,
    anim: Anim,
    started: Instant,
    last_tick: f64,
    last_module_tick: f64,
    last_holiday_check: f64,
    /// 已經看過要不要下載動作圖的那隻（換桌寵、剛啟動時再看一次）。
    pet_download_checked: String,
    last_update_check: f64,
    /// 新版解好了，等空檔換上（`quiet_for_update`）。
    update_ready: bool,
    /// 要去換新版了：講完話從這個時間開始淡出，淡完才換（`leave_for_update`）。
    update_fade_at: Option<f64>,
    memwatch: MemWatch,
    tray: Tray,
    /// 整台電腦的 CPU、記憶體使用率，放在托盤圖示的提示文字。
    sysload: SysLoad,
    bubble: Bubble,
    cards: CardStack,
    /// 上一次算框的倒數是什麼時候。
    last_cards_tick: f64,
    /// 上一格滑鼠在不在框上（離開時把攤開的清單收起來）。
    cards_hovered: bool,
    /// 有新消息要響（下一次畫框時響，太密就不響）。
    chime_due: bool,
    last_chime: f64,
    /// 講第幾句話（講話泡泡在畫面上的身分，換一句重播出場動畫）。
    speech_count: u64,
    /// 最近自己消失的提示框（幾點消失的、框）：點桌寵時再講一次。只留 `RECENT_NOTICE_WINDOW` 內的，
    /// 不存檔：重開多半隔了一段時間，「剛剛」已經不是剛剛。
    recent_notices: VecDeque<(chrono::NaiveDateTime, Card)>,
    /// 點桌寵這一輪還沒講的，與上次點的時間（隔太久重新整理一輪）。
    asking: VecDeque<Card>,
    last_ask: f64,
    modules: ModuleHost,
    /// 目前的深淺色，再換上這隻桌寵的強調色。
    palette: Palette,
    transition: Option<Transition>,
    effects: Effects,
    platforms: Vec<Platform>,
    last_platform_scan: f64,
    /// 有全螢幕程式在前面，桌寵躲起來了。
    /// 桌寵現在沒顯示（全螢幕程式在前面，或使用者藏起來了）。
    hidden: bool,
    /// 使用者從選單藏起來的（跟全螢幕無關）。
    user_hidden: bool,
    /// 桌寵視窗現在是不是滑鼠點得穿（`sync_pet_through` 設的）。
    pet_through: bool,
    /// 全螢幕程式在前面。
    fullscreen: bool,
    last_busy_check: f64,
    last_topmost: f64,
    card_hwnd: HWND,
    rng: u64,
    /// 測試指令指定的變化款：下一次挑變化款時用它（挑過就清掉）。
    forced_variant: Option<String>,
    soak: Option<Soak>,
    /// `--record` 錄影中。
    recorder: Option<crate::record::Recorder>,
    chatter: Chatter,
    speech: Option<Speech>,
    /// 今天要不要上班、是什麼節日：一天算一次，日曆不常駐記憶體。
    day_info: Option<DayInfo>,
    /// 天氣快取（閒聊與頭上的特效看「現在」的天氣；講天氣的是天氣模組自己讀）。
    weather: Option<petkit::weather::Cache>,
    /// 背景正在抓天氣（同時只抓一份）。
    weather_fetching: bool,
    /// 喇叭有沒有在放音樂（`music`，每秒看一次）。
    music: crate::music::Music,
    music_on: bool,
    companions: CompanionFile,
    /// 今天剛好是第一天或紀念日，等牠有空（沒在講別的、沒有提醒卡）再講：(哪一天, 第幾天)。
    pending_milestone: Option<(chrono::NaiveDate, u32)>,
    /// 休息提醒卡是幾點跳的。
    rest_at: Option<chrono::NaiveDateTime>,
    /// 佇列裡的卡上次照哪一天畫的：換日就交回給丟出它的功能重畫（「09:00」要變成「11/24 09:00」）。
    cards_day: chrono::NaiveDate,
    /// 上次看到站著的視窗在移動。
    last_ride_move: f64,
    toy: Option<ToySlot>,
    toy_hwnd: HWND,
    toy_painter: ToyPainter,
    /// 在點心／球上按下左鍵的位置（還沒放開）：拖超過門檻就抓起來。
    toy_press: Option<(f32, f32)>,
    /// 幫我決定（便條紙開著、或正在抽）。
    decide: Option<DecideSlot>,
    /// 今天吃過自己的便當了沒（見 `RuntimeState::bento_on`）。
    bento_on: Option<chrono::NaiveDate>,
    /// 飛來身邊的小蟲與牠的視窗（滑鼠點得穿）。
    critter: Option<Critter>,
    critter_hwnd: HWND,
    critter_painter: CritterPainter,
    /// 點心、球落地的煙與它的視窗（滑鼠點得穿）。
    puff_hwnd: HWND,
    puff: GroundPuff,
    /// 上一隻飛來的小蟲是哪一種。
    last_critter: Option<CritterKind>,
    /// 下一次看要不要在頭上演天氣（這次執行的秒數）。
    next_weather_fx_at: f64,
    /// 隨機節目（小蟲、紙箱、分身）什麼時候演、演哪一齣。
    shows: Shows,
    glow_hwnd: HWND,
    glow: GlowPainter,
    /// 專注時桌寵頭上的倒數。
    countdown: Countdown,
    /// 截圖複製好時滑鼠上方的「已複製」。
    copied_chip: Countdown,
    /// 什麼時候複製好、那時滑鼠在哪（膠囊留 `COPIED_SECS`，淡出後清掉）。
    copied_at: Option<(f64, Vector2)>,
    gfx: Gfx,
    redraw: Redraw,
    /// 測試用：假裝畫布壞掉到這個時間。
    draw_fault_until: Option<f64>,
    /// 正在畫範圍（設定程式按了「畫範圍」）。
    area_editor: Option<AreaEditor>,
    snip: Option<Snip>,
    /// 標註上次用的顏色粗細（`snip_glue::snip_closed`）。
    snip_style: crate::snip_mark::Style,
    /// 「幾秒後截圖」到幾點要拍（`snip_glue::tick_snip_later`）。
    snip_at: Option<f64>,
    /// 最近一次快速存檔存的那張：點「存好囉」的框打開它（`SNIP_SAVED_KEY`）。
    snip_saved: Option<PathBuf>,
    /// 框選畫面開來給某張釘圖畫重點：那張釘圖（藏著）與現在框著的範圍（畫完放回這裡）。
    editing_pin: Option<(isize, Option<Area>)>,
    /// 釘在螢幕上的圖（`pin_glue`）。
    pins: Vec<crate::pin::Pin>,
    /// 打開中的右鍵選單是對著哪一張釘圖開的（視窗代號）；桌寵的選單是 `None`。
    menu_pin: Option<isize>,
    /// 已經向系統註冊的快捷鍵（編號, 鍵）；設定改了才重新註冊。
    hotkeys: Option<[(i32, Option<petkit::hotkey::Hotkey>); 5]>,
    /// 註冊不到（被別的程式佔走）的快捷鍵（編號, 鍵）與上次再試的時間。
    hotkeys_missing: Vec<(i32, petkit::hotkey::Hotkey)>,
    hotkeys_retried: f64,
    /// 連點（`clicker`）：按快捷鍵叫它。
    clicker: crate::clicker::Clicker,
    /// 打開中的右鍵選單，與打開時列出的桌寵（選了第幾隻要對回 id）。
    menu: Option<PopupMenu>,
    menu_pets: Vec<PetChoice>,
    /// 設定程式裡滑鼠停在某個範圍上：桌面上框出來給人看。
    area_preview: Option<AreaPreview>,
    /// 上次寫給設定程式的專注狀態；外層 `None` = 還沒寫過（剛啟動要先清掉上一次留下的檔）。
    focus_written: Option<Option<FocusStatus>>,
    /// 上次存狀態檔時那些「一變就存」的值、什麼時候存的。
    saved_marks: Option<StateMarks>,
    last_state_save: f64,
    /// 吃檔案（`eat_glue`）。
    eat: eat_glue::EatFlow,
    /// 有人拖著檔案停在桌寵身上：牠停下來看著。
    drop_hover: bool,
}

pub fn run(soak_secs: Option<u64>, after_update: bool) -> Result<()> {
    let config = load_config(&paths::config_file());
    if let Some(dir) = paths::install_dir() {
        updater::cleanup(&dir);
        updater::discard_stale(&paths::update_dir());
        // 上次按了「下次啟動時」：一啟動就先換，換好讓新的核心接手。
        if config.auto_update
            && soak_secs.is_none()
            && updater::enabled_for(&dir)
            && let Some(staged) = updater::staged(&paths::update_dir())
        {
            match updater::apply_and_restart(&staged, &dir) {
                Ok(()) => {
                    log!("pending update applied at startup; handing over");
                    return Ok(());
                }
                Err(e) => log!("pending update failed: {e}"),
            }
        }
    }
    let pets_dir = paths::pets_dir().ok_or_else(|| Error::new(E_FAIL, "找不到 pets 資料夾"))?;
    let pack = load_pack_or_default(&pets_dir, &config.pet)?;
    log!("loaded pet '{}' ({} states)", pack.id, pack.states.len());

    let Windows {
        pet: hwnd,
        card: card_hwnd,
        toy: toy_hwnd,
        glow: glow_hwnd,
        countdown: countdown_hwnd,
        critter: critter_hwnd,
        puff: puff_hwnd,
        copied: copied_hwnd,
    } = create_windows()?;
    let gfx = Gfx::new()?;
    let wic = Wic::new()?;
    let Painters {
        renderer,
        card,
        toy,
        critter,
        puff,
        glow,
        countdown,
        copied,
    } = Painters::new(&gfx, countdown_hwnd, copied_hwnd)?;

    let mut runtime: RuntimeState = load_json(&paths::state_file()).unwrap_or_default();
    let saved_cards = std::mem::take(&mut runtime.cards);
    let today = local_now().date();
    let primary_monitor = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
    let primary = work_area(primary_monitor);
    let base_height =
        config.size_dip as f32 * monitor_dpi(primary_monitor) as f32 / BASE_DPI as f32;
    let (x, y) = match runtime.position {
        Some((x, y)) => (x as f32, y as f32),
        None => (
            primary.right as f32 - base_height * DEFAULT_OFFSET_HEIGHTS,
            primary.bottom as f32,
        ),
    };
    let dpi = monitor_dpi(monitor_at(x, y));
    let sprites = wic.load_pet(
        &pack,
        &renderer.canvas.target(),
        px_height(&config, dpi),
        dpi,
    )?;
    let tray = Tray::new(hwnd, pet_icon(&wic, &pack, dpi)?);

    let mut modules = ModuleHost::new(Vec::new());
    modules.sync(&enabled_modules(&config), |id| make_module(id, &config));

    let palette = theme::with_accent(theme::current(config.color_scheme), pack.accent.as_deref());
    let started = Instant::now();
    let seed = u64::from(unsafe { GetTickCount() }) ^ std::process::id() as u64;
    let mut chatter = Chatter::new(0.0, seed.rotate_left(17), runtime.chatter, local_now());
    chatter.set_pet_chat(pack.chat.clone());
    chatter.set_tips(chatter::feature_tips(&config, &pack.id));
    let mut app = App {
        hwnd,
        config_stamp: stamp(&paths::config_file()),
        config,
        pets_dir,
        pack,
        wic,
        renderer,
        sprites,
        window_size: (0, 0),
        pet: Pet::new(x, y, 0.0, seed),
        anim: Anim {
            state: "",
            source: String::new(),
            own: false,
            variant: 0,
            frame: 0,
            elapsed_ms: 0.0,
        },
        started,
        last_tick: 0.0,
        last_module_tick: f64::NEG_INFINITY,
        last_holiday_check: f64::NEG_INFINITY,
        pet_download_checked: String::new(),
        last_update_check: f64::NEG_INFINITY,
        update_ready: false,
        update_fade_at: None,
        memwatch: MemWatch::new(started),
        tray,
        sysload: SysLoad::default(),
        bubble: Bubble::new(card_hwnd, card),
        cards: CardStack::default(),
        last_cards_tick: 0.0,
        cards_hovered: false,
        chime_due: false,
        last_chime: f64::NEG_INFINITY,
        speech_count: 0,
        recent_notices: VecDeque::new(),
        asking: VecDeque::new(),
        last_ask: f64::NEG_INFINITY,
        modules,
        palette,
        transition: None,
        effects: Effects::default(),
        platforms: Vec::new(),
        last_platform_scan: f64::NEG_INFINITY,
        hidden: false,
        user_hidden: runtime.pet_hidden,
        pet_through: false,
        fullscreen: false,
        last_busy_check: f64::NEG_INFINITY,
        last_topmost: f64::NEG_INFINITY,
        card_hwnd,
        // 先把種子打散：種子只有低 32 位元有值，xorshift 前幾次輸出的高位元幾乎都是 0，
        // `rand01`（取高位元）會一直挑到第一種點心／球。
        rng: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
        forced_variant: None,
        soak: soak_secs.map(|s| Soak::new(s, 0.0)),
        recorder: None,
        chatter,
        speech: None,
        day_info: None,
        weather: petkit::weather::Cache::load(&paths::weather_cache_file()),
        weather_fetching: false,
        music: crate::music::Music::default(),
        music_on: false,
        companions: load_companions(),
        pending_milestone: runtime.milestone.filter(|(day, _)| *day == today),
        rest_at: runtime.rest_at,
        cards_day: today,
        last_ride_move: f64::NEG_INFINITY,
        toy: None,
        toy_hwnd,
        toy_painter: toy,
        bento_on: runtime.bento_on,
        critter: None,
        critter_hwnd,
        critter_painter: critter,
        puff_hwnd,
        puff,
        next_weather_fx_at: WEATHER_FX_EVERY_SECS.0 as f64,
        shows: Shows::new(0.0, runtime.show_in_secs, runtime.last_show),
        last_critter: runtime.last_critter,
        toy_press: None,
        decide: None,
        glow_hwnd,
        glow,
        countdown,
        copied_chip: copied,
        copied_at: None,
        gfx,
        redraw: Redraw::default(),
        draw_fault_until: None,
        area_editor: None,
        snip: None,
        snip_style: crate::snip_mark::Style::with_custom(runtime.snip_color),
        snip_at: None,
        snip_saved: None,
        editing_pin: None,
        pins: Vec::new(),
        menu_pin: None,
        hotkeys: None,
        hotkeys_missing: Vec::new(),
        hotkeys_retried: 0.0,
        clicker: Default::default(),
        menu: None,
        menu_pets: Vec::new(),
        focus_written: None,
        area_preview: None,
        saved_marks: None,
        last_state_save: f64::NEG_INFINITY,
        eat: Default::default(),
        drop_hover: false,
    };
    app.resize_window()?;
    eat_glue::attach(app.hwnd);
    app.restore_cards(saved_cards);
    app.sync_hotkeys();
    // 鎖定螢幕時收到 WM_WTSSESSION_CHANGE（連點要停）。
    if let Err(e) = unsafe { WTSRegisterSessionNotification(app.hwnd, NOTIFY_FOR_THIS_SESSION) } {
        log!("session notification unavailable: {e}");
    }
    if after_update {
        app.enqueue(
            "core",
            "info".into(),
            Card::success(
                format!("我換成新版 {} 囉～", env!("CARGO_PKG_VERSION")),
                None,
            ),
        );
    }
    app.tick()?;
    // 上次是藏起來關掉的（或一開就是全螢幕）：第一格已經決定要躲，不要又把它顯示出來。
    if !app.hidden {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
    let result = app.run_loop();
    app.save_state();
    let mem = memwatch::sample();
    log!(
        "exit; private={}KB working_set={}KB",
        mem.private_bytes / 1024,
        mem.working_set / 1024
    );
    result
}

/// 陪伴天數的檔壞掉時不要直接蓋掉（那是一起過的日子）：改名留著，從頭開始。
fn load_companions() -> CompanionFile {
    let path = paths::companion_file();
    CompanionFile::load(&path).unwrap_or_else(|e| {
        let backup = path.with_extension("broken.json");
        log!(
            "companion file unreadable ({e}); kept as {}",
            backup.display()
        );
        let _ = std::fs::rename(&path, backup);
        CompanionFile::default()
    })
}

fn stamp(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// 用使用者 Windows 音效配置裡的「提醒」（行事曆提醒用的那個）；使用者在系統裡關掉它就不會響。
/// 非同步播放，不會卡住畫面。
fn play_reminder_sound() {
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
    if !unsafe {
        PlaySoundW(
            w!("Notification.Reminder"),
            None,
            SND_ALIAS | SND_ASYNC | SND_NODEFAULT,
        )
    }
    .as_bool()
    {
        log!("reminder sound not played");
    }
}

/// 設定裡開著的功能 → 要載入的模組（也是右鍵選單裡的順序）。
fn enabled_modules(config: &Config) -> Vec<&'static str> {
    let f = config.features;
    [
        (f.reminders, reminder_module::ID),
        (f.window_restore, window_restore::ID),
        (f.focus, focus_module::ID),
        (f.relay, relay_module::ID),
        (f.weather, weather_module::ID),
        (f.workspaces, workspace_module::ID),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .map(|(_, id)| id)
    .collect()
}

fn make_module(id: &str, config: &Config) -> Box<dyn crate::modules::Module> {
    match id {
        reminder_module::ID => Box::new(ReminderModule::new(reminder_module::Paths {
            reminders: paths::reminders_file(),
            state: paths::reminder_state_file(),
            holiday_cache: paths::holiday_cache_dir(),
        })),
        window_restore::ID => Box::new(WindowRestore::new(paths::window_layout_file())),
        // 關掉柚伴再打開：還沒結束的那一段接著倒數（關著的時候已經過了就不接）。
        focus_module::ID => Box::new(FocusModule::resume(FocusStatus::load(
            &paths::focus_status_file(),
            local_now(),
        ))),
        relay_module::ID => Box::new(RelayModule::new(
            paths::relay_state_file(),
            paths::relay_log_file(),
        )),
        weather_module::ID => Box::new(WeatherModule::new(
            weather_module::Paths {
                state: paths::weather_state_file(),
                cache: paths::weather_cache_file(),
                holiday_cache: paths::holiday_cache_dir(),
                reminders: paths::reminders_file(),
            },
            config,
            local_now(),
        )),
        workspace_module::ID => Box::new(WorkspaceModule::new(workspace_module::Paths {
            list: paths::workspaces_file(),
            state: paths::workspace_state_file(),
            capture: paths::workspace_capture_file(),
        })),
        _ => unreachable!("unknown module {id}"),
    }
}

fn area_rect(a: Area) -> Rect {
    Rect {
        left: a.left as f32,
        top: a.top as f32,
        right: a.right as f32,
        bottom: a.bottom as f32,
    }
}

/// 設定程式開著就叫它關（跟按它右上角的 ✕ 一樣）。先確認那個視窗真的是設定程式開的：只看標題的話，
/// 剛好同名的別的視窗也會被關掉。
fn close_settings() {
    let Ok(hwnd) =
        (unsafe { FindWindowW(PCWSTR::null(), &HSTRING::from(ipc::settings_window_title())) })
    else {
        return;
    };
    let ours = window_restore::window_exe(hwnd).is_some_and(|exe| {
        Path::new(&exe)
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(paths::SETTINGS_EXE))
    });
    if ours {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

/// 現在的天氣要不要在頭上演：下雨、打雷、下雪，或白天很熱；其他（多雲、晴天不熱）不演。
fn weather_fx(now: &petkit::weather::Hour, clock: chrono::NaiveDateTime) -> Option<WeatherFx> {
    use chrono::Timelike;
    use petkit::weather::{HOT_FROM, SUNNY_HOURS, Sky};
    match now.sky {
        Sky::Thunder => Some(WeatherFx::Storm),
        Sky::Rain => Some(WeatherFx::Rain),
        Sky::Snow => Some(WeatherFx::Snow),
        _ if now.temp >= HOT_FROM && SUNNY_HOURS.contains(&clock.hour()) => Some(WeatherFx::Sun),
        _ => None,
    }
}

/// 現在是吃便當的時間、而且今天還沒吃（`eaten_on` = 上次吃是哪一天）。
fn bento_time(clock: chrono::NaiveDateTime, eaten_on: Option<chrono::NaiveDate>) -> bool {
    use chrono::Timelike;
    (BENTO_FROM..BENTO_UNTIL).contains(&(clock.hour(), clock.minute()))
        && eaten_on != Some(clock.date())
}

fn px_height(config: &Config, dpi: u32) -> f32 {
    config.size_dip as f32 * dpi as f32 / BASE_DPI as f32
}

fn load_config(path: &Path) -> Config {
    match Config::load(path) {
        Ok(c) => c,
        Err(e) => {
            // 壞掉的設定檔先留一份，不要被下一次存檔默默蓋掉。
            let backup = path.with_extension("json.bad");
            let _ = std::fs::rename(path, &backup);
            log!(
                "config unreadable ({e}); moved to {} and using defaults",
                backup.display()
            );
            Config::default()
        }
    }
}

/// 泡泡的尾巴離腳底多高。說話、提醒時會立起來的桌寵（海豚）比站姿高很多，照站姿算會蓋住臉；
/// 比站姿矮的動作（睡覺、坐下）維持站姿高度，泡泡不跟著上下跳。
fn bubble_head_height(base_height: f32, state_height_ratio: f32) -> f32 {
    base_height * state_height_ratio.max(1.0)
}

/// 設定裡的那隻讀不進來，就退回預設那隻（不讓一個壞掉的桌寵包害整個程式開不起來）。
fn load_pack_or_default(pets_dir: &Path, id: &str) -> Result<PetPack> {
    pack::load(&pets_dir.join(id))
        .or_else(|e| {
            log!("pet '{id}' unusable ({e}); falling back to default");
            pack::load(&pets_dir.join(petkit::config::DEFAULT_PET))
        })
        .map_err(|e| Error::new(E_FAIL, e.to_string()))
}

/// `pets/` 裡所有讀得進來的桌寵：(資料夾名, 顯示名稱)。
/// 裝了的一隻桌寵（右鍵選單換桌寵用）。
struct PetChoice {
    id: String,
    name: String,
    /// 站姿的第一張（選單上的小圖）。
    picture: PathBuf,
}

fn list_pets(pets_dir: &Path, config: &Config) -> Vec<PetChoice> {
    let mut out: Vec<PetChoice> = std::fs::read_dir(pets_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let id = e.file_name().to_str()?.to_owned();
            let p = pack::load(&e.path()).ok()?;
            let picture = p
                .states
                .get(states::IDLE)?
                .variants
                .first()?
                .frames
                .first()?
                .clone();
            Some(PetChoice {
                name: config.pet_name(&id, &p.name).to_owned(),
                id,
                picture,
            })
        })
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

fn pet_icon(wic: &Wic, pack: &PetPack, dpi: u32) -> Result<HICON> {
    let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) } as u32;
    wic.make_icon(&pack.states[states::IDLE].variants[0].frames[0], size)
}

fn register_class(name: PCWSTR, proc: WNDPROC, cursor: PCWSTR) -> Result<HINSTANCE> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: proc,
            hInstance: instance,
            hCursor: LoadCursorW(None, cursor)?,
            lpszClassName: name,
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            return Err(Error::from_thread());
        }
        Ok(instance)
    }
}

fn create_layered(class: PCWSTR, title: PCWSTR, instance: HINSTANCE) -> Result<HWND> {
    unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            title,
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance),
            None,
        )
    }
}

fn create_windows() -> Result<Windows> {
    let instance = register_class(pet_class(), Some(pet_proc), IDC_HAND)?;
    register_class(CARD_CLASS, Some(card_proc), IDC_ARROW)?;
    register_class(TOY_CLASS, Some(toy_proc), IDC_HAND)?;
    register_class(GLOW_CLASS, Some(glow_proc), IDC_ARROW)?;
    register_class(AREA_CLASS, Some(area_proc), IDC_CROSS)?;
    register_class(MENU_CLASS, Some(menu_proc), IDC_ARROW)?;
    decide_glue::register()?;
    snip_glue::register()?;
    pin_glue::register()?;
    unsafe {
        TASKBAR_CREATED.store(
            RegisterWindowMessageW(w!("TaskbarCreated")),
            Ordering::Relaxed,
        )
    };
    let pet = create_layered(pet_class(), w!("柚伴"), instance)?;
    let card = create_layered(CARD_CLASS, w!("柚伴提醒"), instance)?;
    let toy = create_layered(TOY_CLASS, w!("柚伴玩具"), instance)?;
    // 牆的紅光：滑鼠點下去要穿過它，點到後面的東西。
    let glow = create_layered(GLOW_CLASS, w!("柚伴牆"), instance)?;
    unsafe {
        SetWindowLongW(
            glow,
            GWL_EXSTYLE,
            GetWindowLongW(glow, GWL_EXSTYLE) | WS_EX_TRANSPARENT.0 as i32,
        );
    }
    // 專注倒數的小膠囊：一樣讓滑鼠點穿過去。
    let countdown = create_layered(GLOW_CLASS, w!("柚伴專注"), instance)?;
    unsafe {
        SetWindowLongW(
            countdown,
            GWL_EXSTYLE,
            GetWindowLongW(countdown, GWL_EXSTYLE) | WS_EX_TRANSPARENT.0 as i32,
        );
    }
    // 飛來的小蟲、點心或球落地的煙、截圖複製好的「已複製」：只是看的，滑鼠點下去穿過它。
    let critter = create_layered(GLOW_CLASS, w!("柚伴小蟲"), instance)?;
    let puff = create_layered(GLOW_CLASS, w!("柚伴落地的煙"), instance)?;
    let copied = create_layered(GLOW_CLASS, w!("柚伴已複製"), instance)?;
    for hwnd in [critter, puff, copied] {
        unsafe {
            SetWindowLongW(
                hwnd,
                GWL_EXSTYLE,
                GetWindowLongW(hwnd, GWL_EXSTYLE) | WS_EX_TRANSPARENT.0 as i32,
            );
        }
    }
    // 設定程式（可能不是系統管理員權限）也要能送指令給以系統管理員權限執行的核心。
    unsafe {
        let _ = ChangeWindowMessageFilterEx(pet, WM_COPYDATA, MSGFLT_ALLOW, None);
        let _ = ChangeWindowMessageFilterEx(pet, ipc::WM_COMMANDS_DONE, MSGFLT_ALLOW, None);
        // 檔案總管重開時的廣播也一樣：收不到的話托盤圖示從此不見。
        let _ = ChangeWindowMessageFilterEx(
            pet,
            TASKBAR_CREATED.load(Ordering::Relaxed),
            MSGFLT_ALLOW,
            None,
        );
    }
    Ok(Windows {
        pet,
        card,
        toy,
        glow,
        countdown,
        critter,
        puff,
        copied,
    })
}

struct Windows {
    pet: HWND,
    card: HWND,
    toy: HWND,
    glow: HWND,
    countdown: HWND,
    critter: HWND,
    puff: HWND,
    copied: HWND,
}

extern "system" fn glow_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

extern "system" fn area_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let (x, y) = client_xy(lparam);
    let (x, y) = (x as i32, y as i32);
    let input = match msg {
        WM_LBUTTONDOWN => Some(AreaInput::Down(x, y)),
        WM_MOUSEMOVE => Some(AreaInput::Move(x, y)),
        WM_LBUTTONUP => Some(AreaInput::Up(x, y)),
        WM_RBUTTONUP => Some(AreaInput::Cancel),
        WM_KEYDOWN if wparam.0 == VK_ESCAPE.0 as usize => Some(AreaInput::Cancel),
        _ => None,
    };
    match input {
        Some(i) => {
            push(Event::Area(i));
            LRESULT(0)
        }
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

extern "system" fn menu_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let (x, y) = client_xy(lparam);
    let input = match msg {
        WM_MOUSEMOVE => {
            // 要求滑鼠離開時通知（WM_MOUSELEAVE），反白才會跟著拿掉。
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut track);
            }
            Some(MenuInput::Move(x, y))
        }
        WM_MOUSELEAVE => Some(MenuInput::Leave),
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => Some(MenuInput::Down(x, y)),
        WM_LBUTTONUP | WM_RBUTTONUP => Some(MenuInput::Up(x, y)),
        WM_KEYDOWN => Some(MenuInput::Key(wparam.0 as u16)),
        WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => Some(MenuInput::Deactivate),
        _ => None,
    };
    if let Some(i) = input {
        push(Event::MenuInput(hwnd.0 as isize, i));
    }
    // 第二層（WS_EX_NOACTIVATE）被點時光靠樣式擋不住：同一個執行緒裡它照樣會被啟用，
    // 第一層就收到「失去焦點」而整個選單收掉，放開滑鼠時已經沒有選單可點。
    let no_activate = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_NOACTIVATE.0 != 0;
    if msg == WM_MOUSEACTIVATE && no_activate {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if msg == WM_SETCURSOR && OVER_MENU_ITEM.get() {
        unsafe {
            if let Ok(c) = LoadCursorW(None, IDC_HAND) {
                SetCursor(Some(c));
            }
        }
        return LRESULT(1);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

extern "system" fn toy_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_LBUTTONDOWN => {
                SetCapture(hwnd);
                push(Event::ToyDown);
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                push(Event::ToyRemove);
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                push(Event::ToyUp);
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

extern "system" fn pet_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_LBUTTONDOWN => {
                SetCapture(hwnd);
                push(Event::PointerDown);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                push(if GetCapture() == hwnd {
                    Event::PointerMove
                } else {
                    Event::Hover
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                push(Event::PointerUp);
                LRESULT(0)
            }
            // 拖到一半被別的視窗搶走滑鼠（例如跳出 UAC），當作放開。
            WM_CAPTURECHANGED => {
                push(Event::PointerUp);
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                push(Event::Menu);
                LRESULT(0)
            }
            WM_HOTKEY => {
                push(Event::Hotkey(wparam.0 as i32));
                LRESULT(0)
            }
            WM_WTSSESSION_CHANGE => {
                if wparam.0 as u32 == WTS_SESSION_LOCK {
                    push(Event::SessionLocked);
                }
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            tray::WM_TRAY => {
                if matches!(lparam.0 as u32, WM_LBUTTONUP | WM_RBUTTONUP) {
                    push(Event::Menu);
                }
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                push(Event::DisplayChanged);
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_SETTINGCHANGE => {
                push(Event::SettingChanged);
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_HOLIDAYS_UPDATED => {
                push(Event::HolidaysUpdated);
                LRESULT(0)
            }
            WM_WEATHER_UPDATED => {
                push(Event::WeatherUpdated);
                LRESULT(0)
            }
            WM_UPDATE_READY => {
                push(Event::UpdateReady);
                LRESULT(0)
            }
            WM_PET_DOWNLOADED => {
                push(Event::PetDownloaded);
                LRESULT(0)
            }
            eat_glue::WM_EAT_UPDATE => {
                push(Event::EatUpdate);
                LRESULT(0)
            }
            // 柚伴是系統管理員身分時只收得到舊式拖放（`eat_drop`）。
            WM_DROPFILES => {
                push(Event::Dropped(crate::eat_drop::dropped_files(wparam.0)));
                LRESULT(0)
            }
            // 回這個指令的號碼；送的一方再用 WM_COMMANDS_DONE 問到做完為止。
            WM_COPYDATA => {
                let data = &*(lparam.0 as *const COPYDATASTRUCT);
                let seq = COMMANDS_RECEIVED.get() + 1;
                COMMANDS_RECEIVED.set(seq);
                if data.lpData.is_null() {
                    COMMANDS_DONE.set(seq);
                } else {
                    let bytes =
                        std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize);
                    push(Event::Command(
                        seq,
                        String::from_utf8_lossy(bytes).into_owned(),
                    ));
                }
                LRESULT(seq as isize)
            }
            ipc::WM_COMMANDS_DONE => LRESULT(COMMANDS_DONE.get() as isize),
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
                push(Event::TaskbarCreated);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn client_xy(lparam: LPARAM) -> (f32, f32) {
    let x = (lparam.0 & 0xFFFF) as u16 as i16;
    let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16;
    (x as f32, y as f32)
}

extern "system" fn card_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEMOVE => {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut track);
                let (x, y) = client_xy(lparam);
                push(Event::Card(Pointer::Move, x, y));
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let (x, y) = client_xy(lparam);
                push(Event::Card(Pointer::Down, x, y));
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = client_xy(lparam);
                push(Event::Card(Pointer::Up, x, y));
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                push(Event::Card(Pointer::Leave, 0.0, 0.0));
                LRESULT(0)
            }
            // 滾輪的座標是螢幕座標，要換成視窗裡的。
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as u16 as i16;
                let (x, y) = client_xy(lparam);
                let mut p = POINT {
                    x: x as i32,
                    y: y as i32,
                };
                let _ = ScreenToClient(hwnd, &mut p);
                push(Event::Card(Pointer::Wheel(delta), p.x as f32, p.y as f32));
                LRESULT(0)
            }
            WM_SETCURSOR if OVER_BUTTON.get() => {
                if let Ok(c) = LoadCursorW(None, IDC_HAND) {
                    SetCursor(Some(c));
                }
                LRESULT(1)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

pub fn window_size(s: &SpriteSet) -> (i32, i32) {
    // 爬牆時桌寵橫躺在牆線的一側，視窗半寬至少要一個身高多一點。
    let w = (s.max_width + s.max_height * WINDOW_WIDTH_PER_HEIGHT)
        .max(s.max_height * CLIMB_MIN_WIDTH_PER_HEIGHT)
        .ceil() as i32;
    let h = (s.max_height * WINDOW_HEIGHT_PER_HEIGHT + FOOT_PAD).ceil() as i32;
    (w, h)
}

/// 腳底在視窗裡的位置。
pub fn anchor((w, h): (i32, i32)) -> Vector2 {
    Vector2 {
        X: w as f32 / 2.0,
        Y: h as f32 - FOOT_PAD,
    }
}

fn monitor_at(x: f32, y: f32) -> HMONITOR {
    // 腳底在地面那條線上，往上一點才會落在螢幕裡。
    unsafe {
        MonitorFromPoint(
            POINT {
                x: x as i32,
                y: y as i32 - 1,
            },
            MONITOR_DEFAULTTONEAREST,
        )
    }
}

fn work_area(monitor: HMONITOR) -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GetMonitorInfoW(monitor, &mut info);
    }
    info.rcWork
}

fn monitor_dpi(monitor: HMONITOR) -> u32 {
    let (mut x, mut y) = (BASE_DPI, BASE_DPI);
    unsafe {
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    x
}

/// 測試用：設了就當作使用者一直在電腦前（不睡著、照常講話、提示框照常倒數），
/// 實測時不用一直動滑鼠，也不用去改設定檔裡的 `sleepAfterSecs`。
const USER_PRESENT_VAR: &str = "YOUBAN_DESKTOP_PET_USER_PRESENT";

fn idle_input_secs() -> f32 {
    static PRESENT: LazyLock<bool> =
        LazyLock::new(|| std::env::var_os(USER_PRESENT_VAR).is_some_and(|v| !v.is_empty()));
    if *PRESENT {
        return 0.0;
    }
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    unsafe {
        if !GetLastInputInfo(&mut info).as_bool() {
            return 0.0;
        }
        GetTickCount().wrapping_sub(info.dwTime) as f32 / 1000.0
    }
}

fn cursor() -> (f32, f32) {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    (pt.x as f32, pt.y as f32)
}

fn local_now() -> chrono::NaiveDateTime {
    chrono::Local::now().naive_local()
}

/// 右鍵選單「不擋路」那一層：隱藏、滑鼠穿透（開著打勾）；透明度、活潑程度各一行小按鈕（現在這檔帶主題色）。
pub(crate) fn unblock_entries(config: &Config) -> Vec<Entry> {
    let choice = |id: u32, label: &str, checked: bool| {
        Entry::Item(Item {
            id,
            label: label.into(),
            icon: None,
            picture: None,
            checked,
            children: Vec::new(),
            beside: true,
            key: None,
        })
    };
    let mut entries = vec![
        // 藏起來之後桌寵身上點不到選單了，先講好去哪叫回來。
        Item::keyed(
            MENU_HIDE_PET,
            "隱藏桌寵",
            Icon::EyeOff,
            Some(SHOW_PET_HINT.into()),
        ),
        Entry::Item(Item {
            id: MENU_CLICK_THROUGH,
            label: CLICK_THROUGH_LABEL.into(),
            icon: Some(Icon::ClickThrough),
            picture: None,
            checked: config.click_through,
            children: Vec::new(),
            beside: false,
            // 開著時多半是按住 Ctrl 點進來的，關著時也先講：打開之後就點不到牠了。
            key: Some(CLICK_THROUGH_HINT.into()),
        }),
        Entry::Label {
            text: OPACITY_LABEL.into(),
            icon: Icon::Droplet,
        },
    ];
    entries.extend(
        PET_OPACITY_CHOICES
            .iter()
            .enumerate()
            .map(|(i, &(percent, label))| {
                choice(
                    MENU_OPACITY_BASE + i as u32,
                    label,
                    percent == config.pet_opacity,
                )
            }),
    );
    // 「安靜」是待在原地，也是不擋路的一種。
    entries.push(Entry::Label {
        text: ACTIVITY_LABEL.into(),
        icon: Icon::PawPrint,
    });
    entries.extend(
        Activity::CHOICES
            .iter()
            .enumerate()
            .map(|(i, &(activity, label))| {
                choice(
                    MENU_ACTIVITY_BASE + i as u32,
                    label,
                    activity == config.activity,
                )
            }),
    );
    entries
}

impl App {
    fn run_loop(&mut self) -> Result<()> {
        let timer = unsafe {
            CreateWaitableTimerExW(
                None,
                PCWSTR::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )?
        };
        let result = self.pump(timer);
        unsafe {
            let _ = CloseHandle(timer);
        }
        result
    }

    fn pump(&mut self, timer: HANDLE) -> Result<()> {
        loop {
            let due = -((HUNDRED_NS_PER_SEC / self.desired_fps() as f32) as i64);
            unsafe { SetWaitableTimer(timer, &due, 0, None, None, false)? };
            loop {
                // 滑鼠穿透時要看 Ctrl 有沒有按著：睡著時一秒才畫一兩格，等下一格才看會慢半拍。
                let wait = if self.config.click_through {
                    CTRL_POLL_MS
                } else {
                    INFINITE
                };
                let woke = unsafe {
                    MsgWaitForMultipleObjectsEx(
                        Some(&[timer]),
                        wait,
                        QS_ALLINPUT,
                        MWMO_INPUTAVAILABLE,
                    )
                };
                let mut msg = MSG::default();
                while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                    if msg.message == WM_QUIT {
                        return Ok(());
                    }
                    unsafe {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                if !self.redraw.pending() {
                    let handled = self.handle_events();
                    self.check_drawn(handled)?;
                }
                if !self.redraw.pending() {
                    self.sync_pet_through();
                }
                if woke == WAIT_OBJECT_0 {
                    break;
                }
            }
            if self.canvases_ready()? {
                let ticked = self.tick();
                if ticked.is_ok() {
                    self.redraw.drew();
                }
                self.check_drawn(ticked)?;
            }
        }
    }

    fn handle_events(&mut self) -> Result<()> {
        let events = EVENTS.with_borrow_mut(std::mem::take);
        for event in events {
            let now = self.now();
            let env = self.env();
            // 選單開著時去抓桌寵或玩具，選單就收起來（它們的視窗不搶焦點，選單不會自己發現）。
            if matches!(event, Event::PointerDown | Event::ToyDown) {
                self.menu = None;
            }
            match event {
                Event::PointerDown => {
                    let (x, y) = cursor();
                    self.pet.input(Input::PointerDown { x, y }, now, &env);
                }
                Event::PointerMove => {
                    let (x, y) = cursor();
                    self.pet.input(Input::PointerMove { x, y }, now, &env);
                }
                Event::PointerUp => {
                    self.pet.input(Input::PointerUp, now, &env);
                }
                Event::Hover => {
                    let (x, _) = cursor();
                    self.pet.input(Input::Hover { x }, now, &env);
                }
                Event::Menu => self.open_menu()?,
                Event::MenuInput(hwnd, input) => self.menu_input(HWND(hwnd as _), input)?,
                Event::TaskbarCreated => self.tray.add(),
                Event::DisplayChanged => self.broadcast(&ModuleEvent::DisplayChanged),
                Event::HolidaysUpdated => {
                    self.day_info = None;
                    self.broadcast(&ModuleEvent::HolidaysUpdated);
                }
                Event::WeatherUpdated => {
                    self.weather_fetching = false;
                    self.weather = petkit::weather::Cache::load(&paths::weather_cache_file());
                    self.broadcast(&ModuleEvent::WeatherUpdated);
                }
                Event::UpdateReady => self.update_ready = true,
                Event::DropHover(on) => self.drop_hover = on,
                Event::Dropped(paths) => self.eat_dropped(paths),
                Event::EatUpdate => self.eat_update(),
                // 還沒下載的那隻換上去；用著舊圖的那隻換成新圖（同一隻也重新載入）。
                Event::PetDownloaded => {
                    let id = self.config.pet.clone();
                    if !pet_download::needs_download(&self.pets_dir.join(&id)) {
                        self.begin_switch(id, false);
                    }
                }
                Event::SettingChanged => self.refresh_palette(),
                Event::Command(seq, text) => {
                    let result = self.command(&text);
                    COMMANDS_DONE.set(seq);
                    result?
                }
                Event::Area(input) => self.area_input(input)?,
                Event::Snip(input) => self.snip_input(input)?,
                Event::Hotkey(id) => self.hotkey(id),
                Event::SessionLocked => self.clicker.stop(),
                Event::Pin(hwnd, input) => self.pin_input(hwnd, input)?,
                Event::ToyDown => self.toy_press = Some(cursor()),
                Event::ToyUp => {
                    let pressed = self.toy_press.take().is_some();
                    let jitter = self.rand01() * 2.0 - 1.0;
                    let s = self.dpi_scale();
                    if let Some(slot) = self.toy.as_mut() {
                        if slot.toy.is_held() {
                            slot.toy.release(s);
                        } else if pressed {
                            slot.toy.poke(jitter, s);
                        }
                        slot.touched = now;
                    }
                }
                Event::ToyRemove => {
                    self.toy_press = None;
                    if let Some(slot) = self.toy.as_mut() {
                        slot.fading.get_or_insert(now);
                    }
                }
                Event::Note(input) => self.note_input(input),
                Event::Paper(input) => self.paper_input(input),
                Event::Card(kind, x, y) => {
                    let press = self.bubble.pointer(kind, x, y);
                    OVER_BUTTON.set(self.bubble.is_over_button(x, y));
                    if let Some(press) = press {
                        self.card_press(press);
                    }
                }
            }
        }
        Ok(())
    }

    fn broadcast(&mut self, event: &ModuleEvent) {
        let mut out = Vec::new();
        self.modules
            .broadcast(event, local_now(), &self.config, &mut out);
        self.apply(out);
    }

    /// 處理模組丟出來的請求。
    fn apply(&mut self, requests: Vec<(&'static str, Request)>) {
        for (owner, request) in requests {
            match request {
                Request::Card { key, card, show } => self.enqueue_with(owner, key, card, show),
                Request::Withdraw { key } => self.cards.withdraw(owner, &key),
                Request::OpenSettings { page } => self.open_settings(Some(page)),
                Request::FetchWeather => {
                    if !self.weather_fetching {
                        self.weather_fetching = weather_sync::spawn(
                            self.config.weather_town.clone(),
                            self.config.weather_source,
                            paths::weather_cache_file(),
                            self.hwnd,
                        );
                    }
                }
                Request::Say { text } => {
                    let now = self.now();
                    let ctx = self.talk_ctx(now);
                    if ctx.can_speak && !ctx.asleep {
                        // 功能自己找話講（例如記住新視窗）；專注自己的台詞是在回應「開始專注」。
                        self.say(
                            Say {
                                text,
                                emote: None,
                                secs: MODULE_SAY_SECS,
                                reply: owner == focus_module::ID,
                            },
                            now,
                        );
                    }
                }
            }
        }
        self.write_focus_status();
    }

    /// 專注開始、換段、停止時寫一份給設定程式（設定的專注頁顯示「停止專注」用）。
    /// 每次模組有動靜都會經過 `apply`，在這裡比對就不會漏掉哪個入口。
    fn write_focus_status(&mut self) {
        let status = self.modules.session(local_now()).map(|s| FocusStatus {
            focusing: s.focusing,
            until: s.until,
            round: s.round,
            since: s.since,
        });
        if self.focus_written == Some(status) {
            return;
        }
        let path = paths::focus_status_file();
        let written = match status {
            Some(s) => s.save(&path),
            None => FocusStatus::clear(&path),
        };
        if let Err(e) = written {
            log!("focus status: {e}");
        }
        self.focus_written = Some(status);
    }

    fn enqueue(&mut self, owner: &'static str, key: String, card: Card) {
        let show = Showing::of(&card);
        self.enqueue_with(owner, key, card, show);
    }

    /// 使用者剛做的事的結果：插隊馬上顯示（`Showing::reply`）。
    fn enqueue_reply(&mut self, owner: &'static str, key: String, card: Card) {
        let show = Showing {
            reply: true,
            ..Showing::of(&card)
        };
        self.enqueue_with(owner, key, card, show);
    }

    fn enqueue_with(&mut self, owner: &'static str, key: String, card: Card, show: Showing) {
        let chimes = matches!(
            card,
            Card::Confirm { .. }
                | Card::Notice { .. }
                | Card::NoticeList { .. }
                | Card::Missed { .. }
        );
        if self.cards.push_with(owner, key, card, show) && chimes {
            self.chime_due = true;
        }
    }

    /// 框上按了什麼。
    fn card_press(&mut self, press: Press) {
        match press {
            Press::Front(action) => {
                if self.cards.front().is_none() && self.speech.is_some() {
                    self.speech = None;
                    self.pet.stop_talking(self.now());
                    return;
                }
                let Some(front) = self.cards.front_mut() else {
                    return;
                };
                if action.is_snooze_menu() {
                    if let Card::Confirm { snooze_open, .. } = &mut front.card {
                        *snooze_open = action == CardAction::OpenSnooze;
                    }
                    return;
                }
                let seq = front.seq;
                self.finish_card(seq, action);
            }
            // 上面那區的 ✕：併成清單的那幾則一起收掉。
            Press::Top(action) => {
                let seqs: Vec<u64> = self.cards.top_items().iter().map(|q| q.seq).collect();
                for seq in seqs {
                    self.finish_card(seq, action);
                }
            }
            Press::Toggle => self.cards.expanded = !self.cards.expanded,
            Press::Pick(i) => {
                if let Some(seq) = self.cards.behind().get(i).map(|q| q.seq) {
                    self.cards.pick(seq);
                }
            }
            Press::Done(i) => {
                if let Some(seq) = self.cards.behind().get(i).map(|q| q.seq) {
                    self.finish_card(seq, CardAction::Done);
                }
            }
            Press::More(More::Expand) => self.cards.top_expanded = true,
            Press::More(More::Reminders) => self.open_settings(Some(SETTINGS_PAGE_REMINDERS)),
            Press::Open { top } => {
                let click = if top {
                    self.top_click()
                } else {
                    self.cards.front().and_then(|q| self.card_click(q))
                };
                match click {
                    Some(CardClick::Settings(page)) => self.open_settings(Some(page)),
                    Some(CardClick::Reveal(path)) => snip_glue::reveal_in_explorer(&path),
                    Some(CardClick::Elevate) => self.relaunch_elevated(),
                    Some(CardClick::Eat(key)) => self.eat_clicked(&key),
                    None => {}
                }
            }
        }
    }

    fn card_click(&self, q: &card_stack::Item) -> Option<CardClick> {
        card_click(q, self.snip_saved.as_deref())
    }

    /// 上面那區點了做什麼：顯示的每一則都是同一個功能、都點得動的才算（混了別的的清單不知道該開哪個）；
    /// 今天、明天的天氣併在一起時開最前面那則講的那天。
    fn top_click(&self) -> Option<CardClick> {
        let items = self.cards.top_items();
        let first = items.first()?;
        let click = self.card_click(first)?;
        items
            .iter()
            .all(|q| q.owner == first.owner && self.card_click(q).is_some())
            .then_some(click)
    }

    /// 某一則按掉了：核心自己的在這裡處理，其他的告訴丟出它的模組。
    fn finish_card(&mut self, seq: u64, action: CardAction) {
        let Some(q) = self.cards.take(seq) else {
            return;
        };
        if q.owner == "core" && q.key == REST_CARD_KEY {
            if let CardAction::Snooze(minutes) = action {
                let every = self.rest_every_secs();
                self.chatter.snooze_rest(self.now(), minutes, every);
            }
            return;
        }
        self.card_closed(&q, action);
    }

    /// 卡片收掉了（按了按鈕，或時間到自己消失）：告訴丟出它的模組。
    fn card_closed(&mut self, q: &card_stack::Item, action: CardAction) {
        if q.owner == crate::eat::ID {
            self.eat_card_closed(&q.key);
            return;
        }
        let mut out = Vec::new();
        self.modules.send(
            q.owner,
            &ModuleEvent::Card {
                key: &q.key,
                action,
            },
            local_now(),
            &self.config,
            &mut out,
        );
        self.apply(out);
    }

    fn command(&mut self, text: &str) -> Result<()> {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
            log!("bad command: {text}");
            return Ok(());
        };
        log!("command: {text}");
        let cmd = v["cmd"].as_str().unwrap_or_default();
        match cmd {
            ipc::CMD_TEST_REMINDER => {
                // 設定裡的「看看樣子」：`style` 跟提醒檔同一組代號，沒給就是確認框。
                let title = v["title"].as_str().unwrap_or("測試提醒").to_owned();
                let time = local_now().format("%H:%M").to_string();
                let icon = Icon::BellRing;
                match serde_json::from_value::<Style>(v["style"].clone()).unwrap_or_default() {
                    Style::Confirm => self.enqueue(
                        "core",
                        "test".into(),
                        Card::Confirm {
                            title,
                            time,
                            snooze_open: false,
                            icon,
                            rain: None,
                        },
                    ),
                    Style::Notice => self.enqueue(
                        "core",
                        "test-notice".into(),
                        Card::Notice {
                            title,
                            time,
                            icon,
                            rain: None,
                        },
                    ),
                }
            }
            ipc::CMD_CARD_ACTION => {
                let action = match v["action"].as_str().unwrap_or_default() {
                    "done" => Some(CardAction::Done),
                    "openSnooze" => Some(CardAction::OpenSnooze),
                    "closeSnooze" => Some(CardAction::CloseSnooze),
                    "dismiss" => Some(CardAction::Dismiss),
                    "snooze" => Some(CardAction::Snooze(v["minutes"].as_u64().unwrap_or(5) as u32)),
                    _ => None,
                };
                // 預設按下面那區最前面那則；`"target": "top"`（或下面沒有框時）按上面那區的。
                let top = v["target"].as_str() == Some("top")
                    || self.cards.front().is_none() && self.cards.top().is_some();
                if let Some(a) = action {
                    self.card_press(if top { Press::Top(a) } else { Press::Front(a) });
                } else if v["action"].as_str() == Some("open") {
                    // 點框本身（`Shown::opens`）。
                    self.card_press(Press::Open { top });
                }
            }
            ipc::CMD_SWITCH_PET => {
                if let Some(id) = v["id"].as_str() {
                    self.begin_switch(id.to_owned(), true);
                }
            }
            ipc::CMD_OPEN_SETTINGS => self.open_settings(v["page"].as_str()),
            ipc::CMD_DUMP_STATUS => self.dump_status(v["path"].as_str()),
            ipc::CMD_SHOT => {
                let path = PathBuf::from(v["path"].as_str().unwrap_or_default());
                let background = v["background"].as_str().and_then(theme::parse_hex);
                match shots::capture(&self.wic, &path, background) {
                    Ok(n) => log!("shot: {n} windows -> {}", path.display()),
                    Err(e) => log!("shot failed: {e}"),
                }
            }
            ipc::CMD_RECORD => {
                let dir = PathBuf::from(v["path"].as_str().unwrap_or_default());
                let secs = v["secs"].as_f64().unwrap_or_default();
                log!("record: {secs}s -> {}", dir.display());
                self.recorder = Some(crate::record::Recorder::start(dir, secs, self.now()));
            }
            ipc::CMD_EAT => {
                let paths: Vec<PathBuf> = v["paths"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|p| p.as_str().map(PathBuf::from))
                    .collect();
                self.eat_dropped(paths);
            }
            ipc::CMD_TOY => self.spawn_toy(v["kind"].as_str() == Some("ball")),
            ipc::CMD_CRITTER => {
                let now = self.now();
                self.remove_critter();
                self.spawn_critter(now);
            }
            ipc::CMD_BOX => {
                let now = self.now();
                self.enter_box(now);
            }
            ipc::CMD_DECIDE
            | ipc::CMD_DECIDE_INPUT
            | ipc::CMD_DECIDE_FORCE
            | ipc::CMD_DECIDE_CHOOSE => self.decide_command(cmd, &v),
            ipc::CMD_CLONES => {
                let now = self.now();
                self.split(now);
            }
            ipc::CMD_BENTO => {
                let now = self.now();
                self.remove_toy();
                self.spawn_bento(now);
            }
            ipc::CMD_PREVIEW_AREA => {
                self.area_preview = None;
                if let Ok(area) = serde_json::from_value::<Area>(v["area"].clone()) {
                    let color = if v["kind"].as_str() == Some(ipc::AREA_ALLOWED) {
                        self.palette.accent
                    } else {
                        self.palette.danger
                    };
                    self.area_preview = Some(AreaPreview::open(
                        &self.gfx,
                        GLOW_CLASS,
                        &area,
                        color.d2d(),
                        self.dpi_scale(),
                        self.now(),
                        v["blink"].as_bool().unwrap_or_default(),
                    )?);
                }
            }
            ipc::CMD_SNIP => self.open_snip(),
            ipc::CMD_PIN => self.pin_file(&v),
            ipc::CMD_MENU_PICK => {
                if let Some(i) = v["pin"].as_u64().and_then(|i| self.pins.get(i as usize)) {
                    self.menu_pin = Some(i.hwnd().0 as isize);
                }
                if let Some(id) = v["id"].as_u64() {
                    self.menu_pick(id as u32);
                }
                self.menu_pin = None;
            }
            ipc::CMD_DRAW_AREA => {
                let kind = if v["kind"].as_str() == Some(ipc::AREA_ALLOWED) {
                    AreaKind::Allowed
                } else {
                    AreaKind::Forbidden
                };
                self.open_area_editor(kind)?;
            }
            ipc::CMD_PET_HIDDEN => self.set_user_hidden(v["hidden"].as_bool().unwrap_or(true)),
            ipc::CMD_SAY => {
                let text = v["text"].as_str().unwrap_or("測試講話").to_owned();
                let secs = v["secs"].as_f64().unwrap_or(4.0) as f32;
                self.say(
                    Say {
                        text,
                        emote: None,
                        secs,
                        reply: true,
                    },
                    self.now(),
                );
            }
            ipc::CMD_DEMO => self.run_demo(v["name"].as_str(), v["variant"].as_str()),
            // 自動測試用：把桌寵拎到 (x, y) 放手（跟真的用滑鼠拖一樣走拖曳流程）。
            ipc::CMD_DROP => {
                if let (Some(x), Some(y)) = (v["x"].as_f64(), v["y"].as_f64()) {
                    let (now, env) = (self.now(), self.env());
                    let (px, py) = (self.pet.x, self.pet.y - self.sprites.base_height / 2.0);
                    self.pet
                        .input(Input::PointerDown { x: px, y: py }, now, &env);
                    self.pet.input(
                        Input::PointerMove {
                            x: x as f32,
                            y: y as f32 - self.sprites.base_height / 2.0,
                        },
                        now,
                        &env,
                    );
                    self.pet.input(Input::PointerUp, now, &env);
                }
            }
            ipc::CMD_TEST_MEMORY_ALERT => {
                const MB: usize = 1024 * 1024;
                let samples: Vec<usize> = (0..memwatch::TREND_SAMPLES)
                    .map(|i| 15 * MB + i * 20 * MB / memwatch::TREND_SAMPLES)
                    .collect();
                self.memory_alert(&memwatch::Leak {
                    from_bytes: samples[0],
                    to_bytes: samples[samples.len() - 1],
                    samples,
                });
            }
            ipc::CMD_TEST_DRAW_FAULT => {
                self.draw_fault_until = Some(self.now() + v["secs"].as_f64().unwrap_or(0.0));
            }
            ipc::CMD_WEATHER_EFFECT => {
                let fx = match v["sky"].as_str() {
                    Some("rain") => WeatherFx::Rain,
                    Some("thunder") => WeatherFx::Storm,
                    Some("snow") => WeatherFx::Snow,
                    _ => WeatherFx::Sun,
                };
                self.show_weather_fx(fx, self.now());
            }
            ipc::CMD_QUIT => self.exit(),
            ipc::CMD_CHECK_UPDATE => self.check_update_now(),
            ipc::CMD_APPLY_UPDATE => self.leave_for_update(self.now()),
            _ => self.broadcast(&ModuleEvent::Command(&v)),
        }
        Ok(())
    }

    /// 寫到 `path`（`--status` 給的），沒給就是 `paths::status_file`。
    fn dump_status(&self, path: Option<&str>) {
        let path = path.map_or_else(paths::status_file, PathBuf::from);
        if let Err(e) = write_atomic(&path, self.status().to_string().as_bytes()) {
            log!("write status failed: {e}");
        }
    }

    /// 記憶體一路往上漲：存一份診斷檔（當下狀態＋這一天的記憶體曲線），再冒泡告訴使用者。
    fn memory_alert(&mut self, leak: &memwatch::Leak) {
        const MB: f64 = 1024.0 * 1024.0;
        log!(
            "memory kept rising: {:.1}MB -> {:.1}MB",
            leak.from_bytes as f64 / MB,
            leak.to_bytes as f64 / MB
        );
        let unix = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let path = paths::logs_dir().join(format!("diagnostic-{unix}.json"));
        let report = serde_json::json!({ "status": self.status(), "fromBytes": leak.from_bytes, "toBytes": leak.to_bytes, "samples": leak.samples });
        if let Err(e) = write_atomic(&path, report.to_string().as_bytes()) {
            log!("write diagnostic failed: {e}");
        }
        let detail = format!(
            "一天內從 {:.0}MB 漲到 {:.0}MB。重新開啟柚伴就會恢復",
            leak.from_bytes as f64 / MB,
            leak.to_bytes as f64 / MB
        );
        self.enqueue(
            "core",
            "memory".into(),
            Card::warning("柚伴的記憶體一直在增加", Some(detail)),
        );
    }

    fn status(&self) -> serde_json::Value {
        let mem = memwatch::sample();
        serde_json::json!({
            "pet": self.pack.id,
            "state": self.pet.state(),
            "x": self.pet.x,
            "y": self.pet.y,
            "card": self.cards.front().map(|q| format!("{}:{}:{:?}", q.owner, q.key, q.card)),
            // 上面那區畫出來的樣子（好幾則提示框會併成提示清單），前面是最早那則的功能與代號。
            "topCard": self.cards.top().zip(self.cards.top_card()).map(|(q, card)| format!("{}:{}:{:?}", q.owner, q.key, card)),
            "behind": self.cards.behind().len(),
            "speech": self.speech.as_ref().map(|s| s.text.clone()),
            "overhead": format!("{:?}", self.overhead()),
            "days": self.companions.days(&self.pack.id),
            "decide": self.decide.as_ref().map(DecideSlot::status),
            "toy": self.toy.as_ref().map(|t| serde_json::json!({ "kind": format!("{:?}", t.toy.kind), "x": t.toy.x, "y": t.toy.y, "resting": t.toy.resting, "kicks": t.toy.kicks })),
            "critter": self.critter.as_ref().map(|c| serde_json::json!({ "kind": c.kind, "x": c.x, "y": c.y, "visiting": c.visiting() })),
            "queued": self.cards.len(),
            "platforms": self.platforms.iter().map(|p| [p.left, p.right, p.y]).collect::<Vec<_>>(),
            "hidden": self.hidden,
            "userHidden": self.user_hidden,
            // 滑鼠鍵盤多久沒動：牠睡著、不講話、提示框停住倒數都看這個。
            "idleSecs": idle_input_secs(),
            // log、狀態放在哪（開在測試用的資料夾時不是平常那個）。
            "dataDir": paths::local_dir(),
            // 看得到的視窗在哪，由上往下排（`--shot` 合成的就是這幾個）。
            "windows": shots::windows_json(),
            "focus": self.modules.session(local_now()).map(|s| serde_json::json!({ "focusing": s.focusing, "secsLeft": s.secs_left })),
            "modules": self.modules.ids(),
            "eat": self.eat.status(),
            "privateBytes": mem.private_bytes,
            "workingSet": mem.working_set,
        })
    }

    /// 右鍵選單：標題是名字和陪伴天數，底下桌寵自己的一組，分隔線後是開著的功能（沒有各功能的小標題，
    /// 選單才不會長到一個螢幕放不下），最後是設定與結束。
    fn menu_entries(&self, pets: &[PetChoice]) -> Vec<Entry> {
        let name = self.config.given_name(&self.pack.id).unwrap_or("桌寵");
        let mut entries = vec![Entry::Header(match self.companions.days(&self.pack.id) {
            0 => name.to_string(),
            days => format!("{name}・陪你第 {days} 天"),
        })];
        let mut choices: Vec<Entry> = pets
            .iter()
            .enumerate()
            .map(|(i, p)| {
                Entry::Item(Item {
                    id: MENU_PET_BASE + i as u32,
                    label: p.name.clone(),
                    icon: None,
                    picture: Some(p.picture.clone()),
                    checked: p.id == self.pack.id,
                    children: Vec::new(),
                    beside: false,
                    key: None,
                })
            })
            .collect();
        choices.push(Entry::Separator);
        choices.push(Item::entry(MENU_PET_SETTINGS, "桌寵設定…", Icon::Settings));
        entries.push(Entry::Item(Item {
            id: MENU_SWITCH_PET,
            label: "換一隻桌寵".into(),
            icon: Some(Icon::PawPrint),
            picture: None,
            checked: false,
            children: choices,
            beside: false,
            key: None,
        }));
        // 隱藏／顯示是同一個開關，兩種狀態都在標題下第一格（藏著時選單從托盤打開，要一眼找到）。
        // 沒藏著時放在「不擋路」那一層，跟穿透、透明度一起（名稱同設定頁那一段）。
        // 藏著時點心和球沒有桌寵接，不放。
        entries.insert(
            1,
            if self.user_hidden {
                Item::entry(MENU_SHOW_PET, "顯示桌寵", Icon::Eye)
            } else {
                Entry::Item(Item {
                    id: MENU_UNBLOCK,
                    label: UNBLOCK_TITLE.into(),
                    icon: Some(Icon::EyeOff),
                    picture: None,
                    checked: false,
                    children: unblock_entries(&self.config),
                    beside: false,
                    key: None,
                })
            },
        );
        // 「截圖｜立即｜3 秒後」：點名稱打開設定頁，跟天氣、視窗歸位那幾行一樣。
        let snip_row = [
            Item::keyed(
                MENU_SNIP_SETTINGS,
                "截圖",
                Icon::Screenshot,
                self.config.snip_key.map(|k| k.to_string()),
            ),
            Item::beside(MENU_SNIP, "立即", Some(Icon::Screenshot)),
            Item::beside(
                MENU_SNIP_LATER,
                format!("{SNIP_DELAY_SECS} 秒後"),
                Some(Icon::Clock),
            ),
        ];
        let after_snip = if self.config.features.snip {
            entries.splice(2..2, snip_row);
            5
        } else {
            2
        };
        // 釘圖全部藏著時：快捷鍵沒設或忘了是哪個，從這裡也叫得回來。
        // 截圖關掉時也留著：藏起釘圖的快捷鍵跟著放掉了，只剩這裡叫得回來。
        let hidden = self.hidden_pins();
        if hidden > 0 {
            entries.insert(
                after_snip,
                Item::keyed(
                    MENU_SHOW_PINS,
                    format!("叫回釘圖（{hidden} 張）"),
                    Icon::Eye,
                    self.live_hotkey(self.config.pins_hide_key)
                        .map(|k| k.to_string()),
                ),
            );
        }
        let through = self.pins.iter().filter(|p| p.is_through()).count();
        if through > 0 {
            entries.insert(
                after_snip + usize::from(hidden > 0),
                Item::entry(
                    MENU_PINS_CLICKABLE,
                    format!("讓釘圖可以點（{through} 張）"),
                    Icon::ClickThrough,
                ),
            );
        }
        if !self.user_hidden {
            entries.push(Entry::Item(Item {
                id: MENU_PLAY,
                label: "互動".into(),
                icon: Some(Icon::Yarn),
                picture: None,
                checked: false,
                children: vec![
                    Item::entry(MENU_DECIDE, "幫我決定…", Icon::Dice),
                    Item::entry(MENU_FEED, "餵點心", Icon::Cookie),
                    Item::entry(MENU_BALL, "丟球", Icon::Ball),
                ],
                beside: false,
                key: None,
            }));
        }
        let mut features = Vec::new();
        for group in self.modules.menu(local_now(), &self.config) {
            if group.module == reminder_module::ID {
                features.push(Item::entry(MENU_REMINDERS, "提醒", Icon::Bell));
                features.push(Item::beside(MENU_ADD_REMINDER, "新增", Some(Icon::Plus)));
            }
            if group.module == relay_module::ID {
                let unread = RelayLog::load(&paths::relay_log_file()).map_or(0, |l| l.unread());
                let label = match unread {
                    0 => "傳話紀錄".to_string(),
                    n => format!("傳話紀錄（{n}）"),
                };
                features.push(Item::entry(MENU_RELAY_LOG, label, Icon::History));
            }
            for row in group.rows {
                match row {
                    MenuRow::One((id, label, icon)) => features.push(Item::entry(id, label, icon)),
                    MenuRow::Choices {
                        item: (id, label, icon),
                        choices,
                    } => {
                        features.push(Item::entry(id, label, icon));
                        features.extend(
                            choices
                                .into_iter()
                                .map(|(id, l, icon)| Item::beside(id, l, icon)),
                        );
                    }
                    MenuRow::Sub {
                        item: (id, label, icon),
                        children,
                    } => features.push(Entry::Item(Item {
                        id,
                        label,
                        icon: Some(icon),
                        picture: None,
                        checked: false,
                        children: children
                            .into_iter()
                            .map(|c| match c {
                                Some(SubItem {
                                    item: (id, l, i),
                                    note,
                                }) => Item::keyed(id, l, i, note),
                                None => Entry::Separator,
                            })
                            .collect(),
                        beside: false,
                        key: None,
                    })),
                }
            }
        }
        if !features.is_empty() {
            entries.push(Entry::Separator);
            entries.extend(features);
        }
        entries.push(Entry::Separator);
        entries.push(Item::entry(
            MENU_SETTINGS,
            paths::mark_dev_build("設定…"),
            Icon::Settings,
        ));
        entries.push(Item::entry(MENU_EXIT, "結束", Icon::Power));
        entries
    }

    fn open_menu(&mut self) -> Result<()> {
        self.menu = None;
        self.menu_pin = None;
        let pets = list_pets(&self.pets_dir, &self.config);
        let entries = self.menu_entries(&pets);
        self.menu_pets = pets;
        let (x, y) = cursor();
        let s = monitor_dpi(monitor_at(x, y + 1.0)) as f32 / BASE_DPI as f32;
        self.menu = Some(PopupMenu::open(
            &self.gfx,
            &self.wic,
            MENU_CLASS,
            entries,
            self.palette,
            s,
        )?);
        Ok(())
    }

    fn menu_input(&mut self, hwnd: HWND, input: MenuInput) -> Result<()> {
        let now = self.now();
        let Some(menu) = self.menu.as_mut() else {
            return Ok(());
        };
        let outcome = menu.input(hwnd, input, now)?;
        // 按下、放開時滑鼠還在同一格上，游標不動；收掉或移出去才換回箭頭。
        match input {
            MenuInput::Move(x, y) => OVER_MENU_ITEM.set(menu.is_clickable(hwnd, x, y)),
            MenuInput::Leave | MenuInput::Deactivate => OVER_MENU_ITEM.set(false),
            _ => {}
        }
        if outcome.is_some() {
            OVER_MENU_ITEM.set(false);
        }
        match outcome {
            Some(MenuOutcome::Pick(id)) => {
                self.menu = None;
                self.menu_pick(id);
            }
            Some(MenuOutcome::Close) => {
                self.menu = None;
                self.menu_pin = None;
            }
            None => {}
        }
        Ok(())
    }

    /// 「不擋路」裡改了設定：存回設定檔（設定頁看得到同一個值）。
    fn save_unblock(&mut self) {
        let path = paths::config_file();
        if let Err(e) = self.config.save(&path) {
            log!("save config failed: {e}");
        }
        self.config_stamp = stamp(&path);
    }

    fn set_click_through(&mut self, on: bool) {
        self.config.click_through = on;
        self.save_unblock();
        if on {
            let now = self.now();
            self.say(
                Say {
                    text: "滑鼠會穿過我囉～要點我的話按住 Ctrl 喔".into(),
                    emote: None,
                    secs: CLICK_THROUGH_SAY_SECS,
                    reply: true,
                },
                now,
            );
        }
    }

    fn menu_pick(&mut self, id: u32) {
        let pets = std::mem::take(&mut self.menu_pets);
        log!("menu pick {id}");
        if self.pin_menu_pick(id) {
            return;
        }
        match id {
            MENU_EXIT => self.exit(),
            MENU_ADD_REMINDER => self.open_settings(Some(SETTINGS_PAGE_ADD_REMINDER)),
            MENU_REMINDERS => self.open_settings(Some(SETTINGS_PAGE_REMINDERS)),
            MENU_RELAY_LOG => self.open_settings(Some(SETTINGS_PAGE_RELAY)),
            MENU_SETTINGS => self.open_settings(None),
            MENU_PET_SETTINGS => self.open_settings(Some(SETTINGS_PAGE_PETS)),
            MENU_FEED => self.spawn_toy(false),
            MENU_BALL => self.spawn_toy(true),
            MENU_DECIDE => self.open_decide(),
            MENU_SNIP => self.open_snip_after_close(),
            MENU_SNIP_SETTINGS => self.open_settings(Some(SETTINGS_PAGE_SNIP)),
            MENU_SNIP_LATER => self.snip_later(),
            MENU_HIDE_PET => self.set_user_hidden(true),
            MENU_SHOW_PET => self.set_user_hidden(false),
            MENU_CLICK_THROUGH => self.set_click_through(!self.config.click_through),
            id if (MENU_OPACITY_BASE..MENU_OPACITY_BASE + PET_OPACITY_CHOICES.len() as u32)
                .contains(&id) =>
            {
                self.config.pet_opacity = PET_OPACITY_CHOICES[(id - MENU_OPACITY_BASE) as usize].0;
                self.save_unblock();
            }
            id if (MENU_ACTIVITY_BASE..MENU_ACTIVITY_BASE + Activity::CHOICES.len() as u32)
                .contains(&id) =>
            {
                self.config.activity = Activity::CHOICES[(id - MENU_ACTIVITY_BASE) as usize].0;
                self.save_unblock();
            }
            id if (MENU_PET_BASE..crate::modules::MENU_BASE).contains(&id) => {
                if let Some(pet) = pets.get((id - MENU_PET_BASE) as usize) {
                    self.begin_switch(pet.id.clone(), true);
                }
            }
            id => {
                let mut out = Vec::new();
                self.modules
                    .menu_clicked(id, local_now(), &self.config, &mut out);
                self.apply(out);
            }
        }
    }

    /// 專注中（不含休息）這一輪過了幾成；不知道從什麼時候開始的（舊版的狀態檔）就不算。
    fn focus_progress(&self) -> Option<f32> {
        let now = local_now();
        let s = self.modules.session(now).filter(|s| s.focusing)?;
        let since = s.since?;
        let total = (s.until - since).num_seconds();
        (total > 0).then(|| ((now - since).num_seconds() as f32 / total as f32).clamp(0.0, 1.0))
    }

    /// 專注中（不含中間的休息）。
    fn focusing(&self) -> bool {
        self.modules
            .session(local_now())
            .is_some_and(|s| s.focusing)
    }

    fn rest_every_secs(&self) -> f64 {
        f64::from(self.config.rest_every_minutes.max(1)) * 60.0
    }

    /// 用 WM_CLOSE 排進訊息佇列，而不是當場 DestroyWindow：當場關掉的話，
    /// 同一輪接下來的那一格還會拿已經不存在的視窗去畫，結束時噴「無效的視窗控制代碼」。
    fn quit(&self) {
        unsafe {
            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    /// 使用者（或解除安裝程式）要柚伴結束：開著的設定程式一起關。
    /// 自動更新重開核心走 `quit`，不關設定程式：更新只要一下子，設定畫面不該跟著消失。
    fn exit(&self) {
        close_settings();
        self.quit();
    }

    fn open_settings(&mut self, page: Option<&str>) {
        let Some(exe) = paths::settings_exe() else {
            self.enqueue_reply(
                "core",
                "info".into(),
                Card::warning(
                    "找不到設定程式",
                    Some(format!(
                        "{} 要跟 {} 放在同一個資料夾",
                        paths::SETTINGS_EXE,
                        paths::CORE_EXE
                    )),
                ),
            );
            return;
        };
        // 設定程式已經開著時，新開的那個會把舊視窗叫到最前面；但桌寵視窗被點不會變成前景，
        // Windows 只准「剛收到點擊」的柚伴把前景權讓出去，不讓的話舊視窗只會在工作列上閃。
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
        }
        let mut cmd = std::process::Command::new(exe);
        if let Some(p) = page {
            cmd.args(["--page", p]);
        }
        if let Err(e) = cmd.spawn() {
            log!("open settings failed: {e}");
        }
    }

    fn desired_fps(&self) -> u32 {
        if self.copied_at.is_some() {
            FPS_ANIMATING
        } else if self.hidden {
            FPS_HIDDEN
        } else if self.recorder.is_some()
            || self.effects.active()
            || self.puff.active()
            || self.transition.is_some()
            || self
                .area_preview
                .as_ref()
                .is_some_and(AreaPreview::blinking)
            || self.now() - self.last_ride_move < RIDE_SMOOTH_SECS
            || self.critter.is_some()
            || self.decide.is_some()
            || self
                .toy
                .as_ref()
                .is_some_and(|t| !t.toy.resting || t.fading.is_some())
        {
            FPS_ANIMATING
        } else {
            self.pet.desired_fps()
        }
    }

    /// 全螢幕程式（影片、簡報、遊戲）在前面時躲起來；提醒卡留在佇列裡，離開全螢幕才出現（除非設定成照樣跳）。
    /// 使用者從選單藏起來時也躲，但卡片照樣跳（在螢幕右下角）。
    /// 回傳 `true` = 現在是躲起來的狀態，這一格不用畫。
    fn update_hidden(&mut self, now: f64) -> bool {
        if now - self.last_busy_check >= BUSY_CHECK_SECS {
            self.last_busy_check = now;
            // 自己的畫範圍、截圖畫面也是蓋滿螢幕的最上層視窗，會被系統當成全螢幕程式：開著的時候不躲。
            self.fullscreen = self.config.hide_in_fullscreen
                && self.area_editor.is_none()
                && self.snip.is_none()
                && platforms::user_is_busy();
            let hide = self.fullscreen || self.user_hidden;
            if hide != self.hidden {
                self.hidden = hide;
                log!(
                    "pet {} (fullscreen {}, user {})",
                    if hide { "hidden" } else { "shown" },
                    self.fullscreen,
                    self.user_hidden
                );
                unsafe {
                    let _ = ShowWindow(self.hwnd, if hide { SW_HIDE } else { SW_SHOWNOACTIVATE });
                    if self.toy.is_some() {
                        let _ = ShowWindow(
                            self.toy_hwnd,
                            if hide { SW_HIDE } else { SW_SHOWNOACTIVATE },
                        );
                    }
                }
                if hide {
                    self.glow.hide(self.glow_hwnd);
                    self.bubble.hide();
                    // 講到一半的話不留：躲著時泡泡畫在螢幕右下角，閒聊會變成像通知一樣跳出來。
                    self.speech = None;
                    self.pet.stop_talking(now);
                    self.remove_critter();
                    self.abort_decide(now);
                } else {
                    // 重新出現時馬上放回最上層。
                    self.last_topmost = f64::NEG_INFINITY;
                }
                // 躲起來的期間不算時間，回來時動畫不會一口氣跳很多格。
                self.last_tick = now;
            }
        }
        self.hidden
    }

    /// 把自己的視窗依序放回最上層：紅光墊在最下、再來點心、桌寵，卡片在最上面。
    fn keep_topmost(&mut self, now: f64) {
        if now - self.last_topmost < TOPMOST_REASSERT_SECS {
            return;
        }
        self.last_topmost = now;
        // 後設的在上面：選單開著的話要蓋過桌寵。
        let menu = self.menu.as_ref().map(PopupMenu::hwnds).unwrap_or_default();
        // 叼在嘴邊吃的點心、牠自己的便當（坐在便當後面吃）蓋在桌寵上面，平常墊在下面（桌寵走過去會擋住它）。
        let in_front = self
            .toy
            .as_ref()
            .is_some_and(|t| t.carried_from.is_some() || t.toy.kind.is_meal());
        let (below, above) = if in_front {
            (self.hwnd, self.toy_hwnd)
        } else {
            (self.toy_hwnd, self.hwnd)
        };
        // 幫我決定：地上的紙條墊在桌寵下面，打開的紙條蓋在上面，便條紙在卡片之上。
        let (slips, paper, note) = self
            .decide
            .as_ref()
            .map(DecideSlot::layers)
            .unwrap_or_default();
        // 小蟲飛在桌寵前面；落地的煙蓋在點心、球上面。
        for hwnd in [self.glow_hwnd]
            .into_iter()
            .chain(slips)
            .chain([below, above, self.puff_hwnd])
            .chain(paper)
            .chain([self.critter_hwnd, self.countdown.hwnd(), self.card_hwnd])
            .chain(note)
            // 釘圖浮在桌寵上面；從釘圖打開的右鍵選單要蓋在它上面。
            .chain(self.pin_hwnds())
            .chain(menu)
            .chain([self.copied_chip.hwnd()])
            // 截圖的框選畫面蓋在所有東西上面（桌寵要不要截進去，在拍的那一刻已經決定了）。
            .chain(self.snip_hwnd())
        {
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                );
            }
        }
    }

    fn scan_platforms(&mut self, now: f64) {
        if !self.config.stand_on_windows {
            return;
        }
        if now - self.last_platform_scan < PLATFORM_SCAN_SECS {
            self.follow_ridden_window(now);
            return;
        }
        self.last_platform_scan = now;
        let work = work_area(monitor_at(self.pet.x, self.pet.y));
        self.platforms = platforms::scan(
            work,
            self.idle_width() * PLATFORM_MIN_WIDTH_RATIO,
            self.sprites.base_height,
        );
    }

    /// 完整掃描之間，只看桌寵站著的那一個視窗：它被拖動就把它的那幾段一起平移（便宜，可以每一格做）。
    fn follow_ridden_window(&mut self, now: f64) {
        let Some(window) = self.pet.riding_window() else {
            return;
        };
        let Some(seg) = self.platforms.iter().find(|p| p.window == window) else {
            return;
        };
        let (old_left, old_top) = (seg.window_left, seg.y);
        match platforms::window_origin(window) {
            Some((left, top)) => {
                let (dx, dy) = (left - old_left, top - old_top);
                if dx == 0.0 && dy == 0.0 {
                    return;
                }
                self.last_ride_move = now;
                for p in self.platforms.iter_mut().filter(|p| p.window == window) {
                    p.left += dx;
                    p.right += dx;
                    p.y += dy;
                    p.window_left = left;
                }
            }
            // 視窗關掉或縮小了：腳下的東西不見，牠會掉下來。
            None => self.platforms.retain(|p| p.window != window),
        }
    }

    fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    fn dpi_scale(&self) -> f32 {
        self.sprites.dpi as f32 / BASE_DPI as f32
    }

    /// 滑鼠停在桌寵看得到的地方（視窗是逐像素透明的，透明的地方點下去會穿過去，所以只算得到身體）。
    fn cursor_on_pet(&self) -> bool {
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
            WindowFromPoint(pt) == self.hwnd
        }
    }

    fn env(&self) -> Env {
        let rect = work_area(monitor_at(self.pet.x, self.pet.y));
        let half = self.idle_width() / 2.0;
        let mut env = Env {
            ground_y: rect.bottom as f32,
            min_x: rect.left as f32 + half,
            max_x: (rect.right as f32 - half).max(rect.left as f32 + half),
            px_per_dip: self.dpi_scale(),
            idle_input_secs: idle_input_secs(),
            sleep_after_secs: self.config.sleep_after_secs as f32,
            focus_progress: self.focus_progress(),
            // 專注時安靜陪著，音樂開著也不搖。
            music: self.music_on && !self.focusing(),
            walk_speed_dip: self.pack.states.get(states::WALK).and_then(|s| s.speed),
            cursor: Some(cursor()),
            held: self.bubble.hovered() || self.cursor_on_pet(),
            pet_height: self.sprites.base_height,
            pet_half_width: half,
            platforms: if self.config.stand_on_windows {
                self.platforms.clone()
            } else {
                Vec::new()
            },
            // 專注中安靜陪著：不散步、不追滑鼠、不爬牆（跟「安靜」一樣）。
            activity: if self.focusing() {
                Activity::Calm
            } else {
                self.config.activity
            },
            wall_left: rect.left as f32,
            wall_right: rect.right as f32,
            ceiling: rect.top as f32,
            item: self
                .toy
                .as_ref()
                .filter(|t| t.fading.is_none())
                .map(|t| ItemView {
                    x: t.toy.x,
                    y: t.toy.y,
                    food: t.toy.kind.is_food(),
                    grounded: t.toy.grounded(),
                    wanted: t.toy.kind.edible()
                        || (!t.toy.kind.is_food() && t.toy.kicks < BALL_MAX_KICKS),
                    meal: t.toy.kind.is_meal(),
                }),
            critter: self
                .critter
                .as_ref()
                .filter(|c| c.visiting())
                .map(|c| (c.x, c.y)),
            blocks: Vec::new(),
            invisible_floor: false,
            invisible_walls: (false, false),
            invisible_ceiling: false,
        };
        match self.config.roam {
            Roam::Screen => {}
            Roam::Inside => {
                if let Some(area) = self.config.allowed_area {
                    env.confine_to(area_rect(area));
                }
            }
            Roam::Avoid => {
                env.blocks = self.forbidden_rects();
                env.platforms.extend(behavior::block_platforms(
                    &env.blocks,
                    env.ceiling,
                    env.pet_height,
                ));
            }
        }
        env
    }

    fn open_area_editor(&mut self, kind: AreaKind) -> Result<()> {
        self.area_editor = None;
        self.area_preview = None;
        let s = self.dpi_scale();
        let (existing, min, color) = match kind {
            AreaKind::Allowed => (
                self.config.allowed_area.into_iter().collect(),
                (
                    self.idle_width() * MIN_ALLOWED_WIDTHS,
                    self.sprites.base_height * MIN_ALLOWED_HEIGHTS,
                ),
                self.palette.accent.d2d(),
            ),
            AreaKind::Forbidden => (
                self.config.forbidden_areas.clone(),
                (MIN_FORBIDDEN_DIP * s, MIN_FORBIDDEN_DIP * s),
                self.palette.danger.d2d(),
            ),
        };
        let min = (min.0.ceil() as i32, min.1.ceil() as i32);
        self.area_editor = Some(AreaEditor::open(
            &self.gfx, AREA_CLASS, kind, existing, min, s, color,
        )?);
        Ok(())
    }

    /// 畫範圍的畫面收到滑鼠或鍵盤：畫好就寫進設定檔（開著的設定程式看到檔案變了會重新讀）。
    fn area_input(&mut self, input: AreaInput) -> Result<()> {
        let Some(editor) = self.area_editor.as_mut() else {
            return Ok(());
        };
        let kind = editor.kind;
        let Some(outcome) = editor.input(input)? else {
            return Ok(());
        };
        self.area_editor = None;
        let Outcome::Done(area) = outcome else {
            return Ok(());
        };
        log!("{kind:?} area drawn: {area:?}");
        let text = match kind {
            AreaKind::Allowed => {
                self.config.allowed_area = Some(area);
                SAY_ALLOWED_SET
            }
            AreaKind::Forbidden => {
                self.config.forbidden_areas.push(area);
                SAY_FORBIDDEN_SET
            }
        };
        let path = paths::config_file();
        if let Err(e) = self.config.save(&path) {
            log!("save config failed: {e}");
        }
        self.config_stamp = stamp(&path);
        if self.config.talk != Talk::Never {
            self.say(
                Say {
                    text: text.to_owned(),
                    emote: Some(Emote::Note),
                    secs: SAY_AREA_SECS,
                    reply: true,
                },
                self.now(),
            );
        }
        Ok(())
    }

    /// 「避開這些地方」開著時的禁止範圍。
    fn forbidden_rects(&self) -> Vec<Rect> {
        if self.config.roam != Roam::Avoid {
            return Vec::new();
        }
        self.config
            .forbidden_areas
            .iter()
            .map(|a| area_rect(*a))
            .collect()
    }

    /// 頭上的膠囊，頭上沒有卡片或泡泡時才顯示。連點時標「連點中」（比倒數優先：忘了關會一直亂點）；
    /// 不然是專注倒數，設定成「滑鼠移過去才顯示」就只在滑鼠停在桌寵身上時顯示。
    fn update_countdown(&mut self, dt: f32) -> Result<()> {
        let h = self.sprites.base_height;
        let hovering = {
            let (cx, cy) = cursor();
            (cx - self.pet.x).abs() <= self.idle_width() / 2.0
                && cy <= self.pet.y
                && cy >= self.pet.y - h
        };
        let free_above = self.overhead() == Overhead::Free && self.menu.is_none();
        let wanted = self.config.focus_countdown == CountdownMode::Always || hovering;
        let head = Vector2 {
            X: self.pet.x,
            Y: self.pet.y - h,
        };
        let clicking = self.clicker.clicking().then(|| {
            let (text, kind) = if self.clicker.paused() {
                (countdown::PAUSED_TEXT, countdown::Chip::Paused)
            } else {
                (countdown::CLICKING_TEXT, countdown::Chip::Clicking)
            };
            countdown::Shown {
                text: text.into(),
                kind,
                head,
            }
        });
        let shown = clicking
            .or_else(|| {
                self.modules
                    .session(local_now())
                    .filter(|_| wanted)
                    .map(|s| countdown::Shown {
                        text: countdown::clock_text(s.secs_left),
                        kind: if s.focusing {
                            countdown::Chip::Focus
                        } else {
                            countdown::Chip::Break
                        },
                        head,
                    })
            })
            .filter(|_| free_above);
        self.countdown
            .update(shown, dt, self.dpi_scale(), &self.palette)
    }

    /// 截圖複製好了：在滑鼠上方標「已複製」。
    fn show_copied(&mut self) {
        let (x, y) = cursor();
        self.copied_at = Some((self.now(), Vector2 { X: x, Y: y }));
    }

    fn update_copied(&mut self, now: f64, dt: f32) -> Result<()> {
        let Some((at, head)) = self.copied_at else {
            return Ok(());
        };
        let expired = now - at >= COPIED_SECS;
        let shown = (!expired).then(|| countdown::Shown {
            text: countdown::COPIED_TEXT.into(),
            kind: countdown::Chip::Copied,
            head,
        });
        let s = monitor_dpi(monitor_at(head.X, head.Y)) as f32 / BASE_DPI as f32;
        self.copied_chip.update(shown, dt, s, &self.palette)?;
        if expired && !self.copied_chip.showing() {
            self.copied_at = None;
        }
        Ok(())
    }

    fn idle_width(&self) -> f32 {
        self.sprites.states[states::IDLE].variants[0].frames[0].width
    }

    fn tick(&mut self) -> Result<()> {
        let now = self.now();
        let dt = ((now - self.last_tick) as f32).clamp(0.0, MAX_DT);
        self.last_tick = now;
        // 拍的是上一格貼上去的樣子：這一格中途 return 的話也拍得到。
        if let Some(r) = self.recorder.as_mut()
            && !r.sample(now)
        {
            self.recorder = None;
        }
        if self
            .area_preview
            .as_ref()
            .is_some_and(|p| now - p.shown_at > AREA_PREVIEW_MAX_SECS)
        {
            self.area_preview = None;
        }
        if let Some(preview) = self.area_preview.as_mut() {
            preview.tick(now)?;
        }
        if let Some(menu) = self.menu.as_mut() {
            menu.tick(now)?;
        }

        self.tick_snip_later(now);
        self.eat_chew(now);
        // 先定好躲不躲，`slow_tick` 才看得到：藏著重開時，躲著期間排著等的小蟲會在第一格就飛出來講話。
        let hidden = self.update_hidden(now);
        if now - self.last_module_tick >= MODULE_TICK_SECS {
            self.last_module_tick = now;
            self.slow_tick(now);
            self.retry_hotkeys(now);
        }
        self.drive_soak(now)?;
        // 桌寵躲著也要標：複製跟桌寵在不在無關。
        self.update_copied(now, dt)?;
        if hidden {
            self.countdown
                .update(None, dt, self.dpi_scale(), &self.palette)?;
            if self.config.remind_in_fullscreen || !self.fullscreen {
                // 全螢幕程式自己也可能是最上層：卡片要定時放回它上面，不然跳了也看不到。
                self.keep_topmost(now);
                self.update_cards(now)?;
            }
            return Ok(());
        }
        self.reload_if_dpi_changed()?;
        self.keep_topmost(now);
        let appear = self.advance_transition(now)?;
        self.scan_platforms(now);

        let env = self.env();
        if self.pet.update(now, dt, &env) {
            self.save_state();
        }
        let glows = self.pet.glows(&env, now);
        let style = GlowStyle {
            pet_height: self.sprites.base_height,
            scale: self.dpi_scale(),
            color: self.palette.danger.d2d(),
        };
        self.glow
            .update(self.glow_hwnd, self.hwnd, &glows, dt, &style)?;
        self.update_countdown(dt)?;
        for happening in self.pet.drain_happenings() {
            // 同一份點心／球搆不到只講一次，之後再放棄只冒 ❓。
            let repeated = matches!(happening, Happening::GaveUp { .. })
                && self
                    .toy
                    .as_mut()
                    .is_some_and(|t| std::mem::replace(&mut t.complained, true));
            let own_meal = happening == Happening::Ate
                && self.toy.as_ref().is_some_and(|t| t.toy.kind.is_meal());
            let answered = matches!(happening, Happening::Clicked { .. }) && self.answer_click(now);
            let ctx = self.talk_ctx(now);
            let said = if own_meal {
                self.chatter.bento_eaten(&ctx)
            } else if answered {
                None
            } else {
                (!repeated)
                    .then(|| self.chatter.on(happening, &ctx))
                    .flatten()
            };
            if let Some(say) = said {
                self.say(say, now);
            }
            match happening {
                // 自己的便當吃完換成空便當，擺一下再淡出（跟玩夠的球一樣）。
                Happening::Ate if own_meal => {
                    if let Some(slot) = self.toy.as_mut() {
                        slot.toy.kind = ToyKind::Bento { eaten: true };
                        slot.done_at = Some(now);
                    }
                }
                Happening::Ate => self.remove_toy(),
                Happening::Pounced => {
                    if let Some(c) = self.critter.as_mut() {
                        c.startle(self.pet.x);
                    }
                }
                Happening::Kicked { dir } => {
                    let s = self.dpi_scale();
                    if let Some(slot) = self.toy.as_mut() {
                        slot.toy.kick(dir, s);
                        slot.touched = now;
                    }
                }
                _ => {}
            }
        }
        self.update_cards(now)?;
        for emote in self.pet.drain_emotes() {
            self.effects.spawn(emote, now);
        }
        self.effects.prune(now);

        let pose = self.pet.pose(now);
        self.advance_anim(pose.state, if pose.still { 0.0 } else { dt });
        let variant = &self.sprites.states[&self.anim.source].variants[self.anim.variant];
        let frame = &variant.frames[self.anim.frame];
        let procedural = !self.anim.own || variant.procedural;
        let anchor = anchor(self.window_size);
        let origin = POINT {
            x: (self.pet.x - anchor.X).round() as i32,
            y: (self.pet.y - anchor.Y).round() as i32,
        };
        let scene = Scene {
            frame,
            pose,
            procedural,
            base_height: self.sprites.base_height,
            appear,
            effects: &self.effects,
            now,
            own_frames: self.anim.own,
        };
        self.renderer.draw(anchor, &scene)?;
        self.injected_fault(now)?;
        self.renderer.canvas.present(
            self.hwnd,
            origin,
            self.update_fade_opacity(now) * self.config.pet_alpha(),
        )?;
        self.update_decide(now, dt, &env)?;
        self.update_toy(now, dt)?;
        self.puff
            .update(self.puff_hwnd, now, self.config.pet_alpha())?;
        self.update_critter(now, dt)?;
        Ok(())
    }

    /// 牠所在螢幕的工作區域（小蟲飛的範圍）。
    fn sky(&self) -> Sky {
        let r = work_area(monitor_at(self.pet.x, self.pet.y));
        Sky {
            left: r.left as f32,
            right: r.right as f32,
            top: r.top as f32,
        }
    }

    /// 小蟲飛一格、畫出來；飛出螢幕就收掉。
    fn update_critter(&mut self, now: f64, dt: f32) -> Result<()> {
        let (pet, h, sky) = (
            (self.pet.x, self.pet.y),
            self.sprites.base_height,
            self.sky(),
        );
        let Some(c) = self.critter.as_mut() else {
            return Ok(());
        };
        if c.update(dt, pet, h, sky) {
            self.remove_critter();
            let ctx = self.talk_ctx(now);
            if let Some(say) = self.chatter.critter_gone(&ctx) {
                self.say(say, now);
            }
            return Ok(());
        }
        let (_, origin) = c.window(h);
        self.critter_painter.draw(c, h)?;
        self.critter_painter.present(
            self.critter_hwnd,
            origin,
            c.opacity() * self.config.pet_alpha(),
        )?;
        unsafe {
            if !IsWindowVisible(self.critter_hwnd).as_bool() {
                let _ = ShowWindow(self.critter_hwnd, SW_SHOWNOACTIVATE);
                self.last_topmost = f64::NEG_INFINITY;
            }
        }
        Ok(())
    }

    fn remove_critter(&mut self) {
        if self.critter.take().is_some() {
            unsafe {
                let _ = ShowWindow(self.critter_hwnd, SW_HIDE);
            }
        }
    }

    /// 小蟲飛來（下一隻跟上一隻不同種）。
    fn spawn_critter(&mut self, now: f64) {
        let kind = CritterKind::pick_other(self.last_critter, self.rand01());
        let picks = (self.rand01(), self.rand01());
        let sky = self.sky();
        self.critter = Some(Critter::arrive(
            kind,
            sky,
            (self.pet.x, self.pet.y),
            self.sprites.base_height,
            picks,
        ));
        self.last_critter = Some(kind);
        self.save_state();
        log!("critter: {kind:?}");
        let ctx = self.talk_ctx(now);
        if let Some(say) = self.chatter.critter_seen(kind, &ctx) {
            self.say(say, now);
        }
    }

    /// 牠自己的便當：放在牠前面（往螢幕中間那側）的地上，牠就會坐下來吃。
    fn spawn_bento(&mut self, now: f64) {
        let h = self.sprites.base_height;
        let work = work_area(monitor_at(self.pet.x, self.pet.y));
        let side = if self.pet.x > (work.left + work.right) as f32 / 2.0 {
            -1.0
        } else {
            1.0
        };
        let size = h * toy::BENTO_SIZE_PER_HEIGHT;
        let x = (self.pet.x + side * toy::BENTO_AHEAD_HEIGHTS * h)
            .clamp(work.left as f32 + size, work.right as f32 - size);
        let toy = Toy::new(
            ToyKind::Bento { eaten: false },
            x,
            self.pet.y,
            0.0,
            0.0,
            size,
        );
        self.toy = Some(ToySlot {
            toy,
            touched: now,
            fading: None,
            done_at: None,
            complained: false,
            carried_from: None,
        });
        self.bento_on = Some(local_now().date());
        self.save_state();
        log!("bento");
        let ctx = self.talk_ctx(now);
        if let Some(say) = self.chatter.bento_start(&ctx) {
            self.say(say, now);
        }
    }

    /// 頭上那塊現在給誰（一次只給一個）。框、講話泡泡、專注倒數、便條紙與打開的紙條都長在頭上，
    /// 誰能出來只在這裡決定，新加一種長在頭上的東西就加進這裡，不要在各處另外判斷。
    fn overhead(&self) -> Overhead {
        if self.decide.as_ref().is_some_and(DecideSlot::overhead) {
            Overhead::Decide
        } else if !self.cards.is_empty() {
            Overhead::Cards
        } else if self.speech.is_some() {
            Overhead::Speech
        } else {
            Overhead::Free
        }
    }

    /// 牠現在有空做自己的事（便當、追小蟲）：在桌面上、醒著、使用者在電腦前、沒有卡片、沒在專注、沒在換桌寵、沒在幫忙決定。
    fn free_for_own_things(&self) -> bool {
        !self.hidden
            && self.cards.is_empty()
            && self.transition.is_none()
            && self.decide.is_none()
            && !self.focusing()
            && self.pet.state() != states::SLEEP
            && idle_input_secs() < PRESENT_IDLE_SECS
    }

    /// 每秒一次：中午拿出便當、小蟲飛來。
    fn own_things_tick(&mut self, now: f64) {
        if bento_time(local_now(), self.bento_on)
            && self.toy.is_none()
            && self.free_for_own_things()
            && self.rand01() < BENTO_CHANCE_PER_SEC
        {
            self.spawn_bento(now);
        }
        if self.shows.due(now) && self.free_for_own_things() {
            let rand = self.rand01();
            let show = self.shows.pick(rand);
            // 輪到時牠常剛好在走路、爬牆：這一輪先留著，每秒再試，等牠停下來就演。
            // 作廢的話實際間隔會比設定的長好幾倍。
            let skip = self.config.activity == Activity::Calm && !show.calm_ok();
            if skip || self.start_show(show, now) {
                let rand = self.rand01();
                self.shows.done(now, rand);
            }
        }
        if now >= self.next_weather_fx_at && self.free_for_own_things() {
            let clock = local_now();
            if let Some(fx) = self.weather_now(clock).and_then(|w| weather_fx(&w, clock)) {
                self.show_weather_fx(fx, now);
            }
            let (lo, hi) = WEATHER_FX_EVERY_SECS;
            self.next_weather_fx_at = now + (lo + (hi - lo) * self.rand01()) as f64;
        }
    }

    /// 開演一齣隨機節目；回傳有沒有演（牠正在忙別的就先不演）。
    fn start_show(&mut self, show: Show, now: f64) -> bool {
        match show {
            Show::Critter => {
                if self.critter.is_some() {
                    return false;
                }
                self.spawn_critter(now);
                true
            }
            Show::Box => self.enter_box(now),
            Show::Clones => self.split(now),
        }
    }

    /// 旁邊冒出紙箱、鑽進去待一陣子；回傳有沒有鑽（牠正在忙別的就不鑽）。
    fn enter_box(&mut self, now: f64) -> bool {
        let (lo, hi) = BOX_STAY_SECS;
        let secs = lo + (hi - lo) * self.rand01();
        if !self.pet.enter_box(secs, now) {
            return false;
        }
        log!("box");
        let ctx = self.talk_ctx(now);
        if let Some(say) = self.chatter.box_start(&ctx) {
            self.say(say, now);
        }
        true
    }

    /// 變出分身；回傳有沒有變（牠正在忙別的就不變）。
    fn split(&mut self, now: f64) -> bool {
        if !self.pet.split(now) {
            return false;
        }
        log!("clones");
        let ctx = self.talk_ctx(now);
        if let Some(say) = self.chatter.clones_start(&ctx) {
            self.say(say, now);
        }
        true
    }

    /// 頭上演一陣天氣；很熱時順便流汗。
    fn show_weather_fx(&mut self, fx: WeatherFx, now: f64) {
        self.effects.spawn_weather(fx, now);
        if fx == WeatherFx::Sun {
            self.effects.spawn(Emote::Sweat, now);
        }
    }

    fn rand01(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }

    /// 從右鍵選單丟一個點心或球：從桌寵旁邊（往螢幕中間那側）的上方掉下來。已經有一個就換掉。
    fn spawn_toy(&mut self, ball: bool) {
        let h = self.sprites.base_height;
        let s = self.dpi_scale();
        let work = work_area(monitor_at(self.pet.x, self.pet.y));
        let side = if self.pet.x > (work.left + work.right) as f32 / 2.0 {
            -1.0
        } else {
            1.0
        };
        let size = h * toy::SIZE_PER_HEIGHT;
        let x = (self.pet.x + side * TOY_DROP_SIDE_HEIGHTS * h)
            .clamp(work.left as f32 + size, work.right as f32 - size);
        // 從桌寵頭上的高度掉下來；中間隔著別的視窗頂的話，從那個視窗頂底下開始掉，才會落在牠搆得到的那一層。
        let blocked = self
            .platforms
            .iter()
            .filter(|p| x >= p.left && x <= p.right && p.y < self.pet.y - 1.0)
            .map(|p| p.y + 1.0)
            .fold(f32::NEG_INFINITY, f32::max);
        let y = (self.pet.y - TOY_DROP_HEIGHTS * h)
            .max(work.top as f32 + size)
            .max(blocked);
        let toy = if ball {
            Toy::new(
                ToyKind::ball(self.rand01()),
                x,
                y,
                side * BALL_THROW_X_DIP * s,
                -BALL_THROW_UP_DIP * s,
                size,
            )
        } else {
            Toy::new(ToyKind::food(self.rand01()), x, y, 0.0, 0.0, size)
        };
        log!("toy: {:?}", toy.kind);
        self.toy = Some(ToySlot {
            toy,
            touched: self.now(),
            fading: None,
            done_at: None,
            complained: false,
            carried_from: None,
        });
    }

    /// 嘴巴現在在螢幕上的哪裡；桌寵包沒寫 `mouth` 就是 `None`。
    fn mouth_point(&self, now: f64) -> Option<(f32, f32)> {
        let mouth = self.pack.mouth?;
        let variant = &self.sprites.states[&self.anim.source].variants[self.anim.variant];
        Some(render::mouth_point(
            (self.pet.x, self.pet.y),
            &self.pet.pose(now),
            !self.anim.own || variant.procedural,
            &self.sprites.states[states::IDLE].variants[0].frames[0],
            self.sprites.base_height,
            mouth,
        ))
    }

    fn remove_toy(&mut self) {
        if self.toy.take().is_some() {
            unsafe {
                let _ = ShowWindow(self.toy_hwnd, SW_HIDE);
            }
        }
    }

    /// 點心／球的物理、什麼時候收掉、畫出來。
    fn update_toy(&mut self, now: f64, dt: f32) -> Result<()> {
        let blocks = self.forbidden_rects();
        let s = self.dpi_scale();
        let press = self.toy_press;
        let eating = self
            .pet
            .eating(now)
            .and_then(|p| Some((p, self.mouth_point(now)?)));
        let Some(slot) = self.toy.as_mut() else {
            return Ok(());
        };
        if let Some((px, py)) = press {
            let (cx, cy) = cursor();
            if !slot.toy.is_held() && (cx - px).hypot(cy - py) > behavior::DRAG_THRESHOLD_DIP * s {
                slot.toy.grab(px, py);
                // 重丟 = 再玩一輪：本來快要淡出收掉的也留下來。
                slot.done_at = None;
                self.pet.item_tossed();
            }
            if slot.toy.is_held() {
                slot.toy.drag_to(cx, cy, dt);
                slot.touched = now;
            }
        }
        // 點心叼到嘴邊吃；便當放在地上吃。
        match eating
            .filter(|_| slot.toy.kind.is_food() && !slot.toy.kind.is_meal() && !slot.toy.is_held())
        {
            Some((progress, (mx, my))) => {
                if slot.carried_from.is_none() {
                    slot.carried_from = Some((slot.toy.x, slot.toy.y, slot.toy.size));
                    // 叼起來的點心要畫在桌寵前面：馬上重排視窗上下順序。
                    self.last_topmost = f64::NEG_INFINITY;
                }
                let from = slot.carried_from.expect("just set");
                let (x, y, size) = toy::carried(from, (mx, my), progress);
                slot.toy.carry_to(x, y, size);
                slot.touched = now;
            }
            None => {
                if slot.carried_from.take().is_some() {
                    self.last_topmost = f64::NEG_INFINITY;
                }
            }
        }
        if slot.carried_from.is_some() {
            return self.draw_toy(1.0);
        }
        let rect = work_area(monitor_at(slot.toy.x, slot.toy.y - 1.0));
        let mut platforms = if self.config.stand_on_windows {
            self.platforms.clone()
        } else {
            Vec::new()
        };
        // 禁止範圍的頂端也接得住東西（掉進範圍裡，桌寵就拿不到了）。
        platforms.extend(behavior::block_platforms(
            &blocks,
            rect.top as f32,
            self.sprites.base_height,
        ));
        let world = toy::World {
            ground_y: rect.bottom as f32,
            wall_left: rect.left as f32,
            wall_right: rect.right as f32,
            platforms: &platforms,
            px_per_dip: self.sprites.dpi as f32 / BASE_DPI as f32,
        };
        // 煙冒在落地的地方；還沒散完的那陣不蓋掉（接著的小彈跳不再冒）。
        if let Some(drop) = slot.toy.update(dt, &world)
            && !self.puff.active()
        {
            self.puff
                .spawn(slot.toy.x, slot.toy.y, slot.toy.size, drop, now);
        }
        let played_out =
            !slot.toy.kind.is_food() && slot.toy.kicks >= BALL_MAX_KICKS && slot.toy.resting;
        let done = played_out || (slot.toy.resting && now - slot.touched >= TOY_UNTOUCHED_MAX_SECS);
        if done && slot.done_at.is_none() {
            slot.done_at = Some(now);
        }
        if slot.fading.is_none() && slot.done_at.is_some_and(|t| now - t >= TOY_LINGER_SECS) {
            slot.fading = Some(now);
        }
        let opacity = slot
            .fading
            .map_or(1.0, |t| 1.0 - ((now - t) / TOY_FADE_SECS) as f32);
        if opacity <= 0.0 {
            self.remove_toy();
            return Ok(());
        }
        self.draw_toy(opacity)
    }

    fn draw_toy(&mut self, opacity: f32) -> Result<()> {
        let Some(slot) = self.toy.as_ref() else {
            return Ok(());
        };
        let (_, origin) = slot.toy.window();
        self.toy_painter.draw(&slot.toy)?;
        self.toy_painter
            .present(self.toy_hwnd, origin, opacity * self.config.pet_alpha())?;
        unsafe {
            if !IsWindowVisible(self.toy_hwnd).as_bool() {
                let _ = ShowWindow(self.toy_hwnd, SW_SHOWNOACTIVATE);
            }
        }
        Ok(())
    }

    /// 每秒一次：功能模組、設定檔變動、辦公日曆下載。
    fn slow_tick(&mut self, now: f64) {
        self.music_on = !self.hidden && self.music.update(now);
        let today = local_now().date();
        if today != self.cards_day {
            self.cards_day = today;
            self.redraw_cards_for_new_day(local_now());
        }
        let mut out = Vec::new();
        self.modules.tick(local_now(), &self.config, &mut out);
        self.apply(out);

        let ctx = self.talk_ctx(now);
        // 照樣要 tick（它也在算連續用電腦多久）；幫忙決定的時候不閒聊，泡泡會跟便條紙、紙條疊在一起。
        let chat = self.chatter.tick(&ctx);
        if let Some(say) = chat.filter(|_| self.decide.is_none()) {
            self.say(say, now);
        }
        self.own_things_tick(now);
        let session = self.modules.session(local_now());
        let who = match self.config.given_name(&self.pack.id) {
            Some(name) => format!("{name}（{}）", petkit::APP_NAME),
            None => petkit::APP_NAME.to_owned(),
        };
        let mut tip = match session {
            Some(s) => format!(
                "{who} · {}中，還剩 {} 分",
                if s.focusing { "專注" } else { "休息" },
                s.minutes_left
            ),
            None => who,
        };
        let load = match (self.sysload.cpu_percent(), self.sysload.memory_percent()) {
            (Some(cpu), Some(mem)) => Some(format!("CPU {cpu}% · 記憶體 {mem}%")),
            (Some(cpu), None) => Some(format!("CPU {cpu}%")),
            (None, Some(mem)) => Some(format!("記憶體 {mem}%")),
            (None, None) => None,
        };
        if let Some(load) = load {
            tip.push('\n');
            tip.push_str(&load);
        }
        self.tray.set_tip(tip);
        // 休息提醒放在設定的「提醒」頁，跟著提醒功能一起開關；專注（含中間的休息）進行中先暫停，不跟番茄鐘搶著叫人休息。
        if self.config.features.reminders
            && self.config.rest_reminder
            && self.modules.session(local_now()).is_none()
            && let Some(text) = self.chatter.rest_due(now, self.rest_every_secs())
        {
            let at = local_now();
            self.rest_at = Some(at);
            let time = bubble::card_time(at, at.date());
            let card = rest_card(text, time, self.config.rest_style);
            self.enqueue(CORE_OWNER, REST_CARD_KEY.into(), card);
        }
        self.count_day(now);
        // 卡片、講過的話、等著慶祝的天數一變就存（隨時可能被關掉）；其他照固定間隔存。
        if self.saved_marks.as_ref() != Some(&self.state_marks())
            || now - self.last_state_save >= STATE_SAVE_SECS
        {
            self.save_state();
        }

        if let Some(leak) = self.memwatch.tick(Instant::now()) {
            self.memory_alert(&leak);
        }

        let config_path = paths::config_file();
        let s = stamp(&config_path);
        if s != self.config_stamp {
            self.config_stamp = s;
            self.config_changed(load_config(&config_path), now);
        }

        if self.pet_download_checked != self.config.pet {
            self.pet_download_checked = self.config.pet.clone();
            let dir = self.pets_dir.join(&self.config.pet);
            if pet_download::needs_download(&dir) {
                pet_fetch::spawn(dir, self.hwnd);
            }
        }

        if self.config.features.reminders && now - self.last_holiday_check >= HOLIDAY_CHECK_SECS {
            self.last_holiday_check = now;
            let cache = paths::holiday_cache_dir();
            if holiday_sync::due(&cache) {
                holiday_sync::spawn(cache, self.hwnd);
            }
        }

        self.check_update(now);
    }

    /// 啟動時查一次新版，之後每小時看一次要不要再查（實際一天最多查一次）；新版解好了就挑空檔換上。
    fn check_update(&mut self, now: f64) {
        // 設定裡按的「現在更新」也走淡出，所以在「自動更新有沒有開」之前看。
        if self
            .update_fade_at
            .is_some_and(|at| now >= at + UPDATE_FADE_SECS)
        {
            self.update_fade_at = None;
            self.update_now();
        }
        let Some(install) = paths::install_dir() else {
            return;
        };
        if !self.config.auto_update || self.soak.is_some() || !updater::enabled_for(&install) {
            return;
        }
        if now - self.last_update_check >= UPDATE_CHECK_SECS {
            // 一啟動就查一次，不管上次查是什麼時候：重開柚伴就能拿到新版，不用等滿一天。
            let just_started = self.last_update_check == f64::NEG_INFINITY;
            self.last_update_check = now;
            let dir = paths::update_dir();
            if updater::staged(&dir).is_some() {
                self.update_ready = true;
            } else if just_started || updater::due(&dir) {
                updater::spawn(dir, &install, self.hwnd);
            }
        }
        if self.update_ready && self.quiet_for_update(now) {
            self.update_ready = false;
            log!("applying update in a quiet moment");
            self.leave_for_update(now);
        }
    }

    /// 換新版時桌寵會消失十幾秒（安裝程式啟動、換檔），不講一聲看起來像當掉：
    /// 先講一句「我去更新囉」，講完慢慢淡出，淡完才換（`check_update` 接手）。
    fn leave_for_update(&mut self, now: f64) {
        if self.update_fade_at.is_some() || updater::staged(&paths::update_dir()).is_none() {
            return;
        }
        let say = self.chatter.update_leaving(now);
        self.update_fade_at = Some(now + f64::from(say.secs));
        self.say(say, now);
    }

    /// 滑鼠穿透（`Config::click_through`）：按住 Ctrl 時接得住滑鼠，放開就穿透。
    fn sync_pet_through(&mut self) {
        let held = |vk: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(vk.0)) } < 0;
        let through = wants_through(
            self.config.click_through,
            held(VK_CONTROL),
            MOUSE_BUTTONS.into_iter().any(held),
            self.pet_through,
        );
        if through == self.pet_through {
            return;
        }
        self.pet_through = through;
        unsafe {
            let style = GetWindowLongW(self.hwnd, GWL_EXSTYLE);
            let bit = WS_EX_TRANSPARENT.0 as i32;
            SetWindowLongW(
                self.hwnd,
                GWL_EXSTYLE,
                if through { style | bit } else { style & !bit },
            );
        }
    }

    /// 換新版前的淡出：講話時不透明，之後 `UPDATE_FADE_SECS` 內淡到看不見。
    fn update_fade_opacity(&self, now: f64) -> f32 {
        self.update_fade_at.map_or(1.0, |at| {
            let p = ((now - at) / UPDATE_FADE_SECS).clamp(0.0, 1.0) as f32;
            1.0 - theme::ease(theme::MOTION_EASE_IN, p)
        })
    }

    /// 自動更新不問人，挑這種時候換上（換的時候桌寵消失一下子）：
    /// - 柚伴剛打開那一分鐘：從不離開電腦、下班直接關機的人，只等「離開時」就永遠換不上。
    /// - 人離開電腦一陣子：但全螢幕看影片、專注時也會很久不碰滑鼠，那兩種不算。
    ///
    /// 頭上有框時不換：自己消失的那種重開就沒了。正在幫忙決定也不換（重開就斷在一半）。
    fn quiet_for_update(&self, now: f64) -> bool {
        let starting = now < UPDATE_AT_START_SECS;
        let away = idle_input_secs() >= UPDATE_AWAY_SECS && !self.fullscreen && !self.focusing();
        (starting || away)
            && self.cards.is_empty()
            && self.transition.is_none()
            && self.decide.is_none()
            // 釘圖、截圖不跨重開：換版會把它們收掉。
            && self.pins.is_empty()
            && self.snip.is_none()
            // 吃到一半重開，會停在搶過來、還沒吃的地方。
            && !self.eat.busy()
    }

    /// 設定裡按了「檢查更新」：不等每天的定時檢查，也不管自動更新有沒有開。
    fn check_update_now(&mut self) {
        let Some(install) = paths::install_dir().filter(|d| updater::enabled_for(d)) else {
            updater::report(&UpdateStatus::Unavailable);
            return;
        };
        let dir = paths::update_dir();
        if let Some(version) =
            updater::staged_version(&dir).filter(|_| updater::staged(&dir).is_some())
        {
            updater::report(&UpdateStatus::Ready { version });
            return;
        }
        updater::spawn(dir, &install, self.hwnd);
    }

    /// 換上新版、結束自己（講完話、淡出之後由 `check_update` 呼叫）。
    fn update_now(&mut self) {
        let (Some(install), Some(staged)) =
            (paths::install_dir(), updater::staged(&paths::update_dir()))
        else {
            return;
        };
        match updater::apply_and_restart(&staged, &install) {
            Ok(()) => {
                log!("update applied; restarting");
                self.quit();
            }
            Err(e) => {
                log!("update apply failed: {e}");
                self.enqueue(
                    "core",
                    "info".into(),
                    Card::warning("更新沒有成功", Some("下次啟動柚伴時會再試一次".into())),
                );
            }
        }
    }

    fn drive_soak(&mut self, now: f64) -> Result<()> {
        let Some(soak) = self.soak.as_mut() else {
            return Ok(());
        };
        if soak.finished(now) {
            soak.report();
            self.soak = None;
            self.quit();
            return Ok(());
        }
        let Some(action) = soak.next(now) else {
            return Ok(());
        };
        let env = self.env();
        let s = self.dpi_scale();
        match action {
            Action::SwitchPet => {
                let pets = list_pets(&self.pets_dir, &self.config);
                if let Some(pet) = pets.iter().find(|p| p.id != self.pack.id) {
                    self.begin_switch(pet.id.clone(), false);
                }
            }
            Action::ShowCard => self.enqueue(
                "core",
                "test".into(),
                Card::Confirm {
                    title: "壓力測試提醒".into(),
                    time: "12:00".into(),
                    snooze_open: false,
                    icon: Icon::BellRing,
                    rain: None,
                },
            ),
            Action::OpenSnooze => self.card_press(Press::Front(CardAction::OpenSnooze)),
            Action::Done => self.card_press(Press::Front(CardAction::Done)),
            Action::ShowInfo => self.enqueue(
                "core",
                "info".into(),
                Card::success("壓力測試通知", Some("第二行說明".into())),
            ),
            Action::Grab => {
                self.pet.input(
                    Input::PointerDown {
                        x: self.pet.x,
                        y: self.pet.y - 10.0 * s,
                    },
                    now,
                    &env,
                );
            }
            Action::Drag => {
                self.pet.input(
                    Input::PointerMove {
                        x: self.pet.x + 120.0 * s,
                        y: self.pet.y - 200.0 * s,
                    },
                    now,
                    &env,
                );
            }
            Action::Release => {
                self.pet.input(Input::PointerUp, now, &env);
            }
        }
        Ok(())
    }

    /// 卡片、泡泡、選單的配色：設定選的深淺色＋這隻桌寵的強調色。
    fn refresh_palette(&mut self) {
        self.palette = theme::with_accent(
            theme::current(self.config.color_scheme),
            self.pack.accent.as_deref(),
        );
    }

    fn config_changed(&mut self, new: Config, now: f64) {
        let old = std::mem::replace(&mut self.config, new);
        self.chatter
            .set_tips(chatter::feature_tips(&self.config, &self.pack.id));
        // 剛幫現在這隻取了（新）名字：開心一下、報上名字。清掉名字不用講。
        let id = &self.pack.id;
        if old.pet == self.config.pet
            && let Some(name) = self
                .config
                .given_name(id)
                .filter(|n| old.given_name(id) != Some(*n))
        {
            let text = chatter::named_line(name);
            self.pet.cheer(now);
            if self.config.talk != Talk::Never {
                self.say(
                    Say {
                        text,
                        emote: Some(Emote::Hearts),
                        secs: NAMED_SAY_SECS,
                        reply: true,
                    },
                    now,
                );
            }
        }
        if old.features != self.config.features {
            for id in self.modules.sync(&enabled_modules(&self.config), |id| {
                make_module(id, &self.config)
            }) {
                self.cards.remove_owner(id);
            }
            log!("modules now {:?}", self.modules.ids());
        }
        if old.color_scheme != self.config.color_scheme {
            self.refresh_palette();
        }
        if crate::clicker::must_stop(&old, &self.config) {
            self.clicker.stop();
        }
        self.sync_hotkeys();
        if old.pet != self.config.pet {
            // 動作圖還沒下載的話，等背景下載好（`Event::PetDownloaded`）再換。
            if !pet_download::must_download_first(&self.pets_dir.join(&self.config.pet)) {
                self.begin_switch(self.config.pet.clone(), false);
            }
        } else if old.size_dip != self.config.size_dip {
            // 尺寸變了：用新尺寸重新縮圖（借用換桌寵的過場）。
            self.begin_switch(self.pack.id.clone(), false);
        }
    }

    /// 講話系統要看的環境。
    fn talk_ctx(&mut self, now: f64) -> chatter::Ctx {
        let clock = local_now();
        chatter::Ctx {
            now,
            clock,
            idle_input_secs: idle_input_secs(),
            talk: self.config.talk,
            workday: self.day_info(clock.date()).workday,
            festival: self.day_info(clock.date()).festival.clone(),
            can_speak: !self.hidden
                && matches!(self.overhead(), Overhead::Speech | Overhead::Free)
                && self.transition.is_none()
                && self.soak.is_none(),
            asleep: self.pet.state() == states::SLEEP,
            name: self.config.given_name(&self.pack.id).map(str::to_owned),
            user_name: self.config.user_name().map(str::to_owned),
            weather: self.weather_now(clock),
        }
    }

    /// 現在的天氣：天氣功能開著、快取是現在這個鄉鎮與來源的、而且不太舊才算數
    /// （天氣模組平常每 `REFRESH` 更新一次，抓不到時舊的資料留著，太舊就當不知道）。
    fn weather_now(&self, clock: chrono::NaiveDateTime) -> Option<petkit::weather::Hour> {
        if !self.config.features.weather {
            return None;
        }
        let cache = self
            .weather
            .as_ref()
            .filter(|c| c.matches(&self.config.weather_town, self.config.weather_source))?;
        let fetched = cache.fetched_at?;
        (clock - fetched <= weather_module::REFRESH * weather_module::STALE_AFTER_REFRESHES)
            .then(|| petkit::weather::current(&cache.hours, clock))
            .flatten()
    }

    /// 看辦公日曆（含使用者在提醒頁手動設的「這天放假／上班」）；同一天只算一次。
    fn day_info(&mut self, date: chrono::NaiveDate) -> &DayInfo {
        if self.day_info.as_ref().is_none_or(|i| i.date != date) {
            let overrides = petkit::reminders::ReminderFile::load(&paths::reminders_file())
                .map(|f| f.day_overrides)
                .unwrap_or_default();
            let (calendar, _) =
                petkit::holidays::load_calendar(&paths::holiday_cache_dir(), overrides);
            self.day_info = Some(DayInfo {
                date,
                workday: calendar.is_workday(date),
                festival: calendar.festival(date).map(str::to_owned),
            });
        }
        self.day_info.as_ref().expect("filled above")
    }

    /// 今天有見到（使用者在電腦前、牠在桌面上）就把今天算進陪伴天數；第一天與紀念日等牠有空時講一句。
    fn count_day(&mut self, now: f64) {
        if !self.hidden && idle_input_secs() < PRESENT_IDLE_SECS {
            let today = local_now().date();
            let c = self
                .companions
                .pets
                .entry(self.pack.id.clone())
                .or_default();
            if c.visit(today) {
                let days = c.days;
                log!("days together with {}: {days}", self.pack.id);
                if let Err(e) = self.companions.save(&paths::companion_file()) {
                    log!("save companion failed: {e}");
                }
                if days == 1 || companion::is_milestone(days) {
                    self.pending_milestone = Some((today, days));
                }
            }
        }
        // 專注中先留著，專注完再慶祝（不然 `say` 會把它擋掉，那一天的紀念就沒了）。
        let free = self.overhead() == Overhead::Free
            && !self.hidden
            && self.transition.is_none()
            && now >= MILESTONE_AFTER_SECS
            && !self.focusing();
        if !free {
            return;
        }
        let Some((_, days)) = self.pending_milestone.take() else {
            return;
        };
        self.pet.cheer(now);
        self.effects.spawn(Emote::Star, now);
        if self.config.talk != Talk::Never {
            let text = chatter::milestone_line(days, self.config.given_name(&self.pack.id));
            self.say(
                Say {
                    text,
                    emote: Some(Emote::Hearts),
                    secs: MILESTONE_SAY_SECS,
                    reply: false,
                },
                now,
            );
        }
    }

    /// 開口講一句：泡泡＋講話動作（＋表情）。
    /// 桌寵講話的唯一出口：專注中只講回應使用者的話（`Say::reply`），自己找話講的一律不講。
    fn say(&mut self, say: Say, now: f64) {
        if !say.reply && self.focusing() {
            log!("hushed while focusing: {}", say.text);
            return;
        }
        log!("say: {}", say.text);
        self.pet.talk(say.secs, now);
        if let Some(e) = say.emote {
            self.effects.spawn(e, now);
        }
        self.speech_count += 1;
        self.speech = Some(Speech {
            text: say.text,
            secs: f64::from(say.secs),
            left: f64::from(say.secs),
        });
    }

    /// 點了桌寵：講「等一下有什麼事」的下一件，有講回傳 `true`。
    /// 連著點（上一張還在、或剛點過）就往下講；隔一陣子再點重新整理一輪。
    /// 這一輪講完了收掉那張框、回 `false`，交給閒聊回一句（再連戳就抗議）。
    fn answer_click(&mut self, now: f64) -> bool {
        let showing = self
            .cards
            .iter()
            .any(|q| q.owner == CORE_OWNER && q.key == ASK_CARD_KEY);
        if !showing && now - self.last_ask > ASK_ROUND_GAP_SECS {
            self.asking = self
                .upcoming(local_now())
                .into_iter()
                .map(|u| u.card)
                .collect();
        }
        self.last_ask = now;
        let Some(card) = self.asking.pop_front() else {
            self.cards.withdraw(CORE_OWNER, ASK_CARD_KEY);
            return false;
        };
        // 不響提醒音：這是使用者自己問的。
        self.cards.push_with(
            CORE_OWNER,
            ASK_CARD_KEY.into(),
            card,
            Showing {
                merge: false,
                reply: true,
            },
        );
        true
    }

    /// 現在問牠「等一下有什麼事」要講的，照要講的先後排好：剛剛自己消失的框（講過一次就不再講）、
    /// 各功能接下來的事、休息提醒還剩多久。
    fn upcoming(&mut self, clock: chrono::NaiveDateTime) -> Vec<Upcoming> {
        let mut list = self.modules.upcoming(clock, &self.config);
        self.recent_notices
            .retain(|(at, _)| clock - *at <= RECENT_NOTICE_WINDOW);
        list.extend(self.recent_notices.drain(..).map(|(at, card)| Upcoming {
            kind: UpcomingKind::Missed,
            at,
            card,
        }));
        // 跟休息提醒本身同樣的條件：專注（含中間的休息）進行中不算。
        if self.config.features.reminders
            && self.config.rest_reminder
            && self.modules.session(clock).is_none()
            && let Some((left, used)) = self.chatter.rest_ahead(self.now(), self.rest_every_secs())
        {
            let at = clock + chrono::TimeDelta::seconds(left.ceil() as i64);
            let (title, time) = chatter::rest_ahead_line(
                left,
                used,
                self.rest_every_secs(),
                bubble::card_time(at, clock.date()),
            );
            list.push(Upcoming {
                kind: UpcomingKind::Rest,
                at,
                card: rest_card(title, time, Style::Notice),
            });
        }
        list.sort_by_key(|u| (u.kind, u.at));
        list
    }

    fn update_cards(&mut self, now: f64) -> Result<()> {
        let dt = (now - self.last_cards_tick).clamp(0.0, MAX_CARD_DT);
        let hovered = self.bubble.hovered();
        if let Some(s) = &mut self.speech {
            s.tick(dt, hovered);
        }
        // 頭上被比講話優先的佔了（框來了、打開便條紙），講到一半的話直接收掉；講完了也收掉。
        let above_speech = matches!(self.overhead(), Overhead::Decide | Overhead::Cards);
        if self
            .speech
            .as_ref()
            .is_some_and(|s| above_speech || s.left <= 0.0)
        {
            self.speech = None;
            self.pet.stop_talking(now);
        }
        if self.overhead() == Overhead::Decide {
            // 框留在佇列裡等，倒數也停（不算這段時間），便條紙、紙條收掉就照常跳。
            self.bubble.hide();
            OVER_BUTTON.set(false);
            self.last_cards_tick = now;
            self.pet.set_attention(false, now);
            return Ok(());
        }
        self.last_cards_tick = now;
        self.cards.notice_secs = f64::from(self.config.notice_linger_secs());
        let hovered = self.bubble.hovered();
        if self.cards_hovered && !hovered {
            self.cards.expanded = false;
        }
        self.cards_hovered = hovered;
        self.cards.refresh(hovered);
        let away = idle_input_secs() >= AWAY_SECS;
        let expired = self.cards.tick(dt, hovered || away);
        if !expired.is_empty() {
            for q in &expired {
                self.card_closed(q, CardAction::Dismiss);
                // 排程、別的程式自己跳的提示框才記（按 ✕ 收掉的是看過了，回應使用者的是他自己叫的）。
                if matches!(q.card, Card::Notice { .. }) && !q.show.reply {
                    if self.recent_notices.len() >= RECENT_NOTICE_MAX {
                        self.recent_notices.pop_front();
                    }
                    self.recent_notices.push_back((local_now(), q.card.clone()));
                }
            }
            self.cards.refresh(hovered);
        }
        if std::mem::take(&mut self.chime_due)
            && self.config.reminder_sound
            && now - self.last_chime >= CHIME_GAP_SECS
        {
            play_reminder_sound();
            self.last_chime = now;
        }
        let shown = |q: &card_stack::Item| Shown {
            id: q.seq,
            card: q.card.clone(),
            opens: self.card_click(q).is_some(),
        };
        // 上面那區可能是好幾則併成的提示清單：全部都打得開同一頁（都是傳話）才能點。
        let top = self.cards.top_card().map(|card| Shown {
            id: self.cards.top().map_or(0, |q| q.seq),
            card,
            opens: self.top_click().is_some(),
        });
        let front = self.cards.front().map(shown);
        if top.is_some() || front.is_some() {
            let scene = CardScene {
                top,
                progress: self.cards.top_progress(),
                top_waiting: self.cards.top_waiting(),
                front,
                behind: self.cards.behind().iter().map(|q| q.card.clone()).collect(),
                waiting: self.modules.waiting(),
                expanded: self.cards.expanded,
                snooze: Snooze(
                    self.config
                        .snooze_choices(self.cards.front().is_some_and(|q| {
                            q.owner == focus_module::ID
                                || (q.owner == "core" && q.key == REST_CARD_KEY)
                        })),
                ),
            };
            self.bubble.set_scene(scene, now);
        } else {
            match &self.speech {
                Some(s) => {
                    let scene = CardScene {
                        front: Some(Shown {
                            id: u64::MAX - self.speech_count,
                            card: Card::Speech {
                                text: s.text.clone(),
                            },
                            opens: false,
                        }),
                        progress: (1.0 - s.left / s.secs).clamp(0.0, 1.0) as f32,
                        ..CardScene::default()
                    };
                    self.bubble.set_scene(scene, now);
                    self.bubble.set_fade((s.left / SPEECH_FADE_SECS) as f32);
                }
                None => {
                    self.bubble.hide();
                    OVER_BUTTON.set(false);
                }
            }
        }
        let attention = self
            .cards
            .front()
            .is_some_and(|q| matches!(q.card, Card::Confirm { .. } | Card::Missed { .. }));
        self.pet.set_attention(attention || self.drop_hover, now);

        let work = work_area(monitor_at(self.pet.x, self.pet.y));
        let head = if self.hidden {
            // 桌寵躲起來了（全螢幕時照樣跳提醒）：卡片放在螢幕右下角，跟系統通知同一個地方。
            let inset = HIDDEN_CARD_INSET_DIP * self.dpi_scale();
            // 卡片以這個點置中：往左退半張卡，右邊才會跟下緣一樣留出距離。
            let half_card = bubble::CARD_WIDTH_DIP * self.dpi_scale() / 2.0;
            Vector2 {
                X: work.right as f32 - inset - half_card,
                Y: work.bottom as f32 - inset,
            }
        } else {
            let ratio = self
                .pack
                .states
                .get(&self.anim.source)
                .map_or(1.0, |s| s.height_ratio);
            Vector2 {
                X: self.pet.x,
                Y: self.pet.y - bubble_head_height(self.sprites.base_height, ratio),
            }
        };
        self.bubble
            .update(now, head, work, self.dpi_scale(), &self.palette)
    }

    fn begin_switch(&mut self, target: String, save: bool) {
        if self.transition.as_ref().is_some_and(|t| t.target == target) {
            return;
        }
        self.transition = Some(Transition {
            phase: Phase::Out,
            start: self.now(),
            target,
            save,
            arrived: false,
        });
    }

    /// 換桌寵的過場；回傳這一格桌寵的大小比例（0～1）。
    fn advance_transition(&mut self, now: f64) -> Result<f32> {
        let Some(t) = &self.transition else {
            return Ok(1.0);
        };
        let p = ((now - t.start)
            / if t.phase == Phase::Out {
                SWITCH_OUT_SECS
            } else {
                SWITCH_IN_SECS
            }) as f32;
        match t.phase {
            Phase::Out if p < 1.0 => Ok(1.0 - theme::ease(theme::MOTION_EASE_IN, p)),
            Phase::Out => {
                let (target, save) = (t.target.clone(), t.save);
                let before = self.pack.id.clone();
                self.swap_pet(&target, save)?;
                self.transition = Some(Transition {
                    phase: Phase::In,
                    // 讀圖要 0.1 秒以上，用這一格開頭的 `now` 起算的話，彈出來最明顯的前半段會被跳過。
                    start: self.now(),
                    target,
                    save,
                    arrived: self.pack.id != before,
                });
                Ok(0.0)
            }
            Phase::In if p < 1.0 => Ok(theme::ease(theme::MOTION_SPRING, p).max(0.0)),
            Phase::In => {
                let arrived = t.arrived;
                self.transition = None;
                if arrived {
                    let ctx = self.talk_ctx(now);
                    if let Some(say) = self.chatter.arrived(&ctx) {
                        self.pet.cheer(now);
                        self.say(say, now);
                    }
                }
                Ok(1.0)
            }
        }
    }

    fn swap_pet(&mut self, id: &str, save: bool) -> Result<()> {
        let pack = match pack::load(&self.pets_dir.join(id)) {
            Ok(p) => p,
            Err(e) => {
                self.enqueue_reply("core", "info".into(), pack_failed_card(&e));
                return Ok(());
            }
        };
        let dpi = self.sprites.dpi;
        let height = px_height(&self.config, dpi);
        // 先丟掉舊的圖再載新的，兩隻不會同時佔記憶體；新的圖解碼失敗就把舊的載回來。
        self.sprites.states.clear();
        let target = self.renderer.canvas.target();
        let (pack, sprites) = match self.wic.load_pet(&pack, &target, height, dpi) {
            Ok(s) => (pack, s),
            Err(e) => {
                self.enqueue_reply(
                    "core",
                    "info".into(),
                    Card::warning("這隻桌寵的圖讀不進來", Some(e.message())),
                );
                let old =
                    pack::load(&self.pack.dir).map_err(|e| Error::new(E_FAIL, e.to_string()))?;
                let sprites = self.wic.load_pet(&old, &target, height, dpi)?;
                (old, sprites)
            }
        };
        self.sprites = sprites;
        self.tray.set_icon(pet_icon(&self.wic, &pack, dpi)?);
        self.chatter.set_pet_chat(pack.chat.clone());
        self.chatter
            .set_tips(chatter::feature_tips(&self.config, &pack.id));
        self.pack = pack;
        self.refresh_palette();
        self.anim.state = "";
        self.resize_window()?;
        log!("switched to pet '{}'", self.pack.id);
        if save && self.config.pet != id {
            self.config.pet = id.to_owned();
            let path = paths::config_file();
            if let Err(e) = self.config.save(&path) {
                log!("save config failed: {e}");
            }
            self.config_stamp = stamp(&path);
        }
        Ok(())
    }

    fn advance_anim(&mut self, state: &'static str, dt: f32) {
        if self.anim.state != state {
            let (source, own) = match self.pack.resolve(state) {
                Some(r) => (r.source.to_owned(), r.own),
                None => (states::IDLE.to_owned(), false),
            };
            let variant = self.pick_variant(&source);
            self.anim = Anim {
                state,
                source,
                own,
                variant,
                frame: 0,
                elapsed_ms: 0.0,
            };
            return;
        }
        let loaded = &self.sprites.states[&self.anim.source];
        let durations = &loaded.variants[self.anim.variant].durations_ms;
        if durations.len() <= 1 {
            return;
        }
        self.anim.elapsed_ms += dt * 1000.0;
        while self.anim.elapsed_ms >= durations[self.anim.frame] as f32 {
            self.anim.elapsed_ms -= durations[self.anim.frame] as f32;
            if self.anim.frame + 1 < durations.len() {
                self.anim.frame += 1;
            } else if loaded.looping {
                self.anim.frame = 0;
            } else {
                self.anim.elapsed_ms = 0.0;
                break;
            }
        }
    }

    fn run_demo(&mut self, name: Option<&str>, variant: Option<&str>) {
        if let Some(id) = variant {
            self.forced_variant = Some(id.to_owned());
            self.anim.state = "";
            return;
        }
        let demo = match name.unwrap_or_default() {
            "hop" => Demo::Hop,
            "look" => Demo::Look,
            "stretch" => Demo::Stretch,
            "doze" => Demo::Doze,
            "petted" => Demo::Petted,
            "walk" => Demo::Walk { secs: 3.0 },
            "climb" => Demo::ClimbLeft,
            "sleep" => Demo::Sleep,
            "sit" => Demo::Sit,
            "yawn" => Demo::Yawn,
            "talk" => Demo::Talk,
            "dizzy" => Demo::Dizzy,
            other => {
                log!("unknown demo '{other}'");
                return;
            }
        };
        let (now, env) = (self.now(), self.env());
        self.pet.start_demo(demo, now, &env);
    }

    /// 依權重隨機挑一個變化款（測試指令指定了就用指定的）。
    fn pick_variant(&mut self, source: &str) -> usize {
        if let Some(id) = self.forced_variant.take()
            && let Some(i) = self.pack.states[source]
                .variants
                .iter()
                .position(|v| v.id == id)
        {
            return i;
        }
        let variants = &self.sprites.states[source].variants;
        let total: u32 = variants.iter().map(|v| v.weight).sum();
        if total == 0 || variants.len() == 1 {
            return 0;
        }
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        let mut pick = (self.rng % total as u64) as u32;
        for (i, v) in variants.iter().enumerate() {
            if pick < v.weight {
                return i;
            }
            pick -= v.weight;
        }
        0
    }

    /// 桌寵被放到另一個縮放比例的螢幕上 → 用新的比例重新縮圖。
    fn reload_if_dpi_changed(&mut self) -> Result<()> {
        if self.pet.is_dragging() {
            return Ok(());
        }
        let dpi = monitor_dpi(monitor_at(self.pet.x, self.pet.y));
        if dpi == self.sprites.dpi {
            return Ok(());
        }
        self.sprites.states.clear();
        self.sprites = self.wic.load_pet(
            &self.pack,
            &self.renderer.canvas.target(),
            px_height(&self.config, dpi),
            dpi,
        )?;
        self.anim.state = "";
        log!("dpi changed to {dpi}; sprites reloaded");
        self.resize_window()
    }

    fn resize_window(&mut self) -> Result<()> {
        let (w, h) = window_size(&self.sprites);
        self.window_size = (w, h);
        self.renderer.canvas.ensure_size(w, h)
    }

    /// 從選單（或測試指令）藏起來／叫出來：下一格就生效，並馬上存檔。
    fn set_user_hidden(&mut self, hidden: bool) {
        if self.user_hidden == hidden {
            return;
        }
        self.user_hidden = hidden;
        self.last_busy_check = f64::NEG_INFINITY;
        self.save_state();
    }

    fn save_state(&mut self) {
        let now = self.now();
        let state = RuntimeState {
            position: Some((self.pet.x.round() as i32, self.pet.y.round() as i32)),
            chatter: self.chatter.saved(now, local_now()),
            milestone: self.pending_milestone,
            cards: self.saved_cards(),
            rest_at: self.rest_at,
            pet_hidden: self.user_hidden,
            bento_on: self.bento_on,
            last_critter: self.last_critter,
            show_in_secs: Some(self.shows.in_secs(now)),
            last_show: self.shows.last(),
            snip_color: self.snip_style.custom,
        };
        let result = serde_json::to_vec_pretty(&state)
            .map_err(std::io::Error::other)
            .and_then(|b| write_atomic(&paths::state_file(), &b));
        if let Err(e) = result {
            log!("save state failed: {e}");
        }
        self.saved_marks = Some(self.state_marks());
        self.last_state_save = now;
    }

    /// 佇列裡要按完成的卡（「稍後」的選項打開著的話存成收起來的樣子）。
    fn saved_cards(&self) -> Vec<SavedCard> {
        self.cards
            .iter()
            .filter(|q| q.card.needs_done())
            .map(|q| {
                let mut card = q.card.clone();
                if let Card::Confirm { snooze_open, .. } = &mut card {
                    *snooze_open = false;
                }
                SavedCard {
                    owner: q.owner.to_owned(),
                    key: q.key.clone(),
                    card,
                }
            })
            .collect()
    }

    fn state_marks(&self) -> StateMarks {
        let c = self.chatter.saved(self.now(), local_now());
        StateMarks {
            cards: self.saved_cards(),
            greeted_on: c.greeted_on,
            moments_day: c.moments_day,
            moments_done: c.moments_done,
            milestone: self.pending_milestone,
        }
    }

    /// 剛開起來：上次沒按掉的卡交回給丟出它的功能，它說還要（可能換成最新的內容）才再跳。
    fn restore_cards(&mut self, saved: Vec<SavedCard>) {
        let now = local_now();
        for s in saved {
            match self.restore_card(&s.owner, &s.key, s.card, now) {
                Some((owner, card)) => self.enqueue(owner, s.key, card),
                None => log!("not restoring card {}:{}", s.owner, s.key),
            }
        }
    }

    /// 換日：佇列裡還沒按掉的卡照今天重畫，原地換掉（不重跳、不響）。說不用再跳的照原樣留著，等使用者按。
    fn redraw_cards_for_new_day(&mut self, now: chrono::NaiveDateTime) {
        let waiting: Vec<(u64, &'static str, String, Card)> = self
            .cards
            .iter()
            .filter(|q| q.card.needs_done())
            .map(|q| (q.seq, q.owner, q.key.clone(), q.card.clone()))
            .collect();
        for (seq, owner, key, old) in waiting {
            let Some((_, mut card)) = self.restore_card(owner, &key, old.clone(), now) else {
                continue;
            };
            if let (
                Card::Confirm {
                    snooze_open: was_open,
                    ..
                },
                Card::Confirm { snooze_open, .. },
            ) = (&old, &mut card)
            {
                *snooze_open = *was_open;
            }
            if let Some(q) = self.cards.iter_mut().find(|q| q.seq == seq) {
                q.card = card;
            }
        }
    }

    /// 還沒按掉的卡交回給丟出它的功能（核心自己的卡在這裡處理）。
    fn restore_card(
        &mut self,
        owner: &str,
        key: &str,
        card: Card,
        now: chrono::NaiveDateTime,
    ) -> Option<(&'static str, Card)> {
        if owner == CORE_OWNER {
            restore_core_card(key, card, self.rest_at, now).map(|c| (CORE_OWNER, c))
        } else {
            self.modules.restore_card(owner, key, card, now)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicking_a_card_opens_its_page_or_saved_picture() {
        let item = |owner, key: &str| card_stack::Item {
            seq: 1,
            owner,
            key: key.into(),
            card: Card::Speech {
                text: String::new(),
            },
            show: card_stack::Showing {
                merge: false,
                reply: false,
            },
        };
        let page = |q: &card_stack::Item| card_click(q, None);
        assert_eq!(
            page(&item(relay_module::ID, "#1")),
            Some(CardClick::Settings(SETTINGS_PAGE_RELAY))
        );
        assert_eq!(
            page(&item(weather_module::ID, "today:2026-12-09")),
            Some(CardClick::Settings("weather"))
        );
        assert_eq!(
            page(&item(weather_module::ID, "tomorrow:2026-12-09")),
            Some(CardClick::Settings("weather-tomorrow"))
        );
        assert_eq!(page(&item("core", "x")), None);
        assert_eq!(
            page(&item(
                "core",
                &snip_glue::hotkey_taken_key(SETTINGS_PAGE_CLICKER)
            )),
            Some(CardClick::Settings(SETTINGS_PAGE_CLICKER)),
            "a key another program took: open the page to pick another"
        );
        let saved = Path::new(r"C:\截圖\截圖_1.png");
        assert_eq!(
            card_click(&item("core", SNIP_SAVED_KEY), Some(saved)),
            Some(CardClick::Reveal(saved.to_owned()))
        );
        assert_eq!(card_click(&item("core", "info"), Some(saved)), None);
    }

    #[test]
    fn speech_waits_while_hovered_and_comes_back_from_fading() {
        let mut s = Speech {
            text: String::new(),
            secs: 5.0,
            left: 5.0,
        };
        s.tick(2.0, true);
        assert_eq!(s.left, 5.0, "hovered: no countdown");
        s.tick(4.9, false);
        assert!(s.left < SPEECH_FADE_SECS, "fading out");
        s.tick(0.1, true);
        assert_eq!(
            s.left, SPEECH_FADE_SECS,
            "hovering mid-fade makes it opaque again"
        );
    }

    #[test]
    fn bubble_rises_with_poses_taller_than_standing() {
        assert_eq!(bubble_head_height(100.0, 1.82), 182.0, "海豚立起來說話");
        assert_eq!(bubble_head_height(100.0, 0.55), 100.0, "睡覺時泡泡不往下掉");
    }

    #[test]
    fn pressing_ctrl_mid_drag_does_not_make_the_pet_catch_the_drop() {
        assert!(wants_through(true, true, true, true));
    }

    #[test]
    fn saved_files_with_old_style_names_still_load() {
        let state: RuntimeState = serde_json::from_str(
            r#"{ "cards": [{ "owner": "core", "key": "rest", "card": { "Reminder": { "title": "休息一下", "time": "15:20", "snooze_open": false, "icon": "Cup" } } }] }"#,
        )
        .unwrap();
        assert!(matches!(&state.cards[0].card, Card::Confirm { title, .. } if title == "休息一下"));
        let styles: Vec<Style> = serde_json::from_str(r#"["card", "auto"]"#).unwrap();
        assert_eq!(styles, [Style::Confirm, Style::Notice]);
        let icon: crate::icons::Icon = serde_json::from_str(r#""CircleCheck""#).unwrap();
        assert_eq!(icon, crate::icons::Icon::Check);
    }

    #[test]
    fn the_picked_snip_colour_survives_a_restart() {
        let picked = RuntimeState {
            snip_color: Some([1, 2, 3]),
            ..RuntimeState::default()
        };
        let back: RuntimeState =
            serde_json::from_str(&serde_json::to_string(&picked).unwrap()).unwrap();
        assert_eq!(back.snip_color, Some([1, 2, 3]));
    }

    #[test]
    fn hidden_pet_stays_hidden_after_restart() {
        let old: RuntimeState = serde_json::from_str(r#"{ "position": [1, 2] }"#).unwrap();
        assert!(!old.pet_hidden, "舊版的狀態檔：照常顯示");
        let hidden = RuntimeState {
            pet_hidden: true,
            ..old
        };
        let back: RuntimeState =
            serde_json::from_str(&serde_json::to_string(&hidden).unwrap()).unwrap();
        assert!(back.pet_hidden);
    }

    #[test]
    fn eats_its_own_lunch_once_a_day_in_the_window_even_across_a_restart() {
        let at = |d: u32, h: u32, m: u32| {
            chrono::NaiveDate::from_ymd_opt(2026, 12, d)
                .unwrap()
                .and_hms_opt(h, m, 0)
                .unwrap()
        };
        assert!(!bento_time(at(1, 11, 29), None));
        assert!(bento_time(at(1, 11, 30), None));
        assert!(bento_time(at(1, 11, 49), None));
        assert!(!bento_time(at(1, 11, 50), None));

        let ate = RuntimeState {
            bento_on: Some(at(1, 11, 35).date()),
            ..RuntimeState::default()
        };
        let back: RuntimeState =
            serde_json::from_str(&serde_json::to_string(&ate).unwrap()).unwrap();
        assert!(
            !bento_time(at(1, 11, 40), back.bento_on),
            "same day after restart"
        );
        assert!(bento_time(at(2, 11, 40), back.bento_on), "next day");
    }

    #[test]
    fn next_critter_differs_from_the_last_one_even_across_a_restart() {
        let saw = RuntimeState {
            last_critter: Some(CritterKind::Bee),
            ..RuntimeState::default()
        };
        let back: RuntimeState =
            serde_json::from_str(&serde_json::to_string(&saw).unwrap()).unwrap();
        for i in 0..10 {
            assert_ne!(
                CritterKind::pick_other(back.last_critter, i as f32 / 10.0),
                CritterKind::Bee
            );
        }
    }

    #[test]
    fn state_file_keeps_old_fields_and_round_trips_unhandled_cards() {
        // 舊版只存了位置和打招呼的日子：照樣讀得懂。
        let old: RuntimeState =
            serde_json::from_str(r#"{ "position": [1, 2], "greeted_on": "2026-11-24" }"#).unwrap();
        assert_eq!(
            (old.position, old.chatter.greeted_on),
            (Some((1, 2)), chrono::NaiveDate::from_ymd_opt(2026, 11, 24))
        );
        let card = Card::Confirm {
            title: "休息一下".into(),
            time: "15:20".into(),
            snooze_open: false,
            icon: REST_CARD_ICON,
            rain: None,
        };
        let state = RuntimeState {
            cards: vec![SavedCard {
                owner: CORE_OWNER.into(),
                key: REST_CARD_KEY.into(),
                card: card.clone(),
            }],
            ..old
        };
        let back: RuntimeState =
            serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        assert_eq!(back.cards, state.cards);
        let day = |d: u32, h: u32, m: u32| {
            chrono::NaiveDate::from_ymd_opt(2026, 11, d)
                .unwrap()
                .and_hms_opt(h, m, 0)
                .unwrap()
        };
        let rest_at = Some(day(24, 15, 20));
        assert_eq!(
            restore_core_card(REST_CARD_KEY, card.clone(), rest_at, day(24, 16, 0)),
            Some(card.clone()),
            "an unhandled rest reminder comes back"
        );
        assert_eq!(
            restore_core_card("test", card.clone(), rest_at, day(24, 16, 0)),
            None,
            "the sample card does not"
        );
        let next_day = Card::Confirm {
            title: "休息一下".into(),
            time: "11/24 15:20".into(),
            snooze_open: false,
            icon: REST_CARD_ICON,
            rain: None,
        };
        assert_eq!(
            restore_core_card(REST_CARD_KEY, card, rest_at, day(25, 8, 0)),
            Some(next_day),
            "seen the next day, it carries the date"
        );
    }
}
