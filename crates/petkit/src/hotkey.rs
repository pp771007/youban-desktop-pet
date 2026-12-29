//! 全域快捷鍵：設定檔裡寫成玩家看得懂的字（`Ctrl+Shift+A`、`F1`），核心拿去向系統註冊。
//! 設定程式改快捷鍵前用 `available` 試註冊一次，看是不是被別的程式或系統佔走了。

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
#[cfg(windows)]
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey,
};

/// 試註冊時用的編號：只在這個執行緒、這一下子用到，跟核心自己的編號不會撞。
#[cfg(windows)]
const PROBE_ID: i32 = 0x7F00;

/// 可以當快捷鍵的按鍵：(設定檔與畫面上的名字, 虛擬鍵碼)。
/// 字母、數字另外算（`key_name` / `key_code`）。
const NAMED_KEYS: [(&str, u32); 37] = [
    ("F1", 0x70),
    ("F2", 0x71),
    ("F3", 0x72),
    ("F4", 0x73),
    ("F5", 0x74),
    ("F6", 0x75),
    ("F7", 0x76),
    ("F8", 0x77),
    ("F9", 0x78),
    ("F10", 0x79),
    ("F11", 0x7A),
    ("F12", 0x7B),
    ("F13", 0x7C),
    ("F14", 0x7D),
    ("F15", 0x7E),
    ("F16", 0x7F),
    ("F17", 0x80),
    ("F18", 0x81),
    ("F19", 0x82),
    ("F20", 0x83),
    ("F21", 0x84),
    ("F22", 0x85),
    ("F23", 0x86),
    ("F24", 0x87),
    ("PrintScreen", 0x2C),
    ("Pause", 0x13),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("Home", 0x24),
    ("End", 0x23),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("Space", 0x20),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
];

const VK_0: u32 = 0x30;
const VK_9: u32 = 0x39;
const VK_A: u32 = 0x41;
const VK_Z: u32 = 0x5A;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// 虛擬鍵碼。
    pub key: u32,
}

impl Hotkey {
    pub const fn plain(key: u32) -> Self {
        Self {
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            key,
        }
    }

    /// 從設定檔的字讀回來；看不懂的回 `None`。
    pub fn parse(text: &str) -> Option<Self> {
        let mut hotkey = Self::plain(0);
        let mut key = None;
        for part in text.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" => hotkey.ctrl = true,
                "alt" => hotkey.alt = true,
                "shift" => hotkey.shift = true,
                "win" => hotkey.win = true,
                _ if key.is_none() => key = Some(key_code(part)?),
                _ => return None,
            }
        }
        hotkey.key = key?;
        Some(hotkey)
    }

    /// `RegisterHotKey` 要的修飾鍵（按住不放不會一直重複送）。
    #[cfg(windows)]
    pub fn modifiers(&self) -> HOT_KEY_MODIFIERS {
        let mut m = MOD_NOREPEAT;
        for (on, flag) in [
            (self.ctrl, MOD_CONTROL),
            (self.alt, MOD_ALT),
            (self.shift, MOD_SHIFT),
            (self.win, MOD_WIN),
        ] {
            if on {
                m |= flag;
            }
        }
        m
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        // 照 Windows 自己寫快捷鍵的順序（Win+Shift+S、Win+Ctrl+D）。
        for (on, name) in [
            (self.win, "Win"),
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
        ] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        match key_name(self.key) {
            Some(name) => f.write_str(&name),
            None => write!(f, "0x{:02X}", self.key),
        }
    }
}

impl Serialize for Hotkey {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Hotkey {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom(format!("bad hotkey {text:?}")))
    }
}

fn key_code(name: &str) -> Option<u32> {
    if let Some((_, vk)) = NAMED_KEYS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
    {
        return Some(*vk);
    }
    let mut chars = name.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    let c = c.to_ascii_uppercase();
    (c.is_ascii_uppercase() || c.is_ascii_digit()).then_some(c as u32)
}

/// 按鍵的名字；不能當快捷鍵的鍵回 `None`（設定程式錄按鍵時靠它過濾）。
pub fn key_name(vk: u32) -> Option<String> {
    if (VK_A..=VK_Z).contains(&vk) || (VK_0..=VK_9).contains(&vk) {
        return char::from_u32(vk).map(String::from);
    }
    NAMED_KEYS
        .iter()
        .find(|(_, v)| *v == vk)
        .map(|(n, _)| (*n).to_owned())
}

/// 核心註冊快捷鍵的結果（`paths::hotkey_status_file`）：核心寫、設定程式讀，被別的程式佔走的那一格標出來。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Status {
    /// 註冊不到的快捷鍵。
    pub unavailable: Vec<Hotkey>,
}

impl Status {
    pub fn load(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)
    }
}

/// 為什麼不能用這組快捷鍵。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// 沒有 Ctrl／Alt／Win 的字母、數字、空白、方向鍵：平常打字就會按到。F 鍵、PrintScreen 這類可以單獨用。
    Typing,
    /// 別的程式或 Windows 自己已經註冊了。
    ByOther,
}

/// 單按就會在打字時誤觸的鍵（要配 Ctrl／Alt／Win 才能用）。
#[cfg(windows)]
fn typing_key(vk: u32) -> bool {
    const SPACE: u32 = 0x20;
    const ARROWS: std::ops::RangeInclusive<u32> = 0x25..=0x28;
    (VK_A..=VK_Z).contains(&vk)
        || (VK_0..=VK_9).contains(&vk)
        || vk == SPACE
        || ARROWS.contains(&vk)
}

/// 這組快捷鍵現在能不能用：在呼叫的執行緒上試註冊一次，成功就馬上放掉。
/// 自己（核心）正在用的那組會被當成「被佔走」：呼叫端要先排除柚伴目前的設定值。
#[cfg(windows)]
pub fn available(hotkey: &Hotkey) -> Result<(), Taken> {
    let only_shift = !hotkey.ctrl && !hotkey.alt && !hotkey.win;
    if only_shift && typing_key(hotkey.key) {
        return Err(Taken::Typing);
    }
    unsafe {
        if RegisterHotKey(None, PROBE_ID, hotkey.modifiers(), hotkey.key).is_err() {
            return Err(Taken::ByOther);
        }
        let _ = UnregisterHotKey(None, PROBE_ID);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_back_what_it_writes() {
        for text in [
            "F1",
            "Ctrl+Shift+A",
            "Alt+PrintScreen",
            "Win+Shift+5",
            "Ctrl+F12",
        ] {
            let hotkey = Hotkey::parse(text).expect(text);
            assert_eq!(hotkey.to_string(), text);
        }
    }

    #[test]
    fn reads_any_case_and_spacing() {
        assert_eq!(
            Hotkey::parse(" ctrl + shift + a "),
            Hotkey::parse("Ctrl+Shift+A")
        );
    }

    #[test]
    fn rejects_unknown_keys_and_two_keys() {
        assert_eq!(Hotkey::parse("Ctrl+Banana"), None);
        assert_eq!(Hotkey::parse("A+B"), None);
        assert_eq!(Hotkey::parse("Ctrl+Shift"), None);
        assert_eq!(Hotkey::parse(""), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_letter_alone_is_refused_but_a_function_key_alone_is_fine() {
        assert_eq!(available(&Hotkey::parse("A").unwrap()), Err(Taken::Typing));
        assert_eq!(
            available(&Hotkey::parse("Shift+A").unwrap()),
            Err(Taken::Typing)
        );
        assert_ne!(available(&Hotkey::parse("F1").unwrap()), Err(Taken::Typing));
    }
}
