//! 吃檔案：把檔案、資料夾拖到桌寵身上，確認後丟進資源回收筒；被別的程式咬住時講是誰咬住、
//! 確認後搶過來（或請那支程式關掉）再吃。
//!
//! 這裡是不碰 Windows 的部分：哪些地方不能吃、框上講什麼、卡住時下一步問什麼，可以直接測。
//! 找誰咬住、搶過來在 `eat_locks`，丟回收筒與吐回來在 `eat_ops`，接住拖放在 `eat_drop`，
//! 接進核心在 `app/eat_glue.rs`。

use std::path::{Path, PathBuf};

use crate::bubble::{Card, Tone};

/// 這個功能丟出的框都用這個當主人（`card_stack` 照主人認「同一個功能上一次的回應」，跟核心其他功能分開）。
pub const ID: &str = "eat";

/// 框上列出名字時最多列幾個，其餘寫「等 N 個」。
const NAMES_SHOWN: usize = 2;

/// 咬住檔案的程式。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Holder {
    pub pid: u32,
    /// 給人看的名字（程式的說明，例如「Microsoft Word」；沒有說明就用執行檔名）。
    pub name: String,
    pub grip: Grip,
    /// 一般權限碰不到它（系統管理員身分開的、系統服務、別的帳號）：要跳 Windows 的「是否允許」才搶得動。
    pub out_of_reach: bool,
    /// 有自己的視窗：「請它關掉」= 幫你按它的 ✕，它會先問要不要存檔。
    pub has_window: bool,
    /// Windows 自己的核心程式：關掉它電腦會出事，只能排到重開機時吃。
    pub critical: bool,
}

/// 怎麼咬住的，決定能不能直接搶過來。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Grip {
    /// 只是開著看（閱讀器、預覽、終端機站在資料夾裡）：直接搶過來，程式照樣開著。
    Reading,
    /// 開著準備寫（編輯中的文件、下載中的檔案）：硬搶的話它之後寫的東西可能落到別的檔案裡，
    /// 所以請它自己關掉。
    Writing,
    /// 正在執行的程式本身（或它載入的元件）：搶不走，只能讓它結束。
    Running,
}

impl Holder {
    /// 搶過來要讓它結束（不只是拿走它手上的檔案）。
    pub fn must_close(&self) -> bool {
        self.grip != Grip::Reading
    }
}

/// 一個東西沒吃下去的原因。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Stuck {
    /// 被這些程式咬住。
    Held(Vec<Holder>),
    /// 看不到是誰咬住、或拿不到刪除的權限：要跳「是否允許」才咬得動。
    Tight,
    /// 網路磁碟上的東西，被別台電腦開著：這台搶不到。
    Elsewhere,
    /// 路徑太長，回收筒裝不下：只能直接刪掉。
    TooDeep,
    /// 用盡辦法還是吃不下（已經用「是否允許」試過了）。
    Hopeless,
}

/// 吃掉的一個東西。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Eaten {
    pub original: PathBuf,
    /// 在回收筒裡的位置（吐回來用）；`None` = 直接刪掉了、吐不回來。
    pub recycled: Option<PathBuf>,
}

/// 吃一輪的結果。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Report {
    pub eaten: Vec<Eaten>,
    /// 拖來的時候還在、要吃的時候已經不見了（別人先刪了）。
    pub gone: Vec<PathBuf>,
    pub left: Vec<(PathBuf, Stuck)>,
    /// Windows 自己跳框問（「要永久刪除嗎」）而使用者按了不要：那些不吃了，也不算在 `left`。
    pub declined: bool,
}

/// 框上那顆鈕（點框本身也一樣）做什麼。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// 剛拖過來：問要不要吃。`permanent`：這裡沒有回收筒，吃了就吐不回來。
    Ask { permanent: bool },
    /// 被咬住：搶過來（或請它關掉）再吃。
    Unlock,
    /// 用力咬：跳「是否允許」，用系統管理員權限再試一次。
    Force,
    /// 路徑太長、回收筒裝不下：直接刪掉。
    Permanent,
    /// 排到下次開機的時候吃。
    Reboot,
    /// 吃完了：吐回來。
    Restore,
}

impl Step {
    /// 框的 key（`card_stack` 用它認得是哪一步的框）。
    pub fn key(self) -> &'static str {
        match self {
            Step::Ask { permanent: false } => "ask",
            Step::Ask { permanent: true } => "ask-permanent",
            Step::Unlock => "unlock",
            Step::Force => "force",
            Step::Permanent => "permanent",
            Step::Reboot => "reboot",
            Step::Restore => "restore",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        [
            Step::Ask { permanent: false },
            Step::Ask { permanent: true },
            Step::Unlock,
            Step::Force,
            Step::Permanent,
            Step::Reboot,
            Step::Restore,
        ]
        .into_iter()
        .find(|s| s.key() == key)
    }
}

/// 沒有按鈕、只是告訴使用者一件事的框用的 key。
pub const NOTE_KEY: &str = "note";

/// 拖來的東西為什麼不能吃。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forbidden {
    /// Windows、程式安裝的地方、整顆磁碟、使用者資料夾本身：吃了電腦會出事。
    System,
    /// 柚伴自己的檔案。
    Mine,
}

/// 不能吃的地方。`exact`：只擋它本身與它的上層（裡面的東西可以吃，例如桌面上的檔案）；
/// `trees`：連裡面的東西都不能吃（Windows 資料夾、回收筒、柚伴自己的資料夾）。
#[derive(Debug, Clone, Default)]
pub struct Fences {
    pub exact: Vec<PathBuf>,
    pub trees: Vec<(PathBuf, Forbidden)>,
}

impl Fences {
    /// 這個東西能不能吃；`Some` = 不能，以及原因。整顆磁碟一律不能吃。
    /// 包住不能吃的東西的資料夾也不能吃（吃了裡面的也一起沒了）。
    pub fn check(&self, path: &Path) -> Option<Forbidden> {
        let p = comparable(path);
        if p.is_empty() || is_root(&p) || is_special_dir(&p) {
            return Some(Forbidden::System);
        }
        let trees: Vec<(String, Forbidden)> = self
            .trees
            .iter()
            .map(|(t, why)| (comparable(t), *why))
            .collect();
        // 原因照「最貼近的那個」講：在柚伴資料夾裡 → 我的東西；整個使用者資料夾 → 電腦要用的
        // （它雖然也包著柚伴的資料夾，但講「那是我的東西」不對）。
        if let Some((_, why)) = trees.iter().find(|(t, _)| inside_or_same(&p, t)) {
            return Some(*why);
        }
        if self
            .exact
            .iter()
            .any(|e| inside_or_same(&comparable(e), &p))
        {
            return Some(Forbidden::System);
        }
        trees
            .iter()
            .find(|(t, _)| inside_or_same(t, &p))
            .map(|(_, why)| *why)
    }
}

/// 拿來比較的寫法：小寫、斜線統一、去掉 `\\?\` 與結尾的斜線。
pub fn comparable(path: &Path) -> String {
    let s = path.to_string_lossy().replace('/', "\\").to_lowercase();
    let s = if let Some(unc) = s.strip_prefix("\\\\?\\unc\\") {
        format!("\\\\{unc}")
    } else {
        s.strip_prefix("\\\\?\\").map(str::to_owned).unwrap_or(s)
    };
    s.trim_end_matches('\\').to_owned()
}

/// `child` 是 `parent` 本身或在它裡面（都要先 `comparable`）。`c:\foo` 不算在 `c:\fo` 裡面。
pub fn inside_or_same(child: &str, parent: &str) -> bool {
    child == parent
        || child
            .strip_prefix(parent)
            .is_some_and(|rest| rest.starts_with('\\'))
}

/// 整顆磁碟（`c:`）或網路分享的根（`\\server\share`）。
fn is_root(p: &str) -> bool {
    if p.len() == 2 && p.ends_with(':') {
        return true;
    }
    p.strip_prefix("\\\\")
        .is_some_and(|rest| rest.split('\\').filter(|s| !s.is_empty()).count() <= 2)
}

/// 每顆磁碟上 Windows 自己的資料夾（回收筒、系統還原）：任何一層都不能吃。
fn is_special_dir(p: &str) -> bool {
    const SPECIAL: [&str; 2] = ["$recycle.bin", "system volume information"];
    p.split('\\').any(|part| SPECIAL.contains(&part))
}

/// 框上列出的名字：「報告.docx」「a.txt、b.txt」「a.txt 等 5 個」。
pub fn names(paths: &[PathBuf]) -> String {
    list(
        paths
            .iter()
            .map(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.display().to_string())
            })
            .collect(),
        "個",
    )
}

/// 咬住的程式名字（同一個程式開好幾個只算一次）：「Word」「Word、記事本」「Word 等 3 個程式」。
pub fn holder_names(holders: &[&Holder]) -> String {
    let mut seen: Vec<String> = Vec::new();
    for h in holders {
        if !seen.contains(&h.name) {
            seen.push(h.name.clone());
        }
    }
    list(seen, "個程式")
}

fn list(items: Vec<String>, unit: &str) -> String {
    match items.len() {
        0 => String::new(),
        n if n <= NAMES_SHOWN => items.join("、"),
        n => format!("{} 等 {n} {unit}", items[0]),
    }
}

/// 剛拖過來時問的框。
pub fn ask_card(paths: &[PathBuf], permanent: bool) -> Card {
    let title = if permanent {
        "這裡沒有回收筒，吃了就吐不回來囉"
    } else {
        "要給我吃掉嗎～"
    };
    Card::Info {
        title: title.into(),
        detail: Some(names(paths)),
        tone: Tone::Warning,
        link: Some(if permanent { "還是吃掉" } else { "吃掉" }.into()),
    }
}

/// 拖來的東西不能吃時講的話。
pub fn forbidden_card(path: &Path, why: Forbidden) -> Card {
    let detail = match why {
        Forbidden::System => "電腦要用的東西，吃了會出事",
        Forbidden::Mine => "那是我自己的東西耶",
    };
    Card::warning(
        format!("{} 不能吃啦～", names(&[path.to_owned()])),
        Some(detail.into()),
    )
}

/// 上一口還沒吃完又拖來新的。
pub fn busy_card() -> Card {
    Card::warning("等我吃完這口～", Some("吃完再拖給我".into()))
}

/// 跳了「是否允許」而使用者按了「否」。
pub fn declined_card() -> Card {
    Card::warning("那我先不吃囉～", None)
}

/// 請程式關掉之後，等它放開的時候講的話。
pub fn waiting_card(holders: &[&Holder]) -> Card {
    Card::warning(
        format!("等 {} 關掉喔～", holder_names(holders)),
        Some("它可能在問你要不要存檔".into()),
    )
}

/// 等很久它還是沒關。
pub fn not_closed_card(holders: &[&Holder]) -> Card {
    Card::warning(
        format!("{} 還沒放開耶～", holder_names(holders)),
        Some("關好再拖給我一次".into()),
    )
}

/// 吃完一輪之後跳的框與下一步：還有沒吃下去的就問下一步，都吃完了就講結果（可以吐回來）。
/// `forced`：這一輪已經用系統管理員權限試過了。
pub fn outcome(report: &Report, forced: bool) -> (Card, Option<Step>) {
    if report.declined && report.eaten.is_empty() && report.left.is_empty() {
        return (declined_card(), None);
    }
    if !report.left.is_empty() {
        return next_step(report, forced);
    }
    let eaten = report.eaten.len();
    if eaten == 0 {
        let gone = report.gone.len();
        let title = if gone > 1 {
            "它們已經不見了耶～"
        } else {
            "它已經不見了耶～"
        };
        return (Card::warning(title, None), None);
    }
    let title = if eaten == 1 {
        "吃掉囉～好飽".to_owned()
    } else {
        format!("吃掉 {eaten} 個囉～好飽")
    };
    let restorable = report.eaten.iter().any(|e| e.recycled.is_some());
    let originals: Vec<PathBuf> = report.eaten.iter().map(|e| e.original.clone()).collect();
    let card = Card::Info {
        title,
        detail: Some(names(&originals)),
        tone: Tone::Success,
        link: restorable.then(|| "吐回來".into()),
    };
    (card, restorable.then_some(Step::Restore))
}

/// 還有沒吃下去的：挑最要緊的那種原因問下一步。一張框只問一件事，處理完再看剩下的。
fn next_step(report: &Report, forced: bool) -> (Card, Option<Step>) {
    let left: Vec<PathBuf> = report.left.iter().map(|(p, _)| p.clone()).collect();
    let paths = names(&left);
    let ate = report.eaten.len();
    // 「其他的吃掉囉」：有一部分已經吃下去時講一聲，不然會以為全部都沒吃。
    let with_ate = |detail: String| {
        if ate > 0 {
            format!("{detail}（其他 {ate} 個吃掉囉）")
        } else {
            detail
        }
    };
    let holders: Vec<&Holder> = report
        .left
        .iter()
        .filter_map(|(_, s)| match s {
            Stuck::Held(h) => Some(h.iter()),
            _ => None,
        })
        .flatten()
        .collect();
    let any = |f: fn(&Stuck) -> bool| report.left.iter().any(|(_, s)| f(s));

    if any(|s| matches!(s, Stuck::Hopeless)) || holders.iter().any(|h| h.critical) {
        let card = Card::Info {
            title: "怎麼咬都咬不動～".into(),
            detail: Some(with_ate(paths)),
            tone: Tone::Warning,
            link: Some("重開機的時候吃掉".into()),
        };
        return (card, Some(Step::Reboot));
    }
    if !holders.is_empty() {
        let who = holder_names(&holders);
        let closing: Vec<&Holder> = holders.iter().copied().filter(|h| h.must_close()).collect();
        let (title, detail, link) = if closing.iter().any(|h| !h.has_window) {
            let who = holder_names(
                &closing
                    .iter()
                    .copied()
                    .filter(|h| !h.has_window)
                    .collect::<Vec<_>>(),
            );
            (
                format!("{who} 正在用它～"),
                "它沒有視窗，只能直接結束它".to_owned(),
                "結束它再吃",
            )
        } else if !closing.is_empty() {
            (
                format!("{} 還開著它～", holder_names(&closing)),
                "關之前它會問你要不要存檔".to_owned(),
                "請它關掉再吃",
            )
        } else {
            (format!("被 {who} 咬住了～"), paths, "搶過來吃掉")
        };
        let card = Card::Info {
            title,
            detail: Some(with_ate(detail)),
            tone: Tone::Warning,
            link: Some(link.into()),
        };
        return (card, Some(Step::Unlock));
    }
    if any(|s| matches!(s, Stuck::Tight)) {
        if forced {
            let card = Card::Info {
                title: "怎麼咬都咬不動～".into(),
                detail: Some(with_ate(paths)),
                tone: Tone::Warning,
                link: Some("重開機的時候吃掉".into()),
            };
            return (card, Some(Step::Reboot));
        }
        let card = Card::Info {
            title: "咬不太動耶～".into(),
            detail: Some(with_ate(paths)),
            tone: Tone::Warning,
            link: Some("用力咬".into()),
        };
        return (card, Some(Step::Force));
    }
    if any(|s| matches!(s, Stuck::TooDeep)) {
        let card = Card::Info {
            title: "藏太深了，回收筒裝不下耶～".into(),
            detail: Some(with_ate("吃了就吐不回來囉".into())),
            tone: Tone::Warning,
            link: Some("還是吃掉".into()),
        };
        return (card, Some(Step::Permanent));
    }
    // 只剩別台電腦開著的：這台搶不到，請使用者等它關掉。
    (
        Card::warning(
            "別台電腦正在用它～",
            Some(with_ate("等它關掉再拖給我".into())),
        ),
        None,
    )
}

/// 排好下次開機吃。
pub fn reboot_card(paths: &[PathBuf]) -> Card {
    Card::success("下次開機就會不見囉～", Some(names(paths)))
}

pub fn reboot_failed_card() -> Card {
    Card::warning(
        "連開機的時候都排不進去耶～",
        Some("可能要重開機後再拖給我一次".into()),
    )
}

/// 吐回來的結果。直接刪掉的（問過「吐不回來」的）不算在裡面。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Restored {
    /// 放回原處的（原本的路徑）。
    pub returned: Vec<PathBuf>,
    /// 被吃掉之前的地方已經有同名的東西了，留在回收筒裡。
    pub taken: usize,
    /// 回收筒裡找不到了（被清掉了、使用者自己從回收筒拿回去了）。
    pub lost: usize,
}

pub fn restored_card(r: Restored) -> Card {
    let only = r.returned.len() + r.taken + r.lost == 1;
    let rest = if !r.returned.is_empty() {
        format!("（其他 {} 個吐回來囉）", r.returned.len())
    } else {
        String::new()
    };
    let title = |n: usize, what: &str| {
        if only {
            format!("{what}～")
        } else {
            format!("有 {n} 個{what}～")
        }
    };
    if r.lost > 0 {
        Card::warning(
            title(r.lost, "吐不回來耶"),
            Some(format!("回收筒裡找不到了{rest}")),
        )
    } else if r.taken > 0 {
        Card::warning(
            title(r.taken, "放不回去，那裡有同名的東西了"),
            Some(format!("還在回收筒裡喔{rest}")),
        )
    } else {
        Card::success("吐回來囉～", Some(names(&r.returned)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fences() -> Fences {
        Fences {
            exact: vec![
                PathBuf::from(r"C:\Users\me"),
                PathBuf::from(r"C:\Users\me\Desktop"),
                PathBuf::from(r"C:\Program Files"),
            ],
            trees: vec![
                (PathBuf::from(r"C:\Windows"), Forbidden::System),
                (
                    PathBuf::from(r"C:\Users\me\AppData\Local\youban-desktop-pet"),
                    Forbidden::Mine,
                ),
            ],
        }
    }

    #[test]
    fn fences_keep_system_places_but_not_what_is_inside_them() {
        let f = fences();
        let check = |p: &str| f.check(Path::new(p));
        assert_eq!(check(r"C:\"), Some(Forbidden::System), "a whole drive");
        assert_eq!(check(r"D:"), Some(Forbidden::System));
        assert_eq!(check(r"\\server\share"), Some(Forbidden::System));
        assert_eq!(
            check(r"C:\Windows\System32\drivers"),
            Some(Forbidden::System)
        );
        assert_eq!(
            check(r"c:/windows"),
            Some(Forbidden::System),
            "case and slashes"
        );
        assert_eq!(
            check(r"\\?\C:\Windows\notepad.exe"),
            Some(Forbidden::System)
        );
        assert_eq!(check(r"C:\Users\me\Desktop"), Some(Forbidden::System));
        assert_eq!(check(r"C:\Users\me"), Some(Forbidden::System));
        assert_eq!(
            check(r"C:\Users"),
            Some(Forbidden::System),
            "holds the profile"
        );
        assert_eq!(
            check(r"C:\Users\me\Desktop\a.txt"),
            None,
            "things on the desktop"
        );
        assert_eq!(
            check(r"C:\Program Files\Old App"),
            None,
            "a leftover app folder"
        );
        assert_eq!(
            check(r"C:\WindowsApps-backup"),
            None,
            "only a prefix of a fence"
        );
        assert_eq!(
            check(r"D:\$RECYCLE.BIN\S-1-5\$R1.txt"),
            Some(Forbidden::System)
        );
        assert_eq!(
            check(r"C:\Users\me\AppData\Local"),
            Some(Forbidden::Mine),
            "a folder that holds my own files"
        );
        assert_eq!(
            check(r"C:\Users\me\AppData\Local\youban-desktop-pet\logs"),
            Some(Forbidden::Mine)
        );
        assert_eq!(check(r"\\server\share\docs\a.txt"), None);
    }

    #[test]
    fn names_are_short() {
        let p = |s: &str| PathBuf::from(s);
        assert_eq!(names(&[p(r"C:\a\報告.docx")]), "報告.docx");
        assert_eq!(names(&[p(r"C:\a\x.txt"), p(r"C:\a\y")]), "x.txt、y");
        assert_eq!(
            names(&[p(r"C:\a\x.txt"), p(r"C:\a\y"), p(r"C:\a\z")]),
            "x.txt 等 3 個"
        );
    }

    fn holder(name: &str, grip: Grip, has_window: bool) -> Holder {
        Holder {
            pid: 1,
            name: name.into(),
            grip,
            out_of_reach: false,
            has_window,
            critical: false,
        }
    }

    fn stuck(s: Stuck) -> Report {
        Report {
            left: vec![(PathBuf::from(r"C:\a\x.txt"), s)],
            ..Report::default()
        }
    }

    fn title(card: &Card) -> &str {
        match card {
            Card::Info { title, .. } => title,
            _ => panic!("info card"),
        }
    }

    #[test]
    fn reading_holders_are_grabbed_writers_are_asked_to_close() {
        let (card, step) = outcome(
            &stuck(Stuck::Held(vec![
                holder("Acrobat", Grip::Reading, true),
                holder("Acrobat", Grip::Reading, true),
            ])),
            false,
        );
        assert_eq!(step, Some(Step::Unlock));
        assert_eq!(
            title(&card),
            "被 Acrobat 咬住了～",
            "same program named once"
        );

        let (card, step) = outcome(
            &stuck(Stuck::Held(vec![holder("Word", Grip::Writing, true)])),
            false,
        );
        assert_eq!(step, Some(Step::Unlock));
        assert_eq!(title(&card), "Word 還開著它～");

        let (card, _) = outcome(
            &stuck(Stuck::Held(vec![
                holder("Word", Grip::Writing, true),
                holder("node", Grip::Writing, false),
            ])),
            false,
        );
        assert_eq!(
            title(&card),
            "node 正在用它～",
            "a program without a window can only be ended: say that first"
        );
    }

    #[test]
    fn critical_holders_and_hopeless_items_go_to_reboot() {
        let mut system = holder("Windows", Grip::Reading, false);
        system.critical = true;
        assert_eq!(
            outcome(&stuck(Stuck::Held(vec![system])), false).1,
            Some(Step::Reboot)
        );
        assert_eq!(outcome(&stuck(Stuck::Hopeless), true).1, Some(Step::Reboot));
    }

    #[test]
    fn tight_asks_to_bite_harder_once_then_reboot() {
        assert_eq!(outcome(&stuck(Stuck::Tight), false).1, Some(Step::Force));
        assert_eq!(outcome(&stuck(Stuck::Tight), true).1, Some(Step::Reboot));
    }

    #[test]
    fn elsewhere_has_nothing_to_press() {
        let (card, step) = outcome(&stuck(Stuck::Elsewhere), false);
        assert_eq!(step, None);
        assert_eq!(title(&card), "別台電腦正在用它～");
    }

    #[test]
    fn done_offers_spitting_back_only_when_something_is_in_the_bin() {
        let eaten = |recycled: Option<&str>| Eaten {
            original: PathBuf::from(r"C:\a\x.txt"),
            recycled: recycled.map(PathBuf::from),
        };
        let report = Report {
            eaten: vec![eaten(Some(r"C:\$Recycle.Bin\S\$R1.txt")), eaten(None)],
            ..Report::default()
        };
        let (card, step) = outcome(&report, false);
        assert_eq!(title(&card), "吃掉 2 個囉～好飽");
        assert!(
            matches!(&card, Card::Info { detail: Some(d), .. } if d == "x.txt、x.txt"),
            "names what was eaten, like the card that asked: {card:?}"
        );
        assert_eq!(step, Some(Step::Restore));

        let report = Report {
            eaten: vec![eaten(None)],
            ..Report::default()
        };
        let (card, step) = outcome(&report, false);
        assert_eq!(title(&card), "吃掉囉～好飽");
        assert_eq!(step, None, "deleted for good: nothing to spit back");
        assert!(matches!(card, Card::Info { link: None, .. }));
    }

    #[test]
    fn nothing_left_to_eat_is_not_called_zero() {
        let report = Report {
            gone: vec![PathBuf::from(r"C:\a\x.txt")],
            ..Report::default()
        };
        assert_eq!(title(&outcome(&report, false).0), "它已經不見了耶～");
    }

    #[test]
    fn partly_eaten_says_the_rest_went_down() {
        let mut report = stuck(Stuck::Tight);
        report.eaten.push(Eaten {
            original: PathBuf::from(r"C:\a\y.txt"),
            recycled: None,
        });
        let (card, _) = outcome(&report, false);
        assert!(
            matches!(&card, Card::Info { detail: Some(d), .. } if d.contains("其他 1 個吃掉囉")),
            "{card:?}"
        );
    }

    #[test]
    fn step_keys_round_trip() {
        for step in [
            Step::Ask { permanent: false },
            Step::Ask { permanent: true },
            Step::Unlock,
            Step::Force,
            Step::Permanent,
            Step::Reboot,
            Step::Restore,
        ] {
            assert_eq!(Step::from_key(step.key()), Some(step));
        }
        assert_eq!(Step::from_key(NOTE_KEY), None);
    }
}
