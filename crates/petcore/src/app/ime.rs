//! 自己畫的輸入框接打字與輸入法：WM_CHAR 拼回罕用字、輸入法組字中與選定的字、選字窗放在游標旁邊。
//! 便條紙（幫我決定）與截圖的文字標註共用。

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM, GCS_COMPSTR, GCS_RESULTSTR,
    IME_COMPOSITION_STRING, ISC_SHOWUICOMPOSITIONWINDOW, ImmGetCompositionStringW, ImmGetContext,
    ImmReleaseContext, ImmSetCandidateWindow, ImmSetCompositionWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, WM_CHAR, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION, WM_IME_SETCONTEXT,
    WM_IME_STARTCOMPOSITION,
};

/// 打進來的字。
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Typed {
    Text(String),
    /// 輸入法還在組的字（空的 = 組完或取消了）。
    Composing(String),
    /// 輸入法選定的字。
    Composed(String),
}

/// 游標在視窗裡的位置：左、上、下。
pub(super) type Caret = (i32, i32, i32);

thread_local! {
    /// 收到一半的 UTF-16 代理對（罕用字、表情符號分兩次 WM_CHAR 送來）。同時只有一個視窗在打字，共用一個。
    static HIGH_SURROGATE: Cell<Option<u16>> = const { Cell::new(None) };
}

/// 打字、輸入法的訊息交給這裡：是的話回傳視窗程序該回的值，打進來的字交給 `typed`。
/// 組字中的字由輸入框自己畫（加底線），不開輸入法自己的組字窗。
pub(super) fn message(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    caret: Caret,
    mut typed: impl FnMut(Typed),
) -> Option<LRESULT> {
    match msg {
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
            if let Some(t) = text {
                typed(Typed::Text(t));
            }
            Some(LRESULT(0))
        }
        WM_IME_SETCONTEXT => {
            let lparam = LPARAM(lparam.0 & !(ISC_SHOWUICOMPOSITIONWINDOW as isize));
            Some(unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) })
        }
        WM_IME_STARTCOMPOSITION => {
            place(hwnd, caret);
            Some(LRESULT(0))
        }
        WM_IME_COMPOSITION => {
            // 自己處理就不交給 DefWindowProcW：交給它會再送一次 WM_CHAR，字會打兩遍。
            let flags = lparam.0 as u32;
            if flags & GCS_RESULTSTR.0 != 0
                && let Some(s) = string(hwnd, GCS_RESULTSTR)
            {
                typed(Typed::Composed(s));
            }
            if flags & GCS_COMPSTR.0 != 0 {
                typed(Typed::Composing(
                    string(hwnd, GCS_COMPSTR).unwrap_or_default(),
                ));
            }
            place(hwnd, caret);
            Some(LRESULT(0))
        }
        WM_IME_ENDCOMPOSITION => {
            typed(Typed::Composing(String::new()));
            Some(LRESULT(0))
        }
        _ => None,
    }
}

/// 輸入法的選字窗、組字窗放到游標旁邊。
fn place(hwnd: HWND, (x, top, bottom): Caret) {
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
fn string(hwnd: HWND, kind: IME_COMPOSITION_STRING) -> Option<String> {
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
