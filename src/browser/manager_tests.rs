use super::{
    args,
    fake::{Call, FakeBrowserHost},
    unsupported::UnsupportedBrowserHost,
    BrowserEvent, BrowserHost, BrowserManager, BrowserPageState,
};
use serde_json::json;

#[test]
fn attach_creates_hidden_instance_and_publishes_complete_state() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    let updates = manager
        .command("browser.attach", &json!({"id": "docs", "slot": "main"}))
        .unwrap();
    assert_eq!(
        *host.calls.borrow(),
        vec![Call::Create {
            id: "docs".into(),
            generation: 1,
            url: "about:blank".into()
        }]
    );
    assert_eq!(
        updates,
        vec![(
            "browser.state.docs".into(),
            Some(json!({
                "id": "docs", "slot": "main", "url": "about:blank", "title": "",
                "loading": false, "canGoBack": false, "canGoForward": false,
                "error": null, "visible": false, "hiddenReason": "slot-hidden"
            }))
        )]
    );
}

#[test]
fn attach_rebinds_existing_instance_without_creating_and_updates_slot() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    manager
        .command("browser.attach", &json!({"id": "docs", "slot": "main"}))
        .unwrap();
    host.calls.borrow_mut().clear();

    let updates = manager
        .command(
            "browser.attach",
            &json!({"id": "docs", "slot": "sidebar", "insets": {"left": 4}}),
        )
        .unwrap();
    assert!(host.calls.borrow().is_empty());
    assert_eq!(updates[0].0, "browser.state.docs");
    assert_eq!(updates[0].1.as_ref().unwrap()["slot"], "sidebar");
    assert_eq!(updates[0].1.as_ref().unwrap()["visible"], false);
    assert_eq!(updates[0].1.as_ref().unwrap()["hiddenReason"], "slot-hidden");
}

#[test]
fn attach_rebind_navigates_before_mutating_and_rolls_back_on_failure() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    manager
        .command(
            "browser.attach",
            &json!({"id": "docs", "slot": "main", "insets": {"top": 2}}),
        )
        .unwrap();
    host.calls.borrow_mut().clear();
    manager
        .command(
            "browser.attach",
            &json!({"id": "docs", "slot": "sidebar", "url": "https://example.test", "insets": {"left": 4}}),
        )
        .unwrap();
    assert_eq!(host.calls.borrow().as_slice(), &[Call::Navigate("docs".into(), "https://example.test".into())]);

    *host.fail_next.borrow_mut() = Some("navigate failed".into());
    let error = manager
        .command(
            "browser.attach",
            &json!({"id": "docs", "slot": "other", "url": "https://failed.test", "insets": {"right": 8}}),
        )
        .unwrap_err();
    assert_eq!(error, "navigate failed");
    assert!(manager
        .command("browser.attach", &json!({"id": "docs", "slot": "sidebar"}))
        .unwrap()
        .is_empty());
}

#[test]
fn arguments_accept_file_and_about_urls_and_reject_invalid_shapes() {
    for url in [
        "http://example.test",
        "https://example.test",
        "file:///tmp/a.html",
        "about:blank",
    ] {
        assert_eq!(args::url(&json!({"url": url})).unwrap(), url);
    }
    for value in [
        json!({"url": ""}),
        json!({"url": "no-scheme"}),
        json!({"url": "http://bad path"}),
    ] {
        assert!(args::url(&value).is_err(), "accepted {value}");
    }
    assert!(args::insets(&json!({"insets": {"top": 2.5}})).is_ok());
    for value in [
        json!({"insets": null}),
        json!({"insets": {"top": -1}}),
        json!({"insets": {"diagonal": 1}}),
    ] {
        assert!(args::insets(&value).is_err(), "accepted {value}");
    }
}

#[test]
fn arguments_reject_boundary_ids_slots_and_required_types() {
    assert!(args::id(&json!({"id": ""})).is_err());
    assert!(args::id(&json!({"id": "a".repeat(65)})).is_err());
    for id in ["with.dot", "with/slash"] {
        assert!(args::id(&json!({"id": id})).is_err());
    }
    for slot in ["", "   ", "overlay:foo", "pane#frame"] {
        assert!(args::slot(&json!({"slot": slot})).is_err());
    }
    assert!(args::id(&json!({})).is_err());
    assert!(args::slot(&json!({})).is_err());
    assert!(args::url(&json!({})).is_err());
    assert!(args::id(&json!({"id": 1})).is_err());
    assert!(args::slot(&json!({"slot": false})).is_err());
    assert!(args::url(&json!({"url": "http://bad\u{0}path"})).is_err());
    assert!(args::insets(&json!({"insets": []})).is_err());
    assert!(args::insets(&json!({"insets": {"top": "1"}})).is_err());
    assert!(args::insets(&json!({"insets": {"top": null}})).is_err());
}

#[test]
fn host_failures_leave_create_navigate_and_destroy_state_consistent() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    *host.fail_next.borrow_mut() = Some("create failed".into());
    assert_eq!(
        manager.command("browser.attach", &json!({"id": "docs", "slot": "main"})),
        Err("create failed".into())
    );
    assert_eq!(
        manager.command("browser.navigate", &json!({"id": "docs", "url": "about:blank"})),
        Err("unknown browser id \"docs\"".into())
    );
    manager
        .command("browser.attach", &json!({"id": "docs", "slot": "main"}))
        .unwrap();
    *host.fail_next.borrow_mut() = Some("navigate failed".into());
    assert_eq!(
        manager.command("browser.navigate", &json!({"id": "docs", "url": "https://failed.test"})),
        Err("navigate failed".into())
    );
    *host.fail_next.borrow_mut() = Some("destroy failed".into());
    assert_eq!(
        manager.command("browser.destroy", &json!({"id": "docs"})),
        Err("destroy failed".into())
    );
    assert!(manager
        .command("browser.navigate", &json!({"id": "docs", "url": "about:blank"}))
        .is_ok());
}

#[test]
fn unknown_ids_error_and_stale_events_are_ignored() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host));
    assert!(manager
        .command(
            "browser.navigate",
            &json!({"id": "missing", "url": "about:blank"})
        )
        .is_err());
    manager
        .command("browser.attach", &json!({"id": "docs", "slot": "main"}))
        .unwrap();
    assert!(manager
        .apply_events([BrowserEvent {
            id: "docs".into(),
            generation: 99,
            page: BrowserPageState {
                url: "about:blank".into(),
                title: "stale".into(),
                ..Default::default()
            },
        }])
        .is_empty());
}

#[test]
fn unsupported_host_reports_platform_and_deterministic_errors() {
    let mut host = UnsupportedBrowserHost;
    let capabilities = host.capabilities();
    assert!(!capabilities.supported);
    assert_eq!(
        host.create("id", 1, "about:blank"),
        Err(format!(
            "browser is not supported on {}",
            std::env::consts::OS
        ))
    );
}
