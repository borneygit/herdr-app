//! Counts model attention and arbitrates the app's badge ownership with mods.

use super::AppWindow;
use crate::model::Model;
use std::collections::HashSet;

pub(super) fn dock_badge_label(model: &Model, enabled: bool) -> Option<String> {
    if !enabled {
        return None;
    }
    let addresses: HashSet<_> = model.all_addresses().into_iter().collect();
    let count = addresses
        .iter()
        .filter(|address| matches!(model.status(address), Some("blocked" | "done")))
        .count();
    (count > 0).then(|| count.to_string())
}

#[derive(Default)]
pub(super) struct DockBadge {
    owned: bool,
    #[cfg(test)]
    pub(super) shown: Option<String>,
}

impl DockBadge {
    pub(super) fn sync(&mut self, model: &Model, enabled: bool) {
        if !enabled {
            if self.owned {
                self.owned = false;
                self.put(None);
            }
            return;
        }
        self.owned = true;
        self.put(dock_badge_label(model, true).as_deref());
    }

    pub(super) fn apply_mod(&mut self, text: Option<String>) {
        if !self.owned {
            self.put(text.as_deref());
        }
    }

    fn put(&mut self, text: Option<&str>) {
        crate::badge::set(text);
        #[cfg(test)]
        {
            self.shown = text
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned);
        }
    }
}

impl AppWindow {
    pub(super) fn sync_dock_badge(&mut self) {
        self.dock_badge.sync(&self.model, self.person.dock_badge);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Agent, Model, Tab};

    fn add_agent(model: &mut Model, address: &str, word: Option<&str>, seen: bool) {
        let tab = Tab::new(address, "", address, address);
        model.add_space(address, address, "/", tab);
        model.agents.insert(
            address.into(),
            Agent {
                word: word.map(str::to_owned),
                seen,
                ..Default::default()
            },
        );
    }

    #[test]
    fn dock_badge_counts_attention_in_kept_panes() {
        let mut model = Model::default();
        for (address, word, seen, expected) in [
            ("blocked", Some("blocked"), true, "1"),
            ("error", Some("error"), true, "2"),
            ("done", Some("done"), false, "3"),
            ("idle-unseen", Some("idle"), false, "4"),
            ("idle-seen", Some("idle"), true, "4"),
            ("working", Some("working"), false, "4"),
            ("shell", None, false, "4"),
        ] {
            add_agent(&mut model, address, word, seen);
            assert_eq!(
                dock_badge_label(&model, true).as_deref(),
                Some(expected),
                "{address}"
            );
        }
        model.agents.insert(
            "child".into(),
            Agent {
                word: Some("blocked".into()),
                ..Default::default()
            },
        );
        assert_eq!(dock_badge_label(&model, true).as_deref(), Some("4"));
        add_agent(&mut model, "child", Some("blocked"), true);
        assert_eq!(dock_badge_label(&model, true).as_deref(), Some("5"));
        add_agent(&mut model, "remote/agent", Some("done"), false);
        model.spaces.last_mut().unwrap().machine = Some("remote".into());
        model.settle("remote/agent", 1);
        assert_eq!(dock_badge_label(&model, true).as_deref(), Some("6"));
        model.add_space(
            "duplicate",
            "duplicate",
            "/",
            Tab::new("duplicate", "", "duplicate", "blocked"),
        );
        assert_eq!(dock_badge_label(&model, true).as_deref(), Some("6"));
        assert_eq!(dock_badge_label(&model, false), None);
    }

    #[test]
    fn dock_badge_uses_shared_seen_turns_and_never_shows_zero() {
        let mut model = Model::default();
        assert_eq!(dock_badge_label(&model, true), None);
        add_agent(&mut model, "agent", Some("idle"), true);
        model.set_turn("agent", 2, Some(1));
        assert_eq!(dock_badge_label(&model, true).as_deref(), Some("1"));
        model.set_turn("agent", 2, Some(2));
        assert_eq!(dock_badge_label(&model, true), None);
        model.set_word("agent", Some("working".into()), None, false);
        assert_eq!(dock_badge_label(&model, true), None);
    }

    #[test]
    fn dock_badge_ownership_releases_and_reclaims_mod_badges() {
        let mut badge = DockBadge::default();
        let mut model = Model::default();
        badge.apply_mod(Some("  custom  ".into()));
        badge.sync(&model, false);
        assert!(!badge.owned);
        assert_eq!(badge.shown.as_deref(), Some("custom"));
        badge.apply_mod(Some(" \n\t ".into()));
        assert_eq!(badge.shown, None);
        badge.apply_mod(Some("custom".into()));
        badge.sync(&model, true);
        assert!(badge.owned);
        assert_eq!(badge.shown, None);
        add_agent(&mut model, "agent", Some("blocked"), true);
        badge.sync(&model, true);
        badge.apply_mod(None);
        badge.apply_mod(Some("override".into()));
        assert_eq!(badge.shown.as_deref(), Some("1"));
        badge.sync(&model, false);
        assert!(!badge.owned);
        assert_eq!(badge.shown, None);
        badge.apply_mod(Some("mod".into()));
        badge.sync(&model, false);
        assert_eq!(badge.shown.as_deref(), Some("mod"));
        badge.sync(&model, true);
        assert_eq!(badge.shown.as_deref(), Some("1"));
    }
}
