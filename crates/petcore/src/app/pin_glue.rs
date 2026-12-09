//! 釘圖跟 App 接起來：視窗類別與視窗程序、從框選畫面或剪貼簿釘一張、右鍵選單。

use std::cell::Cell;

use super::*;
use crate::pin::{self, Pin, PinInput};
use crate::pin_paint::PinButton;
use crate::snip_io::{self, Image};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, ValidateRect,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VK_CONTROL,
};

pub(super) const PIN_CLASS: PCWSTR = w!("YoubanDesktopPet.Pin");
const VK_ESCAPE: u16 = 0x1B;
const VK_C: u16 = 0x43;
const VK_S: u16 = 0x53;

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
        WM_LBUTTONDBLCLK => Some(PinInput::Close),
        WM_RBUTTONUP | WM_CONTEXTMENU => Some(PinInput::Menu),
        WM_MOUSEWHEEL => Some(PinInput::Wheel {
            delta: i32::from((wparam.0 >> 16) as u16 as i16),
            ctrl: unsafe { GetKeyState(i32::from(VK_CONTROL.0)) } < 0,
            x: i32::from(lparam.0 as u16 as i16),
            y: i32::from((lparam.0 >> 16) as u16 as i16),
        }),
        WM_KEYDOWN => Some(PinInput::Key {
            vk: wparam.0 as u16,
            ctrl: unsafe { GetKeyState(i32::from(VK_CONTROL.0)) } < 0,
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
        match snip_io::paste_image(self.hwnd) {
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

    pub(super) fn pin_input(&mut self, hwnd: isize, input: PinInput) -> Result<()> {
        let Some(i) = self.pins.iter().position(|p| p.hwnd().0 as isize == hwnd) else {
            return Ok(());
        };
        match input {
            PinInput::Paint => self.pins[i].draw()?,
            PinInput::Hover(x, y) => self.pins[i].hover(x, y)?,
            PinInput::Leave => self.pins[i].leave()?,
            PinInput::Focus(on) => self.pins[i].focus(on)?,
            PinInput::Tick => self.pins[i].tick()?,
            PinInput::Click(x, y) => match self.pins[i].click(x, y)? {
                Some(PinButton::Copy) => self.copy_pin(i),
                Some(PinButton::Save) => self.save_pin(i),
                Some(PinButton::Close) => {
                    self.pins.remove(i);
                }
                Some(PinButton::Zoom) | None => {}
            },
            PinInput::Wheel { delta, ctrl, x, y } => self.pins[i].wheel(delta, ctrl, x, y)?,
            PinInput::Close | PinInput::Key { vk: VK_ESCAPE, .. } => {
                self.pins.remove(i);
            }
            PinInput::Key {
                vk: VK_C,
                ctrl: true,
            } => self.copy_pin(i),
            PinInput::Key {
                vk: VK_S,
                ctrl: true,
            } => self.save_pin(i),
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
            Item::keyed(MENU_PIN_SAVE, "存檔", Icon::Save, Some("Ctrl+S".into())),
            Item::keyed(MENU_PIN_CLOSE, "收掉", Icon::Close, Some("Esc".into())),
        ];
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
        match (id, index) {
            (MENU_PIN_COPY, Some(i)) => self.copy_pin(i),
            (MENU_PIN_SAVE, Some(i)) => self.save_pin(i),
            (MENU_PIN_CLOSE, Some(i)) => {
                self.pins.remove(i);
            }
            (MENU_PIN_CLOSE_ALL, _) => self.pins.clear(),
            (MENU_PIN_COPY | MENU_PIN_SAVE | MENU_PIN_CLOSE, None) => {}
            _ => return false,
        }
        true
    }

    fn copy_pin(&mut self, i: usize) {
        let image = self.pins[i].image().clone();
        self.copy_snip(&image);
    }

    fn save_pin(&mut self, i: usize) {
        let image = self.pins[i].image().clone();
        self.save_snip(Some(self.pins[i].hwnd()), &image);
    }
}
