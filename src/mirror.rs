//! Machine-owned layout documents and this screen's private view.
use crate::{
    layout::{Content, Kind, Node},
    model::{Agent, Model, Recent, Space, Tab},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Document {
    #[serde(default)]
    pub spaces: Vec<SharedSpace>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SharedSpace {
    id: String,
    name: String,
    folder: String,
    tabs: Vec<SharedTab>,
    /// Fields this build doesn't read, kept so a newer build's survive this one's write.
    #[serde(flatten)]
    rest: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct SharedTab {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default = "empty_root")]
    root: Node,
    /// Fields this build doesn't read, kept so a newer build's survive this one's write.
    #[serde(flatten)]
    rest: serde_json::Map<String, serde_json::Value>,
}

fn empty_root() -> Node {
    Node::container("", crate::layout::Axis::Row, vec![])
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct View {
    active: Option<String>,
    spaces: BTreeMap<String, Option<String>>,
    tabs: BTreeMap<String, TabView>,
    recent: Vec<Recent>,
    attention: BTreeMap<String, Seen>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct TabView {
    focused: Option<String>,
    before: Vec<String>,
    zoomed: Option<String>,
    settled: Option<u64>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Seen {
    word: Option<String>,
    seen: bool,
}

pub fn qualify(id: &str, machine: Option<&str>) -> String {
    machine.map_or_else(|| id.to_owned(), |m| format!("{m}/{id}"))
}

pub fn local<'a>(id: &'a str, machine: Option<&str>) -> &'a str {
    machine.and_then(|m| id.strip_prefix(m).and_then(|s| s.strip_prefix('/'))).unwrap_or(id)
}

fn map_node(node: &mut Node, map: &impl Fn(&str) -> String) {
    node.id = map(&node.id);
    match &mut node.kind {
        Kind::Block { content: Content::Terminal { terminal } } => *terminal = map(terminal),
        Kind::Stack { active: Some(active), .. } => *active = map(active),
        _ => {}
    }
    for float in &mut node.floating {
        float.id = map(&float.id);
        if let Content::Terminal { terminal } = &mut float.content {
            *terminal = map(terminal);
        }
    }
    if let Some(children) = node.children_mut() {
        for child in children {
            map_node(child, map);
        }
    }
}

impl Document {
    pub fn capture(model: &Model, machine: Option<&str>) -> Self {
        let map = |s: &str| local(s, machine).to_owned();
        Self {
            spaces: model
                .spaces
                .iter()
                .filter(|s| s.machine.as_deref() == machine)
                .map(|s| SharedSpace {
                    id: map(&s.id),
                    name: s.name.clone(),
                    folder: s.folder.clone(),
                    tabs: s
                        .tabs
                        .iter()
                        .map(|t| {
                            let mut root = t.root.clone();
                            map_node(&mut root, &map);
                            SharedTab { id: map(&t.id), name: t.name.clone(), root, rest: t.rest.clone() }
                        })
                        .collect(),
                    rest: s.rest.clone(),
                })
                .collect(),
        }
    }

    pub fn replace(&self, model: &mut Model, machine: Option<&str>) {
        let view = View::capture(model);
        let at = model.spaces.iter().position(|s| s.machine.as_deref() == machine).unwrap_or(model.spaces.len());
        model.spaces.retain(|s| s.machine.as_deref() != machine);
        let map = |s: &str| qualify(s, machine);
        let spaces = self.spaces.iter().map(|s| Space {
            id: map(&s.id),
            name: s.name.clone(),
            folder: s.folder.clone(),
            machine: machine.map(str::to_owned),
            active: None,
            tabs: s
                .tabs
                .iter()
                .map(|t| {
                    let mut root = t.root.clone();
                    map_node(&mut root, &map);
                    Tab { id: map(&t.id), name: t.name.clone(), root, focused: None, before: vec![], zoomed: None, settled: None, rest: t.rest.clone() }
                })
                .collect(),
            rest: s.rest.clone(),
        });
        model.spaces.splice(at..at, spaces);
        model.order_spaces();
        view.apply(model);
    }
}

fn is_default_seen(word: Option<&str>, seen: bool) -> bool {
    word.is_none() && seen
}

impl View {
    pub fn capture(model: &Model) -> Self {
        let placed: std::collections::HashSet<String> = model.all_addresses().into_iter().collect();
        Self {
            active: model.active.clone(),
            recent: model.recent.clone(),
            spaces: model.spaces.iter().map(|s| (s.id.clone(), s.active.clone())).collect(),
            tabs: model.tabs().map(|t| (t.id.clone(), TabView { focused: t.focused.clone(), before: t.before.clone(), zoomed: t.zoomed.clone(), settled: t.settled })).collect(),
            attention: model
                .agents
                .iter()
                .filter(|(a, s)| placed.contains(a.as_str()) && !is_default_seen(s.word.as_deref(), s.seen))
                .map(|(a, s)| (a.clone(), Seen { word: s.word.clone(), seen: s.seen }))
                .collect(),
        }
    }

    /// Restore saved choices when a machine's first document arrives, without
    /// resetting choices already made on other machines during startup.
    pub fn apply_machine(&self, model: &mut Model, machine: Option<&str>) {
        let mut merged = Self::capture(model);
        let placed: std::collections::HashSet<String> = model.all_addresses().into_iter().collect();
        for space in model.spaces.iter().filter(|s| s.machine.as_deref() == machine) {
            if let Some(active) = self.spaces.get(&space.id) {
                merged.spaces.insert(space.id.clone(), active.clone());
            }
            for tab in &space.tabs {
                if let Some(view) = self.tabs.get(&tab.id) {
                    merged.tabs.insert(tab.id.clone(), view.clone());
                }
            }
            if self.active.as_deref() == Some(&space.id) {
                merged.active = self.active.clone();
            }
        }
        for (address, seen) in &self.attention {
            if address.split_once('/').map(|(m, _)| m) == machine
                && placed.contains(address.as_str())
                && !is_default_seen(seen.word.as_deref(), seen.seen)
            {
                merged.attention.insert(address.clone(), seen.clone());
            }
        }
        if machine.is_none() {
            merged.recent = self.recent.clone();
        }
        merged.apply(model);
        for (address, seen) in &self.attention {
            if address.split_once('/').map(|(m, _)| m) == machine
                && placed.contains(address.as_str())
                && !is_default_seen(seen.word.as_deref(), seen.seen)
                && let Some(agent) = model.agents.get_mut(address)
                && agent.word == seen.word
            {
                agent.seen = seen.seen;
            }
        }
    }

    pub fn preserve_unloaded(&mut self, saved: &Self, loaded: impl Fn(Option<&str>) -> bool) {
        let unloaded = |id: &str| !loaded(id.split_once('/').map(|(m, _)| m));
        self.spaces.extend(saved.spaces.iter().filter(|(id, _)| unloaded(id)).map(|(id, v)| (id.clone(), v.clone())));
        self.tabs.extend(saved.tabs.iter().filter(|(id, _)| unloaded(id)).map(|(id, v)| (id.clone(), v.clone())));
        self.attention.extend(
            saved
                .attention
                .iter()
                .filter(|(id, v)| unloaded(id) && !is_default_seen(v.word.as_deref(), v.seen))
                .map(|(id, v)| (id.clone(), v.clone())),
        );
    }

    pub fn apply(&self, model: &mut Model) {
        for s in &mut model.spaces {
            s.active = self.spaces.get(&s.id).cloned().flatten().filter(|id| s.tab(id).is_some()).or_else(|| s.tabs.first().map(|t| t.id.clone()));
            for t in &mut s.tabs {
                if let Some(v) = self.tabs.get(&t.id) {
                    t.focused.clone_from(&v.focused);
                    t.zoomed = v
                        .zoomed
                        .as_ref()
                        .filter(|id| {
                            t.root.visible_pane_count() >= 2
                                && t.root.find(id).is_some_and(Node::is_pane)
                        })
                        .cloned();
                    t.before = v.before.iter().filter(|id| t.root.find(id).is_some()).cloned().collect();
                    t.settled = v.settled;
                }
                t.focused = t.focused_pane();
                if let Some(focused) = &t.focused {
                    t.root.activate_path(focused);
                }
            }
        }
        model.active = self.active.clone().filter(|id| model.space(id).is_some()).or_else(|| model.spaces.first().map(|s| s.id.clone()));
        model.recent = self.recent.clone();
        for (a, s) in &self.attention {
            if !is_default_seen(s.word.as_deref(), s.seen) {
                model.agents.entry(a.clone()).or_insert_with(|| Agent { word: s.word.clone(), seen: s.seen, ..Default::default() });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Axis;
    fn model() -> Model {
        let mut m = Model::default();
        m.add_space("s", "work", "/work", Tab::new("t", "task", "p", "t1"));
        m
    }

    fn pane_tabs_document(split: bool) -> Document {
        let mut slots = vec![serde_json::json!({
            "id": "g1", "type": "stack", "active": "p2", "children": [
                {"id": "p1", "type": "block", "content": {"terminal": "term-1"}},
                {"id": "p2", "type": "block", "content": {"terminal": "term-2"}}
            ]
        })];
        if split {
            slots.push(
                serde_json::json!({"id": "p3", "type": "block", "content": {"terminal": "term-3"}}),
            );
        }
        serde_json::from_value(serde_json::json!({"spaces": [{"id": "s", "tabs": [{
            "id": "t", "root": {"id": "t", "type": "row", "children": slots}
        }]}]}))
        .unwrap()
    }

    #[test]
    fn pane_tabs_round_trip_with_visible_default_focus_and_machine_local_ids() {
        for machine in [None, Some("box")] {
            let id = |value| qualify(value, machine);
            let document = pane_tabs_document(true);
            let mut original = Model::default();
            document.replace(&mut original, machine);
            let captured = Document::capture(&original, machine);
            assert_eq!(captured, document);

            let mut restored = Model::default();
            let persisted: Document =
                serde_json::from_str(&serde_json::to_string(&captured).unwrap()).unwrap();
            persisted.replace(&mut restored, machine);
            let c = restored.tab(&id("t")).unwrap();
            let group = c.root.find(&id("g1")).unwrap();
            let Kind::Stack {
                children,
                active,
                header: None,
            } = &group.kind
            else {
                panic!("expected a pane stack");
            };
            assert_eq!(children[0].id, id("p1"));
            assert_eq!(children[1].id, id("p2"));
            assert_eq!(active.as_ref(), Some(&id("p2")));
            assert_eq!(restored.address_of(&id("p1")), Some(id("term-1")));
            assert_eq!(restored.address_of(&id("p2")), Some(id("term-2")));
            assert_eq!(c.root.visible_blocks()[0].id, id("p2"));
            assert_eq!(c.focused, Some(id("p2")), "{machine:?}");
        }
    }

    #[test]
    fn pane_tabs_restore_focus_to_an_inactive_tab_and_zoom_only_with_two_slots() {
        for machine in [None, Some("box")] {
            let id = |value| qualify(value, machine);
            let mut original = Model::default();
            pane_tabs_document(true).replace(&mut original, machine);
            assert!(original.toggle_zoom(&id("p1")));
            let view: View =
                serde_json::from_str(&serde_json::to_string(&View::capture(&original)).unwrap())
                    .unwrap();

            for split in [true, false] {
                let mut restored = Model::default();
                // A different screen last selected p2 in the shared document.
                pane_tabs_document(split).replace(&mut restored, machine);
                view.apply_machine(&mut restored, machine);
                let c = restored.tab(&id("t")).unwrap();
                assert_eq!(c.zoomed, split.then(|| id("p1")), "{machine:?}");
                assert_eq!(c.focused, Some(id("p1")));
                assert_eq!(c.root.visible_blocks()[0].id, id("p1"));
            }
        }
    }
    #[test]
    fn focus_zoom_and_settle_are_private() {
        let mut m = model();
        m.split("p", Axis::Row, "p2", "t2");
        let before = Document::capture(&m, None);
        assert!(m.toggle_zoom("p"));
        m.settle("t", 12);
        assert_eq!(before, Document::capture(&m, None));
        let view = View::capture(&m);
        let mut other = Model::default();
        before.replace(&mut other, None);
        assert_eq!(other.tab("t").unwrap().zoomed, None);
        view.apply(&mut other);
        assert_eq!(other.tab("t").unwrap().zoomed.as_deref(), Some("p"));
        assert_eq!(other.tab("t").unwrap().settled, Some(12));
    }
    #[test]
    fn a_single_pane_does_not_restore_zoom() {
        let mut m = model();
        m.split("p", Axis::Row, "p2", "t2");
        assert!(m.toggle_zoom("p"));
        let saved = View::capture(&m);

        Document::capture(&model(), None).replace(&mut m, None);
        assert_eq!(m.tab("t").unwrap().zoomed, None);

        saved.apply_machine(&mut m, None);
        assert_eq!(m.tab("t").unwrap().zoomed, None);
    }
    #[test]
    fn remote_roundtrip_qualifies_only_identity_not_mod_props() {
        let mut m = model();
        m.split_with("p", Axis::Row, Node::block("mod", Content::Mod { name: "test".into(), props: serde_json::json!({"terminal":"t1"}) }));
        let doc = Document::capture(&m, None);
        doc.replace(&mut m, Some("mac"));
        assert_eq!(m.address_of("mac/p").as_deref(), Some("mac/t1"));
        assert_eq!(doc, Document::capture(&m, Some("mac")));
        assert!(m.space("s").is_some());
        assert!(m.space("mac/s").is_some());
    }
    #[test]
    fn replacement_preserves_valid_view_and_falls_back_when_deleted() {
        let mut m = model();
        m.split("p", Axis::Row, "p2", "t2");
        let doc = Document::capture(&m, None);
        m.focus_pane("p");
        doc.replace(&mut m, None);
        assert_eq!(m.focused_pane().as_deref(), Some("p"));
        let mut other = model();
        other.remove_space("s");
        Document::capture(&other, None).replace(&mut m, None);
        assert!(m.active_space().is_none());
    }

    #[test]
    fn an_empty_space_round_trips_in_a_machine_document() {
        let mut m = model();
        m.remove_tab("t");
        let doc = Document::capture(&m, None);
        let json = serde_json::to_value(&doc).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"spaces": [{"id": "s", "name": "work", "folder": "/work", "tabs": []}]})
        );

        let mut restored = Model::default();
        let decoded: Document = serde_json::from_value(json).unwrap();
        decoded.replace(&mut restored, None);
        assert_eq!(restored.active.as_deref(), Some("s"));
        let space = restored.active_space().unwrap();
        assert!(space.tabs.is_empty());
        assert!(space.active.is_none());
        assert_eq!(Document::capture(&restored, None), doc);
    }

    #[test]
    fn late_remote_load_restores_only_that_machines_view() {
        let mut m = model();
        Document::capture(&m, None).replace(&mut m, Some("mac"));
        m.split("mac/p", Axis::Row, "mac/p2", "mac/t2");
        assert!(m.toggle_zoom("mac/p"));
        m.active = Some("mac/s".into());
        let saved = View::capture(&m);
        let doc = Document::capture(&m, Some("mac"));
        m.spaces.retain(|s| s.machine.is_none());
        m.active = Some("s".into());
        m.tab_mut("t").unwrap().settled = Some(42);
        doc.replace(&mut m, Some("mac"));
        saved.apply_machine(&mut m, Some("mac"));
        assert_eq!(m.tab("t").unwrap().settled, Some(42));
        assert_eq!(m.tab("mac/t").unwrap().zoomed.as_deref(), Some("mac/p"));
        assert_eq!(m.active.as_deref(), Some("mac/s"));
    }
    #[test]
    fn seen_attention_survives_a_screen_restart_but_not_a_new_word() {
        let mut m = model();
        m.set_word("t1", Some("done".into()), None, false);
        m.agents.get_mut("t1").unwrap().seen = false;
        let saved = View::capture(&m);
        m.agents.clear();
        saved.apply_machine(&mut m, None);
        assert!(!m.agents["t1"].seen);
        m.set_word("t1", Some("working".into()), None, false);
        saved.apply_machine(&mut m, None);
        assert!(m.agents["t1"].seen);
    }
    /// A newer build may add fields to a space or tab (#718's `floating`): this
    /// build writes them back as they were, so a mixed-version machine keeps them.
    #[test]
    fn unknown_space_and_tab_fields_survive_a_read_and_write() {
        let text = serde_json::json!({"spaces":[{"id":"s","name":"work","folder":"/w","color":"teal","tabs":[{"id":"t","name":"","root":
            {"id":"t","type":"row","children":[{"id":"p","type":"block","content":{"terminal":"t1"}}]},
            "floating":[{"pane":{"id":"q","type":"block","content":{"terminal":"t2"}},"rect":[0.2,0.2,0.6,0.6]}]}]}]});
        let read: Document = serde_json::from_value(text.clone()).unwrap();
        for machine in [None, Some("mac")] {
            let mut m = Model::default();
            read.replace(&mut m, machine);
            let id = |s: &str| qualify(s, machine);
            m.split(&id("p"), Axis::Row, &id("p2"), &id("t3"));
            let written = serde_json::to_value(Document::capture(&m, machine)).unwrap();
            assert_eq!(written["spaces"][0]["color"], "teal", "{machine:?}");
            assert_eq!(written["spaces"][0]["tabs"][0]["floating"], text["spaces"][0]["tabs"][0]["floating"], "{machine:?}");
        }
        // Read and written alone: the same document.
        let mut m = Model::default();
        read.replace(&mut m, None);
        assert_eq!(serde_json::to_value(Document::capture(&m, None)).unwrap(), text);
        assert!(!serde_json::to_string(&Document::capture(&model(), None)).unwrap().contains("rest"), "nothing extra: no field");
    }

    #[test]
    fn shared_fields_can_be_omitted() {
        let doc: Document = serde_json::from_value(serde_json::json!({"spaces":[{"id":"s","tabs":[{"id":"t"}]}]})).unwrap();
        assert_eq!(doc.spaces[0].name, "");
        assert_eq!(doc.spaces[0].folder, "");
        assert_eq!(doc.spaces[0].tabs[0].name, "");
        assert!(doc.spaces[0].tabs[0].root.children().is_empty());
        assert_eq!(serde_json::from_value::<Document>(serde_json::json!({})).unwrap(), Document::default());
    }
    #[test]
    fn machine_blocks_are_deterministic_and_moves_stay_inside_them() {
        let doc = Document::capture(&model(), None);
        let mut m = Model::default();
        doc.replace(&mut m, Some("z"));
        doc.replace(&mut m, Some("a"));
        doc.replace(&mut m, None);
        assert_eq!(m.spaces.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["s", "a/s", "z/s"]);
        m.add_space("s2", "", "", Tab::new("t2", "", "p2", "t2"));
        m.order_spaces();
        assert!(m.move_space("s", usize::MAX));
        assert_eq!(m.spaces.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["s2", "s", "a/s", "z/s"]);
        assert!(m.move_space("z/s", 1));
        assert_eq!(m.spaces.last().unwrap().id, "z/s");
        doc.replace(&mut m, Some("a"));
        assert_eq!(m.spaces.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["s2", "s", "a/s", "z/s"]);
    }
    #[test]
    fn fresh_ids_are_not_a_per_screen_counter() {
        assert_ne!(Model::default().fresh_id("p"), Model::default().fresh_id("p"));
    }

    #[test]
    fn view_capture_and_restore_drop_dead_and_default_attention() {
        let mut m = model();
        m.set_word("t1", Some("working".into()), None, false);
        m.set_word("t1", Some("done".into()), None, false);
        m.agents.insert("t_default".into(), Agent { word: None, seen: true, ..Default::default() });
        m.agents.insert("dead_term".into(), Agent { word: Some("working".into()), seen: true, ..Default::default() });

        let captured = View::capture(&m);
        assert!(captured.attention.contains_key("t1"));
        assert!(!captured.attention.contains_key("t_default"));
        assert!(!captured.attention.contains_key("dead_term"));

        let mut legacy = captured.clone();
        legacy.attention.insert("dead_term".into(), Seen { word: Some("blocked".into()), seen: false });
        legacy.attention.insert("t_default_2".into(), Seen { word: None, seen: true });
        let mut restored = model();
        legacy.apply_machine(&mut restored, None);
        assert!(restored.agents.contains_key("t1"));
        assert!(!restored.agents["t1"].seen);
        assert!(!restored.agents.contains_key("dead_term"));
        assert!(!restored.agents.contains_key("t_default_2"));
    }

    #[test]
    fn preserve_unloaded_keeps_meaningful_attention_and_drops_default_noise() {
        let mut current = View::default();
        let mut saved = View::default();
        saved.attention.insert("mac/t1".into(), Seen { word: Some("done".into()), seen: false });
        saved.attention.insert("mac/t_noise".into(), Seen { word: None, seen: true });
        saved.attention.insert("t_local_noise".into(), Seen { word: None, seen: true });

        current.preserve_unloaded(&saved, |machine| machine.is_none());
        assert!(current.attention.contains_key("mac/t1"));
        assert!(!current.attention.contains_key("mac/t_noise"));
        assert!(!current.attention.contains_key("t_local_noise"));
    }
}
