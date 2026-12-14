//! 吃檔案接進核心：拖過來時停下來看著、問要不要吃、按了框上的鈕交給背景執行緒做（`eat_work`）、
//! 做完照結果跳下一個框（`eat::outcome`），做的時候邊嚼。

use std::sync::mpsc;

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

use super::*;
use crate::eat::{self, Eaten, Fences, Holder, Report, Step};
use crate::eat_drop::{self, DropEvent};
use crate::eat_ops;
use crate::eat_work::{self, Finished, Job};
use crate::elevation;

/// 背景執行緒有新消息了（請程式關掉開始等、或做完了）。
pub(super) const WM_EAT_UPDATE: u32 = WM_APP + 9;

/// 背景執行緒交回來的消息。
enum Update {
    Waiting(Vec<Holder>),
    Finished(Finished),
}

/// 框上等使用者按的那一步。
struct Pending {
    step: Step,
    paths: Vec<PathBuf>,
    /// 使用者看過「吐不回來」了：沒有回收筒、路徑太長的也直接刪。
    permanent: bool,
}

#[derive(Default)]
pub(super) struct EatFlow {
    pending: Option<Pending>,
    worker: Option<mpsc::Receiver<Update>>,
    /// 這一口（從拖過來到吃完）吃掉的：結果框說吃了幾個、吐回來時一起吐。
    eaten: Vec<Eaten>,
    /// 這一口是不是看過「吐不回來」了（下一步沿用）。
    permanent: bool,
    /// 不能吃的地方；第一次拖東西過來時才查。
    fences: Option<Fences>,
}

impl EatFlow {
    /// 背景還在做（嚼著）。
    pub(super) fn busy(&self) -> bool {
        self.worker.is_some()
    }

    pub(super) fn status(&self) -> serde_json::Value {
        serde_json::json!({
            "busy": self.busy(),
            "step": self.pending.as_ref().map(|p| p.step.key()),
            "eaten": self.eaten.len(),
        })
    }
}

/// 讓桌寵視窗接得住拖過來的檔案（`run` 開好視窗後叫一次）。
pub(super) fn attach(hwnd: HWND) {
    eat_drop::attach(
        hwnd,
        elevation::is_elevated(),
        Box::new(|e| match e {
            DropEvent::Hover(on) => push(Event::DropHover(on)),
            DropEvent::Dropped(paths) => push(Event::Dropped(paths)),
        }),
    );
}

impl App {
    /// 東西拖到牠身上放開了：能吃就問要不要吃。
    pub(super) fn eat_dropped(&mut self, paths: Vec<PathBuf>) {
        let mut paths = paths;
        paths.dedup();
        log!("eat: {} item(s) dropped", paths.len());
        if self.eat.busy() {
            self.eat_note(eat::busy_card());
            return;
        }
        let fences = self.eat.fences.get_or_insert_with(eat_ops::fences);
        // 有一個不能吃就整批不吃：只吃一部分的話，使用者會以為全部都吃掉了。
        if let Some((path, why)) = paths
            .iter()
            .find_map(|p| fences.check(p).map(|why| (p.clone(), why)))
        {
            log!("eat: refused {}", path.display());
            self.eat_note(eat::forbidden_card(&path, why));
            return;
        }
        let permanent = paths.iter().any(|p| !eat_ops::has_bin(p));
        self.eat.eaten.clear();
        self.eat.permanent = permanent;
        let card = eat::ask_card(&paths, permanent);
        self.eat_ask(Step::Ask { permanent }, paths, card);
    }

    /// 跳一個有鈕的框，記住按了要做哪一步。
    fn eat_ask(&mut self, step: Step, paths: Vec<PathBuf>, card: Card) {
        self.eat.pending = Some(Pending {
            step,
            paths,
            permanent: self.eat.permanent,
        });
        self.cards.remove_owner(eat::ID);
        self.enqueue_reply(eat::ID, step.key().into(), card);
    }

    /// 只是告訴使用者一件事的框（沒有鈕）。
    fn eat_note(&mut self, card: Card) {
        self.eat.pending = None;
        self.cards.remove_owner(eat::ID);
        self.enqueue_reply(eat::ID, eat::NOTE_KEY.into(), card);
    }

    /// 框上的鈕（或框本身）按下去了。
    pub(super) fn eat_clicked(&mut self, key: &str) {
        let Some(pending) = self
            .eat
            .pending
            .take_if(|p| Some(p.step) == Step::from_key(key))
        else {
            return;
        };
        if self.eat.busy() {
            return;
        }
        self.cards.remove_owner(eat::ID);
        let Pending {
            step,
            paths,
            permanent,
        } = pending;
        let job = match step {
            Step::Ask { permanent } => Job::Eat { paths, permanent },
            Step::Unlock => Job::Unlock { paths, permanent },
            Step::Force => Job::Force { paths, permanent },
            Step::Permanent => {
                self.eat.permanent = true;
                Job::Eat {
                    paths,
                    permanent: true,
                }
            }
            Step::Reboot => Job::Reboot { paths },
            Step::Restore => Job::Restore {
                items: std::mem::take(&mut self.eat.eaten),
            },
        };
        log!("eat: {}", step.key());
        self.eat_start(job);
    }

    /// 框沒按就收掉了（按 ✕、時間到）：那一步不做了。
    pub(super) fn eat_card_closed(&mut self, key: &str) {
        if self
            .eat
            .pending
            .as_ref()
            .is_some_and(|p| p.step.key() == key)
        {
            self.eat.pending = None;
        }
    }

    fn eat_start(&mut self, job: Job) {
        let (tx, rx) = mpsc::channel();
        let hwnd = self.hwnd.0 as isize;
        let post = move || unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd as *mut _)),
                WM_EAT_UPDATE,
                WPARAM(0),
                LPARAM(0),
            );
        };
        std::thread::spawn(move || {
            // 檔案總管那一套（丟回收筒、太大裝不下時問一聲）要單執行緒模式的 COM。
            let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
            let waiting_tx = tx.clone();
            let finished = eat_work::run(job, hwnd, &|holders| {
                let _ = waiting_tx.send(Update::Waiting(holders));
                post();
            });
            let _ = tx.send(Update::Finished(finished));
            post();
            if com {
                unsafe { CoUninitialize() };
            }
        });
        self.eat.worker = Some(rx);
    }

    /// 背景執行緒有新消息。
    pub(super) fn eat_update(&mut self) {
        let Some(rx) = self.eat.worker.as_ref() else {
            return;
        };
        let updates: Vec<Update> = rx.try_iter().collect();
        for update in updates {
            match update {
                Update::Waiting(holders) => {
                    let who: Vec<&Holder> = holders.iter().collect();
                    self.enqueue_reply(eat::ID, eat::NOTE_KEY.into(), eat::waiting_card(&who));
                }
                Update::Finished(finished) => {
                    self.eat.worker = None;
                    self.eat_finished(finished);
                }
            }
        }
    }

    fn eat_finished(&mut self, finished: Finished) {
        match finished {
            Finished::Ate { report, forced } => {
                self.eat.eaten.extend(report.eaten.iter().cloned());
                let shown = Report {
                    eaten: self.eat.eaten.clone(),
                    ..report
                };
                let (card, step) = eat::outcome(&shown, forced);
                match step {
                    Some(step) => {
                        let paths = shown.left.iter().map(|(p, _)| p.clone()).collect();
                        self.eat_ask(step, paths, card);
                    }
                    None => self.eat_note(card),
                }
            }
            Finished::NotClosed(holders) => {
                let who: Vec<&Holder> = holders.iter().collect();
                self.eat_note(eat::not_closed_card(&who));
            }
            Finished::Rebooted { ok, paths } => self.eat_note(if ok {
                eat::reboot_card(&paths)
            } else {
                eat::reboot_failed_card()
            }),
            Finished::Restored(r) => self.eat_note(eat::restored_card(r)),
            Finished::Declined => self.eat_note(eat::declined_card()),
        }
    }

    /// 背景在做的時候邊嚼（閒著時才嚼：被拎著、在睡覺就照舊）。
    pub(super) fn eat_chew(&mut self, now: f64) {
        if self.eat.busy() {
            self.pet.chew(now);
        }
    }
}
