use std::cmp::Reverse;
use std::collections::HashMap;

use crate::config::{Apps, Rule};
use crate::keys::{Combo, KeyCode, Modifiers};

pub struct Remapper {
    rules: Vec<Rule>,
    held: HashMap<KeyCode, Combo>,
}

impl Remapper {
    pub fn new(rules: Vec<Rule>) -> Self {
        Self {
            rules,
            held: HashMap::new(),
        }
    }

    pub fn set_rules(&mut self, rules: Vec<Rule>) {
        self.rules = rules;
    }

    /// Decides a first key down. Returns the combo to send instead of `key`, or `None` to pass
    /// the event through.
    pub fn key_down(
        &mut self,
        key: KeyCode,
        pressed: Modifiers,
        frontmost: impl FnOnce() -> Option<String>,
    ) -> Option<Combo> {
        let candidates: Vec<&Rule> = self
            .rules
            .iter()
            .filter(|rule| rule.from.key == key && pressed.contains(rule.from.mods))
            .collect();
        let app = if candidates.iter().any(|rule| rule.apps != Apps::Any) {
            frontmost()
        } else {
            None
        };
        let Some(rule) = candidates
            .into_iter()
            .filter(|rule| allows(&rule.apps, app.as_deref()))
            .min_by_key(|rule| Reverse(rule.from.mods.count()))
        else {
            self.held.remove(&key);
            return None;
        };
        let combo = Combo {
            mods: rule.to.mods.union(pressed.difference(rule.from.mods)),
            key: rule.to.key,
        };
        self.held.insert(key, combo);
        Some(combo)
    }

    /// Returns the combo sent for the key down that `key` repeats, or `None` to pass the event
    /// through.
    pub fn key_repeat(&self, key: KeyCode) -> Option<Combo> {
        self.held.get(&key).copied()
    }

    /// Returns the combo sent for the matching key down, or `None` to pass the event through.
    pub fn key_up(&mut self, key: KeyCode) -> Option<Combo> {
        self.held.remove(&key)
    }
}

fn allows(apps: &Apps, app: Option<&str>) -> bool {
    match apps {
        Apps::Any => true,
        Apps::Only(ids) => app.is_some_and(|app| ids.iter().any(|id| id == app)),
        Apps::Except(ids) => app.is_none_or(|app| ids.iter().all(|id| id != app)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn combo(s: &str) -> Combo {
        s.parse().unwrap()
    }

    fn key(s: &str) -> KeyCode {
        combo(s).key
    }

    fn rule(from: &str, to: &str) -> Rule {
        Rule {
            from: combo(from),
            to: combo(to),
            apps: Apps::Any,
        }
    }

    fn with_apps(rule: Rule, apps: Apps) -> Rule {
        Rule { apps, ..rule }
    }

    fn ids(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| id.to_string()).collect()
    }

    fn no_app() -> Option<String> {
        None
    }

    fn down(remapper: &mut Remapper, pressed: &str) -> Option<Combo> {
        let pressed = combo(pressed);
        remapper.key_down(pressed.key, pressed.mods, no_app)
    }

    fn down_in(remapper: &mut Remapper, pressed: &str, app: Option<&str>) -> Option<Combo> {
        let pressed = combo(pressed);
        remapper.key_down(pressed.key, pressed.mods, || app.map(str::to_owned))
    }

    #[test]
    fn exact_match_remaps() {
        let mut r = Remapper::new(vec![rule("ctrl+h", "backspace")]);
        assert_eq!(down(&mut r, "ctrl+h"), Some(combo("backspace")));
    }

    #[test]
    fn extra_held_modifiers_pass_through() {
        let mut r = Remapper::new(vec![rule("escape", "tab"), rule("ctrl+h", "backspace")]);
        assert_eq!(down(&mut r, "shift+escape"), Some(combo("shift+tab")));
        assert_eq!(down(&mut r, "opt+ctrl+h"), Some(combo("opt+backspace")));
    }

    #[test]
    fn target_modifiers_combine_with_passthrough_modifiers() {
        let mut r = Remapper::new(vec![rule("ctrl+j", "cmd+down")]);
        assert_eq!(down(&mut r, "shift+ctrl+j"), Some(combo("cmd+shift+down")));
    }

    #[test]
    fn rule_needs_all_its_modifiers() {
        let mut r = Remapper::new(vec![rule("ctrl+h", "backspace")]);
        assert_eq!(down(&mut r, "h"), None);
        assert_eq!(down(&mut r, "cmd+h"), None);
    }

    #[test]
    fn unmatched_keys_pass_through() {
        let mut r = Remapper::new(vec![rule("ctrl+h", "backspace")]);
        assert_eq!(down(&mut r, "ctrl+j"), None);
        assert_eq!(r.key_up(key("j")), None);
    }

    #[test]
    fn most_specific_rule_wins() {
        let mut r = Remapper::new(vec![rule("h", "left"), rule("ctrl+h", "backspace")]);
        assert_eq!(down(&mut r, "ctrl+h"), Some(combo("backspace")));
        r.key_up(key("h"));
        assert_eq!(down(&mut r, "shift+h"), Some(combo("shift+left")));
    }

    #[test]
    fn tie_goes_to_the_first_rule_in_the_file() {
        let mut r = Remapper::new(vec![
            rule("ctrl+h", "backspace"),
            rule("opt+h", "left"),
            rule("ctrl+h", "right"),
        ]);
        assert_eq!(down(&mut r, "ctrl+h"), Some(combo("backspace")));
        r.key_up(key("h"));
        assert_eq!(down(&mut r, "opt+ctrl+h"), Some(combo("opt+backspace")));
    }

    #[test]
    fn only_needs_a_listed_frontmost_app() {
        let only = with_apps(
            rule("ctrl+h", "backspace"),
            Apps::Only(ids(&["com.a", "com.b"])),
        );
        let mut r = Remapper::new(vec![only]);
        assert_eq!(
            down_in(&mut r, "ctrl+h", Some("com.b")),
            Some(combo("backspace"))
        );
        r.key_up(key("h"));
        assert_eq!(down_in(&mut r, "ctrl+h", Some("com.c")), None);
        assert_eq!(down_in(&mut r, "ctrl+h", Some("com.B")), None);
        assert_eq!(down_in(&mut r, "ctrl+h", None), None);
    }

    #[test]
    fn except_skips_listed_apps_and_fires_without_a_frontmost_app() {
        let except = with_apps(
            rule("ctrl+h", "backspace"),
            Apps::Except(ids(&["com.term"])),
        );
        let mut r = Remapper::new(vec![except]);
        assert_eq!(down_in(&mut r, "ctrl+h", Some("com.term")), None);
        assert_eq!(
            down_in(&mut r, "ctrl+h", Some("com.other")),
            Some(combo("backspace"))
        );
        r.key_up(key("h"));
        assert_eq!(down_in(&mut r, "ctrl+h", None), Some(combo("backspace")));
    }

    #[test]
    fn filtered_out_rule_falls_back_to_a_less_specific_one() {
        let specific = with_apps(
            rule("ctrl+h", "backspace"),
            Apps::Except(ids(&["com.term"])),
        );
        let mut r = Remapper::new(vec![specific, rule("h", "left")]);
        assert_eq!(
            down_in(&mut r, "ctrl+h", Some("com.term")),
            Some(combo("ctrl+left"))
        );
    }

    #[test]
    fn frontmost_is_asked_once_and_only_when_a_candidate_filters_apps() {
        let calls = Cell::new(0);
        let frontmost = || {
            calls.set(calls.get() + 1);
            Some("com.a".to_owned())
        };
        let mut r = Remapper::new(vec![
            with_apps(rule("ctrl+h", "backspace"), Apps::Only(ids(&["com.x"]))),
            with_apps(rule("h", "left"), Apps::Except(ids(&["com.y"]))),
            rule("j", "down"),
        ]);

        assert_eq!(
            r.key_down(key("j"), Modifiers::NONE, frontmost),
            Some(combo("down"))
        );
        assert_eq!(calls.get(), 0);
        assert_eq!(r.key_down(key("k"), Modifiers::NONE, frontmost), None);
        assert_eq!(calls.get(), 0);

        assert_eq!(
            r.key_down(key("h"), Modifiers::CTRL, frontmost),
            Some(combo("ctrl+left"))
        );
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn swapped_keys_do_not_chain() {
        let mut r = Remapper::new(vec![rule("escape", "tab"), rule("tab", "escape")]);
        assert_eq!(down(&mut r, "escape"), Some(combo("tab")));
        assert_eq!(down(&mut r, "tab"), Some(combo("escape")));
        assert_eq!(r.key_up(key("escape")), Some(combo("tab")));
        assert_eq!(r.key_up(key("tab")), Some(combo("escape")));
    }

    #[test]
    fn key_up_sends_the_stored_combo_after_modifiers_are_released() {
        let mut r = Remapper::new(vec![rule("ctrl+h", "backspace")]);
        assert_eq!(down(&mut r, "shift+ctrl+h"), Some(combo("shift+backspace")));
        assert_eq!(r.key_up(key("h")), Some(combo("shift+backspace")));
        assert_eq!(r.key_up(key("h")), None);
    }

    #[test]
    fn autorepeat_repeats_the_remapped_combo() {
        let mut r = Remapper::new(vec![rule("ctrl+h", "backspace")]);
        assert_eq!(down(&mut r, "shift+ctrl+h"), Some(combo("shift+backspace")));
        assert_eq!(r.key_repeat(key("h")), Some(combo("shift+backspace")));
        assert_eq!(r.key_repeat(key("h")), Some(combo("shift+backspace")));
        assert_eq!(r.key_up(key("h")), Some(combo("shift+backspace")));
    }

    #[test]
    fn autorepeat_of_a_passed_through_key_passes_through() {
        let mut r = Remapper::new(vec![rule("ctrl+h", "backspace")]);
        assert_eq!(down(&mut r, "h"), None);
        assert_eq!(r.key_repeat(key("h")), None);
        assert_eq!(r.key_up(key("h")), None);
    }

    #[test]
    fn first_key_down_decides_again_after_a_lost_key_up() {
        let mut r = Remapper::new(vec![rule("ctrl+h", "backspace")]);
        assert_eq!(down(&mut r, "shift+ctrl+h"), Some(combo("shift+backspace")));
        assert_eq!(down(&mut r, "ctrl+h"), Some(combo("backspace")));
        assert_eq!(r.key_repeat(key("h")), Some(combo("backspace")));
        assert_eq!(down(&mut r, "h"), None);
        assert_eq!(r.key_repeat(key("h")), None);
        assert_eq!(r.key_up(key("h")), None);
    }

    #[test]
    fn set_rules_applies_to_new_presses_and_keeps_held_keys() {
        let mut r = Remapper::new(vec![rule("escape", "tab")]);
        assert_eq!(down(&mut r, "escape"), Some(combo("tab")));
        r.set_rules(vec![rule("ctrl+h", "backspace")]);
        assert_eq!(r.key_repeat(key("escape")), Some(combo("tab")));
        assert_eq!(r.key_up(key("escape")), Some(combo("tab")));
        assert_eq!(down(&mut r, "escape"), None);
        assert_eq!(down(&mut r, "ctrl+h"), Some(combo("backspace")));
    }
}
