//! 幫我決定接到主程式：便條紙、地上的紙條、打開的紙條三種視窗，與它們的滑鼠鍵盤輸入。流程在 `crate::decide`。

use std::cell::Cell;

use windows::Win32::Foundation::{HGLOBAL, LPARAM};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM, GCS_COMPSTR, GCS_RESULTSTR,
    IME_COMPOSITION_STRING, ISC_SHOWUICOMPOSITIONWINDOW, ImmGetCompositionStringW, ImmGetContext,
    ImmReleaseContext, ImmSetCandidateWindow, ImmSetCompositionWindow,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT,
    VK_RETURN, VK_RIGHT,
};

use super::*;
use crate::decide::{self, Decide, History, Out, Style};
use crate::decide_note::{NoteHit, NotePainter, NoteScene, NoteText};
use crate::decide_paper::{self, PaperButton, PaperPainter, PaperScene};

const NOTE_CLASS: PCWSTR = w!("YoubanDesktopPet.Note");
const PAPER_CLASS: PCWSTR = w!("YoubanDesktopPet.Paper");
/// 便條紙的游標多久換一次亮暗。
const CARET_BLINK_SECS: f64 = 0.53;
/// 便條紙的底邊在牠腳底往上幾個身高（頭頂再上去一點）。
const NOTE_ABOVE_HEIGHTS: f32 = 1.1;
/// 便條紙放著這麼久沒人動就自己收起來（它佔著頭上，框會一直等它）。
const NOTE_IDLE_SECS: f64 = 120.0;
/// Enter 鍵帽至少沉這麼久（快速點一下也看得出來有按到）。
const KEY_MIN_PRESS_SECS: f64 = 0.12;
/// 貼上時按住的 V。
const VK_V: u16 = b'V' as u16;

thread_local! {
    /// 便條紙上游標的位置（視窗座標的左、上、下），視窗程序拿來放輸入法的選字窗。
    static NOTE_CARET: Cell<(i32, i32, i32)> = const { Cell::new((0, 0, 0)) };
    /// 收到一半的 UTF-16 代理對（罕用字、表情符號分兩次 WM_CHAR 送來）。
    static HIGH_SURROGATE: Cell<Option<u16>> = const { Cell::new(None) };
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum NoteInput {
    Text(String),
    /// 按鍵與有沒有按著 Ctrl。
    Key(u16, bool),
    /// 放開按鍵（Enter 鍵帽彈回來）。
    KeyUp(u16),
    /// 輸入法還在組的字（空的 = 組完或取消了）。
    Composing(String),
    /// 輸入法選定的字。
    Composed(String),
    Move(f32, f32),
    Down(f32, f32),
    Up(f32, f32),
    Leave,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum PaperInput {
    Move(f32, f32),
    Down(f32, f32),
    Up(f32, f32),
    Leave,
}

pub(super) fn register() -> Result<()> {
    register_class(NOTE_CLASS, Some(note_proc), IDC_ARROW)?;
    register_class(PAPER_CLASS, Some(paper_proc), IDC_HAND)?;
    Ok(())
}

struct Note {
    hwnd: HWND,
    painter: NotePainter,
    text: NoteText,
    hover: Option<NoteHit>,
    pressed: Option<NoteHit>,
    origin: POINT,
    dirty: bool,
    caret_on: bool,
    last_blink: f64,
    /// 上次有人動它（打字、點、滑鼠真的移動）：放著太久就自己收起來，不然排在後面的框會一直等。
    last_touched: f64,
    /// 上一次滑鼠移動訊息的位置：游標停著不動、視窗重畫時系統也會補送移動訊息，位置沒變的不算有人動。
    last_move: (f32, f32),
    /// Enter 按著、按下去的時間、上一次畫的鍵帽是不是沉著（變了才重畫）。
    enter_down: bool,
    enter_down_at: f64,
    drawn_down: bool,
}

impl Note {
    /// 鍵帽沉著：Enter 按著，或剛按下去還不到 `KEY_MIN_PRESS_SECS`（快速點一下也看得到沉一下）。
    fn key_down(&self, now: f64) -> bool {
        self.enter_down || now - self.enter_down_at < KEY_MIN_PRESS_SECS
    }
}

impl Drop for Note {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

pub(super) struct DecideSlot {
    d: Decide,
    history: History,
    note: Option<Note>,
    /// 地上紙條的視窗，一張一個（滑鼠點穿過去）。
    slips: Vec<(HWND, ToyPainter)>,
    paper_hwnd: HWND,
    paper: PaperPainter,
    paper_hover: Option<PaperButton>,
    paper_pressed: Option<PaperButton>,
}

impl Drop for DecideSlot {
    fn drop(&mut self) {
        unsafe {
            for (hwnd, _) in &self.slips {
                let _ = DestroyWindow(*hwnd);
            }
            let _ = DestroyWindow(self.paper_hwnd);
        }
    }
}

impl DecideSlot {
    /// 佔著頭上那塊（`App::overhead`）：便條紙開著，或抽到的紙條打開著（開始收的那一刻就讓出來，
    /// 重抽、就這個的那句話才講得出來）。
    pub(super) fn overhead(&self) -> bool {
        self.note.is_some() || self.d.reveal().is_some_and(|r| r.closing.is_none())
    }

    /// 視窗上下順序：(墊在桌寵下面的, 蓋在桌寵上面的, 最上層的)。
    pub(super) fn layers(&self) -> (Vec<HWND>, Vec<HWND>, Vec<HWND>) {
        (
            self.slips.iter().map(|(h, _)| *h).collect(),
            vec![self.paper_hwnd],
            self.note.iter().map(|n| n.hwnd).collect(),
        )
    }

    pub(super) fn status(&self) -> serde_json::Value {
        let r = self.d.reveal();
        serde_json::json!({
            "phase": self.d.phase_name(),
            "options": self.d.options(),
            "style": format!("{:?}", self.d.style()),
            "rerolls": self.d.rerolls(),
            "note": self.note.is_some(),
            "slips": self.d.visible().count(),
            "answer": r.map(|r| r.answer.clone()),
            "caption": r.map(|r| r.caption.clone()),
            "shownAnswer": r.map(|r| r.shown_answer.clone()),
        })
    }
}

fn create_paper_window(instance: HINSTANCE) -> Result<HWND> {
    create_layered(PAPER_CLASS, w!("柚伴紙條"), instance)
}

fn create_slip_window() -> Result<HWND> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let hwnd = create_layered(GLOW_CLASS, w!("柚伴紙條"), instance)?;
        SetWindowLongW(
            hwnd,
            GWL_EXSTYLE,
            GetWindowLongW(hwnd, GWL_EXSTYLE) | WS_EX_TRANSPARENT.0 as i32,
        );
        Ok(hwnd)
    }
}

fn create_note_window() -> Result<HWND> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        // 要打字，所以不加 WS_EX_NOACTIVATE。
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            NOTE_CLASS,
            w!("柚伴便條紙"),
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

impl App {
    /// 右鍵選單的「幫我決定…」：打開便條紙（已經開著就叫到前面；正在抽就不理）。
    pub(super) fn open_decide(&mut self) {
        if let Some(slot) = &self.decide {
            if let Some(n) = &slot.note {
                unsafe {
                    let _ = SetForegroundWindow(n.hwnd);
                }
            }
            return;
        }
        if self.user_hidden || self.hidden {
            return;
        }
        match self.new_decide() {
            Ok(slot) => {
                log!("decide: open");
                self.decide = Some(slot);
                let now = self.now();
                self.pet.begin_script(now);
                self.last_topmost = f64::NEG_INFINITY;
            }
            Err(e) => log!("decide: open failed: {e}"),
        }
    }

    fn new_decide(&mut self) -> Result<DecideSlot> {
        let seed = (self.rand01() * u32::MAX as f32) as u64 ^ self.now().to_bits();
        let history = History::load(&paths::decide_file()).unwrap_or_default();
        let instance: HINSTANCE = unsafe { GetModuleHandleW(None)?.into() };
        let note_hwnd = create_note_window()?;
        let mut note = Note {
            hwnd: note_hwnd,
            painter: NotePainter::new(&self.gfx)?,
            text: NoteText::default(),
            hover: None,
            pressed: None,
            origin: POINT::default(),
            dirty: true,
            caret_on: true,
            last_blink: self.now(),
            last_touched: self.now(),
            last_move: (f32::NAN, f32::NAN),
            enter_down: false,
            enter_down_at: f64::NEG_INFINITY,
            drawn_down: false,
        };
        let s = self.dpi_scale();
        let (w, h) = NotePainter::size(history.recent.len(), 0, s);
        let margin = theme::SHADOW_POPUP_BLUR * s;
        let work = work_area(monitor_at(self.pet.x, self.pet.y - 1.0));
        let card_bottom = self.pet.y - NOTE_ABOVE_HEIGHTS * self.sprites.base_height;
        let x = (self.pet.x - w as f32 / 2.0)
            .min(work.right as f32 + margin - w as f32)
            .max(work.left as f32 - margin);
        let y = (card_bottom + margin - h as f32).max(work.top as f32 - margin);
        note.origin = POINT {
            x: x.round() as i32,
            y: y.round() as i32,
        };
        let mut slot = DecideSlot {
            d: Decide::new(seed),
            history,
            note: Some(note),
            slips: Vec::new(),
            paper_hwnd: create_paper_window(instance)?,
            paper: PaperPainter::new(&self.gfx)?,
            paper_hover: None,
            paper_pressed: None,
        };
        self.draw_note(&mut slot)?;
        if let Some(n) = &slot.note {
            unsafe {
                let _ = ShowWindow(n.hwnd, SW_SHOW);
                let _ = SetForegroundWindow(n.hwnd);
            }
        }
        Ok(slot)
    }

    fn draw_note(&self, slot: &mut DecideSlot) -> Result<()> {
        let s = self.dpi_scale();
        let Some(n) = slot.note.as_mut() else {
            return Ok(());
        };
        let scene = NoteScene {
            text: &n.text,
            recent: &slot.history.recent,
            options: slot.d.options(),
            full: slot.d.full(),
            hover: n.hover,
            pressed: n.pressed,
            caret_on: n.caret_on || n.text.composing(),
            enter_down: n.key_down(self.now()),
            palette: &self.palette,
            s,
        };
        n.drawn_down = scene.enter_down;
        let (_, before) = n.painter.canvas.size();
        n.painter.draw(&scene)?;
        let (_, after) = n.painter.canvas.size();
        // 長高、變矮（選項多了少了、拿掉一組最近用過的）：底邊留在原地，貼著牠頭上。
        if before > 0 {
            n.origin.y += before - after;
        }
        n.painter.canvas.present(n.hwnd, n.origin, 1.0)?;
        let c = n.painter.caret;
        NOTE_CARET.set((c.left as i32, c.top as i32, c.bottom as i32));
        n.dirty = false;
        Ok(())
    }

    /// 每一格：紙條的物理與劇本、畫三種視窗；抽完了收掉。
    pub(super) fn update_decide(&mut self, now: f64, dt: f32, env: &Env) -> Result<()> {
        if self.decide.is_none() {
            return Ok(());
        }
        let rect = work_area(monitor_at(self.pet.x, self.pet.y - 1.0));
        let mut platforms = if self.config.stand_on_windows {
            self.platforms.clone()
        } else {
            Vec::new()
        };
        platforms.extend(behavior::block_platforms(
            &self.forbidden_rects(),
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
        let mouth = self.mouth_point(now);
        let mut slot = self.decide.take().expect("checked above");
        if slot
            .note
            .as_ref()
            .is_some_and(|n| now - n.last_touched >= NOTE_IDLE_SECS)
        {
            log!("decide: note left alone, closing");
            slot.d.cancel(&mut self.pet, now);
            slot.note = None;
        }
        slot.d.update(now, dt, &mut self.pet, env, &world, mouth);
        for out in slot.d.drain() {
            match out {
                Out::Say(line) => {
                    let ctx = self.talk_ctx(now);
                    if let Some(say) = self.chatter.decide(&line, &ctx) {
                        self.say(say, now);
                    }
                }
                Out::Revealed { yes } => {
                    if let Some(r) = slot.d.reveal() {
                        let (caption, answer) =
                            self.chatter
                                .decide_paper(&r.answer, r.question.as_deref(), yes, now);
                        log!("decide: picked {} ({caption} {answer})", r.answer);
                        slot.d.set_words(caption, answer);
                    }
                }
            }
        }
        self.draw_slips(&mut slot)?;
        self.draw_paper(&mut slot, now)?;
        if let Some(n) = slot.note.as_mut()
            && now - n.last_blink >= CARET_BLINK_SECS
        {
            n.last_blink = now;
            n.caret_on = !n.caret_on;
            n.dirty = true;
        }
        if let Some(n) = slot.note.as_mut()
            && n.key_down(now) != n.drawn_down
        {
            n.dirty = true;
        }
        if slot.note.as_ref().is_some_and(|n| n.dirty) {
            self.draw_note(&mut slot)?;
        }
        if slot.d.finished() {
            log!("decide: done");
            self.pet.end_script(now);
        } else {
            self.decide = Some(slot);
        }
        Ok(())
    }

    fn draw_slips(&mut self, slot: &mut DecideSlot) -> Result<()> {
        let visible: Vec<(Toy, f32)> = slot.d.visible().map(|(t, a)| (t.clone(), a)).collect();
        while slot.slips.len() < visible.len() {
            slot.slips
                .push((create_slip_window()?, ToyPainter::new(&self.gfx)?));
            self.last_topmost = f64::NEG_INFINITY;
        }
        for ((hwnd, painter), (toy, alpha)) in slot.slips.iter_mut().zip(&visible) {
            painter.draw(toy)?;
            let (_, origin) = toy.window();
            painter.present(*hwnd, origin, *alpha)?;
            unsafe {
                if !IsWindowVisible(*hwnd).as_bool() {
                    let _ = ShowWindow(*hwnd, SW_SHOWNOACTIVATE);
                    self.last_topmost = f64::NEG_INFINITY;
                }
            }
        }
        for (hwnd, _) in slot.slips.iter().skip(visible.len()) {
            unsafe {
                let _ = ShowWindow(*hwnd, SW_HIDE);
            }
        }
        Ok(())
    }

    fn draw_paper(&mut self, slot: &mut DecideSlot, now: f64) -> Result<()> {
        let hide = |hwnd: HWND| unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        };
        let Some(r) = slot.d.reveal() else {
            hide(slot.paper_hwnd);
            return Ok(());
        };
        let alpha = r
            .closing
            .map_or(1.0, |c| 1.0 - (now - c) as f32 / decide::FADE_SECS);
        if alpha <= 0.0 {
            hide(slot.paper_hwnd);
            return Ok(());
        }
        let s = self.dpi_scale();
        let h = self.sprites.base_height;
        let work = work_area(monitor_at(self.pet.x, self.pet.y - 1.0));
        let folded = decide::SLIP_PER_HEIGHT * h;
        let place = decide_paper::place(
            (self.pet.x, self.pet.y),
            h,
            s,
            r.from,
            folded,
            (
                work.left as f32,
                work.top as f32,
                work.right as f32,
                work.bottom as f32,
            ),
        );
        let (caption, answer, opened_at) = (r.caption.clone(), r.shown_answer.clone(), r.opened_at);
        let (mx, my) = cursor();
        let p = place.screen;
        slot.d
            .set_hovered(mx >= p.left && mx <= p.right && my >= p.top && my <= p.bottom);
        let palette = theme::with_accent(&theme::LIGHT, self.pack.accent.as_deref());
        let origin = POINT {
            x: place.origin.0,
            y: place.origin.1,
        };
        let scene = PaperScene {
            width: place.width,
            height: place.height,
            from: place.from,
            folded_size: folded,
            to: place.to,
            unfold: ((now - opened_at) as f32 / decide::UNFOLD_SECS).min(1.0),
            caption: &caption,
            answer: &answer,
            hover: slot.paper_hover,
            pressed: slot.paper_pressed,
            palette: &palette,
            s,
        };
        slot.paper.draw(&scene)?;
        slot.paper.canvas.present(slot.paper_hwnd, origin, alpha)?;
        unsafe {
            if !IsWindowVisible(slot.paper_hwnd).as_bool() {
                let _ = ShowWindow(slot.paper_hwnd, SW_SHOWNOACTIVATE);
                self.last_topmost = f64::NEG_INFINITY;
            }
        }
        Ok(())
    }

    /// 桌寵躲起來了（全螢幕、使用者藏起來）：什麼都不講，直接收掉。
    pub(super) fn abort_decide(&mut self, now: f64) {
        if let Some(mut slot) = self.decide.take() {
            slot.d.abort(&mut self.pet, now);
            log!("decide: aborted");
        }
    }

    pub(super) fn note_input(&mut self, input: NoteInput) {
        let now = self.now();
        let env = self.env();
        let Some(slot) = self.decide.as_mut() else {
            return;
        };
        let Some(n) = slot.note.as_mut() else {
            return;
        };
        n.dirty = true;
        let moved_in_place = matches!(input, NoteInput::Move(x, y) if (x, y) == n.last_move);
        if let NoteInput::Move(x, y) = input {
            n.last_move = (x, y);
        }
        if moved_in_place {
            return;
        }
        n.caret_on = true;
        n.last_blink = now;
        n.last_touched = now;
        match &input {
            NoteInput::Key(vk, _) if *vk == VK_RETURN.0 => {
                n.enter_down = true;
                n.enter_down_at = now;
            }
            NoteInput::KeyUp(vk) if *vk == VK_RETURN.0 => n.enter_down = false,
            _ => {}
        }
        let mut act = None;
        match input {
            NoteInput::KeyUp(_) => {}
            NoteInput::Text(s) => n.text.insert(&s),
            NoteInput::Composing(s) => n.text.set_comp(&s),
            NoteInput::Composed(s) => {
                n.text.set_comp("");
                n.text.insert(&s);
            }
            NoteInput::Key(vk, ctrl) => match VIRTUAL_KEY(vk) {
                VK_RETURN if n.text.is_empty() => act = Some(NoteHit::Start),
                // 一行打了「拉麵、便當」也照貼上的規則拆成好幾張，不然會變成一張、被當成問要不要。
                VK_RETURN => {
                    for p in decide::split_options(&n.text.take()) {
                        slot.d.add(&p, &self.pet, &env);
                    }
                }
                VK_BACK => {
                    if !n.text.backspace()
                        && let Some(t) = slot.d.take_last(now)
                    {
                        n.text.set(&t);
                    }
                }
                VK_DELETE => n.text.delete(),
                VK_LEFT => n.text.left(),
                VK_RIGHT => n.text.right(),
                VK_HOME => n.text.home(),
                VK_END => n.text.end(),
                VK_ESCAPE => act = Some(NoteHit::Close),
                VIRTUAL_KEY(VK_V) if ctrl => {
                    if let Some(clip) = clipboard_text(n.hwnd) {
                        let pieces = decide::split_options(&clip);
                        if pieces.len() > 1 {
                            for p in pieces {
                                slot.d.add(&p, &self.pet, &env);
                            }
                        } else if let Some(p) = pieces.first() {
                            n.text.insert(p);
                        }
                    }
                }
                _ => {}
            },
            NoteInput::Move(x, y) => n.hover = n.painter.hit(x, y),
            NoteInput::Down(x, y) => n.pressed = n.painter.hit(x, y),
            NoteInput::Up(x, y) => {
                let hit = n.painter.hit(x, y);
                if hit.is_some() && hit == n.pressed {
                    act = hit;
                }
                n.pressed = None;
            }
            NoteInput::Leave => {
                n.hover = None;
                n.pressed = None;
            }
        }
        match act {
            Some(NoteHit::Recent(i)) => {
                for o in slot.history.recent.get(i).cloned().unwrap_or_default() {
                    slot.d.add(&o, &self.pet, &env);
                }
            }
            Some(NoteHit::Forget(i)) if i < slot.history.recent.len() => {
                slot.history.recent.remove(i);
                n.hover = None;
                if let Err(e) = slot.history.save(&paths::decide_file()) {
                    log!("decide: save history failed: {e}");
                }
            }
            Some(NoteHit::Forget(_)) => {}
            Some(NoteHit::Remove(i)) => {
                slot.d.remove(i, now);
                n.hover = None;
            }
            Some(NoteHit::Close) => {
                log!("decide: cancelled");
                slot.d.cancel(&mut self.pet, now);
                slot.note = None;
            }
            Some(NoteHit::Start) if slot.d.start(&mut self.pet, &env, now) => {
                log!("decide: start {:?}", slot.d.options());
                slot.history.remember(slot.d.options());
                if let Err(e) = slot.history.save(&paths::decide_file()) {
                    log!("decide: save history failed: {e}");
                }
                slot.note = None;
            }
            Some(NoteHit::Start) | None => {}
        }
    }

    pub(super) fn paper_input(&mut self, input: PaperInput) {
        let now = self.now();
        let Some(slot) = self.decide.as_mut() else {
            return;
        };
        match input {
            PaperInput::Move(x, y) => slot.paper_hover = slot.paper.hit(x, y),
            PaperInput::Down(x, y) => slot.paper_pressed = slot.paper.hit(x, y),
            PaperInput::Up(x, y) => {
                let hit = slot.paper.hit(x, y);
                if let Some(b) = hit.filter(|_| hit == slot.paper_pressed) {
                    slot.d.choose(b == PaperButton::Accept, &mut self.pet, now);
                }
                slot.paper_pressed = None;
            }
            PaperInput::Leave => {
                slot.paper_hover = None;
                slot.paper_pressed = None;
            }
        }
    }

    /// 測試指令（`petkit::ipc` 的 `CMD_DECIDE*`）。
    pub(super) fn decide_command(&mut self, cmd: &str, v: &serde_json::Value) {
        match cmd {
            ipc::CMD_DECIDE => self.open_decide(),
            ipc::CMD_DECIDE_INPUT => {
                if let Some(t) = v["text"].as_str() {
                    self.note_input(NoteInput::Text(t.to_owned()));
                }
                let key = match v["key"].as_str() {
                    Some("enter") => Some(VK_RETURN),
                    Some("back") => Some(VK_BACK),
                    Some("escape") => Some(VK_ESCAPE),
                    _ => None,
                };
                if let Some(k) = key {
                    self.note_input(NoteInput::Key(k.0, false));
                    self.note_input(NoteInput::KeyUp(k.0));
                }
                // 在某個按鈕正中間按下、放開（跟真的滑鼠走同一條路）。
                let hit = match (v["click"].as_str(), v["index"].as_u64()) {
                    (Some("recent"), Some(i)) => Some(NoteHit::Recent(i as usize)),
                    (Some("forget"), Some(i)) => Some(NoteHit::Forget(i as usize)),
                    (Some("remove"), Some(i)) => Some(NoteHit::Remove(i as usize)),
                    (Some("start"), _) => Some(NoteHit::Start),
                    (Some("close"), _) => Some(NoteHit::Close),
                    _ => None,
                };
                let at = hit.and_then(|h| {
                    let n = self.decide.as_ref()?.note.as_ref()?;
                    let r = n.painter.rect_of(h)?;
                    Some(((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0))
                });
                if let Some((x, y)) = at {
                    self.note_input(NoteInput::Down(x, y));
                    self.note_input(NoteInput::Up(x, y));
                }
            }
            ipc::CMD_DECIDE_FORCE => {
                let style = match v["style"].as_str() {
                    Some("pounce") => Some(Style::Pounce),
                    Some("box") => Some(Style::Box),
                    _ => None,
                };
                let winner = v["winner"].as_u64().map(|w| w as usize);
                if let Some(slot) = self.decide.as_mut() {
                    slot.d.force(style, winner);
                }
            }
            ipc::CMD_DECIDE_CHOOSE => {
                let now = self.now();
                if let Some(slot) = self.decide.as_mut() {
                    let accept = v["accept"].as_bool().unwrap_or(true);
                    slot.d.choose(accept, &mut self.pet, now);
                }
            }
            _ => {}
        }
    }
}

/// 剪貼簿裡的文字（貼上用）。
fn clipboard_text(owner: HWND) -> Option<String> {
    unsafe {
        IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).ok()?;
        OpenClipboard(Some(owner)).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT.0 as u32)
            .ok()
            .and_then(|h| {
                let mem = HGLOBAL(h.0);
                let p = GlobalLock(mem) as *const u16;
                if p.is_null() {
                    return None;
                }
                let mut len = 0;
                while *p.add(len) != 0 {
                    len += 1;
                }
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
                let _ = GlobalUnlock(mem);
                Some(s)
            });
        let _ = CloseClipboard();
        text
    }
}

/// 輸入法的選字窗、組字窗放到便條紙的游標旁邊。
fn place_ime(hwnd: HWND) {
    let (x, top, bottom) = NOTE_CARET.get();
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc.is_invalid() {
            return;
        }
        let comp = COMPOSITIONFORM {
            dwStyle: CFS_POINT,
            ptCurrentPos: POINT { x, y: top },
            ..Default::default()
        };
        let _ = ImmSetCompositionWindow(himc, &comp);
        let cand = CANDIDATEFORM {
            dwIndex: 0,
            dwStyle: CFS_EXCLUDE,
            ptCurrentPos: POINT { x, y: bottom },
            rcArea: RECT {
                left: x,
                top,
                right: x + 1,
                bottom,
            },
        };
        let _ = ImmSetCandidateWindow(himc, &cand);
        let _ = ImmReleaseContext(hwnd, himc);
    }
}

/// 輸入法某一種字串（組字中 / 選定的）。
fn ime_string(hwnd: HWND, kind: IME_COMPOSITION_STRING) -> Option<String> {
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc.is_invalid() {
            return None;
        }
        let bytes = ImmGetCompositionStringW(himc, kind, None, 0);
        let text = (bytes >= 0).then(|| {
            let mut buf = vec![0u16; bytes as usize / 2];
            ImmGetCompositionStringW(himc, kind, Some(buf.as_mut_ptr().cast()), bytes as u32);
            String::from_utf16_lossy(&buf)
        });
        let _ = ImmReleaseContext(hwnd, himc);
        text
    }
}

fn track_leave(hwnd: HWND) {
    let mut track = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe {
        let _ = TrackMouseEvent(&mut track);
    }
}

extern "system" fn note_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let (x, y) = client_xy(lparam);
    let input = match msg {
        WM_CHAR => {
            let unit = wparam.0 as u16;
            let text = if (0xD800..0xDC00).contains(&unit) {
                HIGH_SURROGATE.set(Some(unit));
                None
            } else if let Some(high) = HIGH_SURROGATE.take() {
                Some(String::from_utf16_lossy(&[high, unit]))
            } else {
                char::from_u32(unit as u32)
                    .filter(|c| !c.is_control())
                    .map(String::from)
            };
            text.map(NoteInput::Text)
        }
        // 按住不放時系統會一直補送（lParam 第 30 位元 = 之前就按著）：Enter 只算第一下，
        // 不然按住 Enter 會放進一張紙條、緊接著又當成空著按 Enter 直接開始抽。
        WM_KEYDOWN if wparam.0 == VK_RETURN.0 as usize && (lparam.0 >> 30) & 1 == 1 => {
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
            Some(NoteInput::Key(wparam.0 as u16, ctrl))
        }
        WM_KEYUP => Some(NoteInput::KeyUp(wparam.0 as u16)),
        WM_IME_SETCONTEXT => {
            // 組字中的字自己畫在框裡，不要輸入法另外開一個組字窗。
            let lparam = LPARAM(lparam.0 & !(ISC_SHOWUICOMPOSITIONWINDOW as isize));
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_IME_STARTCOMPOSITION => {
            place_ime(hwnd);
            return LRESULT(0);
        }
        WM_IME_COMPOSITION => {
            // 自己處理就不交給 DefWindowProcW：交給它會再送一次 WM_CHAR，字會打兩遍。
            let flags = lparam.0 as u32;
            if flags & GCS_RESULTSTR.0 != 0
                && let Some(s) = ime_string(hwnd, GCS_RESULTSTR)
            {
                push(Event::Note(NoteInput::Composed(s)));
            }
            if flags & GCS_COMPSTR.0 != 0 {
                let s = ime_string(hwnd, GCS_COMPSTR).unwrap_or_default();
                push(Event::Note(NoteInput::Composing(s)));
            }
            place_ime(hwnd);
            return LRESULT(0);
        }
        WM_IME_ENDCOMPOSITION => {
            push(Event::Note(NoteInput::Composing(String::new())));
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            track_leave(hwnd);
            Some(NoteInput::Move(x, y))
        }
        WM_MOUSELEAVE => Some(NoteInput::Leave),
        WM_LBUTTONDOWN => Some(NoteInput::Down(x, y)),
        WM_LBUTTONUP => Some(NoteInput::Up(x, y)),
        _ => None,
    };
    match input {
        Some(i) => {
            push(Event::Note(i));
            LRESULT(0)
        }
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

extern "system" fn paper_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let (x, y) = client_xy(lparam);
    let input = match msg {
        WM_MOUSEMOVE => {
            track_leave(hwnd);
            Some(PaperInput::Move(x, y))
        }
        WM_MOUSELEAVE => Some(PaperInput::Leave),
        WM_LBUTTONDOWN => Some(PaperInput::Down(x, y)),
        WM_LBUTTONUP => Some(PaperInput::Up(x, y)),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        _ => None,
    };
    match input {
        Some(i) => {
            push(Event::Paper(i));
            LRESULT(0)
        }
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
