use std::cmp::Reverse;
use std::collections::HashMap;

use crate::config::{Action, Apps, Rule};
use crate::keys::{Combo, KeyCode, Modifiers};

pub struct Remapper {
    rules: Vec<Rule>,
    held: HashMap<KeyCode, Action>,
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

    pub fn key_down(
        &mut self,
        key: KeyCode,
        pressed: Modifiers,
        frontmost: impl FnOnce() -> Option<String>,
    ) -> Option<Action> {
        let candidates: Vec<&Rule> = self
            .rules
            .iter()
            .filter(|rule| rule.from.key == key && matches(rule, pressed))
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
        let action = match rule.action {
            Action::Send(to) => Action::Send(Combo {
                mods: to.mods.union(pressed.difference(rule.from.mods)),
                key: to.key,
            }),
            Action::Place(place) => Action::Place(place),
        };
        self.held.insert(key, action);
        Some(action)
    }

    pub fn key_repeat(&self, key: KeyCode) -> Option<Action> {
        self.held.get(&key).copied()
    }

    pub fn key_up(&mut self, key: KeyCode) -> Option<Action> {
        self.held.remove(&key)
    }
}

/// A place has no output to carry extra modifiers, so a place rule matches only
/// its exact modifiers and leaves shortcuts like opt+shift+left alone.
fn matches(rule: &Rule, pressed: Modifiers) -> bool {
    match rule.action {
        Action::Send(_) => pressed.contains(rule.from.mods),
        Action::Place(_) => pressed == rule.from.mods,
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
    use crate::place::Place;
    use std::cell::Cell;

    fn combo(s: &str) -> Combo {
        s.parse().unwrap()
    }

    fn key(s: &str) -> KeyCode {
        combo(s).key
    }

    fn send(s: &str) -> Option<Action> {
        Some(Action::Send(combo(s)))
    }

    fn rule(from: &str, to: &str) -> Rule {
        Rule {
            from: combo(from),
            action: Action::Send(combo(to)),
            apps: Apps::Any,
        }
    }

    fn place_rule(from: &str, place: Place) -> Rule {
        Rule {
            from: combo(from),
            action: Action::Place(place),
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

    fn down(remapper: &mut Remapper, pressed: &str) -> Option<Action> {
        let pressed = combo(pressed);
        remapper.key_down(pressed.key, pressed.mods, no_app)
    }

    fn down_in(remapper: &mut Remapper, pressed: &str, app: Option<&str>) -> Option<Action> {
        let pressed = combo(pressed);
        remapper.key_down(pressed.key, pressed.mods, || app.map(str::to_owned))
    }

    #[test]
    fn exact_match_remaps() {
        let mut r = Remapper::new(vec![rule("ctrl+h", "backspace")]);
        assert_eq!(down(&mut r, "ctrl+h"), send("backspace"));
    }

    #[test]
    fn extra_held_modifiers_pass_through() {
        let mut r = Remapper::new(vec![rule("escape", "tab"), rule("ctrl+h", "backspace")]);
        assert_eq!(down(&mut r, "shift+escape"), send("shift+tab"));
        assert_eq!(down(&mut r, "opt+ctrl+h"), send("opt+backspace"));
    }

    #[test]
    fn target_modifiers_combine_with_passthrough_modifiers() {
        let mut r = Remapper::new(vec![rule("ctrl+j", "cmd+down")]);
        assert_eq!(down(&mut r, "shift+ctrl+j"), send("cmd+shift+down"));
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
        assert_eq!(down(&mut r, "ctrl+h"), send("backspace"));
        r.key_up(key("h"));
        assert_eq!(down(&mut r, "shift+h"), send("shift+left"));
    }

    #[test]
    fn tie_goes_to_the_first_rule_in_the_file() {
        let mut r = Remapper::new(vec![
            rule("ctrl+h", "backspace"),
            rule("opt+h", "left"),
            rule("ctrl+h", "right"),
        ]);
        assert_eq!(down(&mut r, "ctrl+h"), send("backspace"));
        r.key_up(key("h"));
        assert_eq!(down(&mut r, "opt+ctrl+h"), send("opt+backspace"));
    }

    #[test]
    fn only_needs_a_listed_frontmost_app() {
        let only = with_apps(
            rule("ctrl+h", "backspace"),
            Apps::Only(ids(&["com.a", "com.b"])),
        );
        let mut r = Remapper::new(vec![only]);
        assert_eq!(down_in(&mut r, "ctrl+h", Some("com.b")), send("backspace"));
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
            send("backspace")
        );
        r.key_up(key("h"));
        assert_eq!(down_in(&mut r, "ctrl+h", None), send("backspace"));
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
            send("ctrl+left")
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
            send("down")
        );
        assert_eq!(calls.get(), 0);
        assert_eq!(r.key_down(key("k"), Modifiers::NONE, frontmost), None);
        assert_eq!(calls.get(), 0);

        assert_eq!(
            r.key_down(key("h"), Modifiers::CTRL, frontmost),
            send("ctrl+left")
        );
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn swapped_keys_do_not_chain() {
        let mut r = Remapper::new(vec![rule("escape", "tab"), rule("tab", "escape")]);
        assert_eq!(down(&mut r, "escape"), send("tab"));
        assert_eq!(down(&mut r, "tab"), send("escape"));
        assert_eq!(r.key_up(key("escape")), send("tab"));
        assert_eq!(r.key_up(key("tab")), send("escape"));
    }

    #[test]
    fn key_up_sends_the_stored_combo_after_modifiers_are_released() {
        let mut r = Remapper::new(vec![rule("ctrl+h", "backspace")]);
        assert_eq!(down(&mut r, "shift+ctrl+h"), send("shift+backspace"));
        assert_eq!(r.key_up(key("h")), send("shift+backspace"));
        assert_eq!(r.key_up(key("h")), None);
    }

    #[test]
    fn autorepeat_repeats_the_remapped_combo() {
        let mut r = Remapper::new(vec![rule("ctrl+h", "backspace")]);
        assert_eq!(down(&mut r, "shift+ctrl+h"), send("shift+backspace"));
        assert_eq!(r.key_repeat(key("h")), send("shift+backspace"));
        assert_eq!(r.key_repeat(key("h")), send("shift+backspace"));
        assert_eq!(r.key_up(key("h")), send("shift+backspace"));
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
        assert_eq!(down(&mut r, "shift+ctrl+h"), send("shift+backspace"));
        assert_eq!(down(&mut r, "ctrl+h"), send("backspace"));
        assert_eq!(r.key_repeat(key("h")), send("backspace"));
        assert_eq!(down(&mut r, "h"), None);
        assert_eq!(r.key_repeat(key("h")), None);
        assert_eq!(r.key_up(key("h")), None);
    }

    #[test]
    fn set_rules_applies_to_new_presses_and_keeps_held_keys() {
        let mut r = Remapper::new(vec![rule("escape", "tab")]);
        assert_eq!(down(&mut r, "escape"), send("tab"));
        r.set_rules(vec![rule("ctrl+h", "backspace")]);
        assert_eq!(r.key_repeat(key("escape")), send("tab"));
        assert_eq!(r.key_up(key("escape")), send("tab"));
        assert_eq!(down(&mut r, "escape"), None);
        assert_eq!(down(&mut r, "ctrl+h"), send("backspace"));
    }

    #[test]
    fn place_rule_needs_its_exact_modifiers() {
        let mut r = Remapper::new(vec![place_rule("opt+left", Place::Left)]);
        assert_eq!(down(&mut r, "opt+left"), Some(Action::Place(Place::Left)));
        r.key_up(key("left"));
        assert_eq!(down(&mut r, "left"), None);
        assert_eq!(down(&mut r, "opt+shift+left"), None);
        assert_eq!(down(&mut r, "cmd+opt+left"), None);
    }

    #[test]
    fn extra_modifiers_skip_a_place_rule_for_a_less_specific_send_rule() {
        let mut r = Remapper::new(vec![
            place_rule("opt+left", Place::Left),
            rule("left", "home"),
        ]);
        assert_eq!(down(&mut r, "opt+shift+left"), send("opt+shift+home"));
        r.key_up(key("left"));
        assert_eq!(down(&mut r, "opt+left"), Some(Action::Place(Place::Left)));
    }

    #[test]
    fn autorepeat_and_key_up_of_a_place_return_the_held_place() {
        let mut r = Remapper::new(vec![place_rule("opt+return", Place::Fill)]);
        let fill = Some(Action::Place(Place::Fill));
        assert_eq!(down(&mut r, "opt+return"), fill);
        assert_eq!(r.key_repeat(key("return")), fill);
        assert_eq!(r.key_repeat(key("return")), fill);
        assert_eq!(r.key_up(key("return")), fill);
        assert_eq!(r.key_up(key("return")), None);
    }
}
