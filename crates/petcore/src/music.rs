//! 電腦有沒有在放音樂：每秒讀一次預設喇叭的音量大小（0～1 的數字；不是錄音、拿不到聲音內容，也不用任何權限）。
//! 持續有聲音一陣子才算（通知音、按鍵音不算），歌與歌中間停一兩秒不中斷。
//! 不分哪個程式在響：音樂、影片、會議都算。全螢幕看影片時桌寵本來就躲起來了。

use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};

/// 多久讀一次。
const POLL_SECS: f64 = 1.0;
/// 音量（峰值）到這裡以上算有聲音：很小聲的背景音也算，完全靜音是 0。
const LOUD_PEAK: f32 = 0.01;
/// 連續有聲音多久才算在放音樂。
const SUSTAIN_SECS: f64 = 10.0;
/// 安靜多久才算停了（歌與歌中間、一首歌裡的停頓不算）。
const GAP_SECS: f64 = 3.0;

#[derive(Default)]
pub struct Music {
    /// 這一段聲音從什麼時候開始（安靜超過 `GAP_SECS` 就清掉）。
    since: Option<f64>,
    last_loud: f64,
    last_poll: Option<f64>,
}

impl Music {
    /// `now` = 程式開始後的秒數。回傳現在算不算在放音樂。
    pub fn update(&mut self, now: f64) -> bool {
        if self.last_poll.is_none_or(|t| now - t >= POLL_SECS) {
            self.last_poll = Some(now);
            self.feed(now, peak().unwrap_or(0.0));
        }
        self.playing(now)
    }

    fn feed(&mut self, now: f64, peak: f32) {
        if peak >= LOUD_PEAK {
            self.since.get_or_insert(now);
            self.last_loud = now;
        } else if now - self.last_loud > GAP_SECS {
            self.since = None;
        }
    }

    fn playing(&self, now: f64) -> bool {
        self.since.is_some_and(|t| now - t >= SUSTAIN_SECS)
    }
}

/// 預設喇叭現在的音量峰值。沒有喇叭、驅動有問題就是 `None`（當作安靜）。
/// 每次都重新拿預設裝置：插上耳機、換喇叭時跟著換。
fn peak() -> Option<f32> {
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let speaker = devices.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
        let meter: IAudioMeterInformation = speaker.Activate(CLSCTX_ALL, None).ok()?;
        meter.GetPeakValue().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(m: &mut Music, peaks: &[(f64, f32)]) -> bool {
        for &(t, p) in peaks {
            m.feed(t, p);
        }
        m.playing(peaks.last().unwrap().0)
    }

    #[test]
    fn only_sound_that_keeps_going_counts_and_short_pauses_do_not_stop_it() {
        let mut m = Music::default();
        // 一聲通知音：不算。
        assert!(!run(&mut m, &[(0.0, 0.5), (1.0, 0.0), (5.0, 0.0)]));
        let song: Vec<(f64, f32)> = (10..21).map(|t| (t as f64, 0.3)).collect();
        assert!(run(&mut m, &song));
        // 歌與歌中間停兩秒：還算。
        assert!(run(&mut m, &[(22.0, 0.0), (23.0, 0.0), (24.0, 0.3)]));
        // 停超過三秒：停了。
        assert!(!run(&mut m, &[(25.0, 0.0), (28.0, 0.0), (29.0, 0.0)]));
    }
}
