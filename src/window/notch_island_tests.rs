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
fn notch_island_peeks_only_on_background_blocked_and_expires() {
    run_notch_island_test("notch_island_peek_window", &[], true);
}

#[gpui::test]
fn notch_island_peek_window(cx: &mut gpui::TestAppContext) {
    if !running_alone("notch_island_peek_window") {
        return;
    }
    let (view, cx, host) = notch_island_window(cx, true);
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

        // Background done & working never auto-peek.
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
                live_spec("parent-2", "done", 1, "codex", "Codex", None, 0),
            ],
            window,
            cx,
        );
        assert_eq!(host.latest().unwrap().phase, SurfacePhase::Compact);

        // Background transition of a sub-agent to blocked triggers Peeking with parent attribution.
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
                live_spec("parent-2", "done", 1, "codex", "Codex", None, 0),
                live_spec("child-1", "blocked", 0, "pi", "Sub Pi", Some("parent-1"), 0),
            ],
            window,
            cx,
        );
        let snap = host.latest().unwrap();
        assert_eq!(snap.phase, SurfacePhase::Peeking);
        let peek = snap.peek.unwrap();
        assert_eq!(peek.address, "child-1");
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

    // ClickWings toggles immediately; ClickOutside and Escape collapse immediately.
    host.emit(NotchIslandEvent::ClickWings);
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Expanded);
    host.emit(NotchIslandEvent::ClickOutside);
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Compact);

    host.emit(NotchIslandEvent::ClickWings);
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Expanded);
    host.emit(NotchIslandEvent::Escape);
    cx.run_until_parked();
    assert_eq!(host.latest().unwrap().phase, SurfacePhase::Compact);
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
    host.emit(NotchIslandEvent::DismissDone {
        address: "parent-1".into(),
    });
    host.emit(NotchIslandEvent::DismissDone {
        address: "child-blocked".into(),
    });
    host.emit(NotchIslandEvent::DismissDone {
        address: "child-done".into(),
    });
    cx.run_until_parked();
    let snap = host.latest().unwrap();
    assert_eq!(snap.active_parent_count, 2);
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

    // Focusing unseen done parent-2 marks it seen/idle and removes it, even on re-sync.
    host.emit(NotchIslandEvent::FocusAgent {
        address: "parent-2".into(),
    });
    cx.run_until_parked();
    view.update_in(cx, |this, window, cx| {
        assert_eq!(this.model.status("parent-2"), Some("idle"));
        assert_eq!(this.model.active_tab().unwrap().id, "t2");
        assert_eq!(this.dock_badge.shown, None);
        // Simulate another poll with core still returning old label before terminal.label lands:
        this.tend_terminals(true, window, cx);
        assert_eq!(this.model.status("parent-2"), Some("idle"));
    });
    let snap = host.latest().unwrap();
    assert_eq!(snap.active_parent_count, 1);
    assert_eq!(snap.groups[0].parent.address, "parent-1");

    // MarkAllDoneSeen dismisses remaining done entries (none affect working/blocked) and hides if empty.
    view.update_in(cx, |this, window, cx| {
        push_live(
            this,
            &[
                live_spec("parent-1", "working", 0, "claude-code", "Claude", None, 0),
                live_spec("parent-2", "done", 2, "codex", "Codex", None, 1),
            ],
            window,
            cx,
        );
        assert_eq!(host.latest().unwrap().active_parent_count, 2);
    });
    host.emit(NotchIslandEvent::MarkAllDoneSeen);
    cx.run_until_parked();
    let snap = host.latest().unwrap();
    assert_eq!(snap.active_parent_count, 1);
    assert_eq!(snap.groups[0].parent.address, "parent-1");
    assert_eq!(snap.groups[0].parent.status, AgentStatus::Working);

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
