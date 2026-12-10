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

    let groups = collect_parent_groups(&model, &live, "/Users/test");
    assert_eq!(groups.len(), 2);

    // Priority order: Blocked (parent-idle via grandchild) > Done (parent-done).
    assert_eq!(groups[0].parent.address, "parent-idle");
    assert_eq!(groups[0].parent.name, "Main Claude");
    assert_eq!(groups[0].group_status, GroupStatus::Blocked);
    assert_eq!(groups[0].children.len(), 2);
    assert_eq!(groups[0].children[0].address, "grandchild-blocked");
    assert_eq!(
        groups[0].children[0].parent_address.as_deref(),
        Some("parent-idle")
    );
    assert_eq!(groups[0].children[0].space_name, "Herdr");
    assert_eq!(groups[0].children[0].tab_name, "core");
    assert_eq!(groups[0].children[1].address, "child-working");

    assert_eq!(groups[1].parent.address, "parent-done");
    assert_eq!(groups[1].parent.name, "Codex");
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
        status,
        seq,
    }
}

fn group(parent: AgentEntry, children: Vec<AgentEntry>) -> ParentGroup {
    let mut group_status = parent.status.group_status();
    let mut latest_seq = if parent.status.is_active() {
        parent.seq
    } else {
        0
    };
    for c in &children {
        if let Some(cs) = c.status.group_status() {
            group_status = Some(match group_status {
                Some(cur) => cur.max(cs),
                None => cs,
            });
        }
        latest_seq = latest_seq.max(c.seq);
    }
    ParentGroup {
        parent,
        children,
        group_status: group_status.unwrap(),
        latest_seq,
    }
}

#[test]
fn engine_peeks_only_on_background_blocked_and_expires_at_3500ms() {
    let t0 = Instant::now();
    let mut engine = NotchIslandEngine::default();
    assert_eq!(engine.snapshot().phase, SurfacePhase::Hidden);

    // Pre-startup blocked item (allow_peek = false) stays Compact.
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
    engine.sync(vec![blocked_parent.clone()], true, false, false, t0);
    assert_eq!(engine.snapshot().phase, SurfacePhase::Compact);
    assert_eq!(engine.snapshot().peek, None);

    // Foreground blocked transition stays Compact; background working/done stay Compact.
    let p_working = group(
        entry("p2", None, Some("codex"), "Codex", AgentStatus::Working, 2),
        vec![],
    );
    engine.sync(vec![p_working], true, false, true, t0);
    assert_eq!(engine.snapshot().phase, SurfacePhase::Compact);

    let p_fg_blocked = group(
        entry("p2", None, Some("codex"), "Codex", AgentStatus::Blocked, 3),
        vec![],
    );
    engine.sync(vec![p_fg_blocked.clone()], true, true, true, t0);
    assert_eq!(engine.snapshot().phase, SurfacePhase::Compact);

    // Background newly blocked child triggers Peeking with parent attribution and 3.5s timer.
    let p_child_blocked = group(
        entry(
            "p3",
            None,
            Some("claude-code"),
            "Lead Claude",
            AgentStatus::Working,
            4,
        ),
        vec![entry(
            "c1",
            Some("p3"),
            Some("pi"),
            "Worker Pi",
            AgentStatus::Blocked,
            5,
        )],
    );
    engine.sync(
        vec![p_fg_blocked, p_child_blocked.clone()],
        true,
        false,
        true,
        t0,
    );
    let snap = engine.snapshot();
    assert_eq!(snap.phase, SurfacePhase::Peeking);
    let peek = snap.peek.expect("peek item");
    assert_eq!(peek.address, "c1");
    assert_eq!(peek.parent_address.as_deref(), Some("p3"));
    assert_eq!(peek.parent_name.as_deref(), Some("Lead Claude"));
    assert_eq!(engine.next_deadline(), Some(t0 + PEEK_DURATION));

    // At 3499ms still Peeking; at 3500ms collapses to Compact.
    engine.tick(t0 + Duration::from_millis(3499));
    assert_eq!(engine.snapshot().phase, SurfacePhase::Peeking);
    engine.tick(t0 + PEEK_DURATION);
    let snap = engine.snapshot();
    assert_eq!(snap.phase, SurfacePhase::Compact);
    assert_eq!(snap.peek, None);
    assert_eq!(engine.next_deadline(), None);

    // Background newly blocked parent peeks, and collapses early if resolved or app becomes active.
    let p4_blocked = group(
        entry(
            "p4",
            None,
            Some("codex"),
            "Codex 4",
            AgentStatus::Blocked,
            6,
        ),
        vec![],
    );
    engine.sync(
        vec![p_child_blocked.clone(), p4_blocked],
        true,
        false,
        true,
        t0,
    );
    assert_eq!(engine.snapshot().phase, SurfacePhase::Peeking);
    assert_eq!(engine.snapshot().peek.as_ref().unwrap().address, "p4");

    // Resolving p4 collapses Peeking back to Compact immediately.
    engine.sync(
        vec![p_child_blocked],
        true,
        false,
        true,
        t0 + Duration::from_millis(500),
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

    // ClickWings toggles immediately (0ms), ClickOutside/Escape collapse immediately.
    engine.on_click_wings();
    assert_eq!(engine.snapshot().phase, SurfacePhase::Expanded);
    engine.on_click_wings();
    assert_eq!(engine.snapshot().phase, SurfacePhase::Compact);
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

    // Disabled while agent becomes blocked -> Hidden, prev_blocked still recorded.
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
