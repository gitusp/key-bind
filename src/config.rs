use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use std::{fmt, fs, io};

use serde::{Deserialize, Deserializer};

use crate::keys::Combo;
use crate::place::Place;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Send(Combo),
    Place(Place),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Apps {
    Any,
    Only(Vec<String>),
    Except(Vec<String>),
}

#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(try_from = "RawRule")]
pub struct Rule {
    pub from: Combo,
    pub action: Action,
    pub apps: Apps,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRule {
    from: Combo,
    to: Option<Combo>,
    place: Option<Place>,
    only: Option<Vec<String>>,
    except: Option<Vec<String>>,
}

impl TryFrom<RawRule> for Rule {
    type Error = &'static str;

    fn try_from(raw: RawRule) -> Result<Self, Self::Error> {
        let action = match (raw.to, raw.place) {
            (Some(combo), None) => Action::Send(combo),
            (None, Some(place)) => Action::Place(place),
            (None, None) => return Err("a rule needs `to` or `place`"),
            (Some(_), Some(_)) => return Err("a rule cannot set both `to` and `place`"),
        };
        let apps = match (raw.only, raw.except) {
            (None, None) => Apps::Any,
            (Some(ids), None) => Apps::Only(ids),
            (None, Some(ids)) => Apps::Except(ids),
            (Some(_), Some(_)) => return Err("a rule cannot set both `only` and `except`"),
        };
        Ok(Self {
            from: raw.from,
            action,
            apps,
        })
    }
}

impl<'de> Deserialize<'de> for Combo {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    rules: Vec<Rule>,
}

pub fn parse(text: &str) -> Result<Vec<Rule>, toml::de::Error> {
    toml::from_str::<File>(text).map(|file| file.rules)
}

#[derive(Debug)]
pub enum LoadError {
    Read(io::Error),
    Parse(toml::de::Error),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(err) => write!(f, "{err}"),
            Self::Parse(err) => write!(f, "{}", err.to_string().trim_end()),
        }
    }
}

pub fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|meta| meta.modified()).ok()
}

pub fn load(path: &Path) -> Result<Vec<Rule>, LoadError> {
    let text = fs::read_to_string(path).map_err(LoadError::Read)?;
    parse(&text).map_err(LoadError::Parse)
}

/// The XDG spec says to ignore an empty or relative `XDG_CONFIG_HOME`.
pub fn config_path(xdg_config_home: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    let base = match xdg_config_home.map(Path::new) {
        Some(xdg) if xdg.is_absolute() => xdg.to_path_buf(),
        _ => Path::new(home.filter(|home| !home.is_empty())?).join(".config"),
    };
    Some(base.join("key-remap").join("config.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn combo(s: &str) -> Combo {
        s.parse().unwrap()
    }

    fn parse_err(text: &str) -> String {
        parse(text).unwrap_err().to_string()
    }

    #[test]
    fn parses_rules_in_file_order() {
        let rules = parse(
            r#"
[[rules]]
from = "ctrl+h"
to = "backspace"
except = ["com.apple.Terminal"]

[[rules]]
from = "escape"
to = "tab"

[[rules]]
from = "cmd+k"
to = "up"
only = ["com.apple.Safari", "org.mozilla.firefox"]

[[rules]]
from = "opt+left"
place = "left"
"#,
        )
        .unwrap();
        assert_eq!(
            rules,
            vec![
                Rule {
                    from: combo("ctrl+h"),
                    action: Action::Send(combo("backspace")),
                    apps: Apps::Except(vec!["com.apple.Terminal".into()]),
                },
                Rule {
                    from: combo("escape"),
                    action: Action::Send(combo("tab")),
                    apps: Apps::Any,
                },
                Rule {
                    from: combo("cmd+k"),
                    action: Action::Send(combo("up")),
                    apps: Apps::Only(vec![
                        "com.apple.Safari".into(),
                        "org.mozilla.firefox".into()
                    ]),
                },
                Rule {
                    from: combo("opt+left"),
                    action: Action::Place(Place::Left),
                    apps: Apps::Any,
                },
            ]
        );
    }

    #[test]
    fn parses_every_place_name() {
        for (name, place) in [
            ("left", Place::Left),
            ("right", Place::Right),
            ("top", Place::Top),
            ("bottom", Place::Bottom),
            ("fill", Place::Fill),
        ] {
            let rules = parse(&format!("[[rules]]\nfrom = \"a\"\nplace = \"{name}\"\n")).unwrap();
            assert_eq!(rules[0].action, Action::Place(place), "{name}");
        }
    }

    #[test]
    fn unknown_place_names_the_token_and_position() {
        let err = parse_err("[[rules]]\nfrom = \"a\"\nplace = \"middle\"\n");
        assert!(err.contains("line 3"), "{err}");
        assert!(err.contains("middle"), "{err}");
    }

    #[test]
    fn empty_file_has_no_rules() {
        assert_eq!(parse("").unwrap(), vec![]);
    }

    #[test]
    fn unknown_key_names_the_token_and_position() {
        let err = parse_err("[[rules]]\nfrom = \"escape\"\nto = \"tabb\"\n");
        assert!(err.contains("line 3"), "{err}");
        assert!(err.contains("unknown key \"tabb\""), "{err}");
    }

    #[test]
    fn unknown_modifier_names_the_token_and_position() {
        let err = parse_err("[[rules]]\nfrom = \"hyper+h\"\nto = \"left\"\n");
        assert!(err.contains("line 2"), "{err}");
        assert!(err.contains("unknown modifier \"hyper\""), "{err}");
    }

    #[test]
    fn rejects_both_only_and_except() {
        let err =
            parse_err("[[rules]]\nfrom = \"a\"\nto = \"b\"\nonly = [\"x\"]\nexcept = [\"y\"]\n");
        assert!(err.contains("both `only` and `except`"), "{err}");
        assert!(err.contains("line 1"), "{err}");
    }

    #[test]
    fn rejects_unknown_fields() {
        let err = parse_err("[[rules]]\nfrom = \"a\"\nto = \"b\"\nexclude = [\"x\"]\n");
        assert!(err.contains("exclude"), "{err}");
        assert!(err.contains("line 4"), "{err}");

        let err = parse_err("rule = []\n");
        assert!(err.contains("rule"), "{err}");
    }

    #[test]
    fn rejects_a_rule_without_from() {
        let err = parse_err("[[rules]]\nto = \"b\"\n");
        assert!(err.contains("`from`"), "{err}");
    }

    #[test]
    fn rejects_a_rule_without_to_or_place() {
        let err = parse_err("[[rules]]\nfrom = \"a\"\n");
        assert!(err.contains("needs `to` or `place`"), "{err}");
        assert!(err.contains("line 1"), "{err}");
    }

    #[test]
    fn rejects_both_to_and_place() {
        let err = parse_err("[[rules]]\nfrom = \"a\"\nto = \"b\"\nplace = \"fill\"\n");
        assert!(err.contains("both `to` and `place`"), "{err}");
        assert!(err.contains("line 1"), "{err}");
    }

    #[test]
    fn load_reports_a_missing_file_as_not_found() {
        let err = load(Path::new("/nonexistent/key-remap/config.toml")).unwrap_err();
        assert!(matches!(err, LoadError::Read(e) if e.kind() == io::ErrorKind::NotFound));
    }

    fn path(xdg: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
        config_path(xdg.map(OsStr::new), home.map(OsStr::new))
    }

    #[test]
    fn config_path_prefers_absolute_xdg_config_home() {
        assert_eq!(
            path(Some("/xdg"), Some("/home/u")),
            Some(PathBuf::from("/xdg/key-remap/config.toml"))
        );
    }

    #[test]
    fn config_path_falls_back_to_home() {
        let expected = Some(PathBuf::from("/home/u/.config/key-remap/config.toml"));
        assert_eq!(path(None, Some("/home/u")), expected);
        assert_eq!(path(Some(""), Some("/home/u")), expected);
        assert_eq!(path(Some("relative/xdg"), Some("/home/u")), expected);
    }

    #[test]
    fn config_path_needs_a_base_directory() {
        assert_eq!(path(None, None), None);
        assert_eq!(path(Some("relative"), Some("")), None);
    }
}
