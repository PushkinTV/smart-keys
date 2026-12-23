//! Горячая клавиша паузы: «Ctrl+Alt+P» из настроек → клавиша и что держать вместе с ней.
//!
//! Перехватчик видит нажатие раньше всех программ, поэтому занимать сочетание у macOS не
//! нужно и занятым оно быть не может.

use super::ffi::{COMMAND, CONTROL, OPTION, SHIFT};

const MODIFIERS: u64 = COMMAND | CONTROL | OPTION | SHIFT;

/// Клавиши по их месту: сочетание должно работать в любой раскладке.
const KEYS: [(&str, u16); 56] = [
    ("A", 0), ("B", 11), ("C", 8), ("D", 2), ("E", 14), ("F", 3), ("G", 5), ("H", 4), ("I", 34),
    ("J", 38), ("K", 40), ("L", 37), ("M", 46), ("N", 45), ("O", 31), ("P", 35), ("Q", 12),
    ("R", 15), ("S", 1), ("T", 17), ("U", 32), ("V", 9), ("W", 13), ("X", 7), ("Y", 16), ("Z", 6),
    ("0", 29), ("1", 18), ("2", 19), ("3", 20), ("4", 21), ("5", 23), ("6", 22), ("7", 26),
    ("8", 28), ("9", 25), ("F1", 122), ("F2", 120), ("F3", 99), ("F4", 118), ("F5", 96),
    ("F6", 97), ("F7", 98), ("F8", 100), ("F9", 101), ("F10", 109), ("F11", 103), ("F12", 111),
    ("F13", 105), ("F14", 107), ("F15", 113), ("F16", 106), ("F17", 64), ("F18", 79), ("F19", 80),
    ("F20", 90),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Hotkey {
    key: u16,
    modifiers: u64,
    /// Как его пишут в меню macOS: «⌃⌥P».
    pub shown: String,
}

impl Hotkey {
    pub fn parse(text: &str) -> Option<Self> {
        let (mut key, mut modifiers) = (None, 0);
        for part in text.split('+').map(|p| p.trim().to_uppercase()) {
            modifiers |= match part.as_str() {
                "CTRL" | "CONTROL" => CONTROL,
                "ALT" | "OPTION" => OPTION,
                "SHIFT" => SHIFT,
                "WIN" | "CMD" | "COMMAND" => COMMAND,
                name => {
                    key = Some(*KEYS.iter().find(|(known, _)| *known == name)?);
                    0
                }
            };
        }
        // Без модификатора клавиша перестала бы печатать.
        let (name, key) = key.filter(|_| modifiers != 0)?;
        let signs = [(CONTROL, '⌃'), (OPTION, '⌥'), (SHIFT, '⇧'), (COMMAND, '⌘')];
        let held: String = signs.iter().filter(|(m, _)| modifiers & m != 0).map(|(_, sign)| sign).collect();
        Some(Self { key, modifiers, shown: format!("{held}{name}") })
    }

    pub fn is(&self, key: u16, flags: u64) -> bool {
        key == self.key && flags & MODIFIERS == self.modifiers
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_text_is_parsed() {
        let usual = Hotkey::parse("Ctrl+Alt+P").unwrap();
        assert_eq!(usual, Hotkey { key: 35, modifiers: CONTROL | OPTION, shown: "⌃⌥P".into() });
        assert_eq!(Hotkey::parse(" win + shift + f9 ").unwrap().shown, "⇧⌘F9");
        for wrong in ["", "P", "Ctrl+Щ", "Ctrl+F99", "Ctrl+"] {
            assert_eq!(Hotkey::parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn only_the_exact_combination_works() {
        let hotkey = Hotkey::parse("Ctrl+Alt+P").unwrap();
        let caps_and_keypad = 1 << 16 | 1 << 21;
        assert!(hotkey.is(35, CONTROL | OPTION | caps_and_keypad));
        assert!(!hotkey.is(35, CONTROL | OPTION | SHIFT));
        assert!(!hotkey.is(35, OPTION));
        assert!(!hotkey.is(34, CONTROL | OPTION));
    }
}
