//! 釘圖跟 App 接起來：視窗類別與視窗程序、從框選畫面或剪貼簿釘一張、右鍵選單。

use std::cell::Cell;

use super::*;
use crate::pin::{self, Pin, PinInput};
use crate::pin_paint::PinButton;
use crate::snip_io::{self, Image, Turn};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, ValidateRect,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VK_CONTROL, VK_SHIFT,
};

pub(super) const PIN_CLASS: PCWSTR = w!("YoubanDesktopPet.Pin");
/// 讓滑鼠穿過去之後，桌寵講「怎麼叫回來」講幾秒（比平常久：要讀完）。
const THROUGH_SAY_SECS: f32 = 6.0;
const VK_ESCAPE: u16 = 0x1B;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_C: u16 = 0x43;
const VK_S: u16 = 0x53;
/// ＋、－：主鍵盤的（`=` 那顆不按 Shift 也算）與數字鍵盤的。
const VK_ADD: u16 = 0x6B;
const VK_SUBTRACT: u16 = 0x6D;
const VK_OEM_PLUS: u16 = 0xBB;
const VK_OEM_MINUS: u16 = 0xBD;

fn held(vk: u16) -> bool {
    unsafe { GetKeyState(i32::from(vk)) < 0 }
}

thread_local! {
    /// 正在拖的釘圖：按下時游標離視窗左上角多遠。拖曳在視窗程序裡直接搬，不排進佇列（跟手）。
    static DRAG: Cell<Option<(HWND, POINT)>> = const { Cell::new(None) };
    /// 在按鈕列上按下去的釘圖：放開時才算按了按鈕。
    static PRESSED: Cell<Option<HWND>> = const { Cell::new(None) };
}

pub(super) fn register() -> Result<()> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            // 雙擊收掉。
            style: CS_DBLCLKS,
            lpfnWndProc: Some(pin_proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_SIZEALL)?,
            lpszClassName: PIN_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            return Err(Error::from_thread());
        }
    }
    Ok(())
}

/// 按鈕列上的按鈕是右鍵選單的哪一項；比例那顆 `Pin::click` 自己處理掉了。
fn menu_id(button: PinButton) -> Option<u32> {
    Some(match button {
        PinButton::Zoom => return None,
        PinButton::Copy => MENU_PIN_COPY,
        PinButton::QuickSave => MENU_PIN_QUICK_SAVE,
        PinButton::Save => MENU_PIN_SAVE,
        PinButton::Edit => MENU_PIN_EDIT,
        PinButton::Thumb => MENU_PIN_THUMB,
        PinButton::Left => MENU_PIN_LEFT,
        PinButton::Right => MENU_PIN_RIGHT,
        PinButton::Mirror => MENU_PIN_MIRROR,
        PinButton::Upside => MENU_PIN_UPSIDE,
        PinButton::Through => MENU_PIN_THROUGH,
        PinButton::Close => MENU_PIN_CLOSE,
    })
}

fn screen_cursor() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}

extern "system" fn pin_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let (x, y) = client_xy(lparam);
    let (x, y) = (x as i32, y as i32);
    let input = match msg {
        // 按鈕列上：按下記著，放開才算（雙擊的第二下也是按下，不收掉）。
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if pin::in_bar(hwnd, x, y) => {
            PRESSED.set(Some(hwnd));
            None
        }
        WM_LBUTTONUP if PRESSED.get() == Some(hwnd) => {
            PRESSED.set(None);
            Some(PinInput::Click(x, y))
        }
        WM_LBUTTONDOWN => {
            let p = screen_cursor();
            let mut r = RECT::default();
            unsafe {
                let _ = GetWindowRect(hwnd, &mut r);
                SetCapture(hwnd);
            }
            DRAG.set(Some((
                hwnd,
                POINT {
                    x: p.x - r.left,
                    y: p.y - r.top,
                },
            )));
            None
        }
        WM_MOUSEMOVE => {
            if let Some((h, offset)) = DRAG.get()
                && h == hwnd
            {
                let p = screen_cursor();
                unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        p.x - offset.x,
                        p.y - offset.y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                None
            } else {
                // 移出去時要收到 WM_MOUSELEAVE（按鈕列才收得掉）。
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut track);
                }
                Some(PinInput::Hover(x, y))
            }
        }
        WM_MOUSELEAVE => Some(PinInput::Leave),
        WM_ACTIVATE => Some(PinInput::Focus((wparam.0 & 0xFFFF) as u32 != WA_INACTIVE)),
        WM_TIMER => Some(PinInput::Tick),
        WM_SETCURSOR => {
            let mut p = screen_cursor();
            unsafe {
                let _ = ScreenToClient(hwnd, &mut p);
                // 按鈕上是一般箭頭，其他地方是「可以拖」。
                let shape = if pin::in_bar(hwnd, p.x, p.y) {
                    IDC_ARROW
                } else {
                    IDC_SIZEALL
                };
                if let Ok(c) = LoadCursorW(None, shape) {
                    SetCursor(Some(c));
                }
            }
            return LRESULT(1);
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            if DRAG.get().is_some_and(|(h, _)| h == hwnd) {
                DRAG.set(None);
                if msg == WM_LBUTTONUP {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
            }
            if msg == WM_CAPTURECHANGED && PRESSED.get() == Some(hwnd) {
                PRESSED.set(None);
            }
            None
        }
        WM_LBUTTONDBLCLK if held(VK_SHIFT.0) => Some(PinInput::Thumb),
        WM_LBUTTONDBLCLK => Some(PinInput::Close),
        WM_MBUTTONUP => Some(PinInput::Reset),
        WM_RBUTTONUP | WM_CONTEXTMENU => Some(PinInput::Menu),
        WM_MOUSEWHEEL => Some(PinInput::Wheel {
            delta: i32::from((wparam.0 >> 16) as u16 as i16),
            ctrl: held(VK_CONTROL.0),
            x: i32::from(lparam.0 as u16 as i16),
            y: i32::from((lparam.0 >> 16) as u16 as i16),
        }),
        WM_KEYDOWN => Some(PinInput::Key {
            vk: wparam.0 as u16,
            ctrl: held(VK_CONTROL.0),
            shift: held(VK_SHIFT.0),
        }),
        WM_PAINT => {
            unsafe {
                let _ = ValidateRect(Some(hwnd), None);
            }
            Some(PinInput::Paint)
        }
        WM_ERASEBKGND => return LRESULT(1),
        _ => None,
    };
    match input {
        Some(i) => {
            push(Event::Pin(hwnd.0 as isize, i));
            LRESULT(0)
        }
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// 圖放到游標附近、整張在那個螢幕的工作區裡（太大的就從左上角開始）。
fn place_near_cursor(image: &Image) -> POINT {
    let p = screen_cursor();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut info);
    }
    let work = info.rcWork;
    let fit = |center: i32, size: i32, lo: i32, hi: i32| (center - size / 2).min(hi - size).max(lo);
    POINT {
        x: fit(p.x, image.width, work.left, work.right),
        y: fit(p.y, image.height, work.top, work.bottom),
    }
}

impl App {
    pub(super) fn pin_image(&mut self, image: Image, at: POINT) {
        // 藏著的先叫回來：不然新的出來了、舊的還藏著，很容易忘記有藏。
        self.show_pins();
        let (w, h) = (image.width, image.height);
        let s = monitor_dpi(monitor_at(at.x as f32, at.y as f32)) as f32 / BASE_DPI as f32;
        match Pin::open(
            PIN_CLASS,
            image,
            at,
            self.palette.accent,
            &self.gfx.dwrite,
            s,
        ) {
            Ok(pin) => {
                log!("pinned {w}x{h}");
                self.pins.push(pin);
            }
            Err(e) => self.snip_error("釘不上去耶～", e),
        }
    }

    /// 釘圖快捷鍵：框選畫面開著就釘選好的那塊，不然釘剪貼簿裡的圖。
    pub(super) fn pin_hotkey(&mut self) {
        if let Some(snip) = self.snip.as_mut() {
            match snip.pin() {
                Ok(Some(outcome)) => {
                    let (style, area) = (snip.style(), snip.area());
                    self.snip_closed(style, area, Some(&outcome));
                    self.snip_outcome(outcome);
                }
                Ok(None) => {}
                Err(e) => self.snip_error("釘不上去耶～", e),
            }
            return;
        }
        let pasted = match snip_io::paste_image(self.hwnd) {
            Ok(None) => self.copied_picture(),
            other => other,
        };
        match pasted {
            Ok(Some(image)) => {
                let at = place_near_cursor(&image);
                self.pin_image(image, at);
            }
            Ok(None) => self.enqueue_reply(
                "core",
                "info".into(),
                Card::warning("剪貼簿裡沒有圖耶～先截一張再釘", None),
            ),
            Err(e) => self.snip_error("剪貼簿被別的程式拿著，我拿不到圖耶～", e),
        }
    }

    /// 測試用的 `pin` 指令：圖檔直接釘上去，不碰剪貼簿。
    pub(super) fn pin_file(&mut self, v: &serde_json::Value) {
        let Some(path) = v["path"].as_str() else {
            log!("pin: no path");
            return;
        };
        match self.wic.decode_premultiplied(std::path::Path::new(path)) {
            Ok((w, h, pixels)) => {
                let image = Image::from_premultiplied(w as i32, h as i32, pixels);
                let at = match (v["x"].as_i64(), v["y"].as_i64()) {
                    (Some(x), Some(y)) => POINT {
                        x: x as i32,
                        y: y as i32,
                    },
                    _ => place_near_cursor(&image),
                };
                self.pin_image(image, at);
            }
            Err(e) => log!("pin {path} failed: {e}"),
        }
    }

    /// 在檔案總管複製的圖檔：第一個讀得出來的。
    fn copied_picture(&self) -> Result<Option<Image>> {
        Ok(snip_io::copied_files(self.hwnd)?.iter().find_map(|path| {
            let (w, h, pixels) = self.wic.decode_premultiplied(path).ok()?;
            Some(Image::from_premultiplied(w as i32, h as i32, pixels))
        }))
    }

    /// 藏起全部釘圖的快捷鍵：有藏著的就全部叫回來，不然全部藏起來。
    pub(super) fn toggle_pins_hidden(&mut self) {
        if self.pins.iter().any(Pin::is_hidden) {
            self.show_pins();
        } else {
            for pin in &mut self.pins {
                pin.set_hidden(true);
            }
        }
    }

    pub(super) fn show_pins(&mut self) {
        for pin in self.pins.iter_mut().filter(|p| p.is_hidden()) {
            pin.set_hidden(false);
        }
    }

    /// 藏著的釘圖有幾張（桌寵選單放「叫回釘圖」用）。
    pub(super) fn hidden_pins(&self) -> usize {
        self.pins.iter().filter(|p| p.is_hidden()).count()
    }

    pub(super) fn pin_input(&mut self, hwnd: isize, input: PinInput) -> Result<()> {
        let Some(i) = self.pins.iter().position(|p| p.hwnd().0 as isize == hwnd) else {
            return Ok(());
        };
        let screen = || {
            let p = screen_cursor();
            (p.x, p.y)
        };
        match input {
            PinInput::Paint => self.pins[i].draw()?,
            PinInput::Hover(x, y) => self.pins[i].hover(x, y)?,
            PinInput::Leave => self.pins[i].leave()?,
            PinInput::Focus(on) => self.pins[i].focus(on)?,
            PinInput::Tick => self.pins[i].tick()?,
            PinInput::Click(x, y) => {
                if let Some(id) = self.pins[i].click(x, y)?.and_then(menu_id) {
                    self.pin_action(id, Some(i));
                }
            }
            PinInput::Wheel { delta, ctrl, x, y } => self.pins[i].wheel(delta, ctrl, x, y)?,
            // 小縮圖雙擊是放回來，不是收掉（縮小的圖不小心點兩下就不見很可惜）。
            PinInput::Thumb | PinInput::Close if self.pins[i].is_thumb() => {
                let (x, y) = screen();
                self.pins[i].toggle_thumb(x, y)?;
            }
            PinInput::Thumb => {
                let (x, y) = screen();
                self.pins[i].toggle_thumb(x, y)?;
            }
            PinInput::Reset => {
                let (x, y) = screen();
                self.pins[i].reset(x, y)?;
            }
            PinInput::Close | PinInput::Key { vk: VK_ESCAPE, .. } => {
                self.pins.remove(i);
            }
            PinInput::Key {
                vk: VK_C,
                ctrl: true,
                ..
            } => self.copy_pin(i),
            PinInput::Key {
                vk: VK_S,
                ctrl: true,
                shift: true,
            } => self.quick_save_pin(i),
            PinInput::Key {
                vk: VK_S,
                ctrl: true,
                ..
            } => self.save_pin(i),
            PinInput::Key {
                vk: VK_OEM_PLUS | VK_ADD,
                ctrl,
                ..
            } => self.pins[i].step(1, ctrl)?,
            PinInput::Key {
                vk: VK_OEM_MINUS | VK_SUBTRACT,
                ctrl,
                ..
            } => self.pins[i].step(-1, ctrl)?,
            PinInput::Key {
                vk: vk @ (VK_LEFT | VK_UP | VK_RIGHT | VK_DOWN),
                ctrl: false,
                shift,
            } => {
                let (dx, dy) = match vk {
                    VK_LEFT => (-1, 0),
                    VK_RIGHT => (1, 0),
                    VK_UP => (0, -1),
                    _ => (0, 1),
                };
                self.pins[i].nudge(dx, dy, shift)?;
            }
            PinInput::Key { .. } => {}
            PinInput::Menu => self.open_pin_menu(i)?,
        }
        Ok(())
    }

    pub(super) fn pin_hwnds(&self) -> impl Iterator<Item = HWND> + '_ {
        self.pins.iter().map(Pin::hwnd)
    }

    fn open_pin_menu(&mut self, i: usize) -> Result<()> {
        self.menu = None;
        let mut entries = vec![
            Item::keyed(MENU_PIN_COPY, "複製", Icon::Copy, Some("Ctrl+C".into())),
            Item::keyed(
                MENU_PIN_QUICK_SAVE,
                "快速存檔",
                Icon::Download,
                Some("Ctrl+Shift+S".into()),
            ),
            Item::keyed(MENU_PIN_SAVE, "存檔…", Icon::Save, Some("Ctrl+S".into())),
            Item::entry(MENU_PIN_EDIT, "畫重點", Icon::Pencil),
            Item::keyed(MENU_PIN_CLOSE, "收掉", Icon::Close, Some("Esc".into())),
        ];
        entries.push(if self.pins[i].is_thumb() {
            Item::entry(MENU_PIN_THUMB, "放回原大小", Icon::Maximize)
        } else {
            Item::keyed(
                MENU_PIN_THUMB,
                "縮成小圖",
                Icon::Minimize,
                Some("Shift+雙擊".into()),
            )
        });
        entries.extend([
            Entry::Label {
                text: "轉向".into(),
                icon: Icon::Rotate,
            },
            Item::beside(MENU_PIN_LEFT, "左轉", None),
            Item::beside(MENU_PIN_RIGHT, "右轉", None),
            Entry::Label {
                text: "翻面".into(),
                icon: Icon::Flip,
            },
            Item::beside(MENU_PIN_MIRROR, "左右", None),
            Item::beside(MENU_PIN_UPSIDE, "上下", None),
        ]);
        entries.push(Item::entry(
            MENU_PIN_THROUGH,
            "讓滑鼠穿過去",
            Icon::ClickThrough,
        ));
        entries.push(Item::keyed(
            MENU_PIN_HIDE_ALL,
            "全部藏起來",
            Icon::EyeOff,
            self.live_hotkey(self.config.pins_hide_key)
                .map(|k| k.to_string()),
        ));
        if self.pins.len() > 1 {
            entries.push(Item::entry(
                MENU_PIN_CLOSE_ALL,
                format!("全部收掉（{} 張）", self.pins.len()),
                Icon::Close,
            ));
        }
        self.menu_pin = Some(self.pins[i].hwnd().0 as isize);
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

    /// 釘圖右鍵選單選了哪一項；不是釘圖的項目回 `false`。
    pub(super) fn pin_menu_pick(&mut self, id: u32) -> bool {
        let target = self.menu_pin.take();
        let index = target.and_then(|h| self.pins.iter().position(|p| p.hwnd().0 as isize == h));
        self.pin_action(id, index)
    }

    /// 對第 `index` 張釘圖做選單的某一項（右鍵選單、按鈕列共用）；不是釘圖的項目回 `false`。
    fn pin_action(&mut self, id: u32, index: Option<usize>) -> bool {
        match (id, index) {
            (MENU_PIN_COPY, Some(i)) => self.copy_pin(i),
            (MENU_PIN_QUICK_SAVE, Some(i)) => self.quick_save_pin(i),
            (MENU_PIN_SAVE, Some(i)) => self.save_pin(i),
            (MENU_PIN_CLOSE, Some(i)) => {
                self.pins.remove(i);
            }
            (MENU_PIN_CLOSE_ALL, _) => self.pins.clear(),
            (MENU_PIN_THUMB, Some(i)) => {
                let p = screen_cursor();
                if let Err(e) = self.pins[i].toggle_thumb(p.x, p.y) {
                    log!("pin thumbnail failed: {e}");
                }
            }
            (MENU_PIN_LEFT | MENU_PIN_RIGHT | MENU_PIN_MIRROR | MENU_PIN_UPSIDE, Some(i)) => {
                let turn = match id {
                    MENU_PIN_LEFT => Turn::Left,
                    MENU_PIN_RIGHT => Turn::Right,
                    MENU_PIN_MIRROR => Turn::Mirror,
                    _ => Turn::Upside,
                };
                if let Err(e) = self.pins[i].turn(turn) {
                    log!("pin turn failed: {e}");
                }
            }
            (MENU_PIN_EDIT, Some(i)) => self.edit_pin(i),
            (MENU_PIN_THROUGH, Some(i)) => {
                if let Err(e) = self.pins[i].set_through(true) {
                    log!("pin click-through failed: {e}");
                }
                let now = self.now();
                // 桌寵自己也穿透時，直接按右鍵點不到牠。
                let text = if self.config.click_through {
                    "滑鼠會穿過這張囉～要再點它，按住 Ctrl 對我按右鍵就好"
                } else {
                    "滑鼠會穿過這張囉～要再點它，對我按右鍵就好"
                };
                self.say(
                    Say {
                        text: text.into(),
                        emote: None,
                        secs: THROUGH_SAY_SECS,
                        reply: true,
                    },
                    now,
                );
            }
            (MENU_PINS_CLICKABLE, _) => {
                for pin in self.pins.iter_mut().filter(|p| p.is_through()) {
                    if let Err(e) = pin.set_through(false) {
                        log!("pin click-through failed: {e}");
                    }
                }
            }
            (MENU_PIN_HIDE_ALL, _) => {
                for pin in &mut self.pins {
                    pin.set_hidden(true);
                }
            }
            (MENU_SHOW_PINS, _) => self.show_pins(),
            (
                MENU_PIN_COPY | MENU_PIN_QUICK_SAVE | MENU_PIN_SAVE | MENU_PIN_CLOSE
                | MENU_PIN_THUMB | MENU_PIN_LEFT | MENU_PIN_RIGHT | MENU_PIN_MIRROR
                | MENU_PIN_UPSIDE | MENU_PIN_THROUGH | MENU_PIN_EDIT,
                None,
            ) => {}
            _ => return false,
        }
        true
    }

    fn copy_pin(&mut self, i: usize) {
        let image = self.pins[i].image().clone();
        self.copy_snip(&image);
    }

    fn quick_save_pin(&mut self, i: usize) {
        let image = self.pins[i].image().clone();
        self.quick_save(&image);
    }

    fn save_pin(&mut self, i: usize) {
        let image = self.pins[i].image().clone();
        self.save_snip(Some(self.pins[i].hwnd()), &image);
    }
}
