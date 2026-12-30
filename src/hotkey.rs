//! Keyboard shortcuts, stored in settings as text such as `Ctrl+Alt+1`.

use std::fmt;
use std::str::FromStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hotkey {
    pub win: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Windows virtual-key code.
    pub key: u8,
}

const NAMED: &[(&str, u8)] = &[
    ("Space", 0x20),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("End", 0x23),
    ("Home", 0x24),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    // The same code on UK and US keyboards.
    ("\\", 0xDC),
];

impl Hotkey {
    pub fn is_function_key(&self) -> bool {
        (0x70..=0x87).contains(&self.key)
    }

    /// Refuses shortcuts that would take over ordinary typing.
    pub fn validate(&self) -> Result<(), String> {
        if self.win || self.ctrl || self.alt || self.is_function_key() {
            Ok(())
        } else {
            Err(format!("{self} needs Win, Ctrl or Alt."))
        }
    }

    /// As above, but Shift with a symbol is fine too, because the launch shortcut passes on
    /// what it would have typed.
    pub fn validate_launch(&self) -> Result<(), String> {
        let is_symbol =
            !self.key.is_ascii_alphanumeric() && !NAMED[..11].iter().any(|(_, key)| *key == self.key);
        if self.shift && is_symbol {
            return Ok(());
        }
        self.validate()
    }
}

impl FromStr for Hotkey {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let mut hotkey = Hotkey { win: false, ctrl: false, alt: false, shift: false, key: 0 };
        for part in text.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "win" => hotkey.win = true,
                "ctrl" => hotkey.ctrl = true,
                "alt" => hotkey.alt = true,
                "shift" => hotkey.shift = true,
                _ if hotkey.key != 0 => return Err(format!("\"{text}\" has more than one key.")),
                _ => {
                    hotkey.key = parse_key(part).ok_or_else(|| format!("\"{part}\" is not a known key."))?;
                }
            }
        }
        if hotkey.key == 0 {
            return Err(format!("\"{text}\" has no key."));
        }
        Ok(hotkey)
    }
}

fn parse_key(name: &str) -> Option<u8> {
    if let [c] = name.as_bytes() {
        if c.is_ascii_alphanumeric() {
            return Some(c.to_ascii_uppercase());
        }
    }
    if let Some((_, code)) = NAMED.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
        return Some(*code);
    }
    if let Some(digits) = name.strip_prefix(['F', 'f']) {
        if let Ok(n @ 1..=24) = digits.parse::<u8>() {
            return Some(0x6F + n);
        }
    }
    // Punctuation differs between keyboards, so it is stored by code.
    name.strip_prefix("Key")?.parse().ok().filter(|&code| code != 0)
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in
            [(self.win, "Win+"), (self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")]
        {
            if on {
                f.write_str(name)?;
            }
        }
        if self.key.is_ascii_uppercase() || self.key.is_ascii_digit() {
            write!(f, "{}", self.key as char)
        } else if self.is_function_key() {
            write!(f, "F{}", self.key - 0x6F)
        } else if let Some((name, _)) = NAMED.iter().find(|(_, code)| *code == self.key) {
            f.write_str(name)
        } else {
            write!(f, "Key{}", self.key)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_key() {
        for key in 1..=u8::MAX {
            let hotkey = Hotkey { win: key % 3 == 0, ctrl: true, alt: true, shift: key % 2 == 0, key };
            assert_eq!(hotkey.to_string().parse(), Ok(hotkey));
        }
    }

    #[test]
    fn reads_loose_formatting() {
        let expected = Hotkey { win: false, ctrl: true, alt: true, shift: false, key: b'1' };
        assert_eq!("ctrl + ALT + 1".parse(), Ok(expected));
    }

    #[test]
    fn rejects_text_that_is_not_a_shortcut() {
        for bad in ["Ctrl", "", "Ctrl+A+B", "Ctrl+Nope", "Ctrl+F25"] {
            assert!(bad.parse::<Hotkey>().is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn protects_ordinary_typing() {
        let check = |text: &str| {
            let hotkey: Hotkey = text.parse().unwrap();
            (hotkey.validate().is_ok(), hotkey.validate_launch().is_ok())
        };
        assert_eq!(check("A"), (false, false));
        assert_eq!(check("Shift+A"), (false, false));
        assert_eq!(check("Shift+Left"), (false, false));
        assert_eq!(check("Shift+\\"), (false, true));
        assert_eq!(check("Win+\\"), (true, true));
        assert_eq!(check("F13"), (true, true));
    }
}
