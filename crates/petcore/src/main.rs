// 不開黑色主控台視窗（開發版也一樣：平常就拿它當桌寵跑，黑窗只會擋畫面）。
// log 都在 logs\petcore.log；命令列指令的輸出接管線時照樣拿得到。
#![windows_subsystem = "windows"]

mod app;
mod area_editor;
mod autostart;
mod behavior;
mod bubble;
mod card_stack;
mod chatter;
mod clicker;
mod countdown;
mod critter;
mod decide;
mod decide_note;
mod decide_paper;
mod eat;
mod eat_drop;
mod eat_locks;
mod eat_ops;
mod eat_work;
mod effects;
mod elevation;
mod focus_module;
mod glow;
mod holiday_sync;
mod icons;
mod key_hook;
mod logger;
mod memwatch;
mod modules;
mod motion;
mod music;
mod paths;
mod pet_fetch;
mod pin;
mod pin_paint;
mod platforms;
mod popup_menu;
mod preview;
mod record;
mod relay_module;
mod reminder_module;
mod render;
mod shots;
mod shows;
mod slicer;
mod snapshot;
mod snip;
mod snip_io;
mod snip_mark;
mod snip_paint;
mod snip_uia;
mod soak;
mod sprites;
mod sysload;
mod text_line;
mod theme;
mod toy;
mod tray;
mod updater;
mod weather_module;
mod weather_sync;
mod window_guard;
mod window_restore;
mod workspace_module;

use petkit::reminders::Style;
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, WAIT_ABANDONED, WAIT_OBJECT_0,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::core::w;

const SNAPSHOT_FLAG: &str = "--snapshot";
const SNAPSHOT_CARDS_FLAG: &str = "--snapshot-cards";
const SNAPSHOT_SNIP_FLAG: &str = "--snapshot-snip";
const FRAMES_FLAG: &str = "--frames";
const SLICE_FLAG: &str = "--slice";
const SEND_FLAG: &str = "--send";
/// 印出執行中柚伴的目前狀態（`dumpStatus` 的 JSON），不用送指令再去找檔案讀。
const STATUS_FLAG: &str = "--status";
/// 把柚伴現在畫面上的樣子存成 PNG：`--shot <out.png> [#RRGGBB 底色，省略是透明]`。
const SHOT_FLAG: &str = "--shot";
/// 錄下柚伴畫面上的樣子：`--record <資料夾> <秒數>`，送出就回來，錄好時資料夾裡多一個 `done`。
/// 轉成 mp4、邊錄邊送指令用 `scripts/record-video.sh`。
const RECORD_FLAG: &str = "--record";
/// 叫執行中的柚伴結束（解除安裝程式在刪檔前用；不用自己組 JSON）。
const QUIT_FLAG: &str = "--quit";
/// 傳話（給 AI 和其他程式用，用詞見 `CONTEXT.md`）：`--confirm` 跳確認框、`--notice` 跳提示框。
const CONFIRM_FLAG: &str = "--confirm";
const NOTICE_FLAG: &str = "--notice";
/// 收掉之前傳的那一則（同一組 `--from`、`--id`），例如使用者已經在別的地方處理掉了。
const DONE_FLAG: &str = "--done";
const RELAY_FROM_OPT: &str = "--from";
const RELAY_ID_OPT: &str = "--id";
const RELAY_DETAIL_OPT: &str = "--detail";
/// 給 AI 看的完整用法（README 只叫人來跑這個，參數與結束碼只寫在這裡）。
const RELAY_HELP_FLAG: &str = "--relay-help";
/// 傳話的結束碼：送程式的那一方靠它知道使用者有沒有收到。
const RELAY_EXIT_SENT: i32 = 0;
const RELAY_EXIT_NOT_RUNNING: i32 = 1;
const RELAY_EXIT_USAGE: i32 = 2;
const RELAY_EXIT_DISABLED: i32 = 3;

/// 傳話的指令印出來的字一律英文（純 ASCII）：正式版沒有主控台，輸出只會進呼叫端的管線，
/// 而繁中 Windows 的 PowerShell 5.1 預設用 cp950 解讀管線，UTF-8 的中文會變亂碼。
fn relay_help() -> String {
    format!(
        r#"Youban desktop pet: relay a message to the user through the pet.

USAGE
  Youban.exe --confirm <message> [--from <name>] [--id <key>] [--detail <text>]
  Youban.exe --notice  <message> [--from <name>] [--id <key>] [--detail <text>]
  Youban.exe --notice  <message> <message> ... [--from <name>]
    Several messages in one call, each its own box (no --id / --detail then).
  Youban.exe --done [--from <name>] --id <key>
    Close a message sent earlier with the same --from and --id (for example the
    user already answered somewhere else). It is marked done in the relay log.

WHICH ONE
  --confirm  A box with Done / Later buttons. Stays until the user presses Done,
             and comes back if Youban restarts. Use it when the user has to act
             or decide: review a PR, answer a question, a job failed.
  --notice   Disappears by itself after a while (the user sets how long, {notice_secs}
             seconds by default; the countdown waits while the user is away).
             Use it for FYI: build passed, task finished.
             Notices arriving together merge into one list.
  When unsure, use --notice. Do not send one for every small step.

OPTIONS
  --from <name>    Who is talking, shown on the box. Use the same name every time;
                   the relay log groups messages by it.
  --id <key>       A message with the same --from and --id replaces the earlier one
                   instead of piling up. Use it for progress of one task (--id build).
  --detail <text>  Not shown on the box, only in the relay log (right-click the
                   pet > relay log), where the user looks after the box is gone.
                   Put what they need to act on the message: the question and
                   its options, the command waiting for permission, why a job
                   failed and where to look. Leave it out when <message> says
                   it all, and do not copy text the user already has elsewhere
                   (the terminal, the PR page).

WRITING THE MESSAGE
  The box shows at most two short lines, about 20 Chinese characters. Keep
  <message> short; anything else the user needs to act goes in --detail.
  Write in the user's language.

EXIT CODES
  {sent}  delivered
  {not_running}  Youban is not running
  {usage}  bad arguments
  {disabled}  relay is turned off in Youban's settings
  On {not_running} or {disabled} the user did not see it; tell them another way.

POWERSHELL
  PowerShell does not wait for Youban.exe (and $LASTEXITCODE stays empty)
  unless the output is piped:
    Youban.exe --notice "Build passed" --from Claude | Out-String; $LASTEXITCODE

CLAUDE CODE HOOKS
  To tell the user when Claude Code finishes or needs a decision, add hooks to
  ~/.claude/settings.json (every project) or <project>/.claude/settings.json
  (that project only). Each hook gets JSON on stdin with session_id, cwd and
  transcript_path (a JSONL file). Start every <message> with the session name:
  the user often has several sessions open and needs to know which terminal to
  go to. The name is the one the user gave with /rename (the last
  {{"type":"custom-title"}} line of the transcript), else the project folder.
  A setup that works well:
    Stop
        --notice, e.g. "<session name> is done".
    Notification (matcher: permission_prompt|elicitation_dialog)
        --confirm, e.g. "<session name> wants to run <command>". Its message
        is only "Claude needs your permission": read the last tool_use in the
        transcript to say what it wants to run.
    PreToolUse (matcher: AskUserQuestion)
        --confirm, e.g. "<session name>: <tool_input.questions[0].question>".
        A Notification follows right after it; skip that one when the last
        tool_use is AskUserQuestion.
    PostToolUse (matcher: *), UserPromptSubmit, Stop
        --done for the --confirm above: the user already answered in the
        terminal. Keep a temp file saying one is open, so most tool calls
        never start Youban.exe.
  Use one --id per session (for example confirm-<first 8 of session_id>) so
  repeats replace each other. Always exit 0: a closed pet must not block Claude.
  Pass arguments to Youban.exe directly (Node spawn, Python subprocess,
  PowerShell); going through Git Bash garbles non-ASCII text.
"#,
        notice_secs = petkit::config::DEFAULT_NOTICE_SECS,
        sent = RELAY_EXIT_SENT,
        not_running = RELAY_EXIT_NOT_RUNNING,
        usage = RELAY_EXIT_USAGE,
        disabled = RELAY_EXIT_DISABLED,
    )
}
const SOAK_FLAG: &str = "--soak";
const AUTOSTART_FLAG: &str = "--autostart";
const SNAPSHOT_DEFAULT_DPI: u32 = 96;
const SOAK_DEFAULT_SECS: u64 = 120;
/// 更新後的新核心最多等舊的多久才放棄。
const AFTER_UPDATE_WAIT_MS: u32 = 15_000;

fn main() {
    // 要在 log 開檔之前：log 會先建出新資料夾，舊的就搬不過來了。
    let migration = petkit::paths::migrate_legacy_dirs();
    logger::init();
    for problem in migration {
        log!("legacy data folder not moved: {problem}");
    }
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log!("panic: {info}");
        default_hook(info);
    }));

    let args: Vec<String> = std::env::args().collect();
    let arg = |i: usize| args.get(i).map(String::as_str);
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    match arg(1) {
        Some(SLICE_FLAG) => {
            let (Some(sheet), Some(pet)) = (arg(2), arg(3)) else {
                eprintln!(
                    "用法：Youban.exe --slice <多格圖.png> <桌寵資料夾名> <名稱1> <名稱2> ..."
                );
                std::process::exit(2);
            };
            let names: Vec<String> = args.iter().skip(4).cloned().collect();
            if let Err(e) = slicer::run(std::path::Path::new(sheet), pet, &names) {
                eprintln!("slice failed: {e}");
                std::process::exit(1);
            }
        }
        Some(FRAMES_FLAG) => {
            let out = arg(2)
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| "frames".into());
            let dpi = arg(3)
                .and_then(|d| d.parse().ok())
                .unwrap_or(SNAPSHOT_DEFAULT_DPI);
            // 只要挑動作、不挑桌寵時，桌寵那格給空字串。
            let pet = arg(4).filter(|p| !p.is_empty());
            if let Err(e) = preview::frames(&out, dpi, pet, arg(5)) {
                eprintln!("frames failed: {e}");
                std::process::exit(1);
            }
        }
        Some(SNAPSHOT_FLAG) | Some(SNAPSHOT_CARDS_FLAG) | Some(SNAPSHOT_SNIP_FLAG) => {
            let out = arg(2)
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| "snapshot.png".into());
            let dpi = arg(3)
                .and_then(|d| d.parse().ok())
                .unwrap_or(SNAPSHOT_DEFAULT_DPI);
            let result = match arg(1) {
                Some(SNAPSHOT_FLAG) => snapshot::pet(&out, dpi),
                Some(SNAPSHOT_SNIP_FLAG) => snapshot::snip(&out, dpi),
                _ => snapshot::cards(&out, dpi),
            };
            if let Err(e) = result {
                eprintln!("snapshot failed: {e}");
                std::process::exit(1);
            }
        }
        Some(SEND_FLAG) => std::process::exit(if send(arg(2).unwrap_or("{}")) { 0 } else { 1 }),
        Some(STATUS_FLAG) => std::process::exit(print_status()),
        Some(SHOT_FLAG) => std::process::exit(shot(arg(2), arg(3))),
        Some(RECORD_FLAG) => std::process::exit(record(arg(2), arg(3))),
        // 吃檔案「用力咬」時開的系統管理員身分小幫手（`eat_work`）。
        Some(eat_work::FORCE_FLAG | eat_work::REBOOT_FLAG) => {
            std::process::exit(eat_work::helper_main(&args[1..]))
        }
        Some(flag @ (CONFIRM_FLAG | NOTICE_FLAG)) => std::process::exit(relay(flag, &args[2..])),
        Some(DONE_FLAG) => std::process::exit(relay_done(&args[2..])),
        // 讀的那端先關掉（`| head`）不算錯，print! 會因此 panic。
        Some(RELAY_HELP_FLAG) => {
            let _ = std::io::Write::write_all(&mut std::io::stdout(), relay_help().as_bytes());
        }
        Some(QUIT_FLAG) => std::process::exit(
            if send(&serde_json::json!({ "cmd": petkit::ipc::CMD_QUIT }).to_string()) {
                0
            } else {
                1
            },
        ),
        Some(AUTOSTART_FLAG) => std::process::exit(match autostart::cli(arg(2)) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("{e}");
                1
            }
        }),
        other => {
            let soak_secs = (other == Some(SOAK_FLAG)).then(|| {
                arg(2)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(SOAK_DEFAULT_SECS)
            });
            run_app(soak_secs, other);
        }
    }
}

fn run_app(soak_secs: Option<u64>, flag: Option<&str>) {
    let after_update = flag == Some(updater::AFTER_UPDATE_FLAG);
    let takes_over = after_update || flag == Some(elevation::RELAUNCH_FLAG);
    unsafe {
        // 只能有一隻在跑：第二次啟動直接結束。更新後、用系統管理員身分重開的新核心例外：等舊的結束再接手。
        let guard = CreateMutexW(None, true, w!("Local\\YoubanDesktopPet.Core"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // 舊核心結束時沒有放開，所以拿到的會是「被放棄」（WAIT_ABANDONED），一樣算接手成功。
            let taken = takes_over
                && guard.as_ref().is_ok_and(|h| {
                    matches!(
                        WaitForSingleObject(*h, AFTER_UPDATE_WAIT_MS),
                        WAIT_OBJECT_0 | WAIT_ABANDONED
                    )
                });
            if !taken {
                log!("another instance is running; exiting");
                return;
            }
        }
        std::mem::forget(guard);
    }
    log!("start");
    if let Err(e) = app::run(soak_secs, after_update) {
        log!("fatal: {e}");
        std::process::exit(1);
    }
}

/// `--confirm` / `--notice` 的參數拆成要送的傳話：沒帶選項的參數各是一則；`None` = 參數不對。
/// 一次好幾則時不收 `--id`、`--detail`（看不出是給哪一則的）。
fn parse_relay(flag: &str, rest: &[String]) -> Option<Vec<petkit::ipc::Relay>> {
    let (mut titles, mut from, mut id, mut detail) = (Vec::new(), None, None, None);
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        let slot = match a.as_str() {
            RELAY_FROM_OPT => &mut from,
            RELAY_ID_OPT => &mut id,
            RELAY_DETAIL_OPT => &mut detail,
            _ => {
                titles.push(a.clone());
                continue;
            }
        };
        *slot = Some(it.next()?.clone());
    }
    let several = titles.len() > 1;
    if titles.is_empty()
        || titles.iter().any(|t| t.trim().is_empty())
        || several && (id.is_some() || detail.is_some())
    {
        return None;
    }
    let style = if flag == CONFIRM_FLAG {
        Style::Confirm
    } else {
        Style::Notice
    };
    Some(
        titles
            .into_iter()
            .map(|title| petkit::ipc::Relay {
                style,
                title,
                from: from.clone(),
                id: id.clone(),
                detail: detail.clone(),
            })
            .collect(),
    )
}

/// `--confirm` / `--notice` 的參數組成傳話送給桌寵，回傳結束碼。
fn relay(flag: &str, rest: &[String]) -> i32 {
    let Some(relays) = parse_relay(flag, rest) else {
        eprintln!(
            "usage: Youban.exe --confirm|--notice <message>... [--from <name>] [--id <key>] [--detail <text>]\nfull guide: Youban.exe {RELAY_HELP_FLAG}"
        );
        return RELAY_EXIT_USAGE;
    };
    let commands = relays.into_iter().map(|r| {
        let mut v = serde_json::to_value(r).expect("relay serializes");
        v["cmd"] = petkit::ipc::CMD_RELAY.into();
        v.to_string()
    });
    send_relay(commands)
}

/// `--done` 的參數：要有 `--id`，`--from` 可以不給（跟傳的時候一樣）；回傳那一則的代號，`None` = 參數不對。
fn parse_done(rest: &[String]) -> Option<String> {
    let (mut from, mut id) = (None, None);
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        let slot = match a.as_str() {
            RELAY_FROM_OPT => &mut from,
            RELAY_ID_OPT => &mut id,
            _ => return None,
        };
        *slot = Some(it.next()?.as_str());
    }
    Some(petkit::ipc::relay_key(from, id?))
}

/// `--done`：收掉之前傳的那一則，回傳結束碼。
fn relay_done(rest: &[String]) -> i32 {
    let Some(key) = parse_done(rest) else {
        eprintln!(
            "usage: Youban.exe --done [--from <name>] --id <key>\nfull guide: Youban.exe {RELAY_HELP_FLAG}"
        );
        return RELAY_EXIT_USAGE;
    };
    let command = serde_json::json!({ "cmd": petkit::ipc::CMD_RELAY_DONE, "key": key });
    send_relay(std::iter::once(command.to_string()))
}

/// 傳話關著就不送（使用者看不到），否則一個一個送；回傳結束碼。
fn send_relay(commands: impl Iterator<Item = String>) -> i32 {
    let config = petkit::config::Config::load(&petkit::paths::config_file()).unwrap_or_default();
    if !config.features.relay {
        eprintln!("relay is turned off in Youban's settings; the user did not see this");
        return RELAY_EXIT_DISABLED;
    }
    for command in commands {
        if !send(&command) {
            return RELAY_EXIT_NOT_RUNNING;
        }
    }
    RELAY_EXIT_SENT
}

/// 把一段 JSON 指令送給正在跑的桌寵，等它做完才回來（傳話、自動測試用）。
fn send(json: &str) -> bool {
    let sent = petkit::ipc::send(json).is_ok();
    if !sent {
        eprintln!("desktop pet is not running");
    }
    sent
}

/// 檔案位置由這邊給：執行中的柚伴可能開在測試用的資料夾（`paths::HOME_VAR`），
/// 照這支程式自己的環境去找，會讀到另一份舊的。
fn print_status() -> i32 {
    let path = std::env::temp_dir().join(format!("youban-status-{}.json", std::process::id()));
    let cmd = serde_json::json!({ "cmd": petkit::ipc::CMD_DUMP_STATUS, "path": path });
    if !send(&cmd.to_string()) {
        return 1;
    }
    let text = std::fs::read_to_string(&path);
    let _ = std::fs::remove_file(&path);
    match text {
        Ok(json) => {
            let _ = std::io::Write::write_all(&mut std::io::stdout(), ascii_json(&json).as_bytes());
            0
        }
        Err(e) => {
            eprintln!("status not written: {e}");
            1
        }
    }
}

/// 非 ASCII 字元換成 `\uXXXX`：輸出只會進呼叫端的管線，繁中 Windows 的 PowerShell 5.1 會用 cp950 解讀 UTF-8（同 `relay_help`）。
/// JSON 字串以外的地方本來就只有 ASCII，所以換完還是同一份 JSON。
fn ascii_json(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

fn shot(out: Option<&str>, background: Option<&str>) -> i32 {
    let Some(out) = out.and_then(|o| std::path::absolute(o).ok()) else {
        eprintln!("usage: Youban.exe --shot <out.png> [#RRGGBB]");
        return 2;
    };
    // 先刪掉舊的：沒寫出新檔就看得出來。
    let _ = std::fs::remove_file(&out);
    let cmd =
        serde_json::json!({ "cmd": petkit::ipc::CMD_SHOT, "path": out, "background": background });
    if !send(&cmd.to_string()) {
        return 1;
    }
    if out.is_file() {
        0
    } else {
        eprintln!("nothing written (is any of Youban on screen?); see petcore.log");
        1
    }
}

fn record(dir: Option<&str>, secs: Option<&str>) -> i32 {
    let (Some(dir), Some(secs)) = (
        dir.and_then(|d| std::path::absolute(d).ok()),
        secs.and_then(|s| s.parse::<f64>().ok()),
    ) else {
        eprintln!(
            "usage: Youban.exe --record <folder> <seconds, at most {}>",
            record::MAX_SECS
        );
        return 2;
    };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("cannot create {}: {e}", dir.display());
        return 1;
    }
    // 張數變少時不會混到舊的，`done` 也要等這次寫完才出現。
    clear_previous_frames(&dir);
    let cmd = serde_json::json!({ "cmd": petkit::ipc::CMD_RECORD, "path": dir, "secs": secs });
    if send(&cmd.to_string()) { 0 } else { 1 }
}

/// 刪掉 `dir` 裡上一次 `--record` 留下的檔：檔名全是數字的 `.png` 和 `done`。
/// 資料夾是使用者給的（可能是 `.`），其他檔案與子資料夾一律不碰。
fn clear_previous_frames(dir: &std::path::Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let frame = name
            .strip_suffix(".png")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if (frame || name == record::DONE_FILE) && entry.path().is_file() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn several_messages_in_one_call_become_separate_relays() {
        let relays = parse_relay(
            NOTICE_FLAG,
            &args(&["建置好了", "測試通過", "--from", "Claude"]),
        )
        .unwrap();
        let got: Vec<_> = relays
            .iter()
            .map(|r| (r.title.as_str(), r.from.as_deref()))
            .collect();
        assert_eq!(
            got,
            [("建置好了", Some("Claude")), ("測試通過", Some("Claude"))]
        );
        // 好幾則時 --id 不知道是給哪一則的。
        assert!(parse_relay(NOTICE_FLAG, &args(&["a", "b", "--id", "x"])).is_none());
    }

    #[test]
    fn done_closes_the_message_sent_with_the_same_from_and_id() {
        let sent = parse_relay(
            CONFIRM_FLAG,
            &args(&["要你允許", "--from", "Claude", "--id", "ask"]),
        )
        .unwrap();
        let key = petkit::ipc::relay_key(sent[0].from.as_deref(), sent[0].id.as_deref().unwrap());
        assert_eq!(
            parse_done(&args(&["--id", "ask", "--from", "Claude"])),
            Some(key)
        );
        // 沒有 --id 認不出是哪一則。
        assert!(parse_done(&args(&["--from", "Claude"])).is_none());
    }
}
