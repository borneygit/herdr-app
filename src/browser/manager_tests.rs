use super::{
    BrowserEvent, BrowserHost, BrowserInsets, BrowserManager, BrowserPageState, BrowserPageUpdate,
    BrowserRect, EvalRequest, EvalWorld, args,
    fake::{Call, FakeBrowserHost},
    geometry::content_rect,
    unsupported::UnsupportedBrowserHost,
};
use serde_json::json;
use std::collections::{BTreeMap, HashSet};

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
    assert_eq!(
        updates[0].1.as_ref().unwrap()["hiddenReason"],
        "slot-hidden"
    );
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
    assert_eq!(
        host.calls.borrow().as_slice(),
        &[Call::Navigate("docs".into(), "https://example.test".into())]
    );

    *host.fail_next.borrow_mut() = Some("navigate failed".into());
    let error = manager
        .command(
            "browser.attach",
            &json!({"id": "docs", "slot": "other", "url": "https://failed.test", "insets": {"right": 8}}),
        )
        .unwrap_err();
    assert_eq!(error, "navigate failed");
    assert!(
        manager
            .command("browser.attach", &json!({"id": "docs", "slot": "sidebar"}))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn insets_accept_only_nonnegative_known_edges() {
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
    assert!(args::id(&json!({"id": 1})).is_err());
    assert!(args::slot(&json!({"slot": false})).is_err());
    assert!(args::insets(&json!({"insets": []})).is_err());
    assert!(args::insets(&json!({"insets": {"top": "1"}})).is_err());
    assert!(args::insets(&json!({"insets": {"top": null}})).is_err());
}

#[test]
fn url_validation_preserves_command_argument_error_priority() {
    const SYNTAX_ERROR: &str = "url must be non-empty, have a valid scheme followed by ':', and contain no whitespace or control characters";
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    assert_eq!(
        manager.command("browser.navigate", &json!({"id": "docs"})),
        Err("url must be a string".into())
    );
    for url in [json!(null), json!(42), json!(false)] {
        assert_eq!(
            manager.command("browser.navigate", &json!({"id": "docs", "url": url})),
            Err("url must be a string".into())
        );
        assert_eq!(
            manager.command(
                "browser.attach",
                &json!({"id": "docs", "slot": "main", "url": url, "insets": null, "hidden": "yes"})
            ),
            Err("url must be a string".into())
        );
    }
    for url in ["", "bad", "http://bad path"] {
        assert_eq!(
            manager.command("browser.attach", &json!({"id": "docs", "url": url})),
            Err("slot must be a string".into())
        );
        assert_eq!(
            manager.command("browser.navigate", &json!({"id": "docs", "url": url})),
            Err(SYNTAX_ERROR.into())
        );
        assert_eq!(
            manager.command(
                "browser.attach",
                &json!({"id": "docs", "slot": "main", "url": url, "insets": null, "hidden": "yes"})
            ),
            Err(SYNTAX_ERROR.into())
        );
        assert_eq!(
            manager.command(
                "browser.attach",
                &json!({"id": "docs", "slot": "main", "url": url, "hidden": "yes"})
            ),
            Err(SYNTAX_ERROR.into())
        );
    }
    for url in ["http://", "custom+scheme:page"] {
        assert_eq!(
            manager.command("browser.navigate", &json!({"id": "docs", "url": url})),
            Err("unknown browser id \"docs\"".into())
        );
        assert_eq!(
            manager.command("browser.attach", &json!({"id": "docs", "url": url})),
            Err("slot must be a string".into())
        );
        assert_eq!(
            manager.command(
                "browser.attach",
                &json!({"id": "docs", "slot": "main", "url": url, "insets": null, "hidden": "yes"})
            ),
            Err("insets must be an object".into())
        );
        assert_eq!(
            manager.command(
                "browser.attach",
                &json!({"id": "docs", "slot": "main", "url": url, "hidden": "yes"})
            ),
            Err("hidden must be a boolean".into())
        );
    }
    assert!(host.calls.borrow().is_empty());
}

#[test]
fn command_urls_reject_syntax_parse_and_scheme_errors_before_calling_host() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    manager
        .command("browser.attach", &json!({"id": "docs", "slot": "main"}))
        .unwrap();
    host.calls.borrow_mut().clear();
    for (url, error) in [
        (
            "",
            "url must be non-empty, have a valid scheme followed by ':', and contain no whitespace or control characters",
        ),
        (
            "bad",
            "url must be non-empty, have a valid scheme followed by ':', and contain no whitespace or control characters",
        ),
        (
            "http://bad path",
            "url must be non-empty, have a valid scheme followed by ':', and contain no whitespace or control characters",
        ),
        ("http://", "invalid browser URL: empty host"),
        (
            "custom+scheme:page",
            "browser URL scheme \"custom+scheme\" is not allowed",
        ),
    ] {
        for name in ["browser.navigate", "browser.attach"] {
            assert_eq!(
                manager.command(name, &json!({"id": "docs", "slot": "main", "url": url})),
                Err(error.into()),
                "{name}: {url:?}"
            );
        }
    }
    assert!(host.calls.borrow().is_empty());
}

#[test]
fn command_urls_accept_supported_schemes_for_attach_and_navigate() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    for url in [
        "http://example.test",
        "https://example.test",
        "file:///path/that/does/not/exist.html",
        "about:blank",
    ] {
        manager
            .command(
                "browser.attach",
                &json!({"id": "docs", "slot": "main", "url": url}),
            )
            .unwrap();
        assert!(matches!(
            host.calls.borrow().last(),
            Some(Call::Create { url: created, .. }) if created == url
        ));
        manager
            .command("browser.navigate", &json!({"id": "docs", "url": url}))
            .unwrap();
        assert_eq!(
            host.calls.borrow().last(),
            Some(&Call::Navigate("docs".into(), url.into()))
        );
        manager
            .command("browser.destroy", &json!({"id": "docs"}))
            .unwrap();
    }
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
        manager.command(
            "browser.navigate",
            &json!({"id": "docs", "url": "about:blank"})
        ),
        Err("unknown browser id \"docs\"".into())
    );
    manager
        .command("browser.attach", &json!({"id": "docs", "slot": "main"}))
        .unwrap();
    *host.fail_next.borrow_mut() = Some("navigate failed".into());
    assert_eq!(
        manager.command(
            "browser.navigate",
            &json!({"id": "docs", "url": "https://failed.test"})
        ),
        Err("navigate failed".into())
    );
    *host.fail_next.borrow_mut() = Some("destroy failed".into());
    assert_eq!(
        manager.command("browser.destroy", &json!({"id": "docs"})),
        Err("destroy failed".into())
    );
    assert!(
        manager
            .command(
                "browser.navigate",
                &json!({"id": "docs", "url": "about:blank"})
            )
            .is_ok()
    );
}

#[test]
fn unknown_ids_error_and_stale_events_are_ignored() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host));
    assert!(
        manager
            .command(
                "browser.navigate",
                &json!({"id": "missing", "url": "about:blank"})
            )
            .is_err()
    );
    manager
        .command("browser.attach", &json!({"id": "docs", "slot": "main"}))
        .unwrap();
    assert!(
        manager
            .apply_events([BrowserEvent {
                id: "docs".into(),
                generation: 99,
                page: BrowserPageState {
                    url: "about:blank".into(),
                    title: "stale".into(),
                    ..Default::default()
                },
                update: BrowserPageUpdate::Keep,
            }])
            .is_empty()
    );
}

fn lifecycle_event(title: &str, update: BrowserPageUpdate) -> BrowserEvent {
    BrowserEvent {
        id: "docs".into(),
        generation: 1,
        page: BrowserPageState {
            url: "about:blank".into(),
            title: title.into(),
            ..Default::default()
        },
        update,
    }
}

#[test]
fn browser_error_lifecycle_ignores_old_navigation() {
    use BrowserPageUpdate::{Failed, Finished, Started};
    let (mut manager, _, _) = two_instances();
    manager.apply_events([
        lifecycle_event("started A", Started(1)),
        lifecycle_event("started B", Started(2)),
    ]);
    assert!(
        manager
            .apply_events([lifecycle_event(
                "late failure A",
                Failed(1, "A failed".into())
            )])
            .is_empty()
    );
    let updates = manager.apply_events([lifecycle_event("finished B", Finished(2))]);
    assert_eq!(
        updates[0].1.as_ref().unwrap()["error"],
        serde_json::Value::Null
    );
}

#[test]
fn browser_error_lifecycle_keeps_failure_when_loading_stops() {
    use BrowserPageUpdate::{Failed, Keep, Started};
    let (mut manager, _, _) = two_instances();
    let mut failed = lifecycle_event("failed", Failed(1, "connection refused".into()));
    failed.page.loading = true;
    manager.apply_events([lifecycle_event("started", Started(1)), failed]);
    let updates = manager.apply_events([lifecycle_event("failed", Keep)]);
    let state = updates[0].1.as_ref().unwrap();
    assert_eq!(state["loading"], false);
    assert_eq!(state["error"], "connection refused");
}

#[test]
fn browser_error_lifecycle_keeps_termination_after_properties_reset() {
    use BrowserPageUpdate::{Failed, Finished, Keep, ProcessTerminated, Started};
    let (mut manager, _, _) = two_instances();
    let mut terminated = lifecycle_event("old page", ProcessTerminated);
    terminated.page.loading = true;
    manager.apply_events([lifecycle_event("started", Started(1)), terminated]);
    assert!(
        manager
            .apply_events([
                lifecycle_event("late failure", Failed(1, "old error".into())),
                lifecycle_event("late finish", Finished(1)),
            ])
            .is_empty()
    );
    let reset = BrowserEvent {
        page: BrowserPageState::default(),
        ..lifecycle_event("", Keep)
    };
    let updates = manager.apply_events([reset]);
    let state = updates[0].1.as_ref().unwrap();
    assert_eq!(state["url"], "");
    assert_eq!(state["title"], "");
    assert_eq!(state["loading"], false);
    assert_eq!(state["error"], "web content process terminated");
}

#[test]
fn browser_error_lifecycle_preserves_explicit_error_order_in_a_batch() {
    use BrowserPageUpdate::{Finished, Keep, Set, Started};
    let (mut manager, _, _) = two_instances();
    let updates = manager.apply_events([
        lifecycle_event("first", Set("batch error".into())),
        lifecycle_event("second", Keep),
    ]);
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].1.as_ref().unwrap()["error"], "batch error");

    for (title, update) in [("provisional", Started(1)), ("finished", Finished(1))] {
        let updates = manager.apply_events([
            lifecycle_event("policy error", Set("policy error".into())),
            lifecycle_event(title, update),
        ]);
        assert_eq!(updates.len(), 1);
        assert_eq!(
            updates[0].1.as_ref().unwrap()["error"],
            serde_json::Value::Null
        );
    }
}

#[test]
fn browser_error_lifecycle_is_isolated_and_removed_on_teardown() {
    use BrowserPageUpdate::{Failed, Keep, Set, Started};
    let (mut manager, _, _) = two_instances();
    let side_start = BrowserEvent {
        id: "side".into(),
        generation: 2,
        ..lifecycle_event("side started", Started(2))
    };
    manager.apply_events([lifecycle_event("docs started", Started(1)), side_start]);
    let updates = manager.apply_events([lifecycle_event(
        "docs failed",
        Failed(1, "docs error".into()),
    )]);
    assert_eq!(updates[0].1.as_ref().unwrap()["error"], "docs error");
    assert!(
        manager
            .command(
                "browser.navigate",
                &json!({"id": "docs", "url": "custom:page"})
            )
            .is_err()
    );
    let updates = manager.apply_events([lifecycle_event("docs property change", Keep)]);
    assert_eq!(updates[0].1.as_ref().unwrap()["error"], "docs error");
    assert_eq!(
        manager
            .command("browser.destroy", &json!({"id": "docs"}))
            .unwrap(),
        vec![("browser.state.docs".into(), None)],
    );
    let attached = manager
        .command("browser.attach", &json!({"id": "docs", "slot": "main"}))
        .unwrap();
    assert_eq!(
        attached[0].1.as_ref().unwrap()["error"],
        serde_json::Value::Null
    );
    assert!(
        manager
            .apply_events([lifecycle_event("old generation", Set("stale error".into()))])
            .is_empty()
    );
    assert_eq!(
        manager.reconcile_owned(&HashSet::from(["main".into()])),
        (vec![("browser.state.side".into(), None)], vec![]),
    );
    assert_eq!(
        manager.shutdown(),
        (vec![("browser.state.docs".into(), None)], vec![])
    );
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
    let mut manager = BrowserManager::new(Box::new(UnsupportedBrowserHost));
    for url in ["not a URL", "custom:page", "file:///missing.html"] {
        for command in ["browser.attach", "browser.navigate"] {
            assert_eq!(
                manager.command(command, &json!({"id":"docs", "slot":"main", "url":url})),
                Err(format!(
                    "browser is not supported on {}",
                    std::env::consts::OS
                ))
            );
        }
    }
}

#[test]
fn frame_reconciliation_applies_insets_and_coalesces_sync_calls() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    manager
        .command(
            "browser.attach",
            &json!({"id":"docs", "slot":"main", "insets":{"top":4,"left":2}}),
        )
        .unwrap();
    host.calls.borrow_mut().clear();
    let bounds = BTreeMap::from([(
        "main".to_owned(),
        BrowserRect {
            x: 10.,
            y: 20.,
            width: 100.,
            height: 80.,
        },
    )]);
    let (updates, errors) = manager.reconcile_frame(&bounds, true, false);
    assert!(errors.is_empty());
    assert_eq!(
        host.calls.borrow().as_slice(),
        &[Call::SyncFrame(
            "docs".into(),
            BrowserRect {
                x: 12.,
                y: 24.,
                width: 98.,
                height: 76.
            },
            true
        )]
    );
    assert_eq!(updates[0].1.as_ref().unwrap()["visible"], true);
    assert_eq!(
        updates[0].1.as_ref().unwrap()["hiddenReason"],
        serde_json::Value::Null
    );
    host.calls.borrow_mut().clear();
    assert!(manager.reconcile_frame(&bounds, true, false).0.is_empty());
    assert!(host.calls.borrow().is_empty());
}

#[test]
fn frame_reconciliation_prioritizes_overlay_and_slot_hidden_without_destroying() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    manager
        .command("browser.attach", &json!({"id":"docs", "slot":"main"}))
        .unwrap();
    let bounds = BTreeMap::from([(
        "main".to_owned(),
        BrowserRect {
            x: 0.,
            y: 0.,
            width: 20.,
            height: 20.,
        },
    )]);
    manager.reconcile_frame(&bounds, true, false);
    host.calls.borrow_mut().clear();
    let (updates, errors) = manager.reconcile_frame(&BTreeMap::new(), true, false);
    assert!(errors.is_empty());
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].1.as_ref().unwrap()["visible"], false);
    assert_eq!(
        updates[0].1.as_ref().unwrap()["hiddenReason"],
        "slot-hidden"
    );
    assert_eq!(
        host.calls.borrow().as_slice(),
        &[Call::SyncFrame("docs".into(), bounds["main"], false),]
    );
    let (updates, _) = manager.reconcile_frame(&BTreeMap::new(), true, true);
    assert_eq!(updates[0].1.as_ref().unwrap()["hiddenReason"], "overlay");
    assert!(
        !host
            .calls
            .borrow()
            .iter()
            .any(|call| matches!(call, Call::Destroy(_)))
    );
    let (updates, _) = manager.reconcile_frame(&bounds, false, false);
    assert_eq!(
        updates[0].1.as_ref().unwrap()["hiddenReason"],
        "window-hidden"
    );
    let (updates, _) = manager.reconcile_frame(&bounds, true, false);
    assert_eq!(
        updates[0].1.as_ref().unwrap()["hiddenReason"],
        serde_json::Value::Null
    );
}

#[test]
fn focus_requires_visible_instance_and_rejects_pending_destroy() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    manager
        .command("browser.attach", &json!({"id":"docs", "slot":"main"}))
        .unwrap();
    assert_eq!(
        manager.command("browser.focus", &json!({"id":"docs"})),
        Err("browser \"docs\" is not visible".into())
    );

    let bounds = BTreeMap::from([(
        "main".to_owned(),
        BrowserRect {
            width: 20.,
            height: 20.,
            ..Default::default()
        },
    )]);
    assert!(manager.reconcile_frame(&bounds, true, false).1.is_empty());
    host.calls.borrow_mut().clear();
    assert!(
        manager
            .command("browser.focus", &json!({"id":"docs"}))
            .is_ok()
    );
    assert_eq!(
        host.calls.borrow().as_slice(),
        &[Call::Focus("docs".into())]
    );

    *host.fail_next.borrow_mut() = Some("destroy failed".into());
    let (_, errors) = manager.destroy_slots(&HashSet::from(["main".to_owned()]));
    assert_eq!(errors, vec!["browser \"docs\": destroy failed"]);
    assert!(manager.pending_destroy("docs"));
    assert_eq!(
        manager.command("browser.focus", &json!({"id":"docs"})),
        Err("browser \"docs\" is pending destruction".into())
    );
}

#[test]
fn reconcile_owned_destroys_only_unowned_instances_and_cleans_state() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    manager
        .command("browser.attach", &json!({"id":"main", "slot":"one"}))
        .unwrap();
    manager
        .command("browser.attach", &json!({"id":"side", "slot":"two"}))
        .unwrap();
    let (updates, errors) = manager.reconcile_owned(&HashSet::from(["one".to_owned()]));
    assert!(errors.is_empty());
    assert_eq!(updates, vec![("browser.state.side".into(), None)]);
    assert!(
        host.calls
            .borrow()
            .iter()
            .any(|call| call == &Call::Destroy("side".into()))
    );
    assert!(manager.has_slot("one"));
    assert!(!manager.has_slot("two"));
}

#[test]
fn content_rect_rejects_empty_negative_and_nan_dimensions() {
    let rect = BrowserRect {
        x: 10.,
        y: 20.,
        width: 30.,
        height: 40.,
    };
    assert_eq!(
        content_rect(
            rect,
            BrowserInsets {
                left: 3.,
                top: 4.,
                ..Default::default()
            }
        ),
        Some(BrowserRect {
            x: 13.,
            y: 24.,
            width: 27.,
            height: 36.
        })
    );
    assert!(
        content_rect(
            rect,
            BrowserInsets {
                right: 30.,
                ..Default::default()
            }
        )
        .is_none()
    );
    assert!(
        content_rect(
            rect,
            BrowserInsets {
                bottom: 40.,
                ..Default::default()
            }
        )
        .is_none()
    );
    for width in [-1., f64::NAN] {
        assert!(content_rect(BrowserRect { width, ..rect }, BrowserInsets::default()).is_none());
    }
}

#[test]
fn hidden_frame_keeps_previous_rect_and_prioritizes_window_hidden() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    manager
        .command("browser.attach", &json!({"id":"docs", "slot":"main"}))
        .unwrap();
    let bounds = BTreeMap::from([(
        "main".to_owned(),
        BrowserRect {
            x: 1.,
            y: 2.,
            width: 30.,
            height: 40.,
        },
    )]);
    manager.reconcile_frame(&bounds, true, false);
    host.calls.borrow_mut().clear();
    let (updates, errors) = manager.reconcile_frame(&BTreeMap::new(), false, true);
    assert!(errors.is_empty());
    assert_eq!(
        updates[0].1.as_ref().unwrap()["hiddenReason"],
        "window-hidden"
    );
    assert_eq!(
        host.calls.borrow().as_slice(),
        &[Call::SyncFrame(
            "docs".into(),
            BrowserRect {
                x: 1.,
                y: 2.,
                width: 30.,
                height: 40.
            },
            false
        )]
    );
}

#[test]
fn rebind_to_unpainted_slot_hides_without_recreating() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    manager
        .command("browser.attach", &json!({"id":"docs", "slot":"main"}))
        .unwrap();
    let bounds = BTreeMap::from([(
        "main".to_owned(),
        BrowserRect {
            x: 0.,
            y: 0.,
            width: 20.,
            height: 20.,
        },
    )]);
    manager.reconcile_frame(&bounds, true, false);
    host.calls.borrow_mut().clear();
    let rebind_updates = manager
        .command("browser.attach", &json!({"id":"docs", "slot":"other"}))
        .unwrap();
    assert_eq!(
        rebind_updates[0].1.as_ref().unwrap()["hiddenReason"],
        "slot-hidden"
    );
    let (updates, errors) = manager.reconcile_frame(&BTreeMap::new(), true, false);
    assert!(errors.is_empty());
    assert!(updates.is_empty());
    assert_eq!(
        host.calls.borrow().as_slice(),
        &[Call::SyncFrame(
            "docs".into(),
            BrowserRect {
                x: 0.,
                y: 0.,
                width: 20.,
                height: 20.
            },
            false
        )]
    );
    assert!(
        !host
            .calls
            .borrow()
            .iter()
            .any(|call| matches!(call, Call::Create { .. } | Call::Destroy(_)))
    );
}

#[test]
fn inset_changes_hide_and_restore_through_frame_reconciliation() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    manager
        .command("browser.attach", &json!({"id":"docs", "slot":"main"}))
        .unwrap();
    let bounds = BTreeMap::from([(
        "main".to_owned(),
        BrowserRect {
            width: 20.,
            height: 20.,
            ..Default::default()
        },
    )]);
    manager.reconcile_frame(&bounds, true, false);
    host.calls.borrow_mut().clear();
    manager
        .command(
            "browser.attach",
            &json!({"id":"docs", "slot":"main", "insets":{"left":20}}),
        )
        .unwrap();
    let (updates, _) = manager.reconcile_frame(&bounds, true, false);
    assert_eq!(
        updates[0].1.as_ref().unwrap()["hiddenReason"],
        "slot-hidden"
    );
    assert_eq!(
        host.calls.borrow().last(),
        Some(&Call::SyncFrame("docs".into(), bounds["main"], false))
    );
    manager
        .command(
            "browser.attach",
            &json!({"id":"docs", "slot":"main", "insets":{}}),
        )
        .unwrap();
    let (updates, _) = manager.reconcile_frame(&bounds, true, false);
    assert_eq!(updates[0].1.as_ref().unwrap()["visible"], true);
    assert_eq!(
        host.calls.borrow().last(),
        Some(&Call::SyncFrame("docs".into(), bounds["main"], true))
    );
}

#[test]
fn failed_frame_sync_keeps_state_and_retries_without_repeated_errors() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    manager
        .command("browser.attach", &json!({"id":"docs", "slot":"main"}))
        .unwrap();
    let bounds = BTreeMap::from([(
        "main".to_owned(),
        BrowserRect {
            width: 20.,
            height: 20.,
            ..Default::default()
        },
    )]);
    *host.fail_next.borrow_mut() = Some("frame failed".into());
    let (updates, errors) = manager.reconcile_frame(&bounds, true, false);
    assert!(updates.is_empty());
    assert_eq!(errors, vec!["browser \"docs\": frame failed"]);
    for (error, expected) in [
        ("frame failed", Vec::new()),
        (
            "different failure",
            vec!["browser \"docs\": different failure"],
        ),
    ] {
        *host.fail_next.borrow_mut() = Some(error.into());
        let (updates, errors) = manager.reconcile_frame(&bounds, true, false);
        assert!(updates.is_empty());
        assert_eq!(errors, expected);
    }
    let (updates, errors) = manager.reconcile_frame(&bounds, true, false);
    assert!(errors.is_empty());
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].1.as_ref().unwrap()["visible"], true);
    *host.fail_next.borrow_mut() = Some("different failure".into());
    let (updates, errors) = manager.reconcile_frame(&bounds, false, false);
    assert!(updates.is_empty());
    assert_eq!(errors, vec!["browser \"docs\": different failure"]);
    assert_eq!(
        host.calls
            .borrow()
            .iter()
            .filter(|call| matches!(call, Call::SyncFrame(..)))
            .count(),
        5
    );
}

#[test]
fn failed_owned_destroy_keeps_state_until_retry() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    manager
        .command("browser.attach", &json!({"id":"docs", "slot":"main"}))
        .unwrap();
    *host.fail_next.borrow_mut() = Some("destroy failed".into());
    let (updates, errors) = manager.reconcile_owned(&HashSet::new());
    assert!(updates.is_empty());
    assert_eq!(errors, vec!["browser \"docs\": destroy failed"]);
    let (updates, errors) = manager.reconcile_owned(&HashSet::new());
    assert!(errors.is_empty());
    assert_eq!(updates, vec![("browser.state.docs".into(), None)]);
}

fn two_instances() -> (
    BrowserManager,
    FakeBrowserHost,
    BTreeMap<String, BrowserRect>,
) {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    for (id, slot) in [("docs", "main"), ("side", "other")] {
        manager
            .command("browser.attach", &json!({"id":id, "slot":slot}))
            .unwrap();
    }
    let bounds = BTreeMap::from([
        (
            "main".into(),
            BrowserRect {
                width: 20.,
                height: 30.,
                ..Default::default()
            },
        ),
        (
            "other".into(),
            BrowserRect {
                x: 30.,
                width: 40.,
                height: 50.,
                y: 0.,
            },
        ),
    ]);
    manager.reconcile_frame(&bounds, true, false);
    host.calls.borrow_mut().clear();
    (manager, host, bounds)
}

#[test]
fn destroy_slots_cleans_only_selected_state() {
    let (mut manager, host, bounds) = two_instances();
    let (updates, errors) = manager.destroy_slots(&HashSet::from(["main".into()]));
    assert!(errors.is_empty());
    assert_eq!(updates, vec![("browser.state.docs".into(), None)]);
    assert_eq!(
        host.calls.borrow().as_slice(),
        &[Call::Destroy("docs".into())]
    );
    assert!(!manager.has_slot("main"));
    assert!(manager.has_slot("other"));
    assert!(manager.reconcile_frame(&bounds, true, false).0.is_empty());
    assert_eq!(host.calls.borrow().len(), 1);
}

#[test]
fn failed_slot_destroy_hides_and_retries_even_when_slot_is_owned() {
    let (mut manager, host, bounds) = two_instances();
    *host.fail_next.borrow_mut() = Some("destroy failed".into());
    let (updates, errors) = manager.destroy_slots(&HashSet::from(["main".into()]));
    assert!(updates.is_empty());
    assert_eq!(errors, vec!["browser \"docs\": destroy failed"]);
    assert!(!manager.has_slot("main"));
    let (updates, errors) = manager.reconcile_frame(&bounds, true, false);
    assert!(errors.is_empty());
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].1.as_ref().unwrap()["visible"], false);
    assert_eq!(
        updates[0].1.as_ref().unwrap()["hiddenReason"],
        "slot-hidden"
    );
    let (updates, errors) = manager.reconcile_owned(&bounds.keys().cloned().collect());
    assert!(errors.is_empty());
    assert_eq!(updates, vec![("browser.state.docs".into(), None)]);
    assert_eq!(
        host.calls.borrow().as_slice(),
        &[
            Call::Destroy("docs".into()),
            Call::SyncFrame("docs".into(), bounds["main"], false),
            Call::Destroy("docs".into()),
        ]
    );
    assert!(manager.has_slot("other"));
}

#[test]
fn reattach_cancels_pending_destroy_and_preserves_generation() {
    let (mut manager, host, bounds) = two_instances();
    *host.fail_next.borrow_mut() = Some("destroy failed".into());
    assert_eq!(
        manager.destroy_slots(&HashSet::from(["main".into()])).1,
        vec!["browser \"docs\": destroy failed"]
    );
    manager.reconcile_frame(&bounds, true, false);
    host.calls.borrow_mut().clear();
    manager
        .command("browser.attach", &json!({"id":"docs", "slot":"main"}))
        .unwrap();
    assert_eq!(
        manager.reconcile_owned(&bounds.keys().cloned().collect()),
        (Vec::new(), Vec::new())
    );
    let (updates, errors) = manager.reconcile_frame(&bounds, true, false);
    assert!(errors.is_empty());
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].1.as_ref().unwrap()["visible"], true);
    assert_eq!(
        host.calls.borrow().as_slice(),
        &[Call::SyncFrame("docs".into(), bounds["main"], true),]
    );
    let updates = manager.apply_events([BrowserEvent {
        id: "docs".into(),
        generation: 1,
        page: BrowserPageState {
            title: "original".into(),
            ..Default::default()
        },
        update: BrowserPageUpdate::Keep,
    }]);
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].1.as_ref().unwrap()["title"], "original");
}

#[test]
fn browser_list_returns_active_snapshots_and_omits_pending_destroy() {
    let (mut manager, host, bounds) = two_instances();
    manager.reconcile_frame(&bounds, true, false);
    let listed = manager.list();
    let browsers = listed["browsers"].as_array().unwrap();
    assert_eq!(browsers.len(), 2);
    assert_eq!(browsers[0]["id"], "docs");
    assert_eq!(browsers[0]["visible"], true);
    assert_eq!(browsers[1]["id"], "side");

    *host.fail_next.borrow_mut() = Some("destroy failed".into());
    assert_eq!(
        manager.destroy_slots(&HashSet::from(["main".into()])).1,
        vec!["browser \"docs\": destroy failed"]
    );
    let listed = manager.list();
    let browsers = listed["browsers"].as_array().unwrap();
    assert_eq!(browsers.len(), 1);
    assert_eq!(browsers[0]["id"], "side");
}

#[test]
fn browser_eval_validates_args_defaults_and_forwards_to_host() {
    let (mut manager, host, _bounds) = two_instances();
    host.calls.borrow_mut().clear();

    for (bad, needle) in [
        (json!({"script": "return 1"}), "id must be a string"),
        (json!({"id": null, "script": "return 1"}), "id must be a string"),
        (json!({"id": "missing", "script": "return 1"}), "unknown browser"),
        (json!({"id": "docs", "script": ""}), "non-empty string"),
        (json!({"id": "docs", "script": "return 1", "timeout_ms": 0}), "timeout_ms"),
        (json!({"id": "docs", "script": "return 1", "timeout_ms": 25001}), "timeout_ms"),
        (json!({"id": "docs", "script": "return 1", "world": "main"}), "world"),
    ] {
        let (tx, rx) = std::sync::mpsc::channel();
        manager.eval(&bad, tx);
        let reply = rx.recv().unwrap();
        let error = reply["error"].as_str().unwrap_or("");
        assert!(error.contains(needle), "expected {needle:?} in {reply}");
    }
    assert!(host.calls.borrow().is_empty());

    *host.next_eval_reply.borrow_mut() = Some(Some(json!({"value": 42})));
    let (tx, rx) = std::sync::mpsc::channel();
    manager.eval(&json!({"id": "docs", "script": "return 42"}), tx);
    assert_eq!(rx.recv().unwrap(), json!({"value": 42}));
    assert_eq!(
        host.calls.borrow().as_slice(),
        &[Call::Eval {
            id: "docs".into(),
            request: EvalRequest {
                script: "return 42".into(),
                timeout_ms: args::DEFAULT_EVAL_TIMEOUT_MS,
                world: EvalWorld::Isolated,
            },
        }]
    );

    host.calls.borrow_mut().clear();
    let (tx, rx) = std::sync::mpsc::channel();
    manager.eval(
        &json!({"id": "docs", "script": "return location.href", "timeout_ms": 2500, "world": "page"}),
        tx,
    );
    assert_eq!(rx.recv().unwrap(), json!({"ok": true, "value": null}));
    assert_eq!(
        host.calls.borrow().as_slice(),
        &[Call::Eval {
            id: "docs".into(),
            request: EvalRequest {
                script: "return location.href".into(),
                timeout_ms: 2500,
                world: EvalWorld::Page,
            },
        }]
    );

    // Unsupported host replies deterministically on the reply channel.
    let mut unsupported = BrowserManager::new(Box::new(UnsupportedBrowserHost));
    let (tx, rx) = std::sync::mpsc::channel();
    unsupported.eval(&json!({"id": "docs", "script": "return 1"}), tx);
    assert_eq!(
        rx.recv().unwrap(),
        json!({"error": format!("browser is not supported on {}", std::env::consts::OS)})
    );
}

#[test]
fn browser_screenshot_requires_visible_instance_and_absolute_png_path() {
    let (mut manager, host, bounds) = two_instances();
    let abs_png = std::env::temp_dir().join("herdr-shot-test.png");
    let abs_png_str = abs_png.to_string_lossy().into_owned();
    let abs_jpg = std::env::temp_dir().join("herdr-shot-test.jpg");
    let abs_jpg_str = abs_jpg.to_string_lossy().into_owned();

    // Hidden because slot is missing -> rejected with slot-hidden.
    manager.reconcile_frame(&BTreeMap::new(), true, false);
    host.calls.borrow_mut().clear();
    let (tx, rx) = std::sync::mpsc::channel();
    manager.screenshot(&json!({"id": "docs", "path": abs_png_str}), tx);
    assert!(rx.recv().unwrap()["error"].as_str().unwrap().contains("slot-hidden"));

    manager.reconcile_frame(&bounds, true, false);
    host.calls.borrow_mut().clear();

    for (bad, needle) in [
        (json!({"id": "docs", "path": "relative.png"}), "absolute .png"),
        (json!({"id": "docs", "path": abs_jpg_str}), ".png"),
        (json!({"id": "missing", "path": abs_png_str}), "unknown browser"),
    ] {
        let (tx, rx) = std::sync::mpsc::channel();
        manager.screenshot(&bad, tx);
        let reply = rx.recv().unwrap();
        let error = reply["error"].as_str().unwrap_or("");
        assert!(error.contains(needle), "expected {needle:?} in {reply}");
    }
    assert!(host.calls.borrow().is_empty());

    // Hidden by overlay -> rejected.
    manager.reconcile_frame(&bounds, true, true);
    host.calls.borrow_mut().clear();
    let (tx, rx) = std::sync::mpsc::channel();
    manager.screenshot(&json!({"id": "docs", "path": abs_png_str}), tx);
    let reply = rx.recv().unwrap();
    assert!(reply["error"].as_str().unwrap().contains("overlay"), "{reply}");

    // Visible again -> forwarded to host.
    manager.reconcile_frame(&bounds, true, false);
    host.calls.borrow_mut().clear();
    *host.next_screenshot_reply.borrow_mut() =
        Some(Some(json!({"path": abs_png_str, "width": 800, "height": 600})));
    let (tx, rx) = std::sync::mpsc::channel();
    manager.screenshot(&json!({"id": "docs", "path": abs_png_str}), tx);
    assert_eq!(
        rx.recv().unwrap(),
        json!({"path": abs_png_str, "width": 800, "height": 600})
    );
    assert_eq!(
        host.calls.borrow().as_slice(),
        &[Call::Screenshot {
            id: "docs".into(),
            path: abs_png,
        }]
    );
}

#[test]
fn attach_hidden_keeps_sibling_alive_and_toggles_visibility_without_recreating() {
    let (sender, _receiver) = async_channel::unbounded();
    let host = FakeBrowserHost::new(sender);
    let mut manager = BrowserManager::new(Box::new(host.clone()));
    let bounds = BTreeMap::from([(
        "sidebar".into(),
        BrowserRect {
            x: 0.0,
            y: 0.0,
            width: 320.0,
            height: 600.0,
        },
    )]);

    assert_eq!(
        manager.command(
            "browser.attach",
            &json!({"id": "tab-a", "slot": "sidebar", "hidden": "yes"})
        ),
        Err("hidden must be a boolean".into())
    );

    let updates = manager
        .command(
            "browser.attach",
            &json!({"id": "tab-a", "slot": "sidebar", "url": "https://a.example"}),
        )
        .unwrap();
    assert_eq!(updates[0].1.as_ref().unwrap()["hiddenReason"], "slot-hidden");

    let updates = manager
        .command(
            "browser.attach",
            &json!({"id": "tab-b", "slot": "sidebar", "url": "https://b.example", "hidden": true}),
        )
        .unwrap();
    assert_eq!(updates[0].1.as_ref().unwrap()["visible"], false);
    assert_eq!(updates[0].1.as_ref().unwrap()["hiddenReason"], "hidden");

    let gen_a = manager.generation("tab-a");
    let gen_b = manager.generation("tab-b");
    assert!(manager.has_slot("sidebar"));
    assert_eq!(
        manager.slot_instances("sidebar").map(|(id, _)| id).collect::<Vec<_>>(),
        vec!["tab-a"]
    );

    // Reconcile frame: tab-a visible, tab-b stays hidden with reason "hidden".
    let (updates, errors) = manager.reconcile_frame(&bounds, true, false);
    assert!(errors.is_empty());
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].0, "browser.state.tab-a");
    assert_eq!(updates[0].1.as_ref().unwrap()["visible"], true);
    assert_eq!(updates[0].1.as_ref().unwrap()["hiddenReason"], json!(null));

    // Focus and screenshot reject hidden instance.
    assert!(manager.command("browser.focus", &json!({"id": "tab-b"})).is_err());
    let abs_png = std::env::temp_dir().join("herdr-hidden-tab.png");
    let (tx, rx) = std::sync::mpsc::channel();
    manager.screenshot(
        &json!({"id": "tab-b", "path": abs_png.to_string_lossy()}),
        tx,
    );
    assert!(rx.recv().unwrap()["error"].as_str().unwrap().contains("hidden"));

    // Omitting `hidden` on rebind preserves existing hidden state (does not unhide tab-b).
    host.calls.borrow_mut().clear();
    let updates = manager
        .command("browser.attach", &json!({"id": "tab-b", "slot": "sidebar-2"}))
        .unwrap();
    assert_eq!(updates[0].1.as_ref().unwrap()["slot"], "sidebar-2");
    assert_eq!(updates[0].1.as_ref().unwrap()["hiddenReason"], "hidden");
    assert!(manager.is_hidden("tab-b"));
    assert!(manager.has_slot("sidebar-2"));
    assert!(manager.slot_instances("sidebar-2").next().is_none());

    // Move tab-b back to sidebar, hide tab-a and unhide tab-b: zero create/destroy.
    let updates = manager
        .command("browser.attach", &json!({"id": "tab-a", "slot": "sidebar", "hidden": true}))
        .unwrap();
    assert_eq!(updates[0].1.as_ref().unwrap()["visible"], false);
    assert_eq!(updates[0].1.as_ref().unwrap()["hiddenReason"], "hidden");
    let updates = manager
        .command("browser.attach", &json!({"id": "tab-b", "slot": "sidebar", "hidden": false}))
        .unwrap();
    assert_eq!(updates[0].1.as_ref().unwrap()["visible"], false);
    assert_eq!(updates[0].1.as_ref().unwrap()["hiddenReason"], "slot-hidden");
    assert_eq!(manager.generation("tab-a"), gen_a);
    assert_eq!(manager.generation("tab-b"), gen_b);
    assert!(
        !host
            .calls
            .borrow()
            .iter()
            .any(|call| matches!(call, Call::Create { .. } | Call::Destroy(_)))
    );

    let (updates, errors) = manager.reconcile_frame(&bounds, true, false);
    assert!(errors.is_empty());
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].0, "browser.state.tab-b");
    assert_eq!(updates[0].1.as_ref().unwrap()["visible"], true);
    assert!(
        host.calls
            .borrow()
            .contains(&Call::SyncFrame("tab-a".into(), bounds["sidebar"], false))
    );
    assert!(
        host.calls
            .borrow()
            .contains(&Call::SyncFrame("tab-b".into(), bounds["sidebar"], true))
    );

    // Priority order: window-hidden > overlay > hidden > slot-hidden.
    let (updates, _) = manager.reconcile_frame(&bounds, true, true);
    assert!(updates.iter().any(|(k, v)| k == "browser.state.tab-a" && v.as_ref().unwrap()["hiddenReason"] == "overlay"));
    let (updates, _) = manager.reconcile_frame(&bounds, false, true);
    assert!(updates.iter().any(|(k, v)| k == "browser.state.tab-a" && v.as_ref().unwrap()["hiddenReason"] == "window-hidden"));

    // Leaving layout destroys both visible and hidden instances on that slot.
    let (updates, errors) = manager.reconcile_owned(&HashSet::new());
    assert!(errors.is_empty());
    assert_eq!(updates.len(), 2);
    assert!(!manager.has_slot("sidebar"));
}
