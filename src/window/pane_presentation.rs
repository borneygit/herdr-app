//! Transient Pane Presentation: a pane shows its own terminal, a swapped-in
//! terminal, or an in-place view. Overrides live only in memory and are never
//! persisted by `mirror.rs`. The pane's own terminal stays attached in
//! `AppWindow.terms` beneath either override.

use crate::mods::Instance;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

/// Slot suffix for a terminal shown in place of a pane's own terminal.
const SWAP: &str = "#swap";
/// Slot suffix for a view mod shown in a terminal pane.
const VIEW: &str = "#view";
/// Mod shown by `pane.view` when entering a view without a specific mod.
pub(crate) const DEFAULT_PANE_VIEW_MOD: &str = "orbit-chat";

/// Returns the slot for a terminal swapped into `pane`.
pub(super) fn swap_slot(pane: &str) -> String {
    format!("{pane}{SWAP}")
}

/// Looks up the active terminal view for `pane`, preferring the swapped slot
/// and falling back to its own slot.
pub(crate) fn lookup_pane_terminal_view<V>(
    pane: &str,
    mut get: impl FnMut(&str) -> Option<V>,
) -> Option<V> {
    get(&swap_slot(pane)).or_else(|| get(pane))
}

/// Returns the slot for a mod presented in place of the terminal.
pub(super) fn view_slot(pane: &str) -> String {
    format!("{pane}{VIEW}")
}

/// Removes one view suffix, or returns the plain slot unchanged.
pub(super) fn pane_id_from_view_slot(slot: &str) -> &str {
    slot.strip_suffix(VIEW).unwrap_or(slot)
}

/// Removes one swap suffix, or returns the plain slot unchanged.
pub(super) fn pane_id_from_swap_slot(slot: &str) -> &str {
    slot.strip_suffix(SWAP).unwrap_or(slot)
}

/// Resolves the context menu's pane. The legacy menu strips all trailing
/// `#swap` suffixes, while [`pane_id_from_swap_slot`] strips only one.
pub(super) fn pane_id_from_menu_slot(slot: &str) -> &str {
    slot.trim_end_matches(SWAP)
}

/// Finds panes covered by the swapped terminals in the given slots.
pub(super) fn swap_covered_panes<'a>(slots: impl Iterator<Item = &'a str>) -> HashSet<&'a str> {
    slots.filter_map(|slot| slot.strip_suffix(SWAP)).collect()
}

enum PaneOverride {
    Swapped(String),
    View(Instance),
}

/// Stores at most one active override per pane. An absent entry presents the
/// pane's own terminal.
#[derive(Default)]
pub(super) struct PanePresentation {
    overrides: HashMap<String, PaneOverride>,
}

/// A successful `pane.view` transition and the information needed to apply focus.
pub(super) enum PaneViewOutcome {
    /// The pane presents a view mod.
    Shown {
        /// The pane targeted by the command.
        pane: String,
        /// Whether the mod can receive keyboard focus.
        focusable: bool,
    },
    /// The pane no longer presents a view mod. Any swap is preserved.
    Cleared {
        /// The pane targeted by the command.
        pane: String,
    },
}

impl PanePresentation {
    /// Validates and applies `pane.view`. Only a validated request to show a
    /// view calls `resolve_mod`, before any override changes. `None` from the
    /// resolver leaves the current presentation intact and returns an error.
    pub(super) fn apply_view_command(
        &mut self,
        args: &Value,
        focused_pane: impl FnOnce() -> Option<String>,
        has_pane: impl FnOnce(&str) -> bool,
        is_terminal_pane: impl FnOnce(&str) -> bool,
        resolve_mod: impl FnOnce(&str) -> Option<bool>,
    ) -> Result<PaneViewOutcome, String> {
        for arg in ["mode", "mod"] {
            if args
                .get(arg)
                .is_some_and(|value| !value.is_string() && !value.is_null())
            {
                return Err(format!("pane.view {arg} must be a string"));
            }
        }
        let pane = args
            .get("pane")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(focused_pane)
            .ok_or_else(|| "no pane to switch view".to_owned())?;
        if !has_pane(&pane) {
            return Err(format!("no pane {pane:?}"));
        }
        if !is_terminal_pane(&pane) {
            return Err("pane.view only applies to terminal panes".into());
        }
        let requested_mod = args
            .get("mod")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty());
        let show_view = match args.get("mode").and_then(Value::as_str) {
            Some("terminal") => false,
            Some("chat") => true,
            None => !self
                .view_name(&pane)
                .is_some_and(|current| requested_mod.is_none_or(|name| name == current)),
            Some(mode) => {
                return Err(format!(
                    "pane.view mode must be \"terminal\" or \"chat\", not {mode:?}"
                ));
            }
        };
        let props = match args.get("props") {
            None | Some(Value::Null) => json!({}),
            Some(value) if value.is_object() => value.clone(),
            Some(_) => return Err("pane.view props must be an object".into()),
        };
        if !show_view {
            if self.has_view(&pane) {
                self.overrides.remove(&pane);
            }
            return Ok(PaneViewOutcome::Cleared { pane });
        }
        let name = requested_mod.unwrap_or(DEFAULT_PANE_VIEW_MOD);
        let focusable = resolve_mod(name).ok_or_else(|| format!("no mod {name:?} in mods/"))?;
        self.overrides.insert(
            pane.clone(),
            PaneOverride::View(Instance {
                name: name.to_owned(),
                props,
                storage_props: None,
            }),
        );
        Ok(PaneViewOutcome::Shown { pane, focusable })
    }

    /// Presents a live terminal and returns the pane to focus. Terminals with
    /// a pane of their own are focused there. An absent or dead target clears
    /// the override and leaves focus to the caller.
    pub(super) fn show_terminal(
        &mut self,
        pane: &str,
        target: Option<&str>,
        has_terminal: impl FnOnce(&str) -> bool,
        pane_of: impl FnOnce(&str) -> Option<String>,
    ) -> Option<String> {
        match target.filter(|target| has_terminal(target)) {
            Some(target) => {
                if let Some(own) = pane_of(target) {
                    self.overrides.remove(pane);
                    Some(own)
                } else {
                    self.overrides
                        .insert(pane.to_owned(), PaneOverride::Swapped(target.to_owned()));
                    Some(pane.to_owned())
                }
            }
            None => {
                self.overrides.remove(pane);
                None
            }
        }
    }

    /// Restores the pane's own terminal if it currently presents a swap.
    pub(super) fn clear_swap(&mut self, pane: &str) {
        if self.swapped_terminal(pane).is_some() {
            self.overrides.remove(pane);
        }
    }

    /// Handles a terminal ending in a swapped slot. Returns whether the slot
    /// denotes a swap, even if its override has already been cleared.
    pub(super) fn close_swap_slot(&mut self, slot: &str) -> bool {
        let Some(pane) = slot.strip_suffix(SWAP) else {
            return false;
        };
        self.clear_swap(pane);
        true
    }

    /// Removes overrides for vanished panes and swaps to dead terminals.
    pub(super) fn reconcile(
        &mut self,
        has_pane: impl Fn(&str) -> bool,
        has_terminal: impl Fn(&str) -> bool,
    ) {
        self.overrides.retain(|pane, presentation| {
            has_pane(pane)
                && match presentation {
                    PaneOverride::Swapped(target) => has_terminal(target),
                    PaneOverride::View(_) => true,
                }
        });
    }

    /// Finds panes covered by rendered swaps or an in-place view.
    pub(super) fn covered_panes<'a>(
        &'a self,
        slots: impl Iterator<Item = &'a str>,
    ) -> HashSet<&'a str> {
        let mut covered = swap_covered_panes(slots);
        covered.extend(self.overrides.iter().filter_map(|(pane, presentation)| {
            matches!(presentation, PaneOverride::View(_)).then_some(pane.as_str())
        }));
        covered
    }

    fn view(&self, pane: &str) -> Option<&Instance> {
        match self.overrides.get(pane) {
            Some(PaneOverride::View(view)) => Some(view),
            _ => None,
        }
    }

    /// Returns whether a pane presents a view mod.
    pub(super) fn has_view(&self, pane: &str) -> bool {
        self.view(pane).is_some()
    }

    /// For terminal sizing, treats active-tab panes without a view as visible,
    /// including panes presenting a swap.
    pub(super) fn own_terminal_is_visible(&self, pane: &str, active_tab: bool) -> bool {
        active_tab && !self.has_view(pane)
    }

    /// Returns the active mod slot if a view covers the pane's terminal.
    pub(super) fn view_slot_for(&self, pane: &str) -> Option<String> {
        self.has_view(pane).then(|| view_slot(pane))
    }

    /// Builds the view's runtime instance with the current pane and terminal context.
    pub(super) fn view_instance(
        &self,
        pane: &str,
        terminal: Option<&str>,
    ) -> Option<(String, Instance)> {
        let mut view = self.view(pane)?.clone();
        if !view.props.is_object() {
            view.props = json!({});
        }
        view.props["pane"] = json!(pane);
        view.props["terminal"] = json!(terminal);
        Some((view_slot(pane), view))
    }

    /// Returns the terminal presented in a pane, or `None` when a view covers it.
    /// A swapped terminal that is not yet attached falls back to the original.
    pub(super) fn shown_terminal<T>(
        &self,
        pane: &str,
        terminal_at: impl Fn(&str) -> Option<T>,
    ) -> Option<T> {
        match self.overrides.get(pane) {
            Some(PaneOverride::View(_)) => None,
            Some(PaneOverride::Swapped(_)) => lookup_pane_terminal_view(pane, terminal_at),
            None => terminal_at(pane),
        }
    }

    /// Returns the address of the swapped terminal for the per-pane `shown` field.
    pub(super) fn swapped_terminal(&self, pane: &str) -> Option<&str> {
        match self.overrides.get(pane) {
            Some(PaneOverride::Swapped(target)) => Some(target),
            _ => None,
        }
    }

    /// Returns the active mod name for the per-pane `view` field.
    pub(super) fn view_name(&self, pane: &str) -> Option<&str> {
        self.view(pane).map(|view| view.name.as_str())
    }

    /// Builds the `pane_views` status object from panes currently presenting a mod.
    pub(super) fn view_status(&self) -> Map<String, Value> {
        self.overrides
            .iter()
            .filter_map(|(pane, presentation)| match presentation {
                PaneOverride::View(view) => Some((pane.clone(), json!(view.name))),
                PaneOverride::Swapped(_) => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change_view(presentation: &mut PanePresentation, args: Value) -> Result<(), String> {
        presentation
            .apply_view_command(
                &args,
                || Some("pane-1".into()),
                |pane| pane != "missing-pane",
                |pane| pane != "mod-pane",
                |name| (name != "missing-mod").then_some(true),
            )
            .map(|_| ())
    }

    #[test]
    fn pane_presentation_slots_round_trip() {
        let pane = "pane-1";
        assert_eq!(view_slot(pane), "pane-1#view");
        assert_eq!(swap_slot(pane), "pane-1#swap");
        assert_eq!(pane_id_from_view_slot(&view_slot(pane)), pane);
        assert_eq!(pane_id_from_swap_slot(&swap_slot(pane)), pane);
        assert_eq!(pane_id_from_view_slot(pane), pane);
        assert_eq!(pane_id_from_swap_slot(pane), pane);
        assert_eq!(pane_id_from_view_slot("pane-1#swap"), "pane-1#swap");
        assert_eq!(pane_id_from_swap_slot("pane-1#view"), "pane-1#view");
        assert_eq!(pane_id_from_swap_slot("pane-1#swap#swap"), "pane-1#swap");
        assert_eq!(pane_id_from_menu_slot("pane-1#swap#swap"), pane);
    }

    #[test]
    fn lookup_pane_terminal_view_prefers_swap_and_falls_back_to_own_slot() {
        let pane = "pane-1";
        let view = lookup_pane_terminal_view(pane, |slot| match slot {
            "pane-1#swap" => Some("swapped"),
            _ => panic!("successful swapped terminal lookup must not fall back"),
        });
        assert_eq!(view, Some("swapped"));
        assert_eq!(
            lookup_pane_terminal_view(pane, |slot| (slot == "pane-1").then_some("own")),
            Some("own")
        );
        assert_eq!(lookup_pane_terminal_view::<&str>(pane, |_| None), None);
    }

    #[test]
    fn pane_view_toggle_uses_the_current_mod_or_default() {
        let mut presentation = PanePresentation::default();
        change_view(&mut presentation, json!({})).unwrap();
        assert_eq!(presentation.view_name("pane-1"), Some("orbit-chat"));

        change_view(&mut presentation, json!({"mode": null, "mod": "custom"})).unwrap();
        assert_eq!(presentation.view_name("pane-1"), Some("custom"));
        change_view(&mut presentation, json!({"mod": "custom"})).unwrap();
        assert_eq!(presentation.view_name("pane-1"), None);

        for toggle in [json!({}), json!({"mod": ""}), json!({"mod": null})] {
            change_view(&mut presentation, json!({"mode": "chat", "mod": ""})).unwrap();
            assert_eq!(presentation.view_name("pane-1"), Some("orbit-chat"));
            change_view(&mut presentation, toggle).unwrap();
            assert_eq!(presentation.view_name("pane-1"), None);
        }

        for _ in 0..2 {
            change_view(&mut presentation, json!({"mode": "chat", "mod": "custom"})).unwrap();
            assert_eq!(presentation.view_name("pane-1"), Some("custom"));
        }
        change_view(
            &mut presentation,
            json!({"mode": "terminal", "mod": "missing-mod"}),
        )
        .unwrap();
        assert_eq!(presentation.view_name("pane-1"), None);
    }

    #[test]
    fn pane_view_command_resolves_the_mod_before_replacing_the_swap() {
        let mut presentation = PanePresentation::default();
        let pane = "pane-1";
        let target = Some("sub-terminal");
        presentation.show_terminal(pane, target, |_| true, |_| None);
        let args = json!({"pane": pane, "mode": "chat", "mod": "custom"});

        let missing = presentation.apply_view_command(
            &args,
            || None,
            |_| true,
            |_| true,
            |name| {
                assert_eq!(name, "custom");
                None
            },
        );
        assert_eq!(missing.err().as_deref(), Some("no mod \"custom\" in mods/"));
        assert_eq!(presentation.swapped_terminal(pane), target);

        let shown =
            presentation.apply_view_command(&args, || None, |_| true, |_| true, |_| Some(false));
        assert!(
            matches!(shown, Ok(PaneViewOutcome::Shown { pane: id, focusable: false }) if id == pane)
        );
        assert_eq!(presentation.swapped_terminal(pane), None);
        assert_eq!(presentation.view_name(pane), Some("custom"));

        let cleared = presentation.apply_view_command(
            &json!({"pane": pane}),
            || None,
            |_| true,
            |_| true,
            |_| panic!("clearing a view must not look up a mod"),
        );
        assert!(matches!(cleared, Ok(PaneViewOutcome::Cleared { pane: id }) if id == pane));
        assert!(!presentation.has_view(pane));
    }

    #[test]
    fn pane_view_validation_preserves_error_order_and_presentation() {
        let mut presentation = PanePresentation::default();
        change_view(&mut presentation, json!({"mode": "chat"})).unwrap();
        for (args, error) in [
            (
                json!({"mode": 1, "mod": false, "pane": "missing-pane"}),
                "pane.view mode must be a string",
            ),
            (
                json!({"mod": false, "pane": "missing-pane"}),
                "pane.view mod must be a string",
            ),
            (
                json!({"mode": "invalid", "pane": "missing-pane"}),
                "no pane \"missing-pane\"",
            ),
            (
                json!({"mode": "invalid", "pane": "mod-pane"}),
                "pane.view only applies to terminal panes",
            ),
            (
                json!({"mode": "invalid", "props": []}),
                "pane.view mode must be \"terminal\" or \"chat\", not \"invalid\"",
            ),
            (
                json!({"mode": "terminal", "props": []}),
                "pane.view props must be an object",
            ),
            (
                json!({"mod": "missing-mod", "props": 1}),
                "pane.view props must be an object",
            ),
            (
                json!({"mod": "missing-mod"}),
                "no mod \"missing-mod\" in mods/",
            ),
        ] {
            assert_eq!(change_view(&mut presentation, args), Err(error.into()));
            assert_eq!(presentation.view_name("pane-1"), Some("orbit-chat"));
        }
        let error = presentation.apply_view_command(
            &json!({}),
            || None,
            |_| true,
            |_| true,
            |_| panic!("an invalid pane.view request must not look up a mod"),
        );
        assert_eq!(error.err().as_deref(), Some("no pane to switch view"));
    }

    #[test]
    fn pane_view_instances_keep_props_and_use_live_pane_context() {
        let mut presentation = PanePresentation::default();
        change_view(
            &mut presentation,
            json!({"pane": "pane-2", "props": {
                "pane": "wrong", "terminal": "old", "tag": "kept"
            }}),
        )
        .unwrap();
        let (slot, view) = presentation.view_instance("pane-2", Some("live")).unwrap();
        assert_eq!(slot, "pane-2#view");
        assert_eq!(view.name, "orbit-chat");
        assert_eq!(
            view.props,
            json!({"pane": "pane-2", "terminal": "live", "tag": "kept"})
        );
        assert_eq!(view.storage_props, None);
        assert_eq!(
            presentation.view_instance("pane-2", None).unwrap().1.props["terminal"],
            Value::Null
        );

        change_view(&mut presentation, json!({"pane": 42, "props": null})).unwrap();
        assert_eq!(
            presentation.view_instance("pane-1", None).unwrap().1.props,
            json!({"pane": "pane-1", "terminal": null})
        );
    }

    #[test]
    fn pane_view_instance_replaces_non_object_props_with_pane_context() {
        let mut presentation = PanePresentation::default();
        presentation.overrides.insert(
            "pane-1".into(),
            PaneOverride::View(Instance {
                name: "custom".into(),
                props: json!(["not an object"]),
                storage_props: None,
            }),
        );

        let (_, view) = presentation.view_instance("pane-1", Some("live")).unwrap();
        assert_eq!(view.props, json!({"pane": "pane-1", "terminal": "live"}));
    }

    #[test]
    fn terminal_show_and_pane_view_present_only_one_content_source() {
        let mut presentation = PanePresentation::default();
        let pane = "pane-1";
        let target = Some("sub-terminal");
        let terminal_at = |slot: &str| match slot {
            "pane-1" => Some("original"),
            "pane-1#swap" => Some("sub-terminal"),
            _ => None,
        };
        assert_eq!(
            presentation.shown_terminal(pane, terminal_at),
            Some("original")
        );

        assert_eq!(
            presentation
                .show_terminal(pane, target, |_| true, |_| None)
                .as_deref(),
            Some(pane)
        );
        change_view(&mut presentation, json!({"mode": "terminal"})).unwrap();
        assert_eq!(presentation.shown_terminal(pane, terminal_at), target);
        assert_eq!(
            presentation.shown_terminal(pane, |slot| (slot == pane).then_some("original")),
            Some("original")
        );

        change_view(&mut presentation, json!({"mode": "chat"})).unwrap();
        assert_eq!(presentation.shown_terminal(pane, terminal_at), None);
        assert_eq!(presentation.swapped_terminal(pane), None);
        presentation.clear_swap(pane);
        assert!(presentation.close_swap_slot(&swap_slot(pane)));
        assert!(presentation.has_view(pane));

        presentation.show_terminal(pane, target, |_| true, |_| None);
        assert!(!presentation.has_view(pane));
        assert_eq!(
            presentation.show_terminal(pane, Some("owned"), |_| true, |_| Some("pane-2".into())),
            Some("pane-2".into())
        );
        assert_eq!(
            presentation.shown_terminal(pane, terminal_at),
            Some("original")
        );

        presentation.show_terminal(pane, target, |_| true, |_| None);
        assert!(!presentation.close_swap_slot(pane));
        assert!(presentation.close_swap_slot(&swap_slot(pane)));
        assert_eq!(presentation.swapped_terminal(pane), None);

        for target in [None, Some("dead")] {
            presentation.show_terminal(pane, Some("live"), |_| true, |_| None);
            assert_eq!(
                presentation.show_terminal(pane, target, |_| false, |_| None),
                None
            );
            assert_eq!(
                presentation.shown_terminal(pane, terminal_at),
                Some("original")
            );
        }
        change_view(&mut presentation, json!({"mode": "chat"})).unwrap();
        presentation.show_terminal(pane, None, |_| true, |_| None);
        assert_eq!(
            presentation.shown_terminal(pane, terminal_at),
            Some("original")
        );
    }

    #[test]
    fn reconciliation_prunes_stale_panes_and_dead_swapped_terminals() {
        let mut presentation = PanePresentation::default();
        for pane in ["closed-view", "live-view"] {
            change_view(&mut presentation, json!({"pane": pane})).unwrap();
        }
        for (pane, terminal) in [
            ("closed-swap", "live"),
            ("dead-swap", "dead"),
            ("live-swap", "live"),
        ] {
            presentation.show_terminal(pane, Some(terminal), |_| true, |_| None);
        }
        presentation.reconcile(
            |pane| !pane.starts_with("closed-"),
            |terminal| terminal == "live",
        );
        assert_eq!(
            json!(presentation.view_status()),
            json!({"live-view": "orbit-chat"})
        );
        assert_eq!(presentation.swapped_terminal("closed-swap"), None);
        assert_eq!(presentation.swapped_terminal("dead-swap"), None);
        assert_eq!(presentation.swapped_terminal("live-swap"), Some("live"));
    }

    #[test]
    fn covered_panes_sizing_and_status_keep_their_own_policies() {
        let mut presentation = PanePresentation::default();
        change_view(
            &mut presentation,
            json!({"pane": "viewed", "mod": "custom"}),
        )
        .unwrap();
        for pane in ["shown-swap", "hidden-swap"] {
            presentation.show_terminal(pane, Some("sub-terminal"), |_| true, |_| None);
        }
        let slots = [
            "viewed",
            "shown-swap",
            "shown-swap#swap",
            "plain",
            "plain#view",
        ];
        assert_eq!(
            swap_covered_panes(slots.into_iter()),
            HashSet::from(["shown-swap"])
        );
        assert_eq!(
            presentation.covered_panes(slots.into_iter()),
            HashSet::from(["viewed", "shown-swap"])
        );
        assert!(!presentation.own_terminal_is_visible("viewed", true));
        assert!(presentation.own_terminal_is_visible("shown-swap", true));
        assert!(presentation.own_terminal_is_visible("plain", true));
        for pane in ["viewed", "hidden-swap", "plain"] {
            assert!(!presentation.own_terminal_is_visible(pane, false));
        }

        assert_eq!(
            json!(presentation.view_status()),
            json!({"viewed": "custom"})
        );
        for (pane, expected) in [
            ("viewed", json!({"view": "custom", "shown": null})),
            ("shown-swap", json!({"view": null, "shown": "sub-terminal"})),
            ("plain", json!({"view": null, "shown": null})),
        ] {
            assert_eq!(
                json!({"view": presentation.view_name(pane), "shown": presentation.swapped_terminal(pane)}),
                expected
            );
        }
    }
}
