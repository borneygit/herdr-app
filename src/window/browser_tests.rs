//! Exercises the real command dispatcher and queued callback task in an isolated app.

use super::AppWindow;
use crate::{
    browser::{
        fake::{Call, FakeBrowserHost},
        BrowserEvent, BrowserManager, BrowserPageState,
    },
    mods,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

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
    std::fs::write(
        home.join("layouts/test.json"),
        r#"{"id":"test","type":"row","children":[]}"#,
    )
    .unwrap();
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

impl AppWindow {
    fn install_fake_browser(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> FakeBrowserHost {
        self.close_browsers();
        let (sender, receiver) = async_channel::unbounded::<BrowserEvent>();
        let host = FakeBrowserHost::new(sender);
        self.browser = BrowserManager::new(Box::new(host.clone()));
        self.start_browser_events(receiver, window, cx);
        host
    }
}

fn run(view: &Entity<AppWindow>, cx: &mut VisualTestContext, name: &str, args: Value) -> Value {
    view.update_in(cx, |this, window, cx| {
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
    assert_eq!(
        run(view, cx, "browser.attach", json!({"id": "bad.id", "slot": "main"})),
        json!({"error": "id must match [A-Za-z0-9_-]{1,64}"})
    );
    assert_eq!(
        run(view, cx, "browser.attach", json!({"id": "docs"})),
        json!({"error": "browser.attach needs slot"})
    );
    assert_eq!(
        run(view, cx, "browser.navigate", json!({"id": "unknown", "url": "about:blank"})),
        json!({"error": "unknown browser id \"unknown\""})
    );
    assert_ok(
        view,
        cx,
        "browser.attach",
        json!({"id": "docs", "slot": "main", "insets": {"top": 3}}),
    );
    for url in [
        "http://example.test",
        "https://example.test",
        "file:///tmp/doc.html",
        "about:blank",
        "custom+scheme:path",
    ] {
        assert_ok(
            view,
            cx,
            "browser.navigate",
            json!({"id": "docs", "url": url}),
        );
    }
    for name in ["back", "forward", "reload", "stop", "focus"] {
        assert_ok(view, cx, &format!("browser.{name}"), json!({"id": "docs"}));
    }
    let calls = host.calls.borrow();
    assert_eq!(calls.len(), 11);
    assert_eq!(
        calls[0],
        Call::Create {
            id: "docs".into(),
            generation: 1,
            url: "about:blank".into()
        }
    );
    assert_eq!(
        calls[3],
        Call::Navigate("docs".into(), "file:///tmp/doc.html".into())
    );
    assert_eq!(
        &calls[6..],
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
            error: Some("navigation failed".into()),
        },
    }
}

fn assert_events(cx: &mut VisualTestContext, host: &FakeBrowserHost) {
    host.emit(event(1, "first"));
    host.emit(event(1, "final"));
    assert_eq!(mods::shared("browser.state.docs").unwrap()["title"], "");
    cx.run_until_parked();
    assert_eq!(
        mods::shared("browser.state.docs"),
        Some(json!({
            "id":"docs", "slot":"main", "url":"file:///tmp/doc.html", "title":"final",
            "loading":true, "canGoBack":true, "canGoForward":true,
            "error":"navigation failed", "visible":false, "hiddenReason":"slot-hidden"
        }))
    );
    let mut recovered = event(1, "loaded");
    recovered.page.loading = false;
    recovered.page.can_go_forward = false;
    recovered.page.error = None;
    host.emit(recovered);
    cx.run_until_parked();
    let state = mods::shared("browser.state.docs").unwrap();
    assert_eq!(state["loading"], false);
    assert_eq!(state["canGoForward"], false);
    assert_eq!(state["error"], Value::Null);
}

fn assert_reuse(view: &Entity<AppWindow>, cx: &mut VisualTestContext, host: &FakeBrowserHost) {
    assert_ok(view, cx, "browser.destroy", json!({"id":"docs"}));
    host.emit(event(1, "destroyed"));
    cx.run_until_parked();
    assert_eq!(mods::shared("browser.state.docs"), None);
    assert_ok(
        view,
        cx,
        "browser.attach",
        json!({"id":"docs", "slot":"main"}),
    );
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

#[gpui::test]
fn browser_window(cx: &mut TestAppContext) {
    if std::env::var("HERDR_TEST_BROWSER").as_deref() != Ok("1") {
        return;
    }
    let (view, cx, saved) = open_window(cx);
    assert_unsupported(&view, cx);
    let host = view.update_in(cx, |this, window, cx| this.install_fake_browser(window, cx));
    assert_commands(&view, cx, &host);
    assert_events(cx, &host);
    assert_reuse(&view, cx, &host);
    view.update_in(cx, |_, window, _| {
        window.remove_window();
    });
    drop(view);
    cx.cx.update(|_| {});
    cx.run_until_parked();
    assert!(host
        .calls
        .borrow()
        .iter()
        .any(|call| call == &Call::Destroy("docs".into())));
    assert_eq!(mods::shared("browser.state.docs"), None);
    mods::finish_shared();
    assert_eq!(
        std::fs::read(mods::app_dir().join("shared.json")).unwrap(),
        saved
    );
}
