//! 畫失敗時重做畫布再畫，不要整隻結束。
//! 系統記憶體不夠時，Direct2D 就算是軟體算圖也會要求整組重做（`D2DERR_RECREATE_TARGET`），
//! 建畫布、貼視窗也可能一時失敗；等記憶體空出來就好了。截圖和釘圖有自己的畫布，在各自的 `draw` 裡處理。

use windows::Win32::Foundation::D2DERR_RECREATE_TARGET;

use super::*;
use crate::bubble::CardPainter;

/// 兩次重做至少隔多久。
const RETRY_SECS: f64 = 1.0;
/// 連續失敗這麼多次（大約一分鐘）就放棄、結束程式：不是等一下會好的那種。
/// 數次數而不是算時間：電腦睡著的那幾個小時不算在內。
const MAX_TRIES: u32 = 60;

/// 綁在畫布上的東西。啟動和重做都從這裡拿，拆開時少接一個，編譯器會指出來。
pub(super) struct Painters {
    pub renderer: PetRenderer,
    pub card: CardPainter,
    pub toy: ToyPainter,
    pub critter: CritterPainter,
    pub puff: GroundPuff,
    pub glow: GlowPainter,
    pub countdown: Countdown,
    pub copied: Countdown,
}

impl Painters {
    pub(super) fn new(gfx: &Gfx, countdown_hwnd: HWND, copied_hwnd: HWND) -> Result<Self> {
        Ok(Self {
            renderer: PetRenderer::new(gfx)?,
            card: CardPainter::new(gfx)?,
            toy: ToyPainter::new(gfx)?,
            critter: CritterPainter::new(gfx)?,
            puff: GroundPuff::new(gfx)?,
            glow: GlowPainter::new(gfx)?,
            countdown: Countdown::new(gfx, countdown_hwnd)?,
            copied: Countdown::new(gfx, copied_hwnd)?,
        })
    }
}

/// 失敗幾次了、下一次什麼時候重做。
#[derive(Default)]
pub(super) struct Redraw {
    tries: u32,
    retry_at: Option<f64>,
    remade_at: Option<f64>,
}

impl Redraw {
    /// 記一次失敗；`false` = 該放棄了。第一次馬上重做，之後隔 `RETRY_SECS`。
    fn failed(&mut self, now: f64) -> bool {
        self.tries += 1;
        self.retry_at = Some(self.remade_at.map_or(now, |t| now.max(t + RETRY_SECS)));
        self.tries <= MAX_TRIES
    }

    /// 畫布壞著，還沒重做好：這段期間不畫也不處理事件（桌寵的圖可能已經丟掉了）。
    pub(super) fn pending(&self) -> bool {
        self.retry_at.is_some()
    }

    fn due(&self, now: f64) -> bool {
        self.retry_at.is_some_and(|t| now >= t)
    }

    /// 試著重做了一次（成不成功都算，下一次才隔得開）。
    fn attempted(&mut self, now: f64) {
        self.remade_at = Some(now);
        self.retry_at = None;
    }

    /// 完整畫完一格。
    pub(super) fn drew(&mut self) {
        self.tries = 0;
    }
}

impl App {
    /// 畫圖的結果都交給這裡：失敗就排重做，連續太多次才把錯誤往外丟。
    pub(super) fn check_drawn(&mut self, result: Result<()>) -> Result<()> {
        let Err(e) = result else {
            return Ok(());
        };
        let keep_trying = self.redraw.failed(self.now());
        log!("drawing failed ({}/{MAX_TRIES}): {e}", self.redraw.tries);
        if keep_trying { Ok(()) } else { Err(e) }
    }

    /// 這一格能不能畫；畫布壞著就在這裡重做。
    pub(super) fn canvases_ready(&mut self) -> Result<bool> {
        if !self.redraw.pending() {
            return Ok(true);
        }
        let now = self.now();
        if !self.redraw.due(now) {
            return Ok(false);
        }
        self.redraw.attempted(now);
        let remade = self.remake_canvases();
        if remade.is_ok() {
            log!("canvases remade");
        }
        self.check_drawn(remade)?;
        Ok(!self.redraw.pending())
    }

    fn remake_canvases(&mut self) -> Result<()> {
        // 先丟掉舊的圖再載新的，記憶體不夠時才擠得出位置。
        self.sprites.states.clear();
        let dpi = self.sprites.dpi;
        let countdown_hwnd = self.countdown.hwnd();
        let copied_hwnd = self.copied_chip.hwnd();
        let Painters {
            renderer,
            card,
            toy,
            critter,
            puff,
            glow,
            countdown,
            copied,
        } = Painters::new(&self.gfx, countdown_hwnd, copied_hwnd)?;
        let sprites = self.wic.load_pet(
            &self.pack,
            &renderer.canvas.target(),
            px_height(&self.config, dpi),
            dpi,
        )?;
        if let Some(slot) = self.decide.as_mut() {
            slot.remake_painters(&self.gfx)?;
        }
        // 新做的這幾個當作自己還沒顯示，舊的畫面要先收掉，不然沒有人會去藏它。
        for hwnd in [self.glow_hwnd, self.puff_hwnd, countdown_hwnd, copied_hwnd] {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
        self.renderer = renderer;
        self.sprites = sprites;
        self.bubble.set_painter(card);
        self.toy_painter = toy;
        self.critter_painter = critter;
        self.puff = puff;
        self.glow = glow;
        self.countdown = countdown;
        self.copied_chip = copied;
        // 一下子就用完的畫面：收掉，要用再開。
        self.menu = None;
        self.area_editor = None;
        self.area_preview = None;
        self.resize_window()
    }

    /// 測試用（`ipc::CMD_TEST_DRAW_FAULT`）：假裝畫布壞了，至少壞一格。
    pub(super) fn injected_fault(&mut self, now: f64) -> Result<()> {
        let Some(until) = self.draw_fault_until else {
            return Ok(());
        };
        if now >= until {
            self.draw_fault_until = None;
        }
        Err(D2DERR_RECREATE_TARGET.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_failed_draw_is_retried_at_once_and_forgotten_after_a_good_frame() {
        let mut r = Redraw::default();
        assert!(r.failed(10.0), "a single failure must not end the pet");
        assert!(r.pending() && r.due(10.0));
        r.attempted(10.0);
        r.drew();
        assert!(!r.pending());
        for i in 0..MAX_TRIES * 2 {
            let now = 100.0 + f64::from(i) * 10.0;
            assert!(
                r.failed(now),
                "failures with good frames between never add up"
            );
            r.attempted(now);
            r.drew();
        }
    }

    #[test]
    fn lasting_failure_is_spaced_out_and_finally_given_up() {
        let mut r = Redraw::default();
        let mut now = 0.0;
        let mut tries = 0;
        while r.failed(now) {
            tries += 1;
            while !r.due(now) {
                now += 0.1;
            }
            r.attempted(now);
        }
        assert_eq!(tries, MAX_TRIES);
        let least = f64::from(MAX_TRIES - 1) * RETRY_SECS;
        assert!(now >= least, "gave up after only {now} s");
    }
}
