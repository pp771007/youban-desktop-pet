//! 幫我決定：使用者寫幾張紙條，桌寵幫忙抽一張。
//!
//! 便條紙（`decide_note`）上一行寫一個選項，每按一次 Enter 就有一張折好的紙條掉到牠腳邊 →
//! 按「我來抽～」→ 隨機挑一種抽法：在地上聞一聞再撲上去，或把紙條丟進紙箱、鑽進去叼一張出來 →
//! 舉起打開的紙條給你看（`decide_paper`），可以按「再抽一次」。只寫一張就是問「要不要」，
//! 牠在「要」「不要」兩張裡抽。
//!
//! 這裡只管流程與紙條的位置（純邏輯，可以測）；視窗與畫圖在主程式。抽到哪一張一開始就決定好，
//! 前面聞來聞去都是演的。

use std::io;
use std::path::Path;

use petkit::config::{load_json, write_atomic};
use serde::{Deserialize, Serialize};

use crate::behavior::{Act, Emote, Env, Pet};
use crate::toy::{Toy, ToyKind, World};

/// 地上最多幾張（再多就擺不下、也看不出在選）。
pub const MAX_SLIPS: usize = 8;
/// 一個選項最多幾個字：紙條打開來要放得下。
pub const MAX_CHARS: usize = 16;
/// 便條紙上列出最近幾組選項。
const HISTORY_MAX: usize = 3;
const YES: &str = "要";
const NO: &str = "不要";
/// 貼上或按 Enter 時，這些符號都當成分隔（一行一個之外，常見的「拉麵、便當、滷肉飯」也拆得開）。
/// 空白不算：「7-11 御飯糰」這種一個選項裡本來就有空白。
const SEPARATORS: [char; 8] = ['\n', '\r', '\t', '、', ',', '，', ';', '；'];

/// 紙條多寬（以桌寵身高計）。
pub const SLIP_PER_HEIGHT: f32 = 0.34;
/// 寫好的紙條從牠腳底往上多高的地方掉下來、左右散開多少（以身高計）。
const DROP_ABOVE_HEIGHTS: f32 = 1.4;
const DROP_SPREAD_HEIGHTS: f32 = 0.5;
/// 撲紙條：攤開時紙條間隔（以身高計）、往上拋的初速（DIP/秒）。
const SCATTER_GAP_HEIGHTS: f32 = 0.62;
const SCATTER_UP_DIP: f32 = 520.0;
/// 聞幾張（不含撲的那張）、每張聞多久、站在紙條旁邊多遠（以身高計）。
const SNIFF_VISITS: usize = 2;
const SNIFF_SECS: f32 = 0.9;
const SNIFF_GAP_HEIGHTS: f32 = 0.38;
/// 紙箱：跳進去之後多久開始丟紙條、每張間隔、每張飛多久、全部丟完後在箱子裡翻多久、跳出來要多久
/// （跟 `behavior` 的跳進跳出時間差不多，紙條才不會在牠還沒進箱子時就飛進去）。
const BOX_HOP_IN_SECS: f32 = 0.5;
const BOX_TOSS_GAP_SECS: f32 = 0.14;
const BOX_FLY_SECS: f32 = 0.45;
const BOX_RUMMAGE_SECS: f32 = 1.6;
const BOX_HOP_OUT_SECS: f32 = 0.45;
/// 紙箱開口在腳底往上幾個身高、紙條飛進去的弧線多高。
const BOX_MOUTH_HEIGHTS: f32 = 0.55;
const BOX_ARC_HEIGHTS: f32 = 0.9;
/// 丟進箱子的紙條飛到最後這段淡掉（進到箱子裡）。
const BOX_FADE_FROM: f32 = 0.6;
/// 叼起來：飛到嘴邊多久、弧線多高（以身高計）。
const LIFT_SECS: f32 = 0.35;
const LIFT_ARC_HEIGHTS: f32 = 0.3;
/// 桌寵包沒寫嘴巴在哪：當作在身體前面、離腳底這麼高（以身高計）。
const MOUTH_AHEAD_HEIGHTS: f32 = 0.32;
const MOUTH_UP_HEIGHTS: f32 = 0.55;
/// 抽到的那張從嘴邊升到頭上、攤開要多久。
pub const UNFOLD_SECS: f32 = 0.45;
/// 打開的紙條給使用者看多久（滑鼠停在上面的時間不算），沒按就當作「就這個」。
const REVEAL_SECS: f32 = 20.0;
/// 淡出多久（收掉紙條、重抽時闔上打開的那張）。
pub const FADE_SECS: f32 = 0.35;
/// 等紙條落地、等牠站穩，最多等這麼久就照樣開始。
const SETTLE_MAX_SECS: f64 = 3.0;
/// 攤開的紙條至少飛這麼久才開始聞（落地前別急著走過去）。
const SCATTER_MIN_SECS: f64 = 0.3;
/// 重抽時紙條一張張從頭上掉回來的間隔。
const REFILL_GAP_SECS: f64 = 0.1;
/// 紙條跟牠的腳底差這麼多個身高以內算同一層（地面或同一個視窗頂）。
const SAME_LEVEL_HEIGHTS: f32 = 0.3;

/// 把一段文字拆成選項（貼上、按 Enter 時用）：去掉空白、太長的截掉、空的不要。
pub fn split_options(text: &str) -> Vec<String> {
    text.split(SEPARATORS)
        .map(clip)
        .filter(|s| !s.is_empty())
        .collect()
}

/// 去掉頭尾空白，超過 `MAX_CHARS` 的截掉。
pub fn clip(text: &str) -> String {
    text.trim().chars().take(MAX_CHARS).collect()
}

/// 最近用過的幾組選項（`decide.json`），便條紙上點一下就整組叫回來。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    pub recent: Vec<Vec<String>>,
}

impl History {
    pub fn load(path: &Path) -> io::Result<Self> {
        load_json(path)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        write_atomic(
            path,
            &serde_json::to_vec_pretty(self).map_err(io::Error::other)?,
        )
    }

    /// 這一組排到最前面；同樣的幾個選項（不管順序）只留一份。
    pub fn remember(&mut self, options: &[String]) {
        let mut key = options.to_vec();
        key.sort();
        self.recent.retain(|r| {
            let mut k = r.clone();
            k.sort();
            k != key
        });
        self.recent.insert(0, options.to_vec());
        self.recent.truncate(HISTORY_MAX);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// 紙條攤在地上，聞一聞再撲上去。
    Pounce,
    /// 紙條丟進紙箱，鑽進去叼一張出來。
    Box,
}

/// 要牠講的話（台詞在 `chatter`）。
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Start,
    StartBox,
    Sniff,
    /// 第幾次重抽。
    Reroll(u32),
    Accept,
    Cancel,
    Interrupted,
}

/// 給主程式做的事。
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Say(Line),
    /// 紙條打開了：主程式挑好紙條上的字（`Decide::set_words`）。`yes` 是問「要不要」時的答案。
    Revealed {
        yes: Option<bool>,
    },
}

/// 照劇本飛的一段（丟進紙箱、飛到嘴邊）：這段期間不跑物理。
#[derive(Debug, Clone, Copy)]
struct Flight {
    from: (f32, f32, f32),
    to: (f32, f32, f32),
    start: f64,
    secs: f32,
    arc: f32,
    /// 飛到最後淡掉（進了箱子）。
    into_box: bool,
}

#[derive(Debug, Clone)]
pub struct Slip {
    pub toy: Toy,
    /// 0～1。
    pub alpha: f32,
    flight: Option<Flight>,
    /// 不畫：在箱子裡、被叼起來打開了。
    pub hidden: bool,
    /// 開始淡出的時間（被收掉的紙條）。
    fading: Option<f64>,
}

impl Slip {
    fn new(x: f32, y: f32, vx: f32, size: f32) -> Self {
        Self {
            toy: Toy::new(ToyKind::Slip, x, y, vx, 0.0, size),
            alpha: 1.0,
            flight: None,
            hidden: false,
            fading: None,
        }
    }

    fn step(&mut self, now: f64, dt: f32, world: &World) {
        if let Some(fade) = self.fading {
            self.alpha = 1.0 - ((now - fade) as f32 / FADE_SECS).clamp(0.0, 1.0);
        }
        if let Some(f) = self.flight {
            let p = (now - f.start) as f32 / f.secs;
            if p < 0.0 {
                // 還沒輪到它：停在原地等。
                return;
            }
            let p = p.min(1.0);
            let ease = p * p * (3.0 - 2.0 * p);
            let lerp = |a: f32, b: f32| a + (b - a) * ease;
            let arc = (std::f32::consts::PI * p).sin() * f.arc;
            self.toy.carry_to(
                lerp(f.from.0, f.to.0),
                lerp(f.from.1, f.to.1) - arc,
                lerp(f.from.2, f.to.2),
            );
            if f.into_box {
                self.alpha = 1.0 - ((p - BOX_FADE_FROM) / (1.0 - BOX_FADE_FROM)).clamp(0.0, 1.0);
            }
            if p >= 1.0 {
                self.flight = None;
                if f.into_box {
                    self.hidden = true;
                }
            }
            return;
        }
        if !self.hidden {
            self.toy.update(dt, world);
        }
    }

    fn gone(&self) -> bool {
        self.fading.is_some() && self.alpha <= 0.0
    }
}

/// 抽到的那張，打開給人看。
#[derive(Debug, Clone)]
pub struct Reveal {
    /// 從哪裡打開（嘴邊）。
    pub from: (f32, f32),
    pub opened_at: f64,
    /// 開始闔上／淡出的時間。
    pub closing: Option<f64>,
    pub answer: String,
    /// 問「要不要」時問的那件事。
    pub question: Option<String>,
    /// 紙條上寫的：答案上面那句（牠的口氣）與答案（問「要不要」時寫成「要！」「先不要好了～」），主程式挑好放進來。
    pub caption: String,
    pub shown_answer: String,
}

/// 聞一張紙條的步驟。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    /// 還沒動：要走過去就走，不用就直接聞。
    Go,
    /// 走過去了（到了或過不去）。
    Walked,
    Sniffing,
}

#[derive(Debug, Clone, PartialEq)]
enum Phase {
    Writing,
    /// 交給牠了：等紙條落地、牠站穩。
    Settle {
        since: f64,
    },
    /// 紙條往兩邊拋開。
    Scatter {
        since: f64,
    },
    /// 一張張走過去聞（`left[0]` 是現在這張）。
    Visit {
        left: Vec<usize>,
        step: Step,
    },
    /// 走到撲過去的起跳點（`walked` = 走過了，到了或過不去都直接撲）。
    Run {
        walked: bool,
    },
    Pounce,
    /// 在箱子裡，紙條一張張飛進來，翻一翻再跳出來。
    BoxToss,
    /// 抽到的那張飛到嘴邊。
    Lift,
    Reveal,
    /// 重抽：不在地上的紙條一張張從頭上掉回來。
    Refill {
        at: f64,
    },
    Closing,
    Done,
}

pub struct Decide {
    /// 使用者寫的選項（跟 `slips` 一一對應，直到開始抽）。
    options: Vec<String>,
    /// 抽的那幾張的答案：平常就是 `options`，只寫一張時是「要」「不要」。
    answers: Vec<String>,
    question: Option<String>,
    slips: Vec<Slip>,
    /// 被收掉、正在淡出的紙條。
    leaving: Vec<Slip>,
    phase: Phase,
    style: Style,
    winner: usize,
    rerolls: u32,
    reveal: Option<Reveal>,
    /// 打開的紙條已經給人看了多久（滑鼠停在上面不算）。
    reveal_shown: f32,
    hovered: bool,
    /// 不在牠這一層的紙條叫回來過了。
    regathered: bool,
    /// 測試、預覽用：固定抽法與抽到哪張。
    forced: (Option<Style>, Option<usize>),
    out: Vec<Out>,
    rng: u64,
}

impl Decide {
    pub fn new(seed: u64) -> Self {
        Self {
            options: Vec::new(),
            answers: Vec::new(),
            question: None,
            slips: Vec::new(),
            leaving: Vec::new(),
            phase: Phase::Writing,
            style: Style::Pounce,
            winner: 0,
            rerolls: 0,
            reveal: None,
            reveal_shown: 0.0,
            hovered: false,
            regathered: false,
            forced: (None, None),
            out: Vec::new(),
            rng: seed | 1,
        }
    }

    /// 固定之後幾次的抽法、抽到第幾張（`None` = 照樣隨機）。
    pub fn force(&mut self, style: Option<Style>, winner: Option<usize>) {
        self.forced = (style, winner);
    }

    pub fn options(&self) -> &[String] {
        &self.options
    }

    pub fn writing(&self) -> bool {
        self.phase == Phase::Writing
    }

    pub fn full(&self) -> bool {
        self.options.len() >= MAX_SLIPS
    }

    pub fn finished(&self) -> bool {
        self.phase == Phase::Done
    }

    /// 給狀態檔、log 看的。
    pub fn phase_name(&self) -> &'static str {
        match self.phase {
            Phase::Writing => "writing",
            Phase::Settle { .. } => "settle",
            Phase::Scatter { .. } => "scatter",
            Phase::Visit { .. } => "visit",
            Phase::Run { .. } => "run",
            Phase::Pounce => "pounce",
            Phase::BoxToss => "box",
            Phase::Lift => "lift",
            Phase::Reveal => "reveal",
            Phase::Refill { .. } => "refill",
            Phase::Closing => "closing",
            Phase::Done => "done",
        }
    }

    pub fn style(&self) -> Style {
        self.style
    }

    pub fn rerolls(&self) -> u32 {
        self.rerolls
    }

    /// 畫面上看得到的紙條（含淡出中的）與透明度。
    pub fn visible(&self) -> impl Iterator<Item = (&Toy, f32)> {
        self.slips
            .iter()
            .chain(&self.leaving)
            .filter(|s| !s.hidden && s.alpha > 0.0)
            .map(|s| (&s.toy, s.alpha))
    }

    pub fn reveal(&self) -> Option<&Reveal> {
        self.reveal.as_ref()
    }

    /// 紙條上要寫的字（`chatter::decide_paper` 挑的）：答案上面那句、答案本身。
    pub fn set_words(&mut self, caption: String, answer: String) {
        if let Some(r) = self.reveal.as_mut() {
            r.caption = caption;
            r.shown_answer = answer;
        }
    }

    /// 滑鼠在打開的紙條上（給人看的時間暫停）。
    pub fn set_hovered(&mut self, on: bool) {
        self.hovered = on;
    }

    pub fn drain(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.out)
    }

    /// 寫好一張：從牠頭上掉下來。滿了回傳 `false`。
    pub fn add(&mut self, text: &str, pet: &Pet, env: &Env) -> bool {
        let text = clip(text);
        if text.is_empty() || self.full() || !self.writing() {
            return false;
        }
        self.options.push(text);
        let slip = self.drop_slip(pet, env);
        self.slips.push(slip);
        true
    }

    /// 收回最後一張（便條紙上空著按退格）：那張淡掉，字還給便條紙。
    pub fn take_last(&mut self, now: f64) -> Option<String> {
        if !self.writing() {
            return None;
        }
        let text = self.options.pop()?;
        if let Some(mut slip) = self.slips.pop() {
            slip.fading = Some(now);
            self.leaving.push(slip);
        }
        Some(text)
    }

    /// 拿掉第幾張（便條紙上選項的 ✕）：那張淡掉。
    pub fn remove(&mut self, i: usize, now: f64) -> bool {
        if !self.writing() || i >= self.options.len() {
            return false;
        }
        self.options.remove(i);
        let mut slip = self.slips.remove(i);
        slip.fading = Some(now);
        self.leaving.push(slip);
        true
    }

    /// 交給牠抽。一張都沒有回傳 `false`。
    pub fn start(&mut self, pet: &mut Pet, env: &Env, now: f64) -> bool {
        if !self.writing() || self.options.is_empty() {
            return false;
        }
        if self.options.len() == 1 {
            self.question = Some(self.options[0].clone());
            self.answers = vec![YES.into(), NO.into()];
            let slip = self.drop_slip(pet, env);
            self.slips.push(slip);
        } else {
            self.question = None;
            self.answers = self.options.clone();
        }
        pet.script_watch(false);
        self.phase = Phase::Settle { since: now };
        true
    }

    /// 打開的紙條上按了「就這個」（`true`）或「再抽一次」。
    pub fn choose(&mut self, accept: bool, pet: &mut Pet, now: f64) {
        if self.phase != Phase::Reveal {
            return;
        }
        if let Some(r) = self.reveal.as_mut() {
            r.closing = Some(now);
        }
        if accept {
            self.close(now);
            pet.end_script(now);
            pet.cheer(now);
            self.out.push(Out::Say(Line::Accept));
        } else {
            self.rerolls += 1;
            self.out.push(Out::Say(Line::Reroll(self.rerolls)));
            self.phase = Phase::Refill {
                at: now + FADE_SECS as f64,
            };
        }
    }

    /// 使用者收掉便條紙（或從選單關掉）：紙條淡掉、牠回去做自己的事。
    pub fn cancel(&mut self, pet: &mut Pet, now: f64) {
        if matches!(self.phase, Phase::Closing | Phase::Done) {
            return;
        }
        if !self.options.is_empty() {
            self.out.push(Out::Say(Line::Cancel));
        }
        self.close(now);
        pet.end_script(now);
    }

    /// 什麼都不講就收掉（桌寵躲起來了）。
    pub fn abort(&mut self, pet: &mut Pet, now: f64) {
        self.close(now);
        pet.end_script(now);
    }

    fn close(&mut self, now: f64) {
        for mut s in self.slips.drain(..) {
            if s.fading.is_none() {
                s.fading = Some(now);
            }
            self.leaving.push(s);
        }
        if let Some(r) = self.reveal.as_mut() {
            r.closing.get_or_insert(now);
        }
        self.phase = Phase::Closing;
    }

    /// 從牠頭上掉下來的一張紙條。
    fn drop_slip(&mut self, pet: &Pet, env: &Env) -> Slip {
        let h = env.pet_height;
        let spread = (self.rand01() * 2.0 - 1.0) * DROP_SPREAD_HEIGHTS * h;
        let (lo, hi) = Pet::floor_span(env);
        let x = (pet.x + spread).clamp(lo, hi);
        Slip::new(x, pet.y - DROP_ABOVE_HEIGHTS * h, 0.0, SLIP_PER_HEIGHT * h)
    }

    pub fn update(
        &mut self,
        now: f64,
        dt: f32,
        pet: &mut Pet,
        env: &Env,
        world: &World,
        mouth: Option<(f32, f32)>,
    ) {
        for s in self.slips.iter_mut().chain(self.leaving.iter_mut()) {
            s.step(now, dt, world);
        }
        self.leaving.retain(|s| !s.gone());
        let acting = !matches!(self.phase, Phase::Writing | Phase::Closing | Phase::Done);
        if acting && pet.is_dragging() {
            // 抽到一半被拎走：收掉，下次再叫牠。
            self.out.push(Out::Say(Line::Interrupted));
            self.close(now);
            pet.end_script(now);
            return;
        }
        let h = env.pet_height;
        let mouth = mouth.unwrap_or((
            pet.x + pet.facing() * MOUTH_AHEAD_HEIGHTS * h,
            pet.y - MOUTH_UP_HEIGHTS * h,
        ));
        match self.phase.clone() {
            Phase::Writing | Phase::Done => {}
            Phase::Settle { since } => {
                let landed = self.slips.iter().all(|s| s.toy.grounded());
                if !pet.script_waiting() || !(landed || now - since > SETTLE_MAX_SECS) {
                    return;
                }
                // 寫紙條時牠被拎到別層去了：那幾張重新從牠頭上掉下來（只做一次，掉不回來也照樣開始）。
                let elsewhere = |s: &Slip| (s.toy.y - pet.y).abs() > SAME_LEVEL_HEIGHTS * h;
                if !self.regathered && self.slips.iter().any(elsewhere) {
                    self.regathered = true;
                    for s in self.slips.iter_mut().filter(|s| elsewhere(s)) {
                        s.hidden = true;
                    }
                    self.phase = Phase::Refill { at: now };
                    return;
                }
                self.begin(pet, env, now);
            }
            Phase::Scatter { since } => {
                let landed = self.slips.iter().all(|s| s.toy.grounded());
                if now - since >= SCATTER_MIN_SECS && (landed || now - since > SETTLE_MAX_SECS) {
                    let mut left: Vec<usize> = (0..self.slips.len())
                        .filter(|&i| i != self.winner)
                        .collect();
                    self.shuffle(&mut left);
                    left.truncate(SNIFF_VISITS);
                    self.phase = Phase::Visit {
                        left,
                        step: Step::Go,
                    };
                }
            }
            Phase::Visit { mut left, step } => {
                if !pet.script_waiting() {
                    return;
                }
                let Some(&next) = left.first() else {
                    self.phase = Phase::Run { walked: false };
                    return;
                };
                let x = self.slips[next].toy.x;
                match step {
                    Step::Sniffing => {
                        left.remove(0);
                        self.phase = Phase::Visit {
                            left,
                            step: Step::Go,
                        };
                    }
                    Step::Go if (x - pet.x).abs() > SNIFF_GAP_HEIGHTS * h * 1.5 => {
                        // 站到紙條旁邊（靠牠這一側）。
                        let stand = x - (x - pet.x).signum() * SNIFF_GAP_HEIGHTS * h;
                        pet.script_act(Act::Approach { x: stand }, now);
                        self.phase = Phase::Visit {
                            left,
                            step: Step::Walked,
                        };
                    }
                    Step::Go | Step::Walked => {
                        pet.face_toward(x);
                        if left.len() == 1 {
                            pet.script_emote(Emote::Question);
                        }
                        if self.rand01() < 0.5 {
                            self.out.push(Out::Say(Line::Sniff));
                        }
                        pet.script_act(Act::Sniff { secs: SNIFF_SECS }, now);
                        self.phase = Phase::Visit {
                            left,
                            step: Step::Sniffing,
                        };
                    }
                }
            }
            Phase::Run { walked } => {
                if !pet.script_waiting() {
                    return;
                }
                let x = self.slips[self.winner].toy.x;
                let toward = |pet: &Pet| {
                    if (x - pet.x).abs() > 1.0 {
                        (x - pet.x).signum()
                    } else {
                        pet.facing()
                    }
                };
                let (lo, hi) = Pet::floor_span(env);
                let from = (x - toward(pet) * Pet::pounce_distance(h)).clamp(lo, hi);
                if !walked && (from - pet.x).abs() > 2.0 {
                    // 先走到起跳點（可能要往回退一點，助跑）。
                    pet.script_act(Act::Approach { x: from }, now);
                    self.phase = Phase::Run { walked: true };
                    return;
                }
                if pet.script_pounce(toward(pet), now) {
                    self.phase = Phase::Pounce;
                }
            }
            Phase::Pounce => {
                if pet.script_waiting() {
                    let w = &mut self.slips[self.winner];
                    let (x, y, size) = (w.toy.x, w.toy.y, w.toy.size);
                    w.flight = Some(Flight {
                        from: (x, y, size),
                        to: (mouth.0, mouth.1 + size * 0.5, size),
                        start: now,
                        secs: LIFT_SECS,
                        arc: LIFT_ARC_HEIGHTS * h,
                        into_box: false,
                    });
                    self.phase = Phase::Lift;
                }
            }
            Phase::BoxToss => {
                if pet.script_waiting() {
                    // 跳出來了，嘴裡叼著抽到的那張。
                    self.open(mouth, now);
                }
            }
            Phase::Lift => {
                if self.slips[self.winner].flight.is_none() {
                    self.open(mouth, now);
                }
            }
            Phase::Reveal => {
                if !self.hovered {
                    self.reveal_shown += dt;
                }
                if self.reveal_shown >= REVEAL_SECS {
                    // 沒人理：當作就這個，安靜收掉。
                    self.close(now);
                    pet.end_script(now);
                }
            }
            Phase::Refill { at } => {
                if now < at {
                    return;
                }
                self.reveal = None;
                let next = self.slips.iter().position(|s| s.hidden);
                match next {
                    Some(i) => {
                        let fresh = self.drop_slip(pet, env);
                        self.slips[i] = fresh;
                        self.phase = Phase::Refill {
                            at: now + REFILL_GAP_SECS,
                        };
                    }
                    None => self.phase = Phase::Settle { since: now },
                }
            }
            Phase::Closing => {
                let paper_gone = self
                    .reveal
                    .as_ref()
                    .is_none_or(|r| r.closing.is_some_and(|c| now - c >= FADE_SECS as f64));
                if paper_gone && self.leaving.is_empty() {
                    self.reveal = None;
                    self.phase = Phase::Done;
                }
            }
        }
    }

    /// 決定抽法與抽到哪張，開始演。
    fn begin(&mut self, pet: &mut Pet, env: &Env, now: f64) {
        let n = self.slips.len();
        self.winner = match self.forced.1 {
            Some(w) => w.min(n - 1),
            None => ((self.rand01() * n as f32) as usize).min(n - 1),
        };
        self.style = self.forced.0.unwrap_or(if self.rand01() < 0.5 {
            Style::Pounce
        } else {
            Style::Box
        });
        self.reveal_shown = 0.0;
        let h = env.pet_height;
        match self.style {
            Style::Pounce => {
                let (lo, hi) = Pet::floor_span(env);
                let mut gap = SCATTER_GAP_HEIGHTS * h;
                if n > 1 {
                    gap = gap.min((hi - lo) / (n - 1) as f32);
                }
                let width = gap * (n.saturating_sub(1)) as f32;
                let center = pet
                    .x
                    .clamp(lo + width / 2.0, (hi - width / 2.0).max(lo + width / 2.0));
                let mut spots: Vec<usize> = (0..n).collect();
                self.shuffle(&mut spots);
                for (slip, spot) in self.slips.iter_mut().zip(spots) {
                    let x = center - width / 2.0 + gap * spot as f32;
                    slip.toy.launch_to(x, SCATTER_UP_DIP, env.px_per_dip);
                }
                self.out.push(Out::Say(Line::Start));
                self.phase = Phase::Scatter { since: now };
            }
            Style::Box => {
                let toss = BOX_HOP_IN_SECS + n as f32 * BOX_TOSS_GAP_SECS + BOX_FLY_SECS;
                pet.enter_box(toss + BOX_RUMMAGE_SECS + BOX_HOP_OUT_SECS, now);
                let mouth = (pet.x, pet.y - BOX_MOUTH_HEIGHTS * h);
                let mut order: Vec<usize> = (0..n).collect();
                self.shuffle(&mut order);
                for (slip, k) in self.slips.iter_mut().zip(order) {
                    let (x, y, size) = (slip.toy.x, slip.toy.y, slip.toy.size);
                    slip.flight = Some(Flight {
                        from: (x, y, size),
                        to: (mouth.0, mouth.1, size * 0.8),
                        start: now + (BOX_HOP_IN_SECS + k as f32 * BOX_TOSS_GAP_SECS) as f64,
                        secs: BOX_FLY_SECS,
                        arc: BOX_ARC_HEIGHTS * h,
                        into_box: true,
                    });
                }
                self.out.push(Out::Say(Line::StartBox));
                self.phase = Phase::BoxToss;
            }
        }
    }

    /// 抽到的那張在嘴邊打開。
    fn open(&mut self, mouth: (f32, f32), now: f64) {
        let w = &mut self.slips[self.winner];
        w.hidden = true;
        w.flight = None;
        let answer = self.answers[self.winner].clone();
        let yes = self.question.as_ref().map(|_| self.winner == 0);
        self.reveal = Some(Reveal {
            from: mouth,
            opened_at: now,
            closing: None,
            answer,
            question: self.question.clone(),
            caption: String::new(),
            shown_answer: String::new(),
        });
        self.out.push(Out::Revealed { yes });
        self.phase = Phase::Reveal;
    }

    fn shuffle(&mut self, v: &mut [usize]) {
        for i in (1..v.len()).rev() {
            let j = ((self.rand01() * (i + 1) as f32) as usize).min(i);
            v.swap(i, j);
        }
    }

    fn rand01(&mut self) -> f32 {
        // xorshift64：只拿來挑紙條，不需要密碼學等級。
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::test_env as env;

    const DT: f32 = 1.0 / 60.0;

    fn world(env: &Env) -> World<'_> {
        World {
            ground_y: env.ground_y,
            wall_left: env.wall_left,
            wall_right: env.wall_right,
            platforms: &env.platforms,
            px_per_dip: env.px_per_dip,
        }
    }

    /// 跑到 `until` 為真或超過 `secs` 秒；回傳途中收到的事。
    fn run(
        d: &mut Decide,
        pet: &mut Pet,
        env: &Env,
        now: &mut f64,
        secs: f32,
        until: impl Fn(&Decide) -> bool,
    ) -> Vec<Out> {
        let mut out = Vec::new();
        for _ in 0..(secs / DT) as usize {
            *now += DT as f64;
            pet.update(*now, DT, env);
            d.update(*now, DT, pet, env, &world(env), None);
            out.extend(d.drain());
            if until(d) {
                break;
            }
        }
        out
    }

    fn setup(options: &[&str], style: Style, winner: usize) -> (Decide, Pet, Env, f64) {
        let env = env();
        let mut now = 0.0;
        let mut pet = Pet::new(800.0, env.ground_y, now, 7);
        pet.begin_script(now);
        let mut d = Decide::new(11);
        d.force(Some(style), Some(winner));
        for o in options {
            assert!(d.add(o, &pet, &env));
        }
        run(&mut d, &mut pet, &env, &mut now, 2.0, |_| false);
        assert!(d.start(&mut pet, &env, now));
        (d, pet, env, now)
    }

    #[test]
    fn pounces_on_the_chosen_slip_and_holds_it_up() {
        let (mut d, mut pet, env, mut now) = setup(&["拉麵", "便當", "滷肉飯"], Style::Pounce, 1);
        let mut seen = Vec::new();
        let mut out = Vec::new();
        while d.reveal().is_none() && now < 30.0 {
            out.extend(run(&mut d, &mut pet, &env, &mut now, DT, |_| false));
            if seen.last() != Some(&d.phase_name()) {
                seen.push(d.phase_name());
            }
        }
        assert_eq!(
            seen,
            ["scatter", "visit", "run", "pounce", "lift", "reveal"]
        );
        assert!(out.contains(&Out::Say(Line::Start)));
        let r = d.reveal().expect("revealed");
        assert_eq!(r.answer, "便當");
        assert_eq!(r.question, None);
        assert_eq!(d.visible().count(), 2, "the other two stay on the floor");
    }

    #[test]
    fn tosses_slips_into_the_box_and_comes_out_with_one() {
        let (mut d, mut pet, env, mut now) = setup(&["A", "B", "C", "D"], Style::Box, 3);
        let out = run(&mut d, &mut pet, &env, &mut now, 20.0, |d| {
            d.reveal().is_some()
        });
        assert!(out.contains(&Out::Say(Line::StartBox)));
        assert_eq!(d.reveal().expect("revealed").answer, "D");
        assert_eq!(d.visible().count(), 0, "all inside the box");
    }

    #[test]
    fn a_single_option_becomes_yes_or_no() {
        let (mut d, mut pet, env, mut now) = setup(&["去健身房"], Style::Pounce, 1);
        let out = run(&mut d, &mut pet, &env, &mut now, 20.0, |d| {
            d.reveal().is_some()
        });
        let r = d.reveal().expect("revealed");
        assert_eq!(r.answer, NO);
        assert_eq!(r.question.as_deref(), Some("去健身房"));
        assert!(out.contains(&Out::Revealed { yes: Some(false) }));
    }

    #[test]
    fn rerolling_draws_again_and_counts() {
        let (mut d, mut pet, env, mut now) = setup(&["A", "B"], Style::Box, 0);
        for round in 1..=3 {
            run(&mut d, &mut pet, &env, &mut now, 20.0, |d| {
                d.reveal().is_some_and(|r| r.closing.is_none())
            });
            d.choose(false, &mut pet, now);
            assert_eq!(d.drain(), vec![Out::Say(Line::Reroll(round))]);
        }
        run(&mut d, &mut pet, &env, &mut now, 20.0, |d| {
            d.reveal().is_some_and(|r| r.closing.is_none())
        });
        d.choose(true, &mut pet, now);
        assert_eq!(d.drain(), vec![Out::Say(Line::Accept)]);
        run(&mut d, &mut pet, &env, &mut now, 3.0, Decide::finished);
        assert!(d.finished());
        assert!(!pet.script_waiting(), "back to its own business");
    }

    #[test]
    fn being_picked_up_midway_calls_it_off() {
        let (mut d, mut pet, env, mut now) = setup(&["A", "B"], Style::Pounce, 0);
        run(&mut d, &mut pet, &env, &mut now, 0.5, |_| false);
        let (x, y) = (pet.x, pet.y - 50.0);
        pet.input(crate::behavior::Input::PointerDown { x, y }, now, &env);
        pet.input(
            crate::behavior::Input::PointerMove {
                x: x + 80.0,
                y: y - 80.0,
            },
            now,
            &env,
        );
        let out = run(&mut d, &mut pet, &env, &mut now, 3.0, Decide::finished);
        assert!(out.contains(&Out::Say(Line::Interrupted)));
        assert!(d.finished());
    }

    #[test]
    fn taking_back_the_last_slip_returns_its_text() {
        let env = env();
        let pet = Pet::new(800.0, env.ground_y, 0.0, 7);
        let mut d = Decide::new(3);
        d.add("拉麵", &pet, &env);
        d.add("便當", &pet, &env);
        assert_eq!(d.take_last(0.0).as_deref(), Some("便當"));
        assert_eq!(d.options(), ["拉麵"]);
    }

    #[test]
    fn removing_a_middle_option_keeps_the_others() {
        let env = env();
        let pet = Pet::new(800.0, env.ground_y, 0.0, 7);
        let mut d = Decide::new(3);
        for o in ["拉麵", "便當", "滷肉飯"] {
            d.add(o, &pet, &env);
        }
        assert!(d.remove(1, 0.0));
        assert_eq!(d.options(), ["拉麵", "滷肉飯"]);
        assert_eq!(d.slips.len(), 2);
    }

    #[test]
    fn pasted_text_splits_into_options() {
        assert_eq!(
            split_options("拉麵、便當, 滷肉飯\n\n 麥當勞 ；7-11 御飯糰"),
            ["拉麵", "便當", "滷肉飯", "麥當勞", "7-11 御飯糰"]
        );
        assert_eq!(clip(&"字".repeat(30)).chars().count(), MAX_CHARS);
    }

    #[test]
    fn recent_choices_survive_a_restart_newest_first_without_repeats() {
        let dir = std::env::temp_dir().join(format!("youban-decide-{}", std::process::id()));
        let path = dir.join("decide.json");
        let mut h = History::default();
        let set = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        h.remember(&set(&["拉麵", "便當"]));
        h.remember(&set(&["要不要運動"]));
        h.remember(&set(&["便當", "拉麵"]));
        h.save(&path).unwrap();
        let back = History::load(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            back.recent,
            vec![set(&["便當", "拉麵"]), set(&["要不要運動"])]
        );
    }
}
