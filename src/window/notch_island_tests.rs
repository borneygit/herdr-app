use crate::notch_island::geometry::{
    ExpandedHit, ExpandedLayout, ExpandedRowKind, Rect, ScreenMetrics, compute_expanded_layout,
    hit_test_expanded,
};
use crate::notch_island::{
    AgentStatus, GroupStatus, HOVER_ENTER_DELAY, HOVER_LEAVE_DELAY, NotchIslandEvent,
    PEEK_DURATION, SurfacePhase, fake::FakeNotchIslandHost,
};

fn run_notch_island_test(name: &str, env: &[(&str, &str)], clear_no_island: bool) {
    let home = crate::test_tmp().join(format!("herdr-window-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "--exact",
        &format!("window::tests::{name}"),
        "--nocapture",
        "--test-threads=1",
    ])
    .env("HERDR_APP_HOME", &home)
    .env("HERDR_TEST_WINDOW", name);
    if clear_no_island {
        cmd.env_remove("HERDR_APP_NO_ISLAND");
    }
    cmd.envs(env.iter().copied());
    let out = cmd.output().unwrap();
    let _ = std::fs::remove_dir_all(home);
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(output_passed(&out, &log), "{log}");
}

fn output_passed(out: &std::process::Output, log: &str) -> bool {
    out.status.success() && log.contains("1 passed")
}

impl super::AppWindow {
    fn install_fake_notch_island(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> FakeNotchIslandHost {
        self.notch_island.shutdown();
        let (sender, receiver) = async_channel::unbounded::<NotchIslandEvent>();
        let host = FakeNotchIslandHost::new(sender);
        self.notch_island =
            super::notch_island::NotchIslandSurface::with_host(Box::new(host.clone()));
        self.notch_island.start_events(receiver, window, cx);
        host
    }
}

fn notch_island_window(
    cx: &mut gpui::TestAppContext,
    enabled: bool,
) -> (
    gpui::Entity<super::AppWindow>,
    &mut gpui::VisualTestContext,
    FakeNotchIslandHost,
) {
    notch_island_window_with_layout(
        cx,
        enabled,
        serde_json::json!({
            "id": "context",
            "type": "block",
            "content": { "tab": "active" }
        }),
    )
}

fn notch_island_window_with_layout(
    cx: &mut gpui::TestAppContext,
    enabled: bool,
    layout: serde_json::Value,
) -> (
    gpui::Entity<super::AppWindow>,
    &mut gpui::VisualTestContext,
    FakeNotchIslandHost,
) {
    let home = crate::mods::app_dir();
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(
        home.join("settings.json"),
        serde_json::json!({
            "notch_island": enabled,
            "dock_badge": true,
            "sounds": { "enabled": false },
        })
        .to_string(),
    )
    .unwrap();
    let (view, cx) = open_window(cx, "island-probe", "export default () => null;", layout);
    let host = view.update_in(cx, |this, window, cx| {
        this.install_fake_notch_island(window, cx)
    });
    (view, cx, host)
}

fn reset_island_workspace(this: &mut super::AppWindow, active: bool) {
    this.model = crate::model::Model::default();
    this.model.add_space(
        "space",
        "Herdr",
        "/",
        super::Tab::new("t1", "core", "p1", "parent-1"),
    );
    this.model
        .add_tab_unselected("space", super::Tab::new("t2", "ui", "p2", "parent-2"));
    this.model
        .add_tab_unselected("space", super::Tab::new("t3", "sh", "p3", "plain-shell"));
    this.live.clear();
    this.looked.clear();
    this.written_seen.clear();
    this.listed_once = false;
    this.window_active = active;
}

struct LiveSpec<'a> {
    addr: &'a str,
    status: &'a str,
    turn: u64,
    app: &'a str,
    name: &'a str,
    parent: Option<&'a str>,
    seen_turn: u64,
}

fn live_spec<'a>(
    addr: &'a str,
    status: &'a str,
    turn: u64,
    app: &'a str,
    name: &'a str,
    parent: Option<&'a str>,
    seen_turn: u64,
) -> LiveSpec<'a> {
    LiveSpec {
        addr,
        status,
        turn,
        app,
        name,
        parent,
        seen_turn,
    }
}

fn push_live(
    this: &mut super::AppWindow,
    entries: &[LiveSpec<'_>],
    window: &mut gpui::Window,
    cx: &mut gpui::Context<super::AppWindow>,
) {
    this.live.clear();
    for spec in entries {
        let mut obj = serde_json::json!({
            "status": spec.status,
            "turn": spec.turn,
            "report": { "app": spec.app },
            "name": spec.name,
            "labels": { "herdr.seen": spec.seen_turn.to_string() },
        });
        if let Some(parent) = spec.parent {
            obj["parent"] = serde_json::json!(parent);
        }
        this.live.insert(spec.addr.to_owned(), obj);
    }
    this.tend_terminals(true, window, cx);
}

#[test]
fn notch_island_groups_parents_and_keeps_dock_badge_independent() {
    run_notch_island_test("notch_island_grouping_window", &[], true);
}

#[gpui::test]
fn notch_island_grouping_window(cx: &mut gpui::TestAppContext) {
    if !running_alone("notch_island_grouping_window") {
        return;
    }
    let (view, cx, host) = notch_island_window(cx, true);
    view.update_in(cx, |this, window, cx| {
        reset_island_workspace(this, false);
        // parent-1 working + child blocked (bubbles Blocked to parent-1),
        // parent-2 working, plain-shell ignored, orphan-blocked ignored.
        this.live.insert("plain-shell".into(), serde_json::json!({ "name": "zsh" }));
        this.live.insert(
            "parent-1".into(),
            serde_json::json!({ "status": "working", "turn": 0, "report": { "app": "claude-code" }, "name": "Claude Lead" }),
        );
        this.live.insert(
            "child-1".into(),
            serde_json::json!({ "status": "blocked", "turn": 0, "parent": "parent-1", "report": { "app": "codex" }, "name": "Worker 1" }),
        );
        this.live.insert(
            "parent-2".into(),
            serde_json::json!({ "status": "working", "turn": 0, "report": { "app": "pi" }, "name": "Pi Lead" }),
        );
        this.live.insert(
            "orphan-blocked".into(),
            serde_json::json!({ "status": "blocked", "turn": 0, "report": { "app": "claude-code" }, "name": "Orphan" }),
        );
        this.tend_terminals(true, window, cx);

        let snap = host.latest().expect("snapshot published");
        // Startup listing does not pop peek even when child-1 is blocked.
        assert_eq!(snap.phase, SurfacePhase::Compact);
        assert_eq!(snap.active_parent_count, 2);
        assert_eq!(snap.top_status, Some(GroupStatus::Blocked));
        assert_eq!(snap.groups[0].parent.address, "parent-1");
        assert_eq!(snap.groups[0].group_status, GroupStatus::Blocked);
        assert_eq!(snap.groups[0].children.len(), 1);
        assert_eq!(snap.groups[0].children[0].address, "child-1");
        assert_eq!(snap.groups[1].parent.address, "parent-2");
        assert_eq!(snap.groups[1].group_status, GroupStatus::Working);
        // Dock badge excludes both working parents and sub-agents.
        assert_eq!(this.dock_badge.shown, None);
    });
}

#[test]
fn notch_island_peeks_on_background_blocked_and_unseen_done_and_clears_on_focus() {
    run_notch_island_test("notch_island_peek_window", &[], true);
}

#[gpui::test]
fn notch_island_peek_window(cx: &mut gpui::TestAppContext) {
    if !running_alone("notch_island_peek_window") {
        return;
    }
    let (view, cx, host) = notch_island_window(cx, true);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    view.update_in(cx, |this, window, cx| {
        reset_island_workspace(this, true);
        push_live(
            this,
            &[
                live_spec(
                    "parent-1",
                    "working",
                    0,
                    "claude-code",
                    "Claude Lead",
                    None,
                    0,
                ),
                live_spec("parent-2", "working", 0, "codex", "Codex", None, 0),
            ],
            window,
            cx,
        );
        assert_eq!(host.latest().unwrap().phase, SurfacePhase::Compact);

        // Foreground blocked never auto-peeks.
        push_live(
            this,
            &[
                live_spec(
                    "parent-1",
                    "blocked",
                    0,
                    "claude-code",
                    "Claude Lead",
                    None,
                    0,
                ),
                live_spec("parent-2", "working", 0, "codex", "Codex", None, 0),
            ],
            window,
            cx,
        );
        assert_eq!(host.latest().unwrap().phase, SurfacePhase::Compact);
    });

    // Deactivating window updates window_active immediately via observe_window_activation.
    cx.deactivate_window();
    assert!(!cx.update(|window, _| window.is_window_active()));

    view.update_in(cx, |this, window, cx| {
        assert!(!this.window_active);

        // Background already-seen done (turn=1, seen=1 -> idle) neither appears in groups nor peeks.
        push_live(
            this,
            &[
                live_spec(
                    "parent-1",
                    "blocked",
                    0,
                    "claude-code",
                    "Claude Lead",
                    None,
                    0,
                ),
                live_spec("parent-2", "done", 1, "codex", "Codex", None, 1),
            ],
            window,
            cx,
        );
        let snap = host.latest().unwrap();
        assert_eq!(snap.phase, SurfacePhase::Compact);
        assert!(!snap.groups.iter().any(|g| g.parent.address == "parent-2"));

        // Reset parent-2 back to working, then finish in background unseen (turn=2, seen=1) -> Peeking Done.
        push_live(
            this,
            &[
                live_spec(
                    "parent-1",
                    "blocked",
                    0,
                    "claude-code",
                    "Claude Lead",
                    None,
                    0,
                ),
                live_spec("parent-2", "working", 1, "codex", "Codex", None, 1),
            ],
            window,
            cx,
        );
        push_live(
            this,
            &[
                live_spec(
                    "parent-1",
                    "blocked",
                    0,
                    "claude-code",
                    "Claude Lead",
                    None,
                    0,
                ),
                live_spec("parent-2", "done", 2, "codex", "Codex", None, 1),
            ],
            window,
            cx,
        );
        let snap = host.latest().unwrap();
        assert_eq!(snap.phase, SurfacePhase::Peeking);
        let peek = snap.peek.unwrap();
        assert_eq!(peek.address, "parent-2");
        assert_eq!(peek.status, crate::notch_island::GroupStatus::Done);
        assert_eq!(peek.parent_name, None);

        // Background transition of a sub-agent to blocked preempts Done peek with parent attribution.
        push_live(
            this,
            &[
                live_spec(
                    "parent-1",
                    "blocked",
                    0,
                    "claude-code",
                    "Claude Lead",
                    None,
                    0,
                ),
                live_spec("parent-2", "done", 2, "codex", "Codex", None, 1),
                live_spec("child-1", "blocked", 0, "pi", "Sub Pi", Some("parent-1"), 0),
            ],
            window,
            cx,
        );
        let snap = host.latest().unwrap();
        assert_eq!(snap.phase, SurfacePhase::Peeking);
        let peek = snap.peek.unwrap();
        assert_eq!(peek.address, "child-1");
        assert_eq!(peek.status, crate::notch_island::GroupStatus::Blocked);
        assert_eq!(peek.parent_address.as_deref(), Some("parent-1"));
        assert_eq!(peek.parent_name.as_deref(), Some("Claude Lead"));
    });

    cx.executor()
        .advance_clock(std::time::Duration::from_millis(3499));
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Peeking);

    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1));
    cx.run_until_parked();
    let snap = host.latest().unwrap();
    assert_eq!(snap.phase, SurfacePhase::Compact);
    assert_eq!(snap.peek, None);
    assert!(PEEK_DURATION == std::time::Duration::from_millis(3500));

    // Selecting tab t2 (showing only unseen Done parent-2) and activating the window immediately
    // marks parent-2 seen (idle) via observe_window_activation and removes it from Notch Island.
    view.update_in(cx, |this, window, cx| {
        this.model.focus_pane("p2");
        this.sync(window, cx);
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert!(cx.update(|window, _| window.is_window_active()));
    view.update_in(cx, |this, _, _| {
        assert!(this.window_active);
        assert_eq!(this.model.status("parent-2"), Some("idle"));
    });
    let snap = host.latest().unwrap();
    assert!(!snap.groups.iter().any(|g| g.parent.address == "parent-2"));
}

#[test]
fn notch_island_hover_hysteresis_click_and_escape() {
    run_notch_island_test("notch_island_hover_window", &[], true);
}

#[gpui::test]
fn notch_island_hover_window(cx: &mut gpui::TestAppContext) {
    if !running_alone("notch_island_hover_window") {
        return;
    }
    let (view, cx, host) = notch_island_window(cx, true);
    view.update_in(cx, |this, window, cx| {
        reset_island_workspace(this, true);
        push_live(
            this,
            &[live_spec(
                "parent-1",
                "working",
                0,
                "claude-code",
                "Claude",
                None,
                0,
            )],
            window,
            cx,
        );
        assert_eq!(host.latest().unwrap().phase, SurfacePhase::Compact);
    });

    // HoverEnter: 119ms Compact, +1ms Expanded.
    host.emit(NotchIslandEvent::HoverEnter);
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(119));
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Compact);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1));
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Expanded);
    assert_eq!(HOVER_ENTER_DELAY, std::time::Duration::from_millis(120));

    // HoverLeave 200ms then HoverEnter cancels collapse.
    host.emit(NotchIslandEvent::HoverLeave);
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Expanded);
    host.emit(NotchIslandEvent::HoverEnter);
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Expanded);

    // HoverLeave for full 300ms collapses to Compact.
    host.emit(NotchIslandEvent::HoverLeave);
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(299));
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Expanded);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1));
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Compact);
    assert_eq!(HOVER_LEAVE_DELAY, std::time::Duration::from_millis(300));

    // ClickWings expands immediately (0ms) and stays Expanded when clicked while already Expanded;
    // ClickOutside and Escape collapse immediately.
    host.emit(NotchIslandEvent::ClickWings);
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Expanded);
    host.emit(NotchIslandEvent::ClickWings);
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Expanded);
    host.emit(NotchIslandEvent::ClickOutside);
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Compact);

    // ClickWings after Escape re-expands immediately, and HoverEnter -> ClickWings stays Expanded.
    host.emit(NotchIslandEvent::ClickWings);
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Expanded);
    host.emit(NotchIslandEvent::Escape);
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Compact);

    host.emit(NotchIslandEvent::HoverEnter);
    cx.run_until_parked();
    cx.executor().advance_clock(HOVER_ENTER_DELAY);
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Expanded);
    host.emit(NotchIslandEvent::ClickWings);
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Expanded);
}

fn expanded_layout(snapshot: &crate::notch_island::NotchIslandSnapshot) -> ExpandedLayout {
    assert_eq!(snapshot.phase, SurfacePhase::Expanded);
    compute_expanded_layout(
        &ScreenMetrics {
            frame: Rect::new(0.0, 0.0, 1512.0, 982.0),
            safe_area_top: 0.0,
            aux_top_left: Rect::new(0.0, 0.0, 0.0, 0.0),
            aux_top_right: Rect::new(0.0, 0.0, 0.0, 0.0),
            is_main: true,
        },
        &snapshot.groups,
    )
}

#[test]
fn notch_island_expanded_rows_route_to_the_parent_and_each_visible_child() {
    run_notch_island_test("notch_island_expanded_rows_window", &[], true);
}

#[gpui::test]
fn notch_island_expanded_rows_window(cx: &mut gpui::TestAppContext) {
    if !running_alone("notch_island_expanded_rows_window") {
        return;
    }
    let (view, cx, host) = notch_island_window_with_layout(
        cx,
        true,
        serde_json::json!({
            "id": "root",
            "type": "row",
            "children": [
                { "id": "context", "type": "block", "content": { "tab": "active" } },
                { "id": "agent", "type": "block", "content": { "agent": "focused" } }
            ]
        }),
    );
    view.update_in(cx, |this, window, cx| {
        reset_island_workspace(this, false);
        push_live(
            this,
            &[
                live_spec("parent-1", "working", 0, "claude-code", "Claude", None, 0),
                live_spec(
                    "child-blocked",
                    "blocked",
                    0,
                    "pi",
                    "Pi",
                    Some("parent-1"),
                    0,
                ),
                live_spec(
                    "child-done",
                    "done",
                    1,
                    "codex",
                    "Codex",
                    Some("parent-1"),
                    0,
                ),
                live_spec("worker-a", "working", 0, "codex", "A", Some("parent-1"), 0),
                live_spec("worker-b", "working", 0, "codex", "B", Some("parent-1"), 0),
                live_spec("worker-c", "working", 0, "codex", "C", Some("parent-1"), 0),
            ],
            window,
            cx,
        );
    });

    for (target, expected_status, icon_key) in [
        ("parent-1", "working", "claude"),
        ("child-blocked", "blocked", "pi"),
        ("child-done", "idle", "codex"),
    ] {
        cx.deactivate_window();
        assert!(!cx.update(|window, _| window.is_window_active()));
        view.update_in(cx, |this, _, _| this.model.focus_pane("p2"));
        host.emit(NotchIslandEvent::ClickWings);
        cx.run_until_parked();
        let snapshot = host.latest().unwrap();
        let group = &snapshot.groups[0];
        let layout = expanded_layout(&snapshot);
        assert_eq!(group.children.len(), 5);
        assert_eq!(layout.rows.len(), 5);
        assert_eq!(
            layout.rows[4].kind,
            ExpandedRowKind::ChildOverflow {
                group_index: 0,
                hidden_count: 2
            }
        );
        let entry = std::iter::once(&group.parent)
            .chain(&group.children)
            .find(|entry| entry.address == target)
            .unwrap();
        let spec = crate::programs::agent_icon_spec(entry.app.as_deref());
        assert_eq!(spec.key, icon_key);
        assert!(!crate::programs::icon_bytes(&spec.icon).unwrap().is_empty());

        let row = layout
            .rows
            .iter()
            .find(|row| row.address.as_deref() == Some(target))
            .unwrap();
        assert_eq!(row.dismiss_rect.is_some(), target == "child-done");
        let ExpandedHit::FocusRow { address, .. } =
            hit_test_expanded(&layout, row.rect.x + 8.0, row.rect.y + 8.0)
        else {
            panic!("expected a focusable row for {target}");
        };
        host.emit(NotchIslandEvent::FocusAgent { address });
        cx.run_until_parked();
        assert!(cx.update(|window, _| window.is_window_active()));
        view.update_in(cx, |this, _, _| {
            assert_eq!(this.agent.as_deref(), Some(target));
            assert_eq!(this.model.active_tab().unwrap().id, "t1");
            assert_eq!(this.model.status(target), Some(expected_status));
        });
        assert_eq!(host.latest().unwrap().phase, SurfacePhase::Compact);
    }
    let snapshot = host.latest().unwrap();
    let group = &snapshot.groups[0];
    assert_eq!(group.parent.status, AgentStatus::Working);
    assert!(
        group
            .children
            .iter()
            .any(|child| child.status == AgentStatus::Blocked)
    );
    assert_eq!(group.children.len(), 4);
    assert!(
        group
            .children
            .iter()
            .all(|child| child.address != "child-done")
    );
}

#[test]
fn notch_island_focus_and_dismiss_respect_working_blocked_vs_done() {
    run_notch_island_test("notch_island_focus_dismiss_window", &[], true);
}

#[gpui::test]
fn notch_island_focus_dismiss_window(cx: &mut gpui::TestAppContext) {
    if !running_alone("notch_island_focus_dismiss_window") {
        return;
    }
    let (view, cx, host) = notch_island_window_with_layout(
        cx,
        true,
        serde_json::json!({
            "id": "root",
            "type": "row",
            "children": [
                { "id": "context", "type": "block", "content": { "tab": "active" } },
                { "id": "agent", "type": "block", "content": { "agent": "focused" } }
            ]
        }),
    );
    view.update_in(cx, |this, window, cx| {
        reset_island_workspace(this, false);
        this.model.focus_pane("p2");
        assert_eq!(this.model.active_tab().unwrap().id, "t2");
        push_live(
            this,
            &[
                live_spec("parent-1", "working", 0, "claude-code", "Claude", None, 0),
                live_spec(
                    "child-blocked",
                    "blocked",
                    0,
                    "pi",
                    "Worker Pi",
                    Some("parent-1"),
                    0,
                ),
                live_spec("parent-2", "done", 1, "codex", "Codex", None, 0),
                live_spec(
                    "child-done",
                    "done",
                    2,
                    "codex",
                    "Worker Done",
                    Some("parent-1"),
                    1,
                ),
            ],
            window,
            cx,
        );
        assert_eq!(host.latest().unwrap().active_parent_count, 2);
    });

    // Clicking a blocked child focuses it, collapses to Compact, and keeps it active.
    host.emit(NotchIslandEvent::ClickWings);
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Expanded);
    host.emit(NotchIslandEvent::FocusAgent {
        address: "child-blocked".into(),
    });
    cx.run_until_parked();
    view.update_in(cx, |this, _, _| {
        assert_eq!(this.agent.as_deref(), Some("child-blocked"));
        assert_eq!(this.model.active_tab().unwrap().id, "t1");
    });
    let snap = host.latest().unwrap();
    assert_eq!(snap.phase, SurfacePhase::Compact);
    assert_eq!(snap.active_parent_count, 2);
    assert!(
        snap.groups[0]
            .children
            .iter()
            .any(|c| c.address == "child-blocked")
    );

    // DismissDone on working/blocked is a no-op; DismissDone on child-done removes only child-done.
    host.emit(NotchIslandEvent::ClickWings);
    cx.run_until_parked();
    let layout = expanded_layout(&host.latest().unwrap());
    let dismiss = layout
        .rows
        .iter()
        .find(|row| row.address.as_deref() == Some("child-done"))
        .unwrap()
        .dismiss_rect
        .unwrap();
    let ExpandedHit::DismissDone { address, .. } =
        hit_test_expanded(&layout, dismiss.x + 1.0, dismiss.y + 1.0)
    else {
        panic!("expected a dismiss control for child-done");
    };
    host.emit(NotchIslandEvent::DismissDone {
        address: "parent-1".into(),
    });
    host.emit(NotchIslandEvent::DismissDone {
        address: "child-blocked".into(),
    });
    host.emit(NotchIslandEvent::DismissDone { address });
    cx.run_until_parked();
    let snap = host.latest().unwrap();
    assert_eq!(snap.phase, SurfacePhase::Expanded);
    assert_eq!(snap.active_parent_count, 2);
    view.update_in(cx, |this, _, _| {
        assert_eq!(this.model.status("parent-1"), Some("working"));
        assert_eq!(this.model.status("child-blocked"), Some("blocked"));
        assert_eq!(this.model.status("child-done"), Some("idle"));
        assert_eq!(this.model.status("parent-2"), Some("done"));
    });
    assert!(
        !snap.groups[0]
            .children
            .iter()
            .any(|c| c.address == "child-done")
    );
    assert!(
        snap.groups[0]
            .children
            .iter()
            .any(|c| c.address == "child-blocked")
    );

    // Focusing unseen done parent-2 marks it seen/idle immediately; while terminal.label is still
    // in-flight, another poll keeps it idle, and if the core write fails (hc::offline), rollback
    // clears written_seen so the next poll reflects the core's old label again.
    view.update_in(cx, |this, window, cx| {
        this.handle_notch_island_event(
            NotchIslandEvent::FocusAgent {
                address: "parent-2".into(),
            },
            window,
            cx,
        );
        assert_eq!(this.model.status("parent-2"), Some("idle"));
        assert_eq!(this.model.active_tab().unwrap().id, "t2");
        assert_eq!(this.dock_badge.shown, None);
        assert_eq!(this.written_seen.get("parent-2"), Some(&1));
        this.tend_terminals(true, window, cx);
        assert_eq!(this.model.status("parent-2"), Some("idle"));
    });
    let snap = host.latest().unwrap();
    assert_eq!(snap.active_parent_count, 1);
    assert_eq!(snap.groups[0].parent.address, "parent-1");

    // Once the spawned core.call fails against hc::offline, written_seen rolls back cleanly;
    // when the user is no longer looking at parent-2, the next poll restores its "done" status.
    cx.run_until_parked();
    cx.deactivate_window();
    view.update_in(cx, |this, window, cx| {
        assert!(!this.written_seen.contains_key("parent-2"));
        this.tend_terminals(true, window, cx);
        assert_eq!(this.model.status("parent-2"), Some("done"));
    });

    // MarkAllDoneSeen dismisses remaining done entries (none affect working/blocked) and hides if empty.
    view.update_in(cx, |this, window, cx| {
        push_live(
            this,
            &[
                live_spec("parent-1", "working", 0, "claude-code", "Claude", None, 0),
                live_spec(
                    "child-blocked",
                    "blocked",
                    0,
                    "pi",
                    "Pi",
                    Some("parent-1"),
                    0,
                ),
                live_spec(
                    "child-done",
                    "done",
                    3,
                    "codex",
                    "Done",
                    Some("parent-1"),
                    2,
                ),
                live_spec("parent-2", "done", 2, "codex", "Codex", None, 1),
            ],
            window,
            cx,
        );
        assert_eq!(host.latest().unwrap().active_parent_count, 2);
    });
    host.emit(NotchIslandEvent::ClickWings);
    cx.run_until_parked();
    let layout = expanded_layout(&host.latest().unwrap());
    let mark_seen = layout.header_action_rect.unwrap();
    assert_eq!(
        hit_test_expanded(&layout, mark_seen.x + 1.0, mark_seen.y + 1.0),
        ExpandedHit::MarkAllDoneSeen,
    );
    host.emit(NotchIslandEvent::MarkAllDoneSeen);
    cx.run_until_parked();
    let snap = host.latest().unwrap();
    assert_eq!(snap.phase, SurfacePhase::Expanded);
    assert_eq!(snap.active_parent_count, 1);
    assert_eq!(snap.groups[0].parent.address, "parent-1");
    assert_eq!(snap.groups[0].parent.status, AgentStatus::Working);
    assert_eq!(snap.groups[0].children.len(), 1);
    assert_eq!(snap.groups[0].children[0].status, AgentStatus::Blocked);
    assert!(expanded_layout(&snap).header_action_rect.is_none());
    view.update_in(cx, |this, _, _| {
        assert_eq!(this.model.status("child-done"), Some("idle"));
        assert_eq!(this.model.status("parent-2"), Some("idle"));
    });

    // When parent-1 finishes while unseen and is dismissed, island transitions to Hidden.
    view.update_in(cx, |this, window, cx| {
        push_live(
            this,
            &[live_spec(
                "parent-1",
                "done",
                1,
                "claude-code",
                "Claude",
                None,
                0,
            )],
            window,
            cx,
        );
    });
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Expanded);
    host.emit(NotchIslandEvent::MarkAllDoneSeen);
    cx.run_until_parked();
    let snap = host.latest().unwrap();
    assert_eq!(snap.phase, SurfacePhase::Hidden);
    assert_eq!(snap.active_parent_count, 0);
}

#[test]
fn notch_island_settings_toggle_env_override_and_shutdown() {
    run_notch_island_test("notch_island_settings_window", &[], true);
    run_notch_island_test(
        "notch_island_env_override_window",
        &[("HERDR_APP_NO_ISLAND", "1")],
        false,
    );
}

#[gpui::test]
fn notch_island_settings_window(cx: &mut gpui::TestAppContext) {
    if !running_alone("notch_island_settings_window") {
        return;
    }
    let (view, cx, host) = notch_island_window(cx, true);
    view.update_in(cx, |this, window, cx| {
        reset_island_workspace(this, false);
        push_live(
            this,
            &[live_spec(
                "parent-1",
                "working",
                0,
                "claude-code",
                "Claude",
                None,
                0,
            )],
            window,
            cx,
        );
        push_live(
            this,
            &[live_spec(
                "parent-1",
                "blocked",
                0,
                "claude-code",
                "Claude",
                None,
                0,
            )],
            window,
            cx,
        );
        assert_eq!(host.latest().unwrap().phase, SurfacePhase::Peeking);

        // Hot-reload disable hides immediately and drops active timers.
        std::fs::write(crate::settings::path(), r#"{"notch_island":false}"#).unwrap();
        this.watched.settings = None;
        this.reload_config(window, cx);
        let snap = host.latest().unwrap();
        assert_eq!(snap.phase, SurfacePhase::Hidden);
        assert_eq!(snap.active_parent_count, 0);

        // Re-enable restores Compact without popping a stale peek for parent-1.
        std::fs::write(crate::settings::path(), r#"{}"#).unwrap();
        this.watched.settings = None;
        this.reload_config(window, cx);
        let snap = host.latest().unwrap();
        assert_eq!(snap.phase, SurfacePhase::Compact);
        assert_eq!(snap.active_parent_count, 1);
        assert_eq!(snap.peek, None);

        // Shutdown invokes host.shutdown() idempotently.
        assert_eq!(host.shutdowns(), 0);
        this.shutdown_notch_island();
        this.shutdown_notch_island();
        assert_eq!(host.shutdowns(), 1);
        assert!(host.publish_count() >= 3);
    });
}

#[gpui::test]
fn notch_island_env_override_window(cx: &mut gpui::TestAppContext) {
    if !running_alone("notch_island_env_override_window") {
        return;
    }
    let (view, cx, host) = notch_island_window(cx, true);
    view.update_in(cx, |this, window, cx| {
        reset_island_workspace(this, false);
        push_live(
            this,
            &[live_spec(
                "parent-1",
                "blocked",
                0,
                "claude-code",
                "Claude",
                None,
                0,
            )],
            window,
            cx,
        );
        assert_eq!(host.latest().unwrap().phase, SurfacePhase::Hidden);
    });
}

#[test]
fn notch_island_peek_click_activates_window_and_outside_click_collapses() {
    run_notch_island_test("notch_island_peek_click_window", &[], true);
}

#[gpui::test]
fn notch_island_peek_click_window(cx: &mut gpui::TestAppContext) {
    if !running_alone("notch_island_peek_click_window") {
        return;
    }
    let (view, cx, host) = notch_island_window_with_layout(
        cx,
        true,
        serde_json::json!({
            "id": "root",
            "type": "row",
            "children": [
                { "id": "context", "type": "block", "content": { "tab": "active" } },
                { "id": "agent", "type": "block", "content": { "agent": "focused" } }
            ]
        }),
    );

    cx.deactivate_window();
    assert!(!cx.update(|window, _| window.is_window_active()));

    view.update_in(cx, |this, window, cx| {
        reset_island_workspace(this, false);
        this.model.focus_pane("p2");
        assert_eq!(this.model.active_tab().unwrap().id, "t2");
        push_live(
            this,
            &[
                live_spec(
                    "parent-1",
                    "working",
                    0,
                    "claude-code",
                    "Claude Lead",
                    None,
                    0,
                ),
                live_spec("parent-2", "working", 0, "codex", "Codex", None, 0),
            ],
            window,
            cx,
        );
        assert_eq!(host.latest().unwrap().phase, SurfacePhase::Compact);

        // 1) Background parent blocked -> Peeking; clicking it activates window & focuses parent-1.
        push_live(
            this,
            &[
                live_spec(
                    "parent-1",
                    "blocked",
                    0,
                    "claude-code",
                    "Claude Lead",
                    None,
                    0,
                ),
                live_spec("parent-2", "working", 0, "codex", "Codex", None, 0),
            ],
            window,
            cx,
        );
        let snap = host.latest().unwrap();
        assert_eq!(snap.phase, SurfacePhase::Peeking);
        let peek = snap.peek.unwrap();
        assert_eq!(peek.address, "parent-1");
        assert_eq!(peek.parent_name, None);

        crate::notch_island::raise_main_window(window);
    });

    host.emit(NotchIslandEvent::FocusAgent {
        address: "parent-1".into(),
    });
    cx.run_until_parked();
    assert!(cx.update(|window, _| window.is_window_active()));
    view.update_in(cx, |this, _, _| {
        assert_eq!(this.model.active_tab().unwrap().id, "t1");
        assert_eq!(this.agent.as_deref(), Some("parent-1"));
    });
    let snap = host.latest().unwrap();
    assert_eq!(snap.phase, SurfacePhase::Compact);
    assert_eq!(snap.peek, None);
    assert!(
        snap.groups
            .iter()
            .any(|g| { g.parent.address == "parent-1" && g.parent.status == AgentStatus::Blocked })
    );

    // 2) Background sub-agent blocked -> Peeking with parent attribution; click focuses sub-agent.
    cx.deactivate_window();
    assert!(!cx.update(|window, _| window.is_window_active()));
    view.update_in(cx, |this, window, cx| {
        this.window_active = false;
        this.model.focus_pane("p2");
        push_live(
            this,
            &[
                live_spec(
                    "parent-1",
                    "blocked",
                    0,
                    "claude-code",
                    "Claude Lead",
                    None,
                    0,
                ),
                live_spec("parent-2", "working", 0, "codex", "Codex", None, 0),
                live_spec(
                    "child-blocked",
                    "blocked",
                    0,
                    "pi",
                    "Worker Pi",
                    Some("parent-1"),
                    0,
                ),
            ],
            window,
            cx,
        );
        let snap = host.latest().unwrap();
        assert_eq!(snap.phase, SurfacePhase::Peeking);
        let peek = snap.peek.unwrap();
        assert_eq!(peek.address, "child-blocked");
        assert_eq!(peek.parent_name.as_deref(), Some("Claude Lead"));
    });

    host.emit(NotchIslandEvent::FocusAgent {
        address: "child-blocked".into(),
    });
    cx.run_until_parked();
    assert!(cx.update(|window, _| window.is_window_active()));
    view.update_in(cx, |this, _, _| {
        assert_eq!(this.model.active_tab().unwrap().id, "t1");
        assert_eq!(this.agent.as_deref(), Some("child-blocked"));
    });
    let snap = host.latest().unwrap();
    assert_eq!(snap.phase, SurfacePhase::Compact);
    assert_eq!(snap.peek, None);
    assert!(snap.groups.iter().any(|g| {
        g.parent.address == "parent-1"
            && g.children
                .iter()
                .any(|c| c.address == "child-blocked" && c.status == AgentStatus::Blocked)
    }));

    // 3) ClickOutside during Peeking collapses silently while retaining blocked entry.
    cx.deactivate_window();
    assert!(!cx.update(|window, _| window.is_window_active()));
    view.update_in(cx, |this, window, cx| {
        this.window_active = false;
        push_live(
            this,
            &[
                live_spec(
                    "parent-1",
                    "blocked",
                    0,
                    "claude-code",
                    "Claude Lead",
                    None,
                    0,
                ),
                live_spec("parent-2", "blocked", 0, "codex", "Codex", None, 0),
                live_spec(
                    "child-blocked",
                    "blocked",
                    0,
                    "pi",
                    "Worker Pi",
                    Some("parent-1"),
                    0,
                ),
            ],
            window,
            cx,
        );
        let snap = host.latest().unwrap();
        assert_eq!(snap.phase, SurfacePhase::Peeking);
        assert_eq!(snap.peek.unwrap().address, "parent-2");
    });

    host.emit(NotchIslandEvent::ClickOutside);
    cx.run_until_parked();
    assert!(!cx.update(|window, _| window.is_window_active()));
    let snap = host.latest().unwrap();
    assert_eq!(snap.phase, SurfacePhase::Compact);
    assert_eq!(snap.peek, None);
    assert!(
        snap.groups
            .iter()
            .any(|g| { g.parent.address == "parent-2" && g.parent.status == AgentStatus::Blocked })
    );
}

#[test]
fn notch_island_noop_host_reports_noop_while_fake_does_not() {
    use crate::notch_island::{NoopNotchIslandHost, NotchIslandHost};

    let noop = NoopNotchIslandHost;
    assert!(noop.is_noop());
    let surface = super::notch_island::NotchIslandSurface::with_host(Box::new(NoopNotchIslandHost));
    assert!(surface.is_noop());

    let (tx, _rx) = async_channel::unbounded();
    let fake = FakeNotchIslandHost::new(tx);
    assert!(!fake.is_noop());
}
