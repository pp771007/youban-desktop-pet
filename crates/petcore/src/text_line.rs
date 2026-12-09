//! 自己畫的輸入框裡的一行字：游標左右移、退格、輸入法還在組的字。沒有選取、沒有換行。
//! 便條紙（幫我決定）與截圖的文字標註共用。

use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_RANGE;

/// 一行字與游標（以字元計，不是位元組）。
#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    chars: Vec<char>,
    caret: usize,
    /// 輸入法還在組的字（還沒選定），畫在游標的位置。
    comp: String,
    /// 最多幾個字。
    limit: usize,
}

impl TextLine {
    pub fn new(limit: usize) -> Self {
        Self {
            chars: Vec::new(),
            caret: 0,
            comp: String::new(),
            limit,
        }
    }

    /// 打進來的字：控制字元不要，超過上限的丟掉。
    pub fn insert(&mut self, s: &str) {
        for c in s.chars().filter(|c| !c.is_control()) {
            if self.chars.len() >= self.limit {
                break;
            }
            self.chars.insert(self.caret, c);
            self.caret += 1;
        }
    }

    /// 刪游標前一個字；已經空了回傳 `false`（便條紙拿來收回上一張紙條）。
    pub fn backspace(&mut self) -> bool {
        if self.caret == 0 {
            return !self.chars.is_empty();
        }
        self.caret -= 1;
        self.chars.remove(self.caret);
        true
    }

    pub fn delete(&mut self) {
        if self.caret < self.chars.len() {
            self.chars.remove(self.caret);
        }
    }

    pub fn left(&mut self) {
        self.caret = self.caret.saturating_sub(1);
    }

    pub fn right(&mut self) {
        self.caret = (self.caret + 1).min(self.chars.len());
    }

    pub fn home(&mut self) {
        self.caret = 0;
    }

    pub fn end(&mut self) {
        self.caret = self.chars.len();
    }

    /// 換成這段字，游標放最後。
    pub fn set(&mut self, s: &str) {
        self.chars.clear();
        self.caret = 0;
        self.insert(s);
    }

    /// 拿走整行。
    pub fn take(&mut self) -> String {
        self.caret = 0;
        std::mem::take(&mut self.chars).into_iter().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty() && self.comp.is_empty()
    }

    pub fn composing(&self) -> bool {
        !self.comp.is_empty()
    }

    pub fn set_comp(&mut self, s: &str) {
        self.comp = s.to_owned();
    }

    /// 要畫的整行（組字中的字插在游標處）、組字的範圍與游標的位置（UTF-16 單位，給 DirectWrite）。
    pub fn display(&self) -> (String, Option<DWRITE_TEXT_RANGE>, u32) {
        let before: String = self.chars[..self.caret].iter().collect();
        let after: String = self.chars[self.caret..].iter().collect();
        let start = before.encode_utf16().count() as u32;
        let comp_len = self.comp.encode_utf16().count() as u32;
        let range = (comp_len > 0).then_some(DWRITE_TEXT_RANGE {
            startPosition: start,
            length: comp_len,
        });
        (
            format!("{before}{}{after}", self.comp),
            range,
            start + comp_len,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: usize = 16;

    #[test]
    fn typing_moving_and_deleting_in_one_line() {
        let mut t = TextLine::new(LIMIT);
        t.insert("拉麵");
        t.left();
        t.insert("味噌");
        assert_eq!(t.display().0, "拉味噌麵");
        t.end();
        assert!(t.backspace());
        t.home();
        t.delete();
        assert_eq!(t.take(), "味噌");
        assert!(!t.backspace(), "empty: the note takes back the last slip");
    }

    #[test]
    fn the_word_being_composed_shows_at_the_caret_and_is_underlined() {
        let mut t = TextLine::new(LIMIT);
        t.insert("吃麵");
        t.left();
        t.set_comp("ㄌㄚ");
        let (line, comp, caret) = t.display();
        assert_eq!(line, "吃ㄌㄚ麵");
        let comp = comp.expect("composing");
        assert_eq!((comp.startPosition, comp.length), (1, 2));
        assert_eq!(caret, 3);
    }

    #[test]
    fn stops_at_the_length_limit_and_drops_control_characters() {
        let mut t = TextLine::new(LIMIT);
        t.insert(&format!("a\tb{}", "字".repeat(40)));
        let line = t.display().0;
        assert!(line.starts_with("ab"));
        assert_eq!(line.chars().count(), LIMIT);
    }
}
