use std::fmt;
use std::str::FromStr;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct KeyCode(u16);

impl KeyCode {
    pub const fn from_raw(raw: u16) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u16 {
        self.0
    }

    pub fn kind(self) -> KeyKind {
        KEYS.iter()
            .find(|key| key.code == self.0)
            .map_or(KeyKind::Plain, |key| key.kind)
    }
}

/// Which extra flags the keyboard hardware sets on events for this key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyKind {
    Plain,
    /// F1-F20 and the navigation keys: the hardware sets the fn flag.
    Function,
    /// The arrow keys: the hardware sets the fn and numeric pad flags.
    Arrow,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub struct Modifiers(u8);

impl Modifiers {
    pub const NONE: Self = Self(0);
    pub const CMD: Self = Self(1);
    pub const CTRL: Self = Self(1 << 1);
    pub const OPT: Self = Self(1 << 2);
    pub const SHIFT: Self = Self(1 << 3);

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn difference(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub const fn count(self) -> u32 {
        self.0.count_ones()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Combo {
    pub mods: Modifiers,
    pub key: KeyCode,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ComboError {
    EmptyToken,
    UnknownModifier(String),
    UnknownKey(String),
    ModifierAsKey(String),
}

impl fmt::Display for ComboError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyToken => write!(f, "empty name between `+` signs"),
            Self::UnknownModifier(token) => write!(f, "unknown modifier \"{token}\""),
            Self::UnknownKey(token) => write!(f, "unknown key \"{token}\""),
            Self::ModifierAsKey(token) => {
                write!(
                    f,
                    "\"{token}\" is a modifier, but the last name must be a key"
                )
            }
        }
    }
}

impl std::error::Error for ComboError {}

impl FromStr for Combo {
    type Err = ComboError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut tokens: Vec<&str> = s.split('+').collect();
        if tokens.contains(&"") {
            return Err(ComboError::EmptyToken);
        }
        let key_name = tokens.pop().unwrap_or_default();
        let mods = tokens
            .into_iter()
            .try_fold(Modifiers::NONE, |mods, token| {
                modifier_named(token)
                    .map(|m| mods.union(m))
                    .ok_or_else(|| ComboError::UnknownModifier(token.to_owned()))
            })?;
        let key = match key_named(key_name) {
            Some(key) => key,
            None if modifier_named(key_name).is_some() => {
                return Err(ComboError::ModifierAsKey(key_name.to_owned()));
            }
            None => return Err(ComboError::UnknownKey(key_name.to_owned())),
        };
        Ok(Combo { mods, key })
    }
}

fn modifier_named(name: &str) -> Option<Modifiers> {
    MODIFIERS
        .iter()
        .find(|(names, _)| names.contains(&name))
        .map(|&(_, mods)| mods)
}

fn key_named(name: &str) -> Option<KeyCode> {
    KEYS.iter()
        .find(|key| key.names.contains(&name))
        .map(|key| KeyCode(key.code))
}

const MODIFIERS: &[(&[&str], Modifiers)] = &[
    (&["cmd", "command"], Modifiers::CMD),
    (&["ctrl", "control"], Modifiers::CTRL),
    (&["opt", "option", "alt"], Modifiers::OPT),
    (&["shift"], Modifiers::SHIFT),
];

struct Key {
    names: &'static [&'static str],
    code: u16,
    kind: KeyKind,
}

const fn key(names: &'static [&'static str], code: u16, kind: KeyKind) -> Key {
    Key { names, code, kind }
}

/// Physical keys on a US ANSI layout plus the JIS keys. Codes are the
/// HIToolbox `kVK_*` virtual keycodes.
const KEYS: &[Key] = {
    use KeyKind::{Arrow, Function, Plain};
    &[
        key(&["a"], 0x00, Plain),
        key(&["b"], 0x0B, Plain),
        key(&["c"], 0x08, Plain),
        key(&["d"], 0x02, Plain),
        key(&["e"], 0x0E, Plain),
        key(&["f"], 0x03, Plain),
        key(&["g"], 0x05, Plain),
        key(&["h"], 0x04, Plain),
        key(&["i"], 0x22, Plain),
        key(&["j"], 0x26, Plain),
        key(&["k"], 0x28, Plain),
        key(&["l"], 0x25, Plain),
        key(&["m"], 0x2E, Plain),
        key(&["n"], 0x2D, Plain),
        key(&["o"], 0x1F, Plain),
        key(&["p"], 0x23, Plain),
        key(&["q"], 0x0C, Plain),
        key(&["r"], 0x0F, Plain),
        key(&["s"], 0x01, Plain),
        key(&["t"], 0x11, Plain),
        key(&["u"], 0x20, Plain),
        key(&["v"], 0x09, Plain),
        key(&["w"], 0x0D, Plain),
        key(&["x"], 0x07, Plain),
        key(&["y"], 0x10, Plain),
        key(&["z"], 0x06, Plain),
        key(&["0"], 0x1D, Plain),
        key(&["1"], 0x12, Plain),
        key(&["2"], 0x13, Plain),
        key(&["3"], 0x14, Plain),
        key(&["4"], 0x15, Plain),
        key(&["5"], 0x17, Plain),
        key(&["6"], 0x16, Plain),
        key(&["7"], 0x1A, Plain),
        key(&["8"], 0x1C, Plain),
        key(&["9"], 0x19, Plain),
        key(&["f1"], 0x7A, Function),
        key(&["f2"], 0x78, Function),
        key(&["f3"], 0x63, Function),
        key(&["f4"], 0x76, Function),
        key(&["f5"], 0x60, Function),
        key(&["f6"], 0x61, Function),
        key(&["f7"], 0x62, Function),
        key(&["f8"], 0x64, Function),
        key(&["f9"], 0x65, Function),
        key(&["f10"], 0x6D, Function),
        key(&["f11"], 0x67, Function),
        key(&["f12"], 0x6F, Function),
        key(&["f13"], 0x69, Function),
        key(&["f14"], 0x6B, Function),
        key(&["f15"], 0x71, Function),
        key(&["f16"], 0x6A, Function),
        key(&["f17"], 0x40, Function),
        key(&["f18"], 0x4F, Function),
        key(&["f19"], 0x50, Function),
        key(&["f20"], 0x5A, Function),
        key(&["return", "enter"], 0x24, Plain),
        key(&["tab"], 0x30, Plain),
        key(&["space"], 0x31, Plain),
        key(&["delete", "backspace"], 0x33, Plain),
        key(&["forward_delete"], 0x75, Function),
        key(&["escape", "esc"], 0x35, Plain),
        key(&["left"], 0x7B, Arrow),
        key(&["right"], 0x7C, Arrow),
        key(&["down"], 0x7D, Arrow),
        key(&["up"], 0x7E, Arrow),
        key(&["home"], 0x73, Function),
        key(&["end"], 0x77, Function),
        key(&["page_up"], 0x74, Function),
        key(&["page_down"], 0x79, Function),
        key(&["minus"], 0x1B, Plain),
        key(&["equal"], 0x18, Plain),
        key(&["left_bracket"], 0x21, Plain),
        key(&["right_bracket"], 0x1E, Plain),
        key(&["backslash"], 0x2A, Plain),
        key(&["semicolon"], 0x29, Plain),
        key(&["quote"], 0x27, Plain),
        key(&["comma"], 0x2B, Plain),
        key(&["period"], 0x2F, Plain),
        key(&["slash"], 0x2C, Plain),
        key(&["grave"], 0x32, Plain),
        key(&["eisu"], 0x66, Plain),
        key(&["kana"], 0x68, Plain),
        key(&["yen"], 0x5D, Plain),
        key(&["underscore"], 0x5E, Plain),
    ]
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn combo(s: &str) -> Combo {
        s.parse().unwrap()
    }

    #[test]
    fn parses_modifiers_then_key() {
        assert_eq!(
            combo("cmd+shift+k"),
            Combo {
                mods: Modifiers::CMD.union(Modifiers::SHIFT),
                key: KeyCode::from_raw(0x28),
            }
        );
    }

    #[test]
    fn parses_a_bare_key() {
        assert_eq!(
            combo("escape"),
            Combo {
                mods: Modifiers::NONE,
                key: KeyCode::from_raw(0x35),
            }
        );
    }

    #[test]
    fn aliases_name_the_same_combo() {
        assert_eq!(
            combo("command+control+option+esc"),
            combo("cmd+ctrl+opt+escape")
        );
        assert_eq!(combo("alt+enter"), combo("opt+return"));
        assert_eq!(combo("backspace"), combo("delete"));
    }

    #[test]
    fn modifier_order_does_not_matter() {
        assert_eq!(combo("shift+cmd+k"), combo("cmd+shift+k"));
    }

    #[test]
    fn rejects_bad_tokens_by_name() {
        let cases = [
            ("hyper+k", ComboError::UnknownModifier("hyper".into())),
            ("k+cmd+j", ComboError::UnknownModifier("k".into())),
            ("cmd+foo", ComboError::UnknownKey("foo".into())),
            ("Cmd+k", ComboError::UnknownModifier("Cmd".into())),
            ("caps_lock", ComboError::UnknownKey("caps_lock".into())),
            ("cmd+shift", ComboError::ModifierAsKey("shift".into())),
            ("cmd", ComboError::ModifierAsKey("cmd".into())),
            ("", ComboError::EmptyToken),
            ("cmd++k", ComboError::EmptyToken),
            ("cmd+", ComboError::EmptyToken),
        ];
        for (input, expected) in cases {
            assert_eq!(input.parse::<Combo>(), Err(expected), "input {input:?}");
        }
    }

    #[test]
    fn error_messages_name_the_token() {
        let err = "hyper+k".parse::<Combo>().unwrap_err();
        assert!(err.to_string().contains("\"hyper\""), "{err}");
    }

    #[test]
    fn modifier_set_operations() {
        let cmd_shift = Modifiers::CMD.union(Modifiers::SHIFT);
        assert!(cmd_shift.contains(Modifiers::CMD));
        assert!(cmd_shift.contains(Modifiers::NONE));
        assert!(!Modifiers::CMD.contains(cmd_shift));
        assert_eq!(cmd_shift.difference(Modifiers::SHIFT), Modifiers::CMD);
        assert_eq!(cmd_shift.count(), 2);
        assert_eq!(Modifiers::NONE.count(), 0);
    }

    #[test]
    fn every_key_name_and_code_is_unique() {
        let mut names = HashSet::new();
        let mut codes = HashSet::new();
        for key in KEYS {
            assert!(codes.insert(key.code), "duplicate code {:#04x}", key.code);
            for name in key.names {
                assert!(names.insert(*name), "duplicate name {name}");
                assert!(modifier_named(name).is_none(), "{name} is also a modifier");
            }
        }
        assert_eq!(codes.len(), 85);
    }

    #[test]
    fn kind_marks_the_keys_hardware_flags_as_fn() {
        assert_eq!(combo("left").key.kind(), KeyKind::Arrow);
        assert_eq!(combo("f13").key.kind(), KeyKind::Function);
        assert_eq!(combo("page_down").key.kind(), KeyKind::Function);
        assert_eq!(combo("forward_delete").key.kind(), KeyKind::Function);
        assert_eq!(combo("tab").key.kind(), KeyKind::Plain);
        assert_eq!(KeyCode::from_raw(0x52).kind(), KeyKind::Plain);
    }
}
