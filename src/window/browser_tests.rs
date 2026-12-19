//! Exercises the real command dispatcher and queued callback task in an isolated app.

use super::{
    AppWindow,
    browser::{BrowserFocusEffect, BrowserSurface, FrameVisibility},
};
use crate::{
    browser::{
        BrowserEvent, BrowserManager, BrowserPageState, BrowserPageUpdate, BrowserRect,
        fake::{Call, FakeBrowserHost},
    },
    mods,
};
use gpui::{Entity, KeyBinding, KeyDownEvent, Keystroke, TestAppContext, VisualTestContext};
use gpui::{div, point, prelude::*, px, size};
use serde_json::{Value, json};
use std::{cell::Cell, rc::Rc};

#[::core::prelude::v1::test]
fn browser_commands_and_events_in_isolation() {
    let home = crate::test_tmp().join(format!("herdr-browser-window-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "window::browser_tests::browser_window",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("HERDR_APP_HOME", &home)
        .env("HERDR_TEST_BROWSER", "1")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(home);
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success() && log.contains("1 passed"), "{log}");
}

fn open_window(cx: &mut TestAppContext) -> (Entity<AppWindow>, &mut VisualTestContext, Vec<u8>) {
    let home = mods::app_dir();
    mods::write_workspace().unwrap();
    std::fs::create_dir_all(home.join("layouts")).unwrap();
    std::fs::write(home.join("layouts/test.json"), layout("slot").to_string()).unwrap();
    write_mods();
    std::fs::write(home.join("browser.html"), "<html><body>test</body></html>").unwrap();
    let saved = br#"{ "layout":"test", "frame.welcomed":"test", "sentinel":true,
        "browser.capabilities":{"supported":true}, "browser.state.docs":{"url":"file:///old"} }"#
        .to_vec();
    std::fs::write(home.join("shared.json"), &saved).unwrap();
    cx.update(mods::init);
    let requests = mods::install_policy();
    let (view, cx) = cx.add_window_view(|window, cx| {
        AppWindow::with_file_events(crate::hc::offline(), requests, None, window, cx)
    });
    (view, cx, saved)
}

fn layout(name: &str) -> Value {
    json!({"id":"test", "type":"row", "padding":10, "titlebar":"none", "toast":"slot",
    "children":[
        {"id":"main", "type":"block", "size":{"px":120}, "content":{"mod":name}},
        {"id":"other", "type":"block", "size":{"px":80}, "content":{"mod":"slot"}},
        {"id":"hidden", "type":"block", "hidden":true, "content":{"mod":name}},
        {"id":"context", "type":"block", "content":{"tab":"active"}}
    ]})
}

fn write_mods() {
    let main = r#"
        import { View, div } from "gpui-kit";
        import { props } from "herdr";
        export default class Probe extends View {
            init(_, cx) {
                localStorage.setItem("props", JSON.stringify(props()));
                cx.spawn(async () => { await localStorage.flush(); });
            }
            render() { return div().size_full(); }
        }
    "#;
    for name in ["slot", "replacement", "probe"] {
        let folder = mods::app_dir().join("mods").join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("mod.json"), r#"{"place":"none"}"#).unwrap();
        std::fs::write(folder.join("main.js"), main).unwrap();
    }
    std::fs::write(
        mods::app_dir().join("layouts/second.json"),
        layout("replacement").to_string(),
    )
    .unwrap();
}

impl AppWindow {
    fn install_fake_browser(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> FakeBrowserHost {
        self.browser.close();
        let (sender, receiver) = async_channel::unbounded::<BrowserEvent>();
        let host = FakeBrowserHost::new(sender);
        host.enable_native_views();
        self.browser = BrowserSurface::new(BrowserManager::new(Box::new(host.clone())));
        self.browser.start_events(receiver, window, cx);
        host
    }
}

fn run(view: &Entity<AppWindow>, cx: &mut VisualTestContext, name: &str, args: Value) -> Value {
    view.update_in(cx, |this, window, cx| {
        if this.model.active_space().is_some() {
            this.documents.entry(String::new()).or_default().available = true;
        }
        this.run_as(name, args, false, window, cx)
    })
}

fn assert_ok(view: &Entity<AppWindow>, cx: &mut VisualTestContext, name: &str, args: Value) {
    assert_eq!(run(view, cx, name, args), json!({"ok": true}), "{name}");
}

fn assert_unsupported(view: &Entity<AppWindow>, cx: &mut VisualTestContext) {
    let reason = format!("browser is not supported on {}", std::env::consts::OS);
    assert_eq!(
        mods::shared("browser.capabilities"),
        Some(json!({
            "supported": false, "platform": std::env::consts::OS, "reason": reason
        }))
    );
    assert_eq!(mods::shared("browser.state.docs"), None);
    for name in [
        "attach", "navigate", "back", "forward", "reload", "stop", "focus", "destroy",
    ] {
        let args = match name {
            "attach" => json!({"id": "docs", "slot": "main"}),
            "navigate" => json!({"id": "docs", "url": "about:blank"}),
            _ => json!({"id": "docs"}),
        };
        assert_eq!(
            run(view, cx, &format!("browser.{name}"), args),
            json!({"error": reason})
        );
    }
}

fn assert_commands(view: &Entity<AppWindow>, cx: &mut VisualTestContext, host: &FakeBrowserHost) {
    assert_invalid_commands(view, cx);
    assert_ok(
        view,
        cx,
        "browser.attach",
        json!({"id": "docs", "slot": "main", "insets": {"top": 3}}),
    );
    draw(cx);
    let file_url = url::Url::from_file_path(mods::app_dir().join("browser.html"))
        .unwrap()
        .to_string();
    for url in ["http://example.test", "https://example.test", "about:blank"] {
        assert_ok(
            view,
            cx,
            "browser.navigate",
            json!({"id": "docs", "url": url}),
        );
    }
    assert_eq!(
        run(
            view,
            cx,
            "browser.navigate",
            json!({"id": "docs", "url": file_url}),
        ),
        json!({"ok": true})
    );
    assert_eq!(
        run(
            view,
            cx,
            "browser.navigate",
            json!({"id": "docs", "url": "custom+scheme:path"}),
        ),
        json!({"error": "browser URL scheme \"custom+scheme\" is not allowed"})
    );
    for name in ["back", "forward", "reload", "stop", "focus"] {
        assert_ok(view, cx, &format!("browser.{name}"), json!({"id": "docs"}));
    }
    assert_command_calls(host);
}

fn assert_invalid_commands(view: &Entity<AppWindow>, cx: &mut VisualTestContext) {
    assert_eq!(
        run(
            view,
            cx,
            "browser.attach",
            json!({"id": "bad.id", "slot": "main"})
        ),
        json!({"error": "id must match [A-Za-z0-9_-]{1,64}"})
    );
    assert_eq!(
        run(view, cx, "browser.attach", json!({"id": "docs"})),
        json!({"error": "browser.attach needs slot"})
    );
    assert_eq!(
        run(
            view,
            cx,
            "browser.navigate",
            json!({"id": "unknown", "url": "about:blank"})
        ),
        json!({"error": "unknown browser id \"unknown\""})
    );
}

fn assert_command_calls(host: &FakeBrowserHost) {
    let calls: Vec<_> = host
        .calls
        .borrow()
        .iter()
        .filter(|call| !matches!(call, Call::SyncFrame(..)))
        .cloned()
        .collect();
    assert_eq!(calls.len(), 10);
    assert_eq!(
        calls[0],
        Call::Create {
            id: "docs".into(),
            generation: 1,
            url: "about:blank".into()
        }
    );
    assert_eq!(
        &calls[5..],
        &[
            Call::Back("docs".into()),
            Call::Forward("docs".into()),
            Call::Reload("docs".into()),
            Call::Stop("docs".into()),
            Call::Focus("docs".into())
        ]
    );
}

fn event(generation: u64, title: &str) -> BrowserEvent {
    BrowserEvent {
        id: "docs".into(),
        generation,
        page: BrowserPageState {
            url: "file:///tmp/doc.html".into(),
            title: title.into(),
            loading: true,
            can_go_back: true,
            can_go_forward: true,
        },
        update: BrowserPageUpdate::Set("navigation failed".into()),
    }
}

fn assert_events(cx: &mut VisualTestContext, host: &FakeBrowserHost) {
    draw(cx);
    host.emit(event(1, "first"));
    host.emit(event(1, "final"));
    assert_eq!(mods::shared("browser.state.docs").unwrap()["title"], "");
    cx.run_until_parked();
    assert_eq!(
        mods::shared("browser.state.docs"),
        Some(json!({
            "id":"docs", "slot":"main", "url":"file:///tmp/doc.html", "title":"final",
            "loading":true, "canGoBack":true, "canGoForward":true,
            "error":"navigation failed", "visible":true, "hiddenReason":null
        }))
    );
    let mut recovered = event(1, "loaded");
    recovered.page.loading = false;
    recovered.page.can_go_forward = false;
    recovered.update = BrowserPageUpdate::Started(1);
    host.emit(recovered);
    cx.run_until_parked();
    let state = mods::shared("browser.state.docs").unwrap();
    assert_eq!(state["loading"], false);
    assert_eq!(state["canGoForward"], false);
    assert_eq!(state["error"], Value::Null);
}

fn assert_native_view_focus(view: &Entity<AppWindow>, cx: &mut VisualTestContext) {
    let platform_window = cx.platform_test_window();
    assert_eq!(platform_window.attached_native_view_count(), 1);
    let native_view_id = platform_window
        .focused_native_view()
        .expect("browser.focus must focus the attached native view");
    view.update_in(cx, |this, window, cx| {
        assert!(this.browser.is_view_focused("docs", window, cx));
        assert_eq!(this.browser.focused_slot(window, cx), Some("main"));
        this.focused_block = Some("mod-focus".into());
        this.focus.focus(window, cx);
    });
    assert_eq!(platform_window.focused_native_view(), None);
    platform_window.simulate_native_view_focused(native_view_id);
    view.update_in(cx, |this, window, cx| {
        assert!(this.browser.is_view_focused("docs", window, cx));
        assert_eq!(this.browser.focused_slot(window, cx), Some("main"));
    });
    draw(cx);
    assert!(view.read_with(cx, |this, _| this.focused_block.is_none()));
}

#[cfg(target_os = "macos")]
fn assert_reserved_native_actions(cx: &mut VisualTestContext) {
    cx.cx.update(|app| {
        app.bind_keys([
            KeyBinding::new("cmd-q", crate::macos::Quit, None),
            KeyBinding::new("cmd-,", crate::macos::Settings, None),
        ]);
    });
    draw(cx);
    let platform_window = cx.platform_test_window();
    let press = |source: &'static str| KeyDownEvent {
        keystroke: Keystroke::parse(source).unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    assert!(platform_window.simulate_key_down_before_native_view(press("cmd-q")));
    assert!(platform_window.simulate_key_down_before_native_view(press("cmd-,")));
    assert!(!platform_window.simulate_key_down_before_native_view(press("a")));
}

fn assert_reuse(view: &Entity<AppWindow>, cx: &mut VisualTestContext, host: &FakeBrowserHost) {
    assert_ok(view, cx, "browser.destroy", json!({"id":"docs"}));
    assert_eq!(
        host.calls
            .borrow()
            .iter()
            .filter(|call| matches!(call, Call::Destroy(id) if id == "docs"))
            .count(),
        1
    );
    assert_eq!(cx.platform_test_window().attached_native_view_count(), 0);
    host.emit(event(1, "destroyed"));
    cx.run_until_parked();
    assert_eq!(mods::shared("browser.state.docs"), None);
    assert_ok(
        view,
        cx,
        "browser.attach",
        json!({"id":"docs", "slot":"main"}),
    );
    assert_eq!(cx.platform_test_window().attached_native_view_count(), 1);
    host.emit(event(1, "stale"));
    cx.run_until_parked();
    assert_eq!(mods::shared("browser.state.docs").unwrap()["title"], "");
    host.emit(event(2, "current"));
    cx.run_until_parked();
    assert_eq!(
        mods::shared("browser.state.docs").unwrap()["title"],
        "current"
    );
}

fn assert_frame_lifecycle(
    view: &Entity<AppWindow>,
    cx: &mut VisualTestContext,
    host: &FakeBrowserHost,
) {
    cx.simulate_resize(gpui::size(gpui::px(800.), gpui::px(600.)));
    draw(cx);
    host.calls.borrow_mut().clear();
    attach(
        view,
        cx,
        json!({"id":"docs", "slot":"main",
        "insets":{"top":3, "left":4, "right":5, "bottom":6}}),
    );
    let rect = BrowserRect {
        x: 14.,
        y: 13.,
        width: 111.,
        height: 571.,
    };
    assert_frame(host, "docs", rect, true);
    let platform_window = cx.platform_test_window();
    assert!(
        platform_window
            .hit_test_native_view(point(px(15.), px(14.)))
            .is_some()
    );
    for position in [(11., 14.), (15., 11.), (126., 14.), (15., 585.)] {
        assert_eq!(
            platform_window.hit_test_native_view(point(px(position.0), px(position.1))),
            None
        );
    }
    assert_visible("docs", None);
    attach(
        view,
        cx,
        json!({"id":"docs", "slot":"main", "insets":{"left":120}}),
    );
    assert_frame(host, "docs", rect, false);
    assert_visible("docs", Some("slot-hidden"));
    attach(view, cx, json!({"id":"docs", "slot":"main", "insets":{}}));
    assert_frame(
        host,
        "docs",
        BrowserRect {
            x: 10.,
            y: 10.,
            width: 120.,
            height: 580.,
        },
        true,
    );
    assert_visible("docs", None);
    assert_no_lifecycle(host);
}

fn assert_same_slot_views(view: &Entity<AppWindow>, cx: &mut VisualTestContext) {
    attach(
        view,
        cx,
        json!({"id":"docs", "slot":"main", "insets":{"right":70}}),
    );
    attach(
        view,
        cx,
        json!({"id":"second", "slot":"main", "insets":{"left":70}}),
    );
    let platform_window = cx.platform_test_window();
    assert_eq!(platform_window.attached_native_view_count(), 2);
    let first = platform_window
        .hit_test_native_view(point(px(20.), px(50.)))
        .unwrap();
    let second = platform_window
        .hit_test_native_view(point(px(100.), px(50.)))
        .unwrap();
    assert_ne!(
        first, second,
        "both instances in the same slot must be drawn"
    );
    assert_eq!(
        platform_window.hit_test_native_view(point(px(70.), px(50.))),
        None
    );
    assert_ok(view, cx, "browser.destroy", json!({"id":"second"}));
    attach(view, cx, json!({"id":"docs", "slot":"main", "insets":{}}));
    assert_eq!(platform_window.attached_native_view_count(), 1);
}

fn assert_hidden_tab_swap(
    view: &Entity<AppWindow>,
    cx: &mut VisualTestContext,
    host: &FakeBrowserHost,
) {
    attach(
        view,
        cx,
        json!({"id":"tab-b", "slot":"main", "hidden":true}),
    );
    let platform_window = cx.platform_test_window();
    let position = point(px(50.), px(50.));
    assert_eq!(platform_window.attached_native_view_count(), 2);
    let docs_id = platform_window
        .hit_test_native_view(position)
        .expect("visible tab must be hit");
    assert_visible("docs", None);
    assert_visible("tab-b", Some("hidden"));

    assert_ok(view, cx, "browser.focus", json!({"id":"docs"}));
    assert_eq!(platform_window.focused_native_view(), Some(docs_id));
    assert!(run(view, cx, "browser.focus", json!({"id":"tab-b"}))["error"].is_string());

    host.calls.borrow_mut().clear();
    attach(view, cx, json!({"id":"docs", "slot":"main", "hidden":true}));
    assert_eq!(platform_window.focused_native_view(), None);
    assert_eq!(platform_window.hit_test_native_view(position), None);
    assert_visible("docs", Some("hidden"));

    attach(
        view,
        cx,
        json!({"id":"tab-b", "slot":"main", "hidden":false}),
    );
    let tab_b_id = platform_window
        .hit_test_native_view(position)
        .expect("unhidden tab must be hit");
    assert_ne!(tab_b_id, docs_id);
    assert_visible("tab-b", None);
    assert_no_lifecycle(host);

    // Restore docs visible and remove tab-b for subsequent test assertions.
    attach(
        view,
        cx,
        json!({"id":"docs", "slot":"main", "hidden":false}),
    );
    assert_ok(view, cx, "browser.destroy", json!({"id":"tab-b"}));
    draw(cx);
    assert_eq!(platform_window.attached_native_view_count(), 1);
    assert_eq!(
        platform_window.hit_test_native_view(position),
        Some(docs_id)
    );
}

fn assert_content_mask(view: &Entity<AppWindow>, cx: &mut VisualTestContext) {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut surface = BrowserSurface::new(BrowserManager::new(Box::new(host)));
    view.update_in(cx, |_, window, cx| {
        let reply = surface.run_command(
            window,
            "browser.attach",
            &json!({"id":"mask", "slot":"main"}),
            &mut None,
            cx,
        );
        assert_eq!(reply, (Some(json!({"ok": true})), BrowserFocusEffect::None));
    });
    for offset in [0., 80.] {
        surface.clear_bounds();
        let measure = surface.measure_slot("main").unwrap();
        cx.draw(point(px(0.), px(0.)), size(px(100.), px(100.)), |_, _| {
            div()
                .relative()
                .w(px(40.))
                .h(px(40.))
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .left(px(offset))
                        .w(px(40.))
                        .h(px(40.))
                        .child(measure),
                )
        });
        cx.update(|window, _| {
            assert_eq!(surface.has_measured_bounds("main"), offset == 0.);
            surface.reconcile_frame(FrameVisibility {
                window_visible: window.is_visible(),
                overlay_visible: false,
            });
            assert_visible(
                "mask",
                if offset == 0. {
                    None
                } else {
                    Some("slot-hidden")
                },
            );
        });
    }
    draw(cx);
    assert_visible("docs", None);
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn attach(view: &Entity<AppWindow>, cx: &mut VisualTestContext, args: Value) {
    let notified = Rc::new(Cell::new(false));
    let notification = notified.clone();
    let _subscription = cx
        .cx
        .update(|cx| cx.observe(view, move |_, _| notification.set(true)));
    assert_ok(view, cx, "browser.attach", args);
    cx.run_until_parked();
    assert!(notified.get(), "attach must notify");
    draw(cx);
}

fn assert_visible(id: &str, reason: Option<&str>) {
    let state = mods::shared(&format!("browser.state.{id}")).unwrap();
    assert_eq!(state["visible"], reason.is_none(), "{state}");
    assert_eq!(state["hiddenReason"], json!(reason), "{state}");
}

fn assert_frame(host: &FakeBrowserHost, id: &str, rect: BrowserRect, visible: bool) {
    let calls = host.calls.borrow();
    assert!(!calls.is_empty());
    assert_eq!(
        calls
            .iter()
            .rev()
            .find(|call| { matches!(call, Call::SyncFrame(name, _, _) if name == id) }),
        Some(&Call::SyncFrame(id.into(), rect, visible)),
        "{calls:?}"
    );
}

fn assert_no_lifecycle(host: &FakeBrowserHost) {
    assert!(
        !host
            .calls
            .borrow()
            .iter()
            .any(|call| matches!(call, Call::Create { .. } | Call::Destroy(_)))
    );
}

fn seed_tabs(view: &Entity<AppWindow>, cx: &mut VisualTestContext) {
    view.update_in(cx, |this, window, cx| {
        let pane = super::Node::block(
            "seed",
            super::Content::Mod {
                name: "slot".into(),
                props: Value::Null,
            },
        );
        this.model.add_space(
            "space",
            "test",
            "/",
            super::Tab::with_pane("seed-tab", "", pane),
        );
        this.documents.entry(String::new()).or_default().available = true;
        this.sync(window, cx);
    });
    draw(cx);
}

fn assert_overlays(view: &Entity<AppWindow>, cx: &mut VisualTestContext, host: &FakeBrowserHost) {
    host.calls.borrow_mut().clear();
    assert_ok(view, cx, "browser.focus", json!({"id":"docs"}));
    let platform_window = cx.platform_test_window();
    let position = point(px(50.), px(50.));
    let native_id = platform_window
        .hit_test_native_view(position)
        .expect("visible browser must be hit");
    assert_eq!(platform_window.focused_native_view(), Some(native_id));
    overlay(view, cx, Some("dialog"));
    assert_eq!(platform_window.hit_test_native_view(position), None);
    assert_eq!(platform_window.focused_native_view(), None);
    assert_visible("docs", Some("overlay"));
    let rect = BrowserRect {
        x: 10.,
        y: 10.,
        width: 120.,
        height: 580.,
    };
    assert_frame(host, "docs", rect, false);
    cx.simulate_visibility_change(gpui::WindowVisibility::Hidden);
    draw(cx);
    assert_visible("docs", Some("window-hidden"));
    cx.simulate_visibility_change(gpui::WindowVisibility::Visible);
    draw(cx);
    assert_eq!(platform_window.hit_test_native_view(position), None);
    assert_visible("docs", Some("overlay"));
    overlay(view, cx, None);
    assert_eq!(
        platform_window.hit_test_native_view(position),
        Some(native_id)
    );
    assert_visible("docs", None);
    assert_frame(host, "docs", rect, true);
    assert_no_lifecycle(host);
    host.calls.borrow_mut().clear();
    overlay(view, cx, Some("toast"));
    assert_eq!(
        platform_window.hit_test_native_view(position),
        Some(native_id)
    );
    assert_visible("docs", None);
    assert!(
        !host
            .calls
            .borrow()
            .iter()
            .any(|call| matches!(call, Call::SyncFrame(_, _, false)))
    );
    overlay(view, cx, None);
    assert_eq!(
        platform_window.hit_test_native_view(position),
        Some(native_id)
    );
    cx.simulate_visibility_change(gpui::WindowVisibility::Hidden);
    draw(cx);
    assert_visible("docs", Some("window-hidden"));
    cx.simulate_visibility_change(gpui::WindowVisibility::Visible);
    draw(cx);
    assert_visible("docs", None);
    assert_frame(host, "docs", rect, true);
    assert_no_lifecycle(host);
}

fn overlay(view: &Entity<AppWindow>, cx: &mut VisualTestContext, kind: Option<&str>) {
    let request = match kind {
        Some(kind) => mods::Request::OpenOverlay {
            id: "probe-overlay".into(),
            spec: json!({"kind":kind, "mod":"slot", "width":100, "height":50}),
        },
        None => mods::Request::CloseOverlay {
            id: "probe-overlay".into(),
        },
    };
    view.update_in(cx, |this, window, cx| this.handle(request, window, cx));
    draw(cx);
    assert_eq!(
        view.read_with(cx, |this, _| this.overlays.len()),
        usize::from(kind.is_some())
    );
}

fn assert_rebinding(view: &Entity<AppWindow>, cx: &mut VisualTestContext, host: &FakeBrowserHost) {
    assert!(view.read_with(cx, |this, _| this.copies["other"].root.is_some()));
    host.calls.borrow_mut().clear();
    attach(view, cx, json!({"id":"docs", "slot":"other"}));
    let other = BrowserRect {
        x: 130.,
        y: 10.,
        width: 80.,
        height: 580.,
    };
    assert_frame(host, "docs", other, true);
    assert_ok(view, cx, "layout.hide", json!({"id":"main"}));
    draw(cx);
    let shifted = BrowserRect { x: 10., ..other };
    assert_frame(host, "docs", shifted, true);
    assert_visible("docs", None);
    assert_eq!(mods::shared("browser.state.docs").unwrap()["slot"], "other");
    attach(view, cx, json!({"id":"docs", "slot":"hidden"}));
    assert_frame(host, "docs", shifted, false);
    assert_visible("docs", Some("slot-hidden"));
    assert_no_lifecycle(host);
    host.emit(event(2, "same generation"));
    cx.run_until_parked();
    assert_eq!(
        mods::shared("browser.state.docs").unwrap()["title"],
        "same generation"
    );
    assert_ok(view, cx, "layout.show", json!({"id":"main"}));
    attach(view, cx, json!({"id":"docs", "slot":"main"}));
    assert_visible("docs", None);
}

fn new_pane(
    view: &Entity<AppWindow>,
    cx: &mut VisualTestContext,
    name: &str,
    args: Value,
) -> Value {
    let reply = run(view, cx, name, args);
    assert!(reply.get("error").is_none(), "{name}: {reply}");
    assert!(
        reply["pane"].as_str().is_some_and(|pane| !pane.is_empty()),
        "{reply}"
    );
    draw(cx);
    reply
}

fn latest_rect(host: &FakeBrowserHost, id: &str) -> BrowserRect {
    host.calls
        .borrow()
        .iter()
        .rev()
        .find_map(|call| match call {
            Call::SyncFrame(name, rect, true) if name == id => Some(*rect),
            _ => None,
        })
        .expect("a visible frame must have reached the host")
}

fn assert_tabs(view: &Entity<AppWindow>, cx: &mut VisualTestContext, host: &FakeBrowserHost) {
    seed_tabs(view, cx);
    let reply = new_pane(view, cx, "tab.new", json!({"mod":"slot"}));
    attach(view, cx, json!({"id":"pane", "slot":reply["pane"]}));
    let rect = latest_rect(host, "pane");
    assert!(rect.width > 0. && rect.height > 0.);
    assert_ne!(rect, latest_rect(host, "docs"));
    assert_visible("pane", None);
    assert_visible("docs", None);
    host.calls.borrow_mut().clear();
    assert_ok(view, cx, "tab.select", json!({"id":"seed-tab"}));
    draw(cx);
    assert_visible("pane", Some("slot-hidden"));
    assert_frame(host, "pane", rect, false);
    assert_visible("docs", None);
    assert!(
        !host
            .calls
            .borrow()
            .iter()
            .any(|call| { matches!(call, Call::SyncFrame(id, _, _) if id == "docs") })
    );
    assert_ok(view, cx, "tab.select", json!({"id":reply["tab"]}));
    draw(cx);
    assert_visible("pane", None);
    assert_frame(host, "pane", rect, true);
    assert_no_lifecycle(host);
    assert_pane_close(view, cx, host, &reply["pane"]);
    host.calls.borrow_mut().clear();
    assert_ok(
        view,
        cx,
        "tab.close",
        json!({"id":reply["tab"], "confirmed":true}),
    );
    draw(cx);
    assert_destroyed(host, "pane");
    assert_visible("docs", None);
}

fn assert_destroyed(host: &FakeBrowserHost, id: &str) {
    assert!(
        host.calls.borrow().contains(&Call::Destroy(id.into())),
        "missing destroy for {id}"
    );
    assert_eq!(mods::shared(&format!("browser.state.{id}")), None);
}

fn assert_pane_close(
    view: &Entity<AppWindow>,
    cx: &mut VisualTestContext,
    host: &FakeBrowserHost,
    pane: &Value,
) {
    let split = new_pane(
        view,
        cx,
        "pane.split",
        json!({"pane":pane, "direction":"right", "mod":"slot"}),
    );
    attach(view, cx, json!({"id":"split", "slot":split["pane"]}));
    assert_visible("split", None);
    assert_visible("pane", None);
    let target = latest_rect(host, "pane");
    let platform_window = cx.platform_test_window();
    let native_id = platform_window
        .hit_test_native_view(point(
            px((target.x + target.width / 2.) as f32),
            px((target.y + target.height / 2.) as f32),
        ))
        .expect("pane browser must receive clicks");
    view.update_in(cx, |this, window, cx| {
        this.focus.focus(window, cx);
        this.focused_block = Some("other-control".into());
        assert_ne!(this.focused_pane.as_deref(), pane.as_str());
    });
    assert_eq!(platform_window.focused_native_view(), None);
    platform_window.simulate_native_view_focused(native_id);
    draw(cx);
    view.update_in(cx, |this, window, cx| {
        assert!(this.browser.is_view_focused("pane", window, cx));
        assert_eq!(this.browser.focused_slot(window, cx), pane.as_str());
        assert_eq!(this.focused_pane.as_deref(), pane.as_str());
        assert!(this.focused_block.is_none());
    });
    host.calls.borrow_mut().clear();
    assert_ok(view, cx, "pane.close", json!({"pane":split["pane"]}));
    draw(cx);
    assert_destroyed(host, "split");
    assert_visible("pane", None);
    assert_visible("docs", None);
    assert!(!host.calls.borrow().contains(&Call::Destroy("pane".into())));
}

fn assert_layout_lifecycle(
    view: &Entity<AppWindow>,
    cx: &mut VisualTestContext,
    host: &FakeBrowserHost,
) {
    attach(view, cx, json!({"id":"hidden", "slot":"hidden"}));
    attach(view, cx, json!({"id":"survivor", "slot":"seed"}));
    assert_visible("survivor", None);
    assert_visible("hidden", Some("slot-hidden"));
    assert!(view.read_with(cx, |this, _| {
        this.owned_mods().contains_key("hidden") && !this.copies.contains_key("hidden")
    }));
    host.calls.borrow_mut().clear();
    assert_ok(view, cx, "layout.switch", json!({"name":"second"}));
    draw(cx);
    assert_destroyed(host, "docs");
    assert_destroyed(host, "hidden");
    assert_visible("survivor", None);
    assert_eq!(
        view.read_with(cx, |this, _| this.copies["main"].inst.name.clone()),
        "replacement"
    );
    assert_same_slot_replacement(view, cx, host);
    attach(view, cx, json!({"id":"removed", "slot":"main"}));
    let mut without_main = layout("slot");
    without_main["children"]
        .as_array_mut()
        .unwrap()
        .retain(|node| node["id"] != "main");
    std::fs::write(
        mods::app_dir().join("layouts/third.json"),
        without_main.to_string(),
    )
    .unwrap();
    host.calls.borrow_mut().clear();
    assert_ok(view, cx, "layout.switch", json!({"name":"third"}));
    draw(cx);
    assert_destroyed(host, "removed");
    assert_visible("survivor", None);
    assert_ok(view, cx, "browser.destroy", json!({"id":"survivor"}));
    assert_eq!(cx.platform_test_window().attached_native_view_count(), 0);
}

fn assert_same_slot_replacement(
    view: &Entity<AppWindow>,
    cx: &mut VisualTestContext,
    host: &FakeBrowserHost,
) {
    attach(view, cx, json!({"id":"replaced", "slot":"main"}));
    assert_visible("replaced", None);
    host.calls.borrow_mut().clear();
    assert_ok(view, cx, "layout.set", json!({"layout":layout("slot")}));
    draw(cx);
    assert_destroyed(host, "replaced");
    assert_visible("survivor", None);
}

fn storage_paths() -> Vec<std::path::PathBuf> {
    let mut paths: Vec<_> = std::fs::read_dir(mods::app_dir().join("data/probe"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    paths
}

fn assert_layout_detaches_all_views(
    view: &Entity<AppWindow>,
    cx: &mut VisualTestContext,
    host: &FakeBrowserHost,
) {
    let platform_window = cx.platform_test_window();
    assert_eq!(platform_window.attached_native_view_count(), 0);
    attach(view, cx, json!({"id":"replaced-only", "slot":"main"}));
    assert_eq!(platform_window.attached_native_view_count(), 1);
    assert_ok(
        view,
        cx,
        "layout.set",
        json!({"layout":layout("replacement")}),
    );
    draw(cx);
    assert_destroyed(host, "replaced-only");
    assert_eq!(platform_window.attached_native_view_count(), 0);

    attach(view, cx, json!({"id":"removed-only", "slot":"main"}));
    assert_eq!(platform_window.attached_native_view_count(), 1);
    assert_ok(view, cx, "layout.switch", json!({"name":"second"}));
    draw(cx);
    assert_destroyed(host, "removed-only");
    assert_eq!(platform_window.attached_native_view_count(), 0);

    attach(view, cx, json!({"id":"unowned-only", "slot":"main"}));
    assert_eq!(platform_window.attached_native_view_count(), 1);
    let mut without_main = layout("replacement");
    without_main["children"]
        .as_array_mut()
        .unwrap()
        .retain(|node| node["id"] != "main");
    assert_ok(view, cx, "layout.set", json!({"layout":without_main}));
    draw(cx);
    assert_destroyed(host, "unowned-only");
    assert_eq!(platform_window.attached_native_view_count(), 0);
}

fn stored_props(path: &std::path::Path) -> Value {
    let store: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    serde_json::from_str(store["props"].as_str().unwrap()).unwrap()
}

fn reference_store(
    view: &Entity<AppWindow>,
    cx: &mut VisualTestContext,
    authored: &Value,
) -> std::path::PathBuf {
    let mut reference = layout("slot");
    reference["children"].as_array_mut().unwrap().push(json!({
        "id":"authored", "type":"block", "content":{"mod":"probe", "props":authored}
    }));
    assert_ok(view, cx, "layout.set", json!({"layout":reference}));
    draw(cx);
    let path = storage_paths()
        .into_iter()
        .find(|path| stored_props(path) == *authored)
        .expect("the standalone mod must persist authored props through JS localStorage");
    if authored.is_null() {
        assert_eq!(path.file_name().unwrap(), "store.json");
    }
    path
}

fn assert_pane_props(view: &Entity<AppWindow>, cx: &mut VisualTestContext) {
    let cases = [
        (None, json!({"pane":"$pane"})),
        (Some(Value::Null), json!({"pane":"$pane"})),
        (
            Some(json!({"mode":"test"})),
            json!({"mode":"test", "pane":"$pane"}),
        ),
        (Some(json!({"pane":"explicit"})), json!({"pane":"explicit"})),
        (Some(json!(["array"])), json!(["array"])),
        (Some(json!(42)), json!(42)),
    ];
    for command in ["tab.new", "pane.split"] {
        for (props, expected) in &cases {
            assert_pane_props_case(view, cx, command, props.as_ref(), expected.clone());
        }
    }
}

fn assert_pane_props_case(
    view: &Entity<AppWindow>,
    cx: &mut VisualTestContext,
    command: &str,
    props: Option<&Value>,
    mut expected: Value,
) {
    let authored = props.cloned().unwrap_or(Value::Null);
    let storage = reference_store(view, cx, &authored);
    let paths = storage_paths();
    let mut args = json!({"mod":"probe"});
    if command == "pane.split" {
        args["pane"] = json!("seed");
        args["direction"] = json!("right");
    }
    if let Some(props) = props {
        args["props"] = props.clone();
    }
    let reply = new_pane(view, cx, command, args);
    let pane = reply["pane"].as_str().unwrap();
    if expected["pane"] == "$pane" {
        expected["pane"] = json!(pane);
    }
    let persisted = model_props(view, cx, pane);
    assert_eq!(
        persisted, authored,
        "{command} must retain authored props in the model"
    );
    assert_eq!(
        storage_paths(),
        paths,
        "{command} must reuse authored storage identity"
    );
    assert_eq!(
        stored_props(&storage),
        expected,
        "{command} JS herdr.props()"
    );
    let (close, args) = if command == "tab.new" {
        ("tab.close", json!({"id":reply["tab"], "confirmed":true}))
    } else {
        ("pane.close", json!({"pane":pane}))
    };
    assert_ok(view, cx, close, args);
    assert_ok(view, cx, "layout.set", json!({"layout":layout("slot")}));
    draw(cx);
}

fn model_props(view: &Entity<AppWindow>, cx: &mut VisualTestContext, pane: &str) -> Value {
    view.read_with(cx, |this, _| {
        let node = this.model.tab_of(pane).unwrap().root.find(pane).unwrap();
        match node.content() {
            Some(super::Content::Mod { props, .. }) => props.clone(),
            _ => panic!("command must create a mod pane"),
        }
    })
}

#[gpui::test]
fn browser_window(cx: &mut TestAppContext) {
    if std::env::var("HERDR_TEST_BROWSER").as_deref() != Ok("1") {
        return;
    }
    let (view, cx, saved) = open_window(cx);
    assert_unsupported(&view, cx);
    let host = view.update_in(cx, |this, window, cx| this.install_fake_browser(window, cx));
    assert_commands(&view, cx, &host);
    assert_native_view_focus(&view, cx);
    #[cfg(target_os = "macos")]
    assert_reserved_native_actions(cx);
    assert_events(cx, &host);
    assert_reuse(&view, cx, &host);
    mods::finish_shared();
    assert_eq!(
        std::fs::read(mods::app_dir().join("shared.json")).unwrap(),
        saved
    );
    assert_frame_lifecycle(&view, cx, &host);
    assert_same_slot_views(&view, cx);
    assert_hidden_tab_swap(&view, cx, &host);
    assert_content_mask(&view, cx);
    assert_overlays(&view, cx, &host);
    assert_rebinding(&view, cx, &host);
    assert_tabs(&view, cx, &host);
    assert_layout_lifecycle(&view, cx, &host);
    assert_pane_props(&view, cx);
    assert_layout_detaches_all_views(&view, cx, &host);
    assert_close_cancels_event_task(&view, cx);
    attach(&view, cx, json!({"id":"docs", "slot":"other"}));
    host.calls.borrow_mut().clear();
    let platform_window = cx.platform_test_window();
    assert_eq!(platform_window.attached_native_view_count(), 1);
    let destroy_checks = Rc::new(Cell::new(0));
    let observed_checks = destroy_checks.clone();
    let observed_window = platform_window.clone();
    host.on_destroy(move |_| {
        assert_eq!(
            observed_window.attached_native_view_count(),
            0,
            "detach must precede host destruction"
        );
        observed_checks.set(observed_checks.get() + 1);
    });
    view.update_in(cx, |_, window, _| {
        window.remove_window();
    });
    drop(view);
    cx.cx.update(|_| {});
    cx.run_until_parked();
    assert_eq!(platform_window.attached_native_view_count(), 0);
    assert_eq!(destroy_checks.get(), 1);
    assert!(
        host.calls
            .borrow()
            .iter()
            .any(|call| call == &Call::Destroy("docs".into()))
    );
    assert_eq!(mods::shared("browser.state.docs"), None);
    assert_ephemeral_not_saved(&saved);
}

fn assert_close_cancels_event_task(view: &Entity<AppWindow>, cx: &mut VisualTestContext) {
    let (sender, receiver) = async_channel::unbounded();
    view.update_in(cx, |this, window, cx| {
        this.browser.start_events(receiver, window, cx);
    });
    cx.run_until_parked();
    assert!(!sender.is_closed());
    view.update_in(cx, |this, _, _| {
        this.browser.close();
        this.browser.close();
    });
    cx.run_until_parked();
    assert!(
        sender.is_closed(),
        "closing the surface must stop its event task"
    );
}

fn assert_ephemeral_not_saved(saved: &[u8]) {
    mods::set_shared("sentinel".into(), json!("round3"));
    mods::finish_shared();
    let persisted: Value =
        serde_json::from_slice(&std::fs::read(mods::app_dir().join("shared.json")).unwrap())
            .unwrap();
    let saved: Value = serde_json::from_slice(saved).unwrap();
    let browser_keys = |value: &Value| -> serde_json::Map<String, Value> {
        value
            .as_object()
            .unwrap()
            .iter()
            .filter(|(key, _)| key.starts_with("browser."))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    };
    assert_eq!(persisted["sentinel"], "round3");
    assert_eq!(browser_keys(&persisted), browser_keys(&saved));
}

#[::core::prelude::v1::test]
fn divider_drag_across_browser_native_view_in_isolation() {
    let home = crate::test_tmp().join(format!("herdr-browser-divider-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "window::browser_tests::divider_drag_across_browser_native_view",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("HERDR_APP_HOME", &home)
        .env("HERDR_TEST_BROWSER", "1")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(home);
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success() && log.contains("1 passed"), "{log}");
}

#[gpui::test]
fn divider_drag_across_browser_native_view(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton};
    if std::env::var("HERDR_TEST_BROWSER").as_deref() != Ok("1") {
        return;
    }
    let home = mods::app_dir();
    mods::write_workspace().unwrap();
    std::fs::create_dir_all(home.join("layouts")).unwrap();
    let layout = json!({
        "id": "test", "type": "row", "gap": 3, "titlebar": "none",
        "children": [
            { "id": "workspace", "type": "block", "content": { "mod": "slot" } },
            { "id": "browser", "type": "block", "size": { "px": 360 }, "content": { "mod": "slot" } }
        ]
    });
    std::fs::write(home.join("layouts/test.json"), layout.to_string()).unwrap();
    write_mods();
    std::fs::write(
        home.join("shared.json"),
        br#"{ "layout":"test", "frame.welcomed":"test" }"#,
    )
    .unwrap();
    cx.update(mods::init);
    let requests = mods::install_policy();
    let (view, cx) = cx.add_window_view(|window, cx| {
        AppWindow::with_file_events(crate::hc::offline(), requests, None, window, cx)
    });
    view.update_in(cx, |this, window, cx| {
        this.install_fake_browser(window, cx);
    });
    assert_ok(
        &view,
        cx,
        "browser.attach",
        json!({ "id": "docs", "slot": "browser" }),
    );
    cx.simulate_resize(size(px(900.), px(600.)));
    draw(cx);

    let platform_window = cx.platform_test_window();
    let right = view.read_with(cx, |this, _| this.bounds.borrow()["browser"]);
    let overhang = point(right.left() + px(1.), right.center().y);
    let deep_inside = point(right.right() - px(40.), right.center().y);
    let drag_target = point(right.left() + px(100.), right.center().y);

    assert_eq!(
        platform_window.hit_test_native_view(overhang),
        None,
        "divider handle overhang must sit above the right sibling's native view"
    );
    let native_id = platform_window
        .hit_test_native_view(deep_inside)
        .expect("browser native view must remain hittable away from the divider");

    cx.simulate_mouse_down(overhang, MouseButton::Left, Modifiers::default());
    view.read_with(cx, |this, _| {
        assert!(
            this.drag.is_some(),
            "pressing the overhang must start a drag"
        );
    });

    // Move deep over the native view before a redraw to prove capture-phase tracking works immediately.
    cx.simulate_mouse_move(drag_target, MouseButton::Left, Modifiers::default());
    let browser_width = |cx: &VisualTestContext| {
        view.read_with(cx, |this, _| match this.chrome.children()[1].size {
            Some(super::Span::Px { px }) => px,
            other => panic!("expected px size on browser block, got {other:?}"),
        })
    };
    let moved_width = browser_width(cx);
    assert!(
        moved_width < 360.0,
        "dragging right over the browser must shrink the browser column immediately (got {moved_width})"
    );

    draw(cx);
    assert_eq!(
        platform_window.hit_test_native_view(deep_inside),
        None,
        "active divider drag shield must occlude the native view"
    );

    let release_target = drag_target + point(px(20.), px(0.));
    cx.simulate_mouse_move(release_target, MouseButton::Left, Modifiers::default());
    let final_width = browser_width(cx);
    assert!(
        final_width < moved_width,
        "continued drag over the occluded browser must keep resizing ({final_width} vs {moved_width})"
    );
    cx.simulate_mouse_up(release_target, MouseButton::Left, Modifiers::default());
    view.read_with(cx, |this, _| {
        assert!(this.drag.is_none(), "mouse up must end the divider drag");
    });

    draw(cx);
    assert_eq!(
        platform_window.hit_test_native_view(deep_inside),
        Some(native_id),
        "ending the drag must restore native view hit testing"
    );
}
