//! 區域截圖接進核心：全域快捷鍵、框選畫面的視窗程序、框完之後複製、存檔或釘到螢幕上。

use petkit::hotkey::Hotkey;
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, RegisterHotKey, UnregisterHotKey, VK_CONTROL, VK_MENU, VK_SHIFT, VK_SPACE,
};

use super::ime::{self, Typed};
use super::*;
use crate::snip::{Held, Outcome, Snip, SnipInput};
use crate::snip_io::{self, Image};
use crate::snip_mark::Style;
use crate::snip_uia;

const SNIP_CLASS: PCWSTR = w!("YoubanDesktopPet.Snip");
/// 全域快捷鍵的編號（`WM_HOTKEY` 帶回來的）。
const HOTKEY_SNIP: i32 = 1;
const HOTKEY_PIN: i32 = 2;
const HOTKEY_PINS_HIDE: i32 = 3;
const HOTKEY_CLICKER: i32 = 4;
const HOTKEY_CLICKER_STOP: i32 = 5;

/// 這組快捷鍵在設定的哪一頁。
fn hotkey_page(id: i32) -> &'static str {
    match id {
        HOTKEY_CLICKER | HOTKEY_CLICKER_STOP => SETTINGS_PAGE_CLICKER,
        _ => SETTINGS_PAGE_SNIP,
    }
}

/// 「快捷鍵被別的程式拿走了」那個框的 key（設定的每一頁一個）：點它打開那一頁換一組。
pub(super) fn hotkey_taken_key(page: &str) -> String {
    format!("hotkey-taken:{page}")
}

/// 快捷鍵被別的程式佔走了：講是哪幾組、接下來會怎樣，底下一顆鈕去設定換一組。
pub fn hotkey_taken_card(keys: &[Hotkey]) -> Card {
    let names: Vec<String> = keys.iter().map(ToString::to_string).collect();
    Card::Info {
        title: format!("{} 被拿走了～", names.join("、")),
        detail: Some("等別的程式放開，我就接回來喔".into()),
        tone: crate::bubble::Tone::Warning,
        link: Some("換一組快捷鍵".into()),
    }
}

/// 存檔的檔名（不含副檔名）：截下來的時間。
fn snip_file_stem() -> String {
    format!("截圖_{}", chrono::Local::now().format("%Y%m%d_%H%M%S"))
}
/// 快速存檔後的「存好囉」：檔名寫在標題底下（跟吃檔案的框一樣），底下一顆鈕講存在哪、點了打開（`SNIP_SAVED_KEY`）。
/// 只寫資料夾名稱：整條路徑太長，還會露出使用者名稱（截圖分享出去時）。
pub fn snip_saved_card(path: &Path) -> Card {
    let link = match path.parent().and_then(|p| p.file_name()) {
        Some(name) => format!("打開「{}」資料夾", name.to_string_lossy()),
        None => "打開資料夾".to_owned(),
    };
    Card::Info {
        title: "幫你存好囉～".into(),
        detail: path.file_name().map(|n| n.to_string_lossy().into_owned()),
        tone: crate::bubble::Tone::Success,
        link: Some(link),
    }
}

/// 打開檔案總管、選好這個檔案。
pub(super) fn reveal_in_explorer(path: &Path) {
    use std::os::windows::process::CommandExt;
    // 剛被點的是柚伴：不讓出前景權的話，檔案總管已經開著那個資料夾時只會在工作列上閃。
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    // 檔案總管自己解析命令列，認的寫法是 `/select,"路徑"`：引號要自己放在逗號後面。
    let spawned = std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn();
    if let Err(e) = spawned {
        log!("reveal {} failed: {e}", path.display());
    }
}

/// 被別的程式佔走的快捷鍵多久再試一次：那個程式關掉之後柚伴自己接手，設定程式上的紅字跟著消失。
const HOTKEY_RETRY_SECS: f64 = 10.0;
/// 按鍵訊息 lParam 的第 30 位元：按下前就已經是按著的（自動重複）。
const KEY_WAS_DOWN: isize = 1 << 30;

pub(super) fn register() -> Result<()> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            // 收雙擊：雙擊框裡面 = 複製。
            style: CS_DBLCLKS,
            lpfnWndProc: Some(snip_proc),
            hInstance: instance,
            lpszClassName: SNIP_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            return Err(Error::from_thread());
        }
    }
    Ok(())
}

fn key_down(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(i32::from(vk.0)) < 0 }
}

impl From<Typed> for SnipInput {
    fn from(t: Typed) -> Self {
        match t {
            Typed::Text(s) => SnipInput::Text(s),
            Typed::Composing(s) => SnipInput::Composing(s),
            Typed::Composed(s) => SnipInput::Composed(s),
        }
    }
}

extern "system" fn snip_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if let Some(r) = ime::message(hwnd, msg, wparam, lparam, crate::snip::caret(), |t| {
        push(Event::Snip(t.into()))
    }) {
        return r;
    }
    let (x, y) = client_xy(lparam);
    let (x, y) = (x as i32, y as i32);
    let held = || Held {
        shift: key_down(VK_SHIFT),
        space: key_down(VK_SPACE),
        ctrl: key_down(VK_CONTROL),
    };
    let input = match msg {
        WM_LBUTTONDOWN => Some(SnipInput::Down(x, y, held())),
        WM_MOUSEMOVE => Some(SnipInput::Move(x, y, held())),
        WM_LBUTTONUP => Some(SnipInput::Up(x, y, held())),
        WM_LBUTTONDBLCLK => Some(SnipInput::DoubleClick(x, y, held())),
        WM_RBUTTONUP => Some(SnipInput::RightClick),
        WM_MOUSEWHEEL => Some(SnipInput::Wheel(i32::from((wparam.0 >> 16) as u16 as i16))),
        snip_uia::WM_SNIP_FOUND => Some(SnipInput::Found),
        WM_KEYDOWN | WM_SYSKEYDOWN => Some(SnipInput::Key {
            vk: wparam.0 as u16,
            ctrl: key_down(VK_CONTROL),
            shift: key_down(VK_SHIFT),
            alt: key_down(VK_MENU),
            repeat: lparam.0 & KEY_WAS_DOWN != 0,
        }),
        WM_PAINT => {
            unsafe {
                let _ = ValidateRect(Some(hwnd), None);
            }
            Some(SnipInput::Paint)
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_SETCURSOR => {
            unsafe {
                if let Ok(c) = LoadCursorW(None, crate::snip::cursor()) {
                    SetCursor(Some(c));
                }
            }
            return LRESULT(1);
        }
        _ => None,
    };
    match input {
        Some(i) => {
            push(Event::Snip(i));
            LRESULT(0)
        }
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

impl App {
    /// 照設定註冊截圖的全域快捷鍵（設定改了就重來），結果寫給設定程式看（被別的程式佔走的標出來）。
    /// 設定裡的截圖／釘圖快捷鍵實際有沒有在用：截圖關著時一個都不登記（組合鍵讓給別的程式），
    /// 選單上也就不標。
    pub(super) fn live_hotkey(&self, key: Option<Hotkey>) -> Option<Hotkey> {
        key.filter(|_| self.config.features.snip)
    }

    /// 柚伴全部的全域快捷鍵都在這裡登記（連點的也是）：被佔走時一起重試、一起寫給設定程式看。
    pub(super) fn sync_hotkeys(&mut self) {
        let wanted = [
            (HOTKEY_SNIP, self.live_hotkey(self.config.snip_key)),
            (HOTKEY_PIN, self.live_hotkey(self.config.pin_key)),
            (
                HOTKEY_PINS_HIDE,
                self.live_hotkey(self.config.pins_hide_key),
            ),
            (
                HOTKEY_CLICKER,
                self.config
                    .clicker_key
                    .filter(|_| self.config.features.clicker),
            ),
            (
                HOTKEY_CLICKER_STOP,
                self.config
                    .clicker_stop_key
                    .filter(|_| self.config.features.clicker),
            ),
        ];
        if self.hotkeys == Some(wanted) {
            return;
        }
        self.hotkeys = Some(wanted);
        let mut missing = Vec::new();
        let mut hooked = Vec::new();
        for (id, key) in wanted {
            unsafe {
                let _ = UnregisterHotKey(Some(self.hwnd), id);
            }
            match key {
                Some(key) if crate::key_hook::needs_hook(&key) => hooked.push((id, key)),
                Some(key) if !self.register_hotkey(id, key) => missing.push((id, key)),
                _ => {}
            }
        }
        crate::key_hook::set(self.hwnd, hooked);
        self.set_missing_hotkeys(missing);
    }

    /// 被佔走的快捷鍵隔一陣子再試一次（只有結果變了才記 log、改狀態檔）。
    pub(super) fn retry_hotkeys(&mut self, now: f64) {
        if self.hotkeys_missing.is_empty() || now - self.hotkeys_retried < HOTKEY_RETRY_SECS {
            return;
        }
        self.hotkeys_retried = now;
        let hwnd = self.hwnd;
        let still: Vec<_> = self
            .hotkeys_missing
            .iter()
            .copied()
            .filter(|&(id, key)| {
                let ok =
                    unsafe { RegisterHotKey(Some(hwnd), id, key.modifiers(), key.key) }.is_ok();
                if ok {
                    log!("hotkey {key} registered after it was freed");
                }
                !ok
            })
            .collect();
        if still.len() != self.hotkeys_missing.len() {
            self.set_missing_hotkeys(still);
        }
    }

    /// 被佔走的換了一批：寫給設定程式看（那一列標紅），桌寵也講一聲（每一頁一個框）——
    /// 剛被佔走的才講，一直佔著的不重複講；那一頁的都接回來了就把還沒消失的框收掉。
    fn set_missing_hotkeys(&mut self, missing: Vec<(i32, Hotkey)>) {
        let status = petkit::hotkey::Status {
            unavailable: missing.iter().map(|&(_, key)| key).collect(),
        };
        if let Err(e) = status.save(&paths::hotkey_status_file()) {
            log!("save hotkey status failed: {e}");
        }
        for page in [SETTINGS_PAGE_SNIP, SETTINGS_PAGE_CLICKER] {
            let on_page = |keys: &[(i32, Hotkey)]| -> Vec<Hotkey> {
                keys.iter()
                    .filter(|&&(id, _)| hotkey_page(id) == page)
                    .map(|&(_, key)| key)
                    .collect()
            };
            let (before, now) = (on_page(&self.hotkeys_missing), on_page(&missing));
            let key = hotkey_taken_key(page);
            if now.is_empty() {
                self.cards.withdraw(CORE_OWNER, &key);
            } else if now.iter().any(|k| !before.contains(k)) {
                self.enqueue(CORE_OWNER, key, hotkey_taken_card(&now));
            }
        }
        self.hotkeys_missing = missing;
    }

    fn register_hotkey(&self, id: i32, key: Hotkey) -> bool {
        let result = unsafe { RegisterHotKey(Some(self.hwnd), id, key.modifiers(), key.key) };
        match &result {
            Ok(()) => log!("hotkey {key} registered"),
            Err(e) => log!("hotkey {key} unavailable: {e}"),
        }
        result.is_ok()
    }

    pub(super) fn hotkey(&mut self, id: i32) {
        match id {
            HOTKEY_SNIP => self.open_snip(),
            HOTKEY_PIN => self.pin_hotkey(),
            HOTKEY_PINS_HIDE => self.toggle_pins_hidden(),
            HOTKEY_CLICKER => self.clicker_hotkey(),
            HOTKEY_CLICKER_STOP => self.clicker_stop_hotkey(),
            _ => log!("unknown hotkey {id}"),
        }
    }

    /// 「幾秒後截圖」：先講一聲（泡泡講到要拍的時候），時間到才拍。
    pub(super) fn snip_later(&mut self) {
        let now = self.now();
        self.snip_at = Some(now + f64::from(SNIP_DELAY_SECS));
        self.say(
            Say {
                text: format!("{SNIP_DELAY_SECS} 秒後幫你拍喔～"),
                emote: None,
                secs: SNIP_DELAY_SECS as f32,
                reply: true,
            },
            now,
        );
    }

    pub(super) fn tick_snip_later(&mut self, now: f64) {
        if !self.snip_at.is_some_and(|at| now >= at) {
            return;
        }
        // 泡泡別拍進去：馬上收，不等下一格。
        self.speech = None;
        self.pet.stop_talking(now);
        self.bubble.hide();
        self.open_snip_after_close();
    }

    /// 開框選畫面：先拍下整個桌面（設定不拍桌寵就先把牠藏起來，拍完放回來）。
    pub(super) fn open_snip(&mut self) {
        self.open_snip_on(None, false);
    }

    /// 柚伴自己的視窗（選單、泡泡）剛收掉才開框選畫面：等它真的從畫面上消失再拍。
    pub(super) fn open_snip_after_close(&mut self) {
        self.open_snip_on(None, true);
    }

    /// 在第 `i` 張釘圖上畫重點：藏起它、拍螢幕，把它的原圖貼回原處再框好，畫完換掉那張釘圖。
    pub(super) fn edit_pin(&mut self, i: usize) {
        if self.snip.is_some() {
            return;
        }
        let pin = &mut self.pins[i];
        let image = pin.image().clone();
        let at = pin.origin();
        // 有一部分在螢幕外：整張拉回它所在的螢幕裡再畫，不然外面那塊會被切掉。
        let area = snip_io::pull_onto_screen(
            Area {
                left: at.x,
                top: at.y,
                right: at.x + image.width,
                bottom: at.y + image.height,
            },
            &snip_io::monitors(),
        );
        let at = POINT {
            x: area.left,
            y: area.top,
        };
        pin.set_hidden(true);
        self.editing_pin = Some((pin.hwnd().0 as isize, None));
        self.open_snip_on(Some((image, at)), true);
        match self.snip.as_mut() {
            Some(snip) => snip.select(area),
            // 沒打開（出錯了）：放回去。
            None => self.end_pin_edit(),
        }
    }

    /// 畫重點結束（取消、出錯）：釘圖原樣叫回來。
    fn end_pin_edit(&mut self) {
        let Some((h, _)) = self.editing_pin.take() else {
            return;
        };
        if let Some(pin) = self.pins.iter_mut().find(|p| p.hwnd().0 as isize == h) {
            pin.set_hidden(false);
        }
    }

    /// 打開框選畫面；`on` 是要貼回畫面上的釘圖（原圖與左上角，螢幕座標）；
    /// `just_closed` = 呼叫前剛收掉柚伴自己的視窗（選單、泡泡、要畫重點的釘圖）。
    fn open_snip_on(&mut self, on: Option<(Image, POINT)>, just_closed: bool) {
        self.snip_at = None;
        if self.snip.is_some() {
            log!("snip already open");
            return;
        }
        let started = std::time::Instant::now();
        let menu_closed = self.menu.take().is_some();
        let hidden = if self.config.snip_pet {
            Vec::new()
        } else {
            snip_io::own_visible_windows()
        };
        for &h in &hidden {
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
        // 等合成要幾十毫秒，按下快捷鍵時佔了開畫面的一大半：畫面上沒有東西要消失就不等。
        if just_closed || menu_closed || !hidden.is_empty() {
            snip_io::wait_for_compose();
        }
        let targets = snip_io::targets();
        let opened = snip_io::capture(self.config.snip_cursor).and_then(|mut shot| {
            if let Some((image, at)) = &on {
                shot.image
                    .paste(image, at.x - shot.origin.x, at.y - shot.origin.y);
            }
            Snip::open(
                &self.gfx,
                SNIP_CLASS,
                shot,
                targets.iter().map(|t| t.1).collect(),
                snip_io::screens(),
                self.palette,
                self.snip_style,
            )
        });
        for &h in &hidden {
            unsafe {
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }
        }
        match opened {
            Ok(mut snip) => {
                log!("snip opened, {} ms", started.elapsed().as_millis());
                snip.set_pin_key(self.config.pin_key.map(|k| k.to_string()));
                snip_uia::spawn(
                    targets.iter().map(|t| t.0).collect(),
                    snip.hwnd(),
                    snip.found(),
                );
                self.snip = Some(snip);
                // 自己也是蓋滿螢幕的最上層視窗：馬上排一次，牠的視窗都在它底下。
                self.last_topmost = f64::NEG_INFINITY;
            }
            Err(e) => {
                log!("snip failed: {e}");
                self.snip_error("截圖打不開耶～", e);
            }
        }
    }

    pub(super) fn snip_input(&mut self, input: SnipInput) -> Result<()> {
        let Some(snip) = self.snip.as_mut() else {
            return Ok(());
        };
        let result = snip.input(input);
        let (style, area) = (snip.style(), snip.area());
        if !matches!(result, Ok(None)) {
            self.snip_closed(style, area, result.as_ref().ok().and_then(Option::as_ref));
        }
        let outcome = match result {
            Ok(Some(outcome)) => outcome,
            Ok(None) => return Ok(()),
            Err(e) => {
                self.snip_error("截圖畫面出錯了耶～再截一次看看", e);
                return Ok(());
            }
        };
        self.snip_outcome(outcome);
        Ok(())
    }

    /// 框選畫面收掉：顏色粗細下次沿用；在釘圖上畫重點的話記下框在哪（畫好的換到那裡）。
    pub(super) fn snip_closed(
        &mut self,
        style: Style,
        area: Option<Area>,
        outcome: Option<&Outcome>,
    ) {
        self.snip = None;
        match (&mut self.editing_pin, outcome) {
            // 沒有結果（出錯）：釘圖放回去。
            (Some(_), None) => self.end_pin_edit(),
            (Some((_, at)), Some(_)) => *at = area,
            (None, _) => {}
        }
        let picked = style.custom != self.snip_style.custom;
        self.snip_style = style;
        if picked {
            self.save_state();
        }
    }

    /// 框選畫面收掉之後：複製、存檔、釘起來。
    pub(super) fn snip_outcome(&mut self, outcome: Outcome) {
        if self.editing_pin.is_some() {
            return self.pin_edited(outcome);
        }
        match outcome {
            Outcome::Cancel => log!("snip cancelled"),
            Outcome::Copy(image) => {
                if self.copy_snip(&image) {
                    self.show_copied();
                }
            }
            Outcome::Text(text) => match snip_io::copy_text(self.hwnd, &text) {
                Ok(()) => {
                    log!("color copied {text}");
                    self.show_copied();
                }
                Err(e) => self.snip_error("剪貼簿被別的程式拿著，我放不進去耶～", e),
            },
            Outcome::Save(image) => self.save_snip(None, &image),
            Outcome::QuickSave(image) => self.quick_save(&image),
            Outcome::Pin(image, at) => self.pin_image(image, at),
        }
    }

    /// 釘圖畫完重點：複製、存檔照做，再把釘圖換成畫好的那塊（放在框的位置）；取消就原樣放回。
    fn pin_edited(&mut self, outcome: Outcome) {
        let Some((h, area)) = self.editing_pin else {
            return;
        };
        let (image, at) = match outcome {
            Outcome::Copy(image) => {
                if self.copy_snip(&image) {
                    self.show_copied();
                }
                (image, None)
            }
            Outcome::Save(image) => {
                self.save_snip(None, &image);
                (image, None)
            }
            Outcome::QuickSave(image) => {
                self.quick_save(&image);
                (image, None)
            }
            Outcome::Pin(image, at) => (image, Some(at)),
            Outcome::Cancel | Outcome::Text(_) => {
                self.end_pin_edit();
                return self.snip_outcome(outcome);
            }
        };
        self.editing_pin = None;
        let at = at
            .or(area.map(|a| POINT {
                x: a.left,
                y: a.top,
            }))
            .unwrap_or_default();
        if let Some(pin) = self.pins.iter_mut().find(|p| p.hwnd().0 as isize == h)
            && let Err(e) = pin.replace(image, at)
        {
            log!("pin edit failed: {e}");
        }
    }

    /// 回傳有沒有放進剪貼簿（放不進去已經跟使用者講了）。
    pub(super) fn copy_snip(&mut self, image: &Image) -> bool {
        let copied = self
            .wic
            .png_bytes(image.width as u32, image.height as u32, &image.pixels)
            .and_then(|png| snip_io::copy_image(self.hwnd, image, png));
        match copied {
            Ok(()) => {
                log!("snip copied {}x{}", image.width, image.height);
                true
            }
            Err(e) => {
                self.snip_error("剪貼簿被別的程式拿著，我放不進去耶～", e);
                false
            }
        }
    }

    /// 問要存在哪（`owner` 是存檔視窗擋住的那個視窗：從釘圖存的話是那張釘圖）。
    pub(super) fn save_snip(&mut self, owner: Option<HWND>, image: &Image) {
        let name = format!("{}.png", snip_file_stem());
        match snip_io::ask_save_path(owner, &name) {
            Ok(Some(path)) => {
                match self.wic.save_png(
                    &path,
                    image.width as u32,
                    image.height as u32,
                    &image.pixels,
                ) {
                    Ok(()) => log!("snip saved {}", path.display()),
                    Err(e) => self.snip_error("存不進去耶～換個資料夾試試看", e),
                }
            }
            Ok(None) => {}
            Err(e) => self.snip_error("存檔的視窗打不開耶～", e),
        }
    }

    /// 快速存檔（Ctrl+Shift+S）：不問，直接存進 `paths::quick_save_dir`。
    pub(super) fn quick_save(&mut self, image: &Image) {
        let saved = paths::quick_save_dir(self.config.snip_save_dir.as_deref())
            .ok_or_else(|| Error::new(E_FAIL, "no pictures folder"))
            .and_then(|dir| {
                std::fs::create_dir_all(&dir).map_err(|e| Error::new(E_FAIL, e.to_string()))?;
                let path = snip_io::free_path(&dir, &snip_file_stem());
                self.wic
                    .save_png(
                        &path,
                        image.width as u32,
                        image.height as u32,
                        &image.pixels,
                    )
                    .map(|()| path)
            });
        match saved {
            Ok(path) => {
                log!("snip quick-saved {}", path.display());
                self.snip_saved = Some(path.clone());
                self.enqueue_reply("core", SNIP_SAVED_KEY.into(), snip_saved_card(&path));
            }
            Err(e) => self.snip_error("存不進去耶～到設定裡換個資料夾試試看", e),
        }
    }

    pub(super) fn snip_hwnd(&self) -> Option<HWND> {
        self.snip.as_ref().map(Snip::hwnd)
    }

    pub(super) fn snip_error(&mut self, title: &str, e: Error) {
        log!("snip: {title} {e}");
        self.enqueue_reply(
            "core",
            "info".into(),
            Card::warning(title, Some(e.message())),
        );
    }
}
