fn dock_badge_window(
    cx: &mut gpui::TestAppContext,
    enabled: bool,
) -> (gpui::Entity<super::AppWindow>, &mut gpui::VisualTestContext) {
    let home = crate::mods::app_dir();
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("settings.json"), serde_json::json!({
        "dock_badge": enabled, "sounds": {"enabled": false}
    }).to_string()).unwrap();
    open_window(cx, "badge-probe", "export default () => null;", serde_json::json!({
        "id": "context", "type": "block", "content": {"tab": "active"}
    }))
}

fn reset_badge_test_agent(this: &mut super::AppWindow, active: bool) {
    this.model = crate::model::Model::default();
    this.model.add_space("space", "test", "/", super::Tab::new("tab", "", "pane", "agent"));
    this.live.clear();
    this.looked.clear();
    this.written_seen.clear();
    this.listed_once = false;
    this.window_active = active;
}

fn push_agent_status(
    this: &mut super::AppWindow,
    word: &str,
    turn: u64,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<super::AppWindow>,
) {
    this.live.insert("agent".into(), serde_json::json!({
        "status": word, "turn": turn, "report": {"app": "codex"}, "labels": {"herdr.seen": "0"}
    }));
    this.tend_terminals(true, window, cx);
}

#[test]
fn dock_badge_initial_attention_is_published() {
    in_own_process("dock_badge_initial_window");
}

#[gpui::test]
fn dock_badge_initial_window(cx: &mut gpui::TestAppContext) {
    if !running_alone("dock_badge_initial_window") { return; }
    let (view, cx) = dock_badge_window(cx, true);
    for active in [true, false] {
        view.update_in(cx, |this, window, cx| {
            this.dock_badge = super::dock_badge::DockBadge::default();
            assert_eq!(this.dock_badge.shown, None);
            reset_badge_test_agent(this, active);
            this.model.add_tab_unselected("space", super::Tab::new("other", "", "other-pane", "other"));
            this.live.insert("other".into(), serde_json::json!({
                "status": "idle", "turn": 1, "labels": {"herdr.seen": "0"}
            }));
            push_agent_status(this, "blocked", 0, window, cx);
            assert_eq!(this.dock_badge.shown.as_deref(), Some("2"));
            this.handle(super::Request::SetBadge(Some("mod".into())), window, cx);
            assert_eq!(this.dock_badge.shown.as_deref(), Some("2"));
        });
    }
}

#[test]
fn dock_badge_tracks_foreground_and_background_transitions() {
    in_own_process("dock_badge_transitions_window");
}

#[gpui::test]
fn dock_badge_transitions_window(cx: &mut gpui::TestAppContext) {
    if !running_alone("dock_badge_transitions_window") { return; }
    let (view, cx) = dock_badge_window(cx, true);
    for active in [true, false] {
        view.update_in(cx, |this, window, cx| {
            reset_badge_test_agent(this, active);
            push_agent_status(this, "working", 0, window, cx);
            assert_eq!(this.dock_badge.shown, None);
            push_agent_status(this, "blocked", 0, window, cx);
            assert_eq!(this.dock_badge.shown.as_deref(), Some("1"));
            push_agent_status(this, "idle", 1, window, cx);
            assert_eq!(this.dock_badge.shown.as_deref(), (!active).then_some("1"));
            this.window_active = true;
            this.sync(window, cx);
            assert_eq!(this.model.agents["agent"].seen_turn, Some(1));
            assert_eq!(this.dock_badge.shown, None);
        });
    }
    view.update_in(cx, |this, window, cx| {
        reset_badge_test_agent(this, false);
        push_agent_status(this, "working", 0, window, cx);
        push_agent_status(this, "done", 1, window, cx);
        assert_eq!(this.dock_badge.shown.as_deref(), Some("1"));
        this.model.set_turn("agent", 1, None);
        this.live.clear();
        this.window_active = true;
        this.sync(window, cx);
        assert!(this.model.agents["agent"].seen);
        assert_eq!(this.dock_badge.shown, None);
    });
}

#[test]
fn dock_badge_clears_on_exit_and_close() {
    in_own_process("dock_badge_removed_window");
}

#[gpui::test]
fn dock_badge_removed_window(cx: &mut gpui::TestAppContext) {
    if !running_alone("dock_badge_removed_window") { return; }
    let (view, cx) = dock_badge_window(cx, true);
    view.update_in(cx, |this, window, cx| {
        reset_badge_test_agent(this, false);
        push_agent_status(this, "blocked", 0, window, cx);
        assert_eq!(this.dock_badge.shown.as_deref(), Some("1"));
        this.live.clear();
        this.checked_closed(this.core_generation, vec![("pane".into(), "agent".into(),
            Ok(serde_json::json!({"state": "finished", "reason": "exited"})))], window, cx);
        assert_eq!(this.dock_badge.shown, None);
        reset_badge_test_agent(this, false);
        push_agent_status(this, "blocked", 0, window, cx);
        assert_eq!(this.dock_badge.shown.as_deref(), Some("1"));
        this.model.add_tab_unselected("space", super::Tab::new("spare", "", "spare-pane", "shell"));
        this.dispatch("pane.close", &serde_json::json!({"pane": "pane"}), false, window, cx);
        assert!(this.model.pane_of("agent").is_none());
        assert_eq!(this.dock_badge.shown, None);
    });
}

fn dock_badge_reload(
    this: &mut super::AppWindow,
    content: &str,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<super::AppWindow>,
) {
    std::fs::write(crate::settings::path(), content).unwrap();
    this.watched.settings = None;
    this.reload_config(window, cx);
}

#[test]
fn dock_badge_disabled_start_leaves_mod_in_control() {
    in_own_process("dock_badge_disabled_window");
}

#[gpui::test]
fn dock_badge_disabled_window(cx: &mut gpui::TestAppContext) {
    if !running_alone("dock_badge_disabled_window") { return; }
    let (view, cx) = dock_badge_window(cx, false);
    view.update_in(cx, |this, window, cx| {
        assert!(!this.person.dock_badge);
        this.handle(super::Request::SetBadge(Some("mod".into())), window, cx);
        reset_badge_test_agent(this, false);
        push_agent_status(this, "blocked", 0, window, cx);
        assert_eq!(this.dock_badge.shown.as_deref(), Some("mod"));
        dock_badge_reload(this, r#"{"dock_badge":false,"zoom":1.1}"#, window, cx);
        assert_eq!(this.dock_badge.shown.as_deref(), Some("mod"));
        dock_badge_reload(this, "{", window, cx);
        assert!(!this.person.dock_badge);
        assert_eq!(this.dock_badge.shown.as_deref(), Some("mod"));
    });
}

#[test]
fn dock_badge_hot_settings_release_and_reclaim_ownership() {
    in_own_process("dock_badge_reload_window");
}

#[gpui::test]
fn dock_badge_reload_window(cx: &mut gpui::TestAppContext) {
    if !running_alone("dock_badge_reload_window") { return; }
    let (view, cx) = dock_badge_window(cx, true);
    view.update_in(cx, |this, window, cx| {
        reset_badge_test_agent(this, false);
        push_agent_status(this, "blocked", 0, window, cx);
        assert_eq!(this.dock_badge.shown.as_deref(), Some("1"));
        dock_badge_reload(this, r#"{"dock_badge":false}"#, window, cx);
        assert_eq!(this.dock_badge.shown, None);
        this.handle(super::Request::SetBadge(Some("mod".into())), window, cx);
        dock_badge_reload(this, r#"{"dock_badge":false,"zoom":1.1}"#, window, cx);
        assert_eq!(this.dock_badge.shown.as_deref(), Some("mod"));
        dock_badge_reload(this, "{}", window, cx);
        assert_eq!(this.dock_badge.shown.as_deref(), Some("1"));
        dock_badge_reload(this, "{", window, cx);
        assert_eq!(this.dock_badge.shown.as_deref(), Some("1"));
        dock_badge_reload(this, r#"{"dock_badge":false}"#, window, cx);
        this.model = crate::model::Model::default();
        this.handle(super::Request::SetBadge(Some("mod".into())), window, cx);
        assert_eq!(this.dock_badge.shown.as_deref(), Some("mod"));
        dock_badge_reload(this, "{}", window, cx);
        assert_eq!(this.dock_badge.shown, None);
        this.handle(super::Request::SetBadge(Some("ignored".into())), window, cx);
        assert_eq!(this.dock_badge.shown, None);
    });
}
