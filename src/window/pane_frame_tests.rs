#[test]
fn pane_frame_tracks_split_selection_and_terminal_background() {
    in_own_process("pane_frame_split_selection");
}

#[gpui::test]
fn pane_frame_split_selection(cx: &mut gpui::TestAppContext) {
    use gpui::{Background, VisualTestContext, point, px, size};
    use serde_json::json;
    if !running_alone("pane_frame_split_selection") {
        return;
    }
    let layout = json!({
        "id": "root", "type": "block", "titlebar": "none",
        "content": { "tab": "active", "pane": { "unfocused_background": "accent" } }
    });
    let (view, cx) = open_window(cx, "unused", "", layout.clone());
    let mut plain = layout.clone();
    plain["content"].as_object_mut().unwrap().remove("pane");
    let mut two_colors = layout;
    two_colors["content"]["pane"]["background"] = json!("#27384a");
    for (name, source) in [("plain", plain), ("two-colors", two_colors)] {
        std::fs::write(
            crate::mods::app_dir()
                .join("layouts")
                .join(format!("{name}.json")),
            source.to_string(),
        )
        .unwrap();
    }
    let focus: crate::layout::Header =
        serde_json::from_value(json!({ "content": "tabs", "reveal": "focus" })).unwrap();
    let hover: crate::layout::Header =
        serde_json::from_value(json!({ "content": "tabs", "reveal": "hover" })).unwrap();
    view.update_in(cx, |this, window, cx| {
        assert!(!this.is_unfocused_split_pane("p1"));
        let mut tab = crate::model::Tab::new("tab", "test", "p1", "t1");
        this.model.add_space("sp", "work", "/tmp", tab.clone());
        assert!(!this.is_unfocused_split_pane("p1"), "lone pane");
        assert!(tab.root.split(
            "p1",
            super::Axis::Row,
            crate::model::pane("p2", "t2"),
            "split".into(),
        ));
        *this.model.tab_mut("tab").unwrap() = tab;
        for address in ["t1", "t2"] {
            this.live.insert(
                address.into(),
                json!({ "address": address, "state": "live" }),
            );
        }
        this.documents.entry(String::new()).or_default().available = true;
        this.sync(window, cx);
        this.focus.focus(window, cx);
        assert!(!this.is_unfocused_split_pane("p1"));
        assert!(this.is_unfocused_split_pane("p2"));
        assert!(this.pane_header_visible(&focus, "p1"));
        assert!(!this.pane_header_visible(&focus, "p2"));
        assert!(!this.pane_header_visible(&hover, "p1"));
        assert!(!this.pane_header_visible(&hover, "p2"));
    });
    cx.simulate_resize(size(px(600.), px(320.)));
    let painted = |pane: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            crate::terminal::flush_output_clock(cx);
            window.draw(cx).clear(cx);
            let bounds = view.read(cx).bounds.borrow()[pane];
            let at = point(bounds.center().x, bounds.top() + bounds.size.height * 0.6)
                .scale(window.scale_factor());
            window
                .painted_quads()
                .iter()
                .rev()
                .find(|quad| {
                    quad.bounds.contains(&at)
                        && quad.content_mask.bounds.contains(&at)
                        && quad.bounds.size.width.0 > 100.
                        && quad.bounds.size.height.0 > 100.
                })
                .unwrap()
                .background
        })
    };
    let tint: Background = crate::settings::color("accent").into();
    let normal: Background = crate::terminal::hsla(crate::vt::theme().bg).into();
    assert_eq!(painted("p1", cx), normal);
    assert_eq!(painted("p2", cx), tint);

    view.update(cx, |this, cx| {
        this.terms["p2"].view.update(cx, |term, cx| {
            term.ingest_test_output(b"\x1b]11;rgb:31/52/74\x1b\\", cx);
        });
    });
    let program = crate::terminal::hsla(crate::vt::Rgb(0x31, 0x52, 0x74));
    assert_eq!(painted("p2", cx), program.into());
    view.update(cx, |this, cx| {
        this.terms["p2"].view.update(cx, |term, cx| {
            term.ingest_test_output(b"\x1b]111\x07", cx);
        });
    });
    assert_eq!(painted("p2", cx), tint);

    let run = |name, pane, cx: &mut VisualTestContext| {
        view.update_in(cx, |this, window, cx| {
            this.run(name, json!({ "pane": pane }), window, cx)
        });
    };
    run("pane.focus", "p2", cx);
    assert_eq!(painted("p1", cx), tint);
    assert_eq!(painted("p2", cx), normal);
    let switch = |name, cx: &mut VisualTestContext| {
        view.update_in(cx, |this, window, cx| {
            this.switch_layout(Some(name), window, cx)
        });
    };
    switch("two-colors", cx);
    assert_eq!(painted("p1", cx), tint);
    assert_eq!(painted("p2", cx), super::c("#27384a").into());
    switch("plain", cx);
    assert_eq!(painted("p1", cx), normal);
    assert_eq!(painted("p2", cx), normal);
    switch("test", cx);
    assert_eq!(painted("p1", cx), tint);
    run("pane.zoom", "p1", cx);
    assert_eq!(painted("p1", cx), normal);
    view.read_with(cx, |this, _| {
        assert!(!this.is_unfocused_split_pane("p1"));
        assert!(!this.is_unfocused_split_pane("p2"));
        assert!(this.pane_header_visible(&focus, "p1"));
    });
    run("pane.zoom", "p1", cx);
    assert_eq!(painted("p2", cx), tint);
    run("pane.close", "p1", cx);
    assert_eq!(painted("p2", cx), normal);
}
