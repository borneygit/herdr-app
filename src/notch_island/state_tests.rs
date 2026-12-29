use super::*;
use crate::model::{Agent, Model, Tab};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::{Duration, Instant};

fn add_pane(
    model: &mut Model,
    space_id: &str,
    space_name: &str,
    tab_id: &str,
    tab_name: &str,
    pane_id: &str,
    addr: &str,
) {
    let tab = Tab::new(tab_id, tab_name, pane_id, addr);
    if model.space(space_id).is_some() {
        model.add_tab_unselected(space_id, tab);
    } else {
        model.add_space(space_id, space_name, &format!("/{space_id}"), tab);
    }
}

fn set_agent(
    model: &mut Model,
    addr: &str,
    word: Option<&str>,
    app: Option<&str>,
    seen: bool,
    seq: u64,
) {
    model.agents.insert(
        addr.to_owned(),
        Agent {
            word: word.map(str::to_owned),
            app: app.map(str::to_owned),
            seen,
            seq,
            ..Default::default()
        },
    );
}

#[test]
fn groups_managed_parents_and_live_subagents_and_excludes_shells_and_orphans() {
    let mut model = Model::default();
    let mut live: HashMap<String, Value> = HashMap::new();

    // Top-level idle parent kept active because a child is blocked (priority bubbles to Blocked).
    add_pane(&mut model, "s1", "Herdr", "t1", "core", "p1", "parent-idle");
    set_agent(
        &mut model,
        "parent-idle",
        Some("idle"),
        Some("claude-code"),
        true,
        1,
    );
    live.insert("parent-idle".into(), json!({ "name": "Main Claude" }));

    // Direct child sub-agent (working) and multi-hop grandchild sub-agent (blocked).
    set_agent(
        &mut model,
        "child-working",
        Some("working"),
        Some("codex"),
        true,
        2,
    );
    live.insert(
        "child-working".into(),
        json!({ "parent": "parent-idle", "name": "Worker 1" }),
    );

    set_agent(
        &mut model,
        "grandchild-blocked",
        Some("blocked"),
        Some("pi"),
        true,
        5,
    );
    live.insert(
        "grandchild-blocked".into(),
        json!({ "parent": "child-working", "name": "Sub Reviewer" }),
    );

    // Idle child should not appear in active children.
    set_agent(
        &mut model,
        "child-idle",
        Some("idle"),
        Some("codex"),
        true,
        9,
    );
    live.insert("child-idle".into(), json!({ "parent": "parent-idle" }));

    // Plain shell child under parent-idle must be excluded.
    live.insert(
        "child-shell".into(),
        json!({ "parent": "parent-idle", "name": "zsh" }),
    );

    // Second top-level parent (unseen done), plus plain shell pane in workspace.
    add_pane(&mut model, "s1", "Herdr", "t2", "ui", "p2", "parent-done");
    set_agent(
        &mut model,
        "parent-done",
        Some("done"),
        Some("codex"),
        false,
        3,
    );
    live.insert("parent-done".into(), json!({}));

    add_pane(
        &mut model,
        "s1",
        "Herdr",
        "t3",
        "shell",
        "p3",
        "plain-shell",
    );
    live.insert("plain-shell".into(), json!({ "name": "zsh" }));

    // Unmanaged orphan agent + its sub-agent outside workspace must be excluded.
    set_agent(
        &mut model,
        "orphan-blocked",
        Some("blocked"),
        Some("claude-code"),
        true,
        20,
    );
    live.insert("orphan-blocked".into(), json!({ "name": "Orphan" }));
    set_agent(
        &mut model,
        "orphan-child",
        Some("working"),
        Some("codex"),
        true,
        21,
    );
    live.insert("orphan-child".into(), json!({ "parent": "orphan-blocked" }));

    // Cyclic parent chain outside workspace must terminate safely without matching.
    set_agent(
        &mut model,
        "cycle-a",
        Some("blocked"),
        Some("codex"),
        true,
        22,
    );
    set_agent(
        &mut model,
        "cycle-b",
        Some("working"),
        Some("codex"),
        true,
        23,
    );
    live.insert("cycle-a".into(), json!({ "parent": "cycle-b" }));
    live.insert("cycle-b".into(), json!({ "parent": "cycle-a" }));

    let groups = collect_parent_groups(
        &model,
        &live,
        &HashMap::new(),
        &HashMap::new(),
        "/Users/test",
    );
    assert_eq!(groups.len(), 2);

    // Priority order: Blocked (parent-idle via grandchild) > Done (parent-done).
    assert_eq!(groups[0].parent.address, "parent-idle");
    assert_eq!(groups[0].parent.name, "core");
    assert!(groups[0].parent.tab_named);
    assert!(groups[0].parent.many_in_space);
    assert_eq!(groups[0].group_status, GroupStatus::Blocked);
    assert_eq!(groups[0].children.len(), 2);
    assert_eq!(groups[0].children[0].address, "grandchild-blocked");
    assert_eq!(
        groups[0].children[0].parent_address.as_deref(),
        Some("parent-idle")
    );
    assert_eq!(groups[0].children[0].name, "Sub Reviewer");
    assert_eq!(groups[0].children[0].space_name, "Herdr");
    assert_eq!(groups[0].children[0].tab_name, "core");
    assert!(groups[0].children[0].many_in_space);
    assert_eq!(groups[0].children[1].address, "child-working");

    assert_eq!(groups[1].parent.address, "parent-done");
    assert_eq!(groups[1].parent.name, "ui");
    assert!(groups[1].parent.tab_named);
    assert!(groups[1].parent.many_in_space);
    assert_eq!(groups[1].group_status, GroupStatus::Done);
    assert!(groups[1].children.is_empty());
}

fn entry(
    addr: &str,
    parent_addr: Option<&str>,
    app: Option<&str>,
    name: &str,
    status: AgentStatus,
    seq: u64,
) -> AgentEntry {
    AgentEntry {
        address: addr.to_owned(),
        parent_address: parent_addr.map(str::to_owned),
        app: app.map(str::to_owned),
        name: name.to_owned(),
        space_name: "Herdr".to_owned(),
        tab_name: "core".to_owned(),
        tab_named: true,
        many_in_space: false,
        status,
        seq,
    }
}

fn group(parent: AgentEntry, children: Vec<AgentEntry>) -> ParentGroup {
    ParentGroup::from_parts(parent, children).expect("active parent group")
}

#[test]
fn engine_peeks_on_background_blocked_and_unseen_done_and_expires() {
    let t0 = Instant::now();
    let mut engine = NotchIslandEngine::default();
    assert_eq!(engine.snapshot().phase, SurfacePhase::Hidden);

    // Pre-startup blocked and done items (allow_peek = false) stay Compact.
    let blocked_parent = group(
        entry(
            "p1",
            None,
            Some("claude-code"),
            "Claude",
            AgentStatus::Blocked,
            1,
        ),
        vec![],
    );
    let startup_done = group(
        entry("p0", None, Some("pi"), "Startup Pi", AgentStatus::Done, 1),
        vec![],
    );
    engine.sync(
        vec![blocked_parent.clone(), startup_done.clone()],
        true,
        false,
        false,
        t0,
    );
    assert_eq!(engine.snapshot().phase, SurfacePhase::Compact);
    assert_eq!(engine.snapshot().peek, None);

    // Foreground blocked/done stay Compact; background working stays Compact.
    let p_working = group(
        entry("p2", None, Some("codex"), "Codex", AgentStatus::Working, 2),
        vec![],
    );
    engine.sync(vec![p_working.clone()], true, false, true, t0);
    assert_eq!(engine.snapshot().phase, SurfacePhase::Compact);

    let p_fg_blocked = group(
        entry("p2", None, Some("codex"), "Codex", AgentStatus::Blocked, 3),
        vec![],
    );
    let p_fg_done = group(
        entry(
            "p5",
            None,
            Some("pi"),
            "Foreground Pi",
            AgentStatus::Done,
            3,
        ),
        vec![],
    );
    engine.sync(vec![p_fg_blocked.clone(), p_fg_done], true, true, true, t0);
    assert_eq!(engine.snapshot().phase, SurfacePhase::Compact);

    // Background newly unseen Done triggers Peeking with Done status and expires after 3.5s.
    let p_bg_done = group(
        entry("p2", None, Some("codex"), "Codex", AgentStatus::Done, 4),
        vec![],
    );
    engine.sync(vec![p_bg_done.clone()], true, false, true, t0);
    let snap = engine.snapshot();
    assert_eq!(snap.phase, SurfacePhase::Peeking);
    let done_peek = snap.peek.expect("done peek item");
    assert_eq!(done_peek.address, "p2");
    assert_eq!(done_peek.status, GroupStatus::Done);
    assert_eq!(engine.next_deadline(), Some(t0 + PEEK_DURATION));

    // At 3499ms still Peeking; at 3500ms collapses to Compact.
    engine.tick(t0 + Duration::from_millis(3499));
    assert_eq!(engine.snapshot().phase, SurfacePhase::Peeking);
    engine.tick(t0 + PEEK_DURATION);
    assert_eq!(engine.snapshot().phase, SurfacePhase::Compact);
    assert_eq!(engine.snapshot().peek, None);

    // Reading/marking Done as seen during an active Done peek collapses immediately (Hidden when empty).
    let p_done_again = group(
        entry("p6", None, Some("codex"), "Codex 6", AgentStatus::Done, 5),
        vec![],
    );
    engine.sync(vec![p_done_again], true, false, true, t0);
    assert_eq!(engine.snapshot().phase, SurfacePhase::Peeking);
    engine.sync(vec![], true, false, true, t0 + Duration::from_millis(200));
    assert_eq!(engine.snapshot().phase, SurfacePhase::Hidden);
    assert_eq!(engine.snapshot().peek, None);

    // Blocked preempts an active Done peek immediately; Done does not preempt an active Blocked peek.
    let p_done_3 = group(
        entry("p7", None, Some("codex"), "Codex 7", AgentStatus::Done, 6),
        vec![],
    );
    engine.sync(vec![p_done_3.clone()], true, false, true, t0);
    assert_eq!(
        engine.snapshot().peek.as_ref().unwrap().status,
        GroupStatus::Done
    );

    let p_child_blocked = group(
        entry(
            "p3",
            None,
            Some("claude-code"),
            "Lead Claude",
            AgentStatus::Working,
            7,
        ),
        vec![entry(
            "c1",
            Some("p3"),
            Some("pi"),
            "Worker Pi",
            AgentStatus::Blocked,
            8,
        )],
    );
    engine.sync(
        vec![p_done_3.clone(), p_child_blocked.clone()],
        true,
        false,
        true,
        t0 + Duration::from_millis(100),
    );
    let snap = engine.snapshot();
    assert_eq!(snap.phase, SurfacePhase::Peeking);
    let peek = snap.peek.expect("blocked peek item");
    assert_eq!(peek.address, "c1");
    assert_eq!(peek.status, GroupStatus::Blocked);
    assert_eq!(peek.parent_address.as_deref(), Some("p3"));
    assert_eq!(peek.parent_name.as_deref(), Some("Lead Claude"));

    // New Done arriving while already Peeking Blocked does NOT preempt the Blocked peek.
    let p_done_4 = group(
        entry("p8", None, Some("codex"), "Codex 8", AgentStatus::Done, 9),
        vec![],
    );
    engine.sync(
        vec![p_done_3, p_child_blocked.clone(), p_done_4],
        true,
        false,
        true,
        t0 + Duration::from_millis(200),
    );
    let peek = engine.snapshot().peek.expect("still peeking blocked");
    assert_eq!(peek.address, "c1");
    assert_eq!(peek.status, GroupStatus::Blocked);

    // Same-tick simultaneous Blocked + Done selects Blocked over Done even with lower seq.
    engine.tick(t0 + Duration::from_millis(100) + PEEK_DURATION);
    assert_eq!(engine.snapshot().phase, SurfacePhase::Compact);
    let sim_blocked = group(
        entry(
            "sb",
            None,
            Some("claude-code"),
            "Claude SB",
            AgentStatus::Blocked,
            10,
        ),
        vec![],
    );
    let sim_done = group(
        entry("sd", None, Some("codex"), "Codex SD", AgentStatus::Done, 99),
        vec![],
    );
    engine.sync(
        vec![sim_blocked, sim_done],
        true,
        false,
        true,
        t0 + Duration::from_secs(10),
    );
    let sim_peek = engine.snapshot().peek.expect("simultaneous peek");
    assert_eq!(sim_peek.address, "sb");
    assert_eq!(sim_peek.status, GroupStatus::Blocked);

    // Background newly blocked parent peeks, and collapses early if resolved.
    let p4_blocked = group(
        entry(
            "p4",
            None,
            Some("codex"),
            "Codex 4",
            AgentStatus::Blocked,
            100,
        ),
        vec![],
    );
    engine.sync(
        vec![p_child_blocked.clone(), p4_blocked],
        true,
        false,
        true,
        t0 + Duration::from_secs(15),
    );
    assert_eq!(engine.snapshot().phase, SurfacePhase::Peeking);
    assert_eq!(engine.snapshot().peek.as_ref().unwrap().address, "p4");

    // Resolving p4 collapses Peeking back to Compact immediately.
    engine.sync(
        vec![p_child_blocked],
        true,
        false,
        true,
        t0 + Duration::from_secs(16),
    );
    assert_eq!(engine.snapshot().phase, SurfacePhase::Compact);
    assert_eq!(engine.snapshot().peek, None);
}

#[test]
fn engine_hover_debounce_click_and_immediate_collapse() {
    let t0 = Instant::now();
    let mut engine = NotchIslandEngine::default();
    let g = group(
        entry(
            "p1",
            None,
            Some("claude-code"),
            "Claude",
            AgentStatus::Working,
            1,
        ),
        vec![],
    );

    // Hover on Hidden does nothing.
    engine.on_hover_enter(t0);
    assert_eq!(engine.snapshot().phase, SurfacePhase::Hidden);

    engine.sync(vec![g], true, true, true, t0);
    assert_eq!(engine.snapshot().phase, SurfacePhase::Compact);

    // 119ms stays Compact; leaving cancels; 120ms enters Expanded.
    engine.on_hover_enter(t0);
    assert_eq!(engine.next_deadline(), Some(t0 + HOVER_ENTER_DELAY));
    engine.tick(t0 + Duration::from_millis(119));
    assert_eq!(engine.snapshot().phase, SurfacePhase::Compact);
    engine.on_hover_leave(t0 + Duration::from_millis(119));
    engine.tick(t0 + HOVER_ENTER_DELAY);
    assert_eq!(engine.snapshot().phase, SurfacePhase::Compact);

    let t1 = t0 + Duration::from_millis(200);
    engine.on_hover_enter(t1);
    engine.tick(t1 + HOVER_ENTER_DELAY);
    assert_eq!(engine.snapshot().phase, SurfacePhase::Expanded);

    // Leave for 299ms stays Expanded, re-enter cancels leave, leave for 300ms collapses.
    let t2 = t1 + Duration::from_millis(500);
    engine.on_hover_leave(t2);
    engine.tick(t2 + Duration::from_millis(299));
    assert_eq!(engine.snapshot().phase, SurfacePhase::Expanded);
    engine.on_hover_enter(t2 + Duration::from_millis(299));
    engine.tick(t2 + HOVER_LEAVE_DELAY);
    assert_eq!(engine.snapshot().phase, SurfacePhase::Expanded);

    let t3 = t2 + Duration::from_millis(500);
    engine.on_hover_leave(t3);
    engine.tick(t3 + HOVER_LEAVE_DELAY);
    assert_eq!(engine.snapshot().phase, SurfacePhase::Compact);

    // ClickWings expands immediately (0ms) and stays Expanded idempotently if clicked after hover.
    engine.on_click_wings();
    assert_eq!(engine.snapshot().phase, SurfacePhase::Expanded);
    engine.on_click_wings();
    assert_eq!(engine.snapshot().phase, SurfacePhase::Expanded);
    engine.on_collapse_immediate();
    assert_eq!(engine.snapshot().phase, SurfacePhase::Compact);
}

#[test]
fn engine_setting_toggle_and_done_addresses_avoid_stale_peeks() {
    let t0 = Instant::now();
    let mut engine = NotchIslandEngine::default();
    let blocked = group(
        entry(
            "p1",
            None,
            Some("claude-code"),
            "Claude",
            AgentStatus::Blocked,
            1,
        ),
        vec![entry(
            "c1",
            Some("p1"),
            Some("codex"),
            "Sub",
            AgentStatus::Done,
            2,
        )],
    );
    let done_parent = group(
        entry("p2", None, Some("pi"), "Pi", AgentStatus::Done, 3),
        vec![],
    );

    // Disabled while agent becomes blocked -> Hidden, prev_peekable still recorded.
    engine.sync(
        vec![blocked.clone(), done_parent.clone()],
        false,
        false,
        true,
        t0,
    );
    let snap = engine.snapshot();
    assert_eq!(snap.phase, SurfacePhase::Hidden);
    assert_eq!(snap.active_parent_count, 0);
    assert!(snap.groups.is_empty());

    // Re-enabled -> Compact without popping a stale peek for p1.
    engine.sync(
        vec![blocked, done_parent],
        true,
        false,
        true,
        t0 + Duration::from_secs(1),
    );
    assert_eq!(engine.snapshot().phase, SurfacePhase::Compact);
    assert_eq!(engine.snapshot().active_parent_count, 2);
    assert_eq!(
        engine.done_addresses(),
        vec!["c1".to_owned(), "p2".to_owned()]
    );
}

#[test]
fn engine_hover_during_peek_pauses_expiry_and_expands() {
    let t0 = Instant::now();
    let mut engine = NotchIslandEngine::default();
    let blocked = group(
        entry(
            "p1",
            None,
            Some("claude-code"),
            "Claude",
            AgentStatus::Blocked,
            1,
        ),
        vec![],
    );

    engine.sync(vec![blocked], true, false, true, t0);
    assert_eq!(engine.snapshot().phase, SurfacePhase::Peeking);

    // Hover in near end of peek: expiry is paused while pointer is inside, expands at +120ms.
    let hover_at = t0 + Duration::from_millis(3450);
    engine.on_hover_enter(hover_at);
    assert_eq!(engine.next_deadline(), Some(hover_at + HOVER_ENTER_DELAY));
    engine.tick(t0 + PEEK_DURATION);
    assert_eq!(engine.snapshot().phase, SurfacePhase::Peeking);
    engine.tick(hover_at + HOVER_ENTER_DELAY);
    assert_eq!(engine.snapshot().phase, SurfacePhase::Expanded);
    assert_eq!(engine.snapshot().peek, None);
}

#[test]
fn collect_parent_groups_resolves_task_titles_never_agent_names_and_tracks_multiplicity() {
    use crate::layout::{Axis, Node};
    let mut model = Model::default();
    let mut live: HashMap<String, Value> = HashMap::new();
    let mut live_titles: HashMap<String, String> = HashMap::new();

    // Unnamed tab in space "aimcp" with live VT OSC title taking precedence over live["title"].
    add_pane(
        &mut model,
        "s-aimcp",
        "aimcp",
        "tab-aimcp",
        "",
        "p-aimcp",
        "a1",
    );
    set_agent(&mut model, "a1", Some("working"), Some("agy"), true, 1);
    live.insert("a1".into(), json!({ "title": "Stale live title" }));
    live_titles.insert(
        "a1".into(),
        "\u{280B} Antigravity - Fix island titles".into(),
    );

    // Unnamed tab in space "herdr-mods" with non-telling OSC title -> falls back to space_name, never "Antigravity".
    add_pane(
        &mut model,
        "s-mods",
        "herdr-mods",
        "tab-mods",
        "",
        "p-mods",
        "a2",
    );
    set_agent(
        &mut model,
        "a2",
        Some("working"),
        Some("antigravity"),
        true,
        2,
    );
    live.insert(
        "a2".into(),
        json!({ "name": "Antigravity", "title": "~/src/herdr-mods" }),
    );

    // Multi-agent shared named tab in space "herdr-app": each agent uses its own OSC title.
    let multi_tab = Tab {
        id: "tab-multi".into(),
        name: "Shared Tab".into(),
        root: Node::container(
            "tab-multi",
            Axis::Row,
            vec![
                crate::model::pane("pm1", "m1"),
                crate::model::pane("pm2", "m2"),
            ],
        ),
        focused: Some("pm1".into()),
        before: Vec::new(),
        zoomed: None,
        settled: None,
        rest: Default::default(),
    };
    model.add_space("s-app", "herdr-app", "/herdr-app", multi_tab);
    set_agent(
        &mut model,
        "m1",
        Some("working"),
        Some("claude-code"),
        true,
        3,
    );
    set_agent(&mut model, "m2", Some("done"), Some("codex"), false, 4);
    live_titles.insert("m1".into(), "\u{2733} Alpha task".into());
    live_titles.insert("m2".into(), "Beta task".into());

    // Sub-agents under m1: one with OSC title (live.name is agent identity), one with template only, one completely unnamed.
    set_agent(&mut model, "c-osc", Some("blocked"), Some("codex"), true, 5);
    set_agent(&mut model, "c-tpl", Some("working"), Some("pi"), true, 6);
    set_agent(&mut model, "c-none", Some("working"), Some("agy"), true, 7);
    live.insert("c-osc".into(), json!({ "parent": "m1", "name": "Codex" }));
    live_titles.insert("c-osc".into(), "Codex: Check diff".into());
    live.insert(
        "c-tpl".into(),
        json!({ "parent": "m1", "template": "reviewer" }),
    );
    live.insert(
        "c-none".into(),
        json!({ "parent": "m1", "name": "Antigravity", "title": "Antigravity" }),
    );

    let groups = collect_parent_groups(&model, &live, &live_titles, &HashMap::new(), "/Users/test");
    let by_addr: HashMap<&str, &ParentGroup> = groups
        .iter()
        .map(|g| (g.parent.address.as_str(), g))
        .collect();

    let g_aimcp = by_addr["a1"];
    assert_eq!(g_aimcp.parent.name, "Fix island titles");
    assert!(!g_aimcp.parent.tab_named);
    assert_eq!(g_aimcp.parent.tab_name, "1");
    assert!(!g_aimcp.parent.many_in_space);

    let g_mods = by_addr["a2"];
    assert_eq!(g_mods.parent.name, "herdr-mods");
    assert!(!g_mods.parent.tab_named);
    assert!(!g_mods.parent.many_in_space);

    let g_m1 = by_addr["m1"];
    assert_eq!(g_m1.parent.name, "Alpha task");
    assert!(g_m1.parent.tab_named);
    assert!(g_m1.parent.many_in_space);
    let children: HashMap<&str, &AgentEntry> = g_m1
        .children
        .iter()
        .map(|c| (c.address.as_str(), c))
        .collect();
    assert_eq!(children["c-osc"].name, "Check diff");
    assert_eq!(children["c-tpl"].name, "reviewer");
    assert_eq!(children["c-none"].name, "Sub-agent");
    assert!(children["c-osc"].many_in_space);

    let g_m2 = by_addr["m2"];
    assert_eq!(g_m2.parent.name, "Beta task");
    assert!(g_m2.parent.many_in_space);

    // Verify PeekItem preserves task title, parent task title, and place metadata.
    let mut engine = NotchIslandEngine::default();
    engine.sync(groups, true, false, true, Instant::now());
    let peek = engine.snapshot().peek.expect("blocked child peek");
    assert_eq!(peek.address, "c-osc");
    assert_eq!(peek.name, "Check diff");
    assert_eq!(peek.parent_name.as_deref(), Some("Alpha task"));
    assert!(peek.tab_named);
    assert!(peek.many_in_space);
}

#[test]
fn collect_parent_groups_prefers_report_msg_survives_done_and_ignores_adopted_kids_for_many_in_tab()
{
    use crate::layout::{Axis, Node};
    let mut model = Model::default();
    let mut live: HashMap<String, Value> = HashMap::new();
    let mut live_titles: HashMap<String, String> = HashMap::new();
    let mut cached_msgs: HashMap<String, String> = HashMap::new();

    // Parent Antigravity on explicit named tab "Named" WITH adopted codex child in the same tab.
    // Because the child has a managed ancestor, the tab has only 1 top-level agent (`many_in_tab == false`),
    // so explicit tab name stays preferred unless unnamed.
    let named_tab = Tab {
        id: "tab-aimcp".into(),
        name: "".into(),
        root: Node::container(
            "tab-aimcp",
            Axis::Row,
            vec![
                crate::model::pane("p-parent", "t3rn"),
                crate::model::pane("adopt:p:t3v6", "t3v6"),
            ],
        ),
        focused: Some("p-parent".into()),
        before: Vec::new(),
        zoomed: None,
        settled: None,
        rest: Default::default(),
    };
    model.add_space("s-aimcp", "aimcp", "/aimcp", named_tab);
    set_agent(
        &mut model,
        "t3rn",
        Some("working"),
        Some("antigravity"),
        true,
        1,
    );
    set_agent(&mut model, "t3v6", Some("done"), Some("codex"), false, 2);
    live.insert(
        "t3rn".into(),
        json!({ "title": "agy", "report": { "app": "antigravity", "msg": "Client BYOK Model Spec", "state": "working" } }),
    );
    live.insert(
        "t3v6".into(),
        json!({ "parent": "t3rn", "title": "Add per-request models for Ticket 01 | aimcp-byok-01" }),
    );
    live_titles.insert("t3rn".into(), "agy".into());

    // Parent Antigravity whose latest done report omitted `msg`, falling back to cached_msgs.
    add_pane(
        &mut model,
        "s-app",
        "herdr-app",
        "tab-app",
        "",
        "p-app",
        "t3rq",
    );
    set_agent(
        &mut model,
        "t3rq",
        Some("done"),
        Some("antigravity"),
        false,
        3,
    );
    live.insert(
        "t3rq".into(),
        json!({ "title": "agy", "report": { "app": "antigravity", "state": "done" } }),
    );
    cached_msgs.insert("t3rq".into(), "灵动岛任务标题显示设置".into());

    // Parent with explicit tab name and an adopted child in the same tab:
    // many_in_tab must be false (1 top-level agent), so explicit tab name wins over report.msg.
    let explicit_with_adopted = Tab {
        id: "tab-explicit".into(),
        name: "My Custom Tab".into(),
        root: Node::container(
            "tab-explicit",
            Axis::Row,
            vec![
                crate::model::pane("p-exp", "t-exp"),
                crate::model::pane("adopt:p:c-exp", "c-exp"),
            ],
        ),
        focused: Some("p-exp".into()),
        before: Vec::new(),
        zoomed: None,
        settled: None,
        rest: Default::default(),
    };
    model.add_space("s-exp", "exp-space", "/exp", explicit_with_adopted);
    set_agent(
        &mut model,
        "t-exp",
        Some("working"),
        Some("antigravity"),
        true,
        4,
    );
    set_agent(&mut model, "c-exp", Some("working"), Some("codex"), true, 5);
    live.insert(
        "t-exp".into(),
        json!({ "title": "agy", "report": { "app": "antigravity", "msg": "Should not override tab", "state": "working" } }),
    );
    live.insert(
        "c-exp".into(),
        json!({ "parent": "t-exp", "report": { "app": "codex", "msg": "Child report task" } }),
    );

    let groups = collect_parent_groups(&model, &live, &live_titles, &cached_msgs, "/Users/test");
    let by_addr: HashMap<&str, &ParentGroup> = groups
        .iter()
        .map(|g| (g.parent.address.as_str(), g))
        .collect();

    assert_eq!(by_addr["t3rn"].parent.name, "Client BYOK Model Spec");
    assert_eq!(by_addr["t3rn"].children.len(), 1);
    assert_eq!(
        by_addr["t3rn"].children[0].name,
        "Add per-request models for Ticket 01 | aimcp-byok-01"
    );

    assert_eq!(by_addr["t3rq"].parent.name, "灵动岛任务标题显示设置");

    assert_eq!(by_addr["t-exp"].parent.name, "My Custom Tab");
    // Non-Antigravity report.msg (codex) must not be promoted to a task title per ADR-0003.
    assert_eq!(by_addr["t-exp"].children[0].name, "Sub-agent");
}

#[test]
fn collect_parent_groups_identifies_freehand_from_versioned_python_program() {
    let mut model = Model::default();
    let mut live: HashMap<String, Value> = HashMap::new();
    let live_titles: HashMap<String, String> = HashMap::new();

    add_pane(&mut model, "s-fh", "herdr-app", "tab-fh", "", "p-fh", "fh1");
    set_agent(&mut model, "fh1", Some("working"), None, true, 1);
    let program = crate::programs::of(
        None,
        &[
            "/opt/uv/bin/python3.12".to_owned(),
            "/Users/me/.local/bin/freehand".to_owned(),
        ],
    );
    live.insert(
        "fh1".into(),
        json!({
            "program": program,
            "labels": {
                "herdr.session": "/Users/me/.freehand/sessions/sid-99/log/journal.jsonl",
                "herdr.title": "Audit Freehand Hooks",
                "herdr.title_source": "explicit",
            }
        }),
    );

    let groups = collect_parent_groups(&model, &live, &live_titles, &HashMap::new(), "/Users/test");
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].parent.app.as_deref(), Some("freehand"));
    assert_eq!(groups[0].parent.name, "Audit Freehand Hooks");
}
