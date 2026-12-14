//! 錄下柚伴畫面上的樣子（`Youban.exe --record`）：每秒 `FPS` 格存成透明底的 PNG 序列，
//! `scripts/record-video.sh` 再轉成 mp4。跟 `--shot` 一樣只拿柚伴自己貼上去的圖，拍不到使用者的其他視窗。
//! 主執行緒每格只複製各視窗的像素；疊圖、裁切、存檔在另一條執行緒，錄影不會拖慢桌寵。

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{Error, Result};

use crate::log;
use crate::shots::{self, Composite, Layer};
use crate::sprites::Wic;

/// 每秒幾格（`scripts/record-video.sh` 轉 mp4 時用同一個數字）。
pub const FPS: f64 = 25.0;
/// 最長錄多久：每一格都留在記憶體裡，存檔時才寫出去。
pub const MAX_SECS: f64 = 30.0;
/// 最後一張寫完後放的空檔，腳本看到它就知道錄好了。
pub const DONE_FILE: &str = "done";
/// 存檔時四周留白（實體像素），轉 mp4 時裁切還有空間往外留。
const MARGIN: i32 = 16;
const BYTES_PER_PIXEL: usize = 4;

enum Msg {
    /// 這一格的樣子；`copies` > 1 是主迴圈慢了，同一張補滿漏掉的格數。
    Frame {
        layers: Vec<Layer>,
        copies: u64,
    },
    Finish,
}

pub struct Recorder {
    tx: Sender<Msg>,
    start: f64,
    total: u64,
    sent: u64,
}

impl Recorder {
    /// 開始錄 `secs` 秒，存到 `dir`。中途換掉（又下了一次 `--record`）的話，舊的那份不存。
    pub fn start(dir: PathBuf, secs: f64, now: f64) -> Self {
        let (tx, rx) = channel();
        std::thread::spawn(move || work(dir, rx));
        Self {
            tx,
            start: now,
            total: (secs.clamp(0.0, MAX_SECS) * FPS).round().max(1.0) as u64,
            sent: 0,
        }
    }

    /// 主迴圈每一格呼叫；錄完回傳 `false`。
    pub fn sample(&mut self, now: f64) -> bool {
        let due = (((now - self.start) * FPS).floor() as u64 + 1).min(self.total);
        if due > self.sent {
            let _ = self.tx.send(Msg::Frame {
                layers: shots::layers(),
                copies: due - self.sent,
            });
            self.sent = due;
        }
        if self.sent < self.total {
            return true;
        }
        let _ = self.tx.send(Msg::Finish);
        false
    }
}

fn work(dir: PathBuf, rx: Receiver<Msg>) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut shots: Vec<Option<Composite>> = Vec::new();
    let mut order: Vec<usize> = Vec::new();
    for msg in rx {
        match msg {
            Msg::Frame { layers, copies } => {
                shots.push(shots::compose(&layers, 0, None).and_then(trim));
                order.extend(std::iter::repeat_n(shots.len() - 1, copies as usize));
            }
            Msg::Finish => {
                match save(&dir, &shots, &order) {
                    Ok(()) => log!("record: {} frames -> {}", order.len(), dir.display()),
                    Err(e) => log!("record failed: {e}"),
                }
                return;
            }
        }
    }
}

/// 裁掉四周全透明的部分：存在記憶體裡的只剩桌寵、泡泡、框本身。整張透明回傳 `None`。
fn trim(c: Composite) -> Option<Composite> {
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for (i, px) in c.px.as_chunks::<BYTES_PER_PIXEL>().0.iter().enumerate() {
        if px[3] != 0 {
            let (x, y) = (i % c.width, i / c.width);
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
        }
    }
    if x0 > x1 {
        return None;
    }
    let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
    let mut px = Vec::with_capacity(w * h * BYTES_PER_PIXEL);
    for y in y0..=y1 {
        let at = (y * c.width + x0) * BYTES_PER_PIXEL;
        px.extend_from_slice(&c.px[at..at + w * BYTES_PER_PIXEL]);
    }
    Some(Composite {
        left: c.left + x0 as i32,
        top: c.top + y0 as i32,
        width: w,
        height: h,
        px,
    })
}

/// 每一張都畫在同一個舞台上（所有格子合起來的範圍），桌寵走動也不會出框。
fn save(dir: &std::path::Path, shots: &[Option<Composite>], order: &[usize]) -> Result<()> {
    let drawn = || shots.iter().flatten();
    let left = drawn().map(|c| c.left).min().unwrap_or(0) - MARGIN;
    let top = drawn().map(|c| c.top).min().unwrap_or(0) - MARGIN;
    let right = drawn().map(|c| c.left + c.width as i32).max().unwrap_or(0) + MARGIN;
    let bottom = drawn().map(|c| c.top + c.height as i32).max().unwrap_or(0) + MARGIN;
    let (w, h) = ((right - left) as usize, (bottom - top) as usize);
    let wic = Wic::new()?;
    for (n, &i) in order.iter().enumerate() {
        let mut px = vec![0u8; w * h * BYTES_PER_PIXEL];
        if let Some(c) = &shots[i] {
            let (dx, dy) = ((c.left - left) as usize, (c.top - top) as usize);
            for y in 0..c.height {
                let src = &c.px[y * c.width * BYTES_PER_PIXEL..][..c.width * BYTES_PER_PIXEL];
                let at = ((dy + y) * w + dx) * BYTES_PER_PIXEL;
                px[at..at + src.len()].copy_from_slice(src);
            }
        }
        wic.save_png(&dir.join(format!("{n:03}.png")), w as u32, h as u32, &px)?;
    }
    std::fs::File::create(dir.join(DONE_FILE)).map_err(|e| Error::new(E_FAIL, e.to_string()))?;
    Ok(())
}
