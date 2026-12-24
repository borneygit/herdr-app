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

#[test]
fn panes_snapshot_reports_slot_activity_independently_of_zoom() {
    in_own_process("pane_slot_snapshot");
}

#[gpui::test]
fn pane_slot_snapshot(cx: &mut gpui::TestAppContext) {
    use crate::layout::{Content, Node};
    use crate::model::{Tab, pane};
    use gpui::VisualTestContext;
    use serde_json::json;

    if !running_alone("pane_slot_snapshot") {
        return;
    }
    let (view, cx) = open_window(
        cx,
        "snapshot-probe",
        r#"
import { View, div } from "gpui-kit";
import { panes, setShared } from "herdr";
export default class extends View {
  render() {
    setShared("probe.panes", panes().map(p => [p.pane, p.group, p.active, p.zoomed]));
    return div().size_full();
  }
}
"#,
        json!({"id":"root", "type":"column", "children":[
            {"id":"probe", "type":"block", "content":{"mod":"snapshot-probe"}},
            {"id":"context", "type":"block", "content":{"tab":"active"}}
        ]}),
    );
    let snapshot = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        crate::mods::shared("probe.panes").unwrap()
    };
    view.update_in(cx, |this, window, cx| {
        this.model
            .add_space("space", "test", "/", Tab::new("tab", "", "p1", "t1"));
        this.sync(window, cx);
    });
    assert_eq!(snapshot(cx), json!([["p1", "p1", true, false]]));

    let group = view.update_in(cx, |this, window, cx| {
        let tab = this.model.tab_mut("tab").unwrap();
        assert!(
            tab.root
                .split("p1", super::Axis::Row, pane("p3", "t3"), "row".into())
        );
        this.model
            .add_pane_tab("p1", pane("p2", "t2"), false)
            .unwrap();
        let panel = Node::block(
            "panel",
            Content::Mod {
                name: "unused".into(),
                props: json!({}),
            },
        );
        let group = this.model.add_pane_tab("p1", panel, true).unwrap();
        this.sync(window, cx);
        group
    });
    let mut expected = json!([
        ["p1", group, false, false],
        ["p2", group, false, false],
        ["panel", group, true, false],
        ["p3", "p3", true, false],
    ]);
    assert_eq!(snapshot(cx), expected);

    view.update_in(cx, |this, window, cx| {
        this.run("pane.zoom", json!({"pane":"p3"}), window, cx);
    });
    expected[3][3] = json!(true);
    assert_eq!(snapshot(cx), expected);
}

#[test]
fn inactive_pane_tab_resizes_with_the_active_space_tab() {
    in_own_process("inactive_pane_tab_resize");
}

#[gpui::test]
fn inactive_pane_tab_resize(cx: &mut gpui::TestAppContext) {
    use gpui::{VisualTestContext, px, size};
    use serde_json::json;

    if !running_alone("inactive_pane_tab_resize") {
        return;
    }
    let layout = json!({
        "id": "context", "type": "block", "titlebar": "none", "content": {
            "tab": "active", "pane": { "border": { "width": 14, "color": "border" } }
        }
    });
    let (view, cx) = open_window(cx, "unused", "", layout);
    add_header_test_tab(&view, cx);
    view.update_in(cx, |this, window, cx| {
        this.model
            .add_pane_tab("p1", crate::model::pane("p2", "t2"), false)
            .unwrap();
        this.sync(window, cx);
    });
    let resize = |width, height, cx: &mut VisualTestContext| {
        cx.simulate_resize(size(px(width), px(height)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        view.update_in(cx, |this, window, cx| {
            this.fit_hidden_tabs(window, cx);
            this.fit_hidden_tabs(window, cx);
            let size = |pane| this.terms[pane].view.read(cx).dimensions();
            (size("p1"), size("p2"))
        })
    };
    let (small_visible, small_hidden) = resize(400., 240., cx);
    let (large_visible, large_hidden) = resize(720., 420., cx);
    assert!(large_visible.0 > small_visible.0 && large_visible.1 > small_visible.1);
    assert_eq!(
        large_hidden, large_visible,
        "inactive tab's grid after resize"
    );
    assert_eq!(small_hidden, small_visible);
    view.update_in(cx, |this, window, _| {
        let root = &this.model.active_tab().unwrap().root;
        assert_eq!(this.initial_size(root, "p2", window), Some(large_visible));
    });
}

const HEADER_PROBE: &str = r##"
import { View, div } from "gpui-kit";
import { setShared } from "herdr";

export default class HeaderProbe extends View {
  render() {
    return div().size_full().flex().safe_left_inset().child(
      div().id("control").size(12).flex_none().bg("#fa06db")
        .on_mouse_down("left", (_event, cx) => {
          setShared("header.control.pressed", true);
          cx.stop_propagation();
        })
    );
  }
}
"##;

fn add_header_test_tab(view: &gpui::Entity<super::AppWindow>, cx: &mut gpui::VisualTestContext) {
    view.update_in(cx, |this, window, cx| {
        this.model
            .add_space("space", "test", "/", super::Tab::new("tab", "", "p1", "t1"));
        this.sync(window, cx);
    });
    cx.simulate_resize(gpui::size(gpui::px(640.), gpui::px(360.)));
}

fn assert_pane_header_inset(
    view: &gpui::Entity<super::AppWindow>,
    pane: &str,
    expected: f32,
    cx: &mut gpui::VisualTestContext,
) {
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        let app = view.read(cx);
        assert!(app.copies[&format!("{pane}#frame")].root.is_some());
        let bounds = app.bounds.borrow()[pane].scale(window.scale_factor());
        let marker = window
            .painted_quads()
            .into_iter()
            .find(|quad| {
                quad.background == super::c("#fa06db").into()
                    && bounds.contains(&quad.bounds.center())
            })
            .expect("pane header mod drew its control");
        let inset = (marker.bounds.left() - bounds.left()).0 / window.scale_factor();
        assert_eq!(inset, expected, "{pane} rendered inset");
    });
}

#[test]
fn active_pane_header_owns_the_inset_when_other_contexts_are_inactive() {
    in_own_process("pane_header_active_context_inset");
}

#[gpui::test]
fn pane_header_active_context_inset(cx: &mut gpui::TestAppContext) {
    use serde_json::json;

    if !running_alone("pane_header_active_context_inset") {
        return;
    }
    let content = json!({ "tab": "active", "pane": { "lone": true,
        "header": { "content": { "mod": "header-probe" } }
    } });
    let layout = json!({
        "id": "root", "type": "row", "padding": 3, "titlebar": "none",
        "safe_left": { "px": 113 },
        "children": [
            { "id": "stage", "type": "stack", "active": "main", "children": [
                { "id": "main", "type": "block", "content": content },
                { "id": "inactive", "type": "block", "content": content }
            ] },
            { "id": "hidden", "type": "block", "hidden": true, "content": content }
        ]
    });
    let (view, cx) = open_window(cx, "header-probe", HEADER_PROBE, layout);
    add_header_test_tab(&view, cx);
    assert_pane_header_inset(&view, "p1", 110., cx);
}

#[test]
fn pane_header_inset_clears_when_the_top_row_is_covered() {
    in_own_process("pane_header_covered_top_row");
}

#[gpui::test]
fn pane_header_covered_top_row(cx: &mut gpui::TestAppContext) {
    use serde_json::json;

    if !running_alone("pane_header_covered_top_row") {
        return;
    }
    let layout = json!({
        "id": "root", "type": "column", "titlebar": "none", "safe_left": { "px": 113 },
        "children": [
            { "id": "top-bar", "type": "block", "size": { "px": 30 },
              "content": { "mod": "header-probe" }, "hidden": true },
            { "id": "workbench-body", "type": "row", "padding": 3, "children": [
                { "id": "main-stage", "type": "block", "content": {
                    "tab": "active", "pane": { "lone": true,
                        "header": { "content": { "mod": "header-probe" } } }
                } }
            ] }
        ]
    });
    let (view, cx) = open_window(cx, "header-probe", HEADER_PROBE, layout);
    add_header_test_tab(&view, cx);
    assert_pane_header_inset(&view, "p1", 110., cx);

    for (command, expected) in [("layout.show", 0.), ("layout.hide", 110.)] {
        view.update_in(cx, |app, window, cx| {
            app.run(command, json!({ "id": "top-bar" }), window, cx);
        });
        assert_pane_header_inset(&view, "p1", expected, cx);
    }
}

#[test]
fn pane_header_inset_accounts_for_nested_row_siblings() {
    in_own_process("pane_header_nested_row_inset");
}

#[gpui::test]
fn pane_header_nested_row_inset(cx: &mut gpui::TestAppContext) {
    use serde_json::json;

    if !running_alone("pane_header_nested_row_inset") {
        return;
    }
    let layout = json!({
        "id": "root", "type": "row", "padding": 3, "titlebar": "none",
        "safe_left": { "px": 113 },
        "children": [{ "id": "col-main", "type": "column", "children": [
            { "id": "stage-row", "type": "row", "gap": 5, "divider": { "width": 2 }, "children": [
                { "id": "local-nav", "type": "block", "size": { "px": 36 }, "min": 40,
                  "content": { "mod": "header-probe" } },
                { "id": "main-stage", "type": "block", "content": {
                    "tab": "active", "pane": { "lone": true,
                        "header": { "content": { "mod": "header-probe" } } }
                } }
            ] }
        ] }]
    });
    let (view, cx) = open_window(cx, "header-probe", HEADER_PROBE, layout);
    add_header_test_tab(&view, cx);
    assert_pane_header_inset(&view, "p1", 63., cx);

    view.update_in(cx, |app, window, cx| {
        app.run("layout.hide", json!({ "id": "local-nav" }), window, cx);
    });
    assert_pane_header_inset(&view, "p1", 110., cx);
}

#[test]
fn a_lone_pane_stack_uses_the_resting_frame() {
    in_own_process("lone_stack_pane_frame");
}

#[gpui::test]
fn lone_stack_pane_frame(cx: &mut gpui::TestAppContext) {
    use serde_json::json;

    if !running_alone("lone_stack_pane_frame") {
        return;
    }
    let layout = json!({
        "id": "context", "type": "block", "content": { "tab": "active", "pane": {
            "lone": true, "focus_lone": false,
            "border": { "width": 1, "color": "border" },
            "focus": { "width": 3, "color": "accent" }
        } }
    });
    let (view, cx) = open_window(cx, "unused", "", layout);
    add_header_test_tab(&view, cx);
    view.update_in(cx, |this, window, cx| {
        this.model
            .add_pane_tab("p1", crate::model::pane("p2", "t2"), false)
            .unwrap();
        this.sync(window, cx);
        let tab = this.model.active_tab().unwrap();
        assert_eq!(tab.root.visible_pane_count(), 1);
        let border = this.pane_frame().unwrap().border(true).unwrap();
        assert_eq!(
            (this.is_unfocused_split_pane("p2"), border.color.as_str()),
            (false, "border"),
        );
    });
}

#[test]
fn pane_header_inset_follows_the_active_tab_in_the_left_split_slot() {
    in_own_process("pane_header_stack_inset");
}

#[gpui::test]
fn pane_header_stack_inset(cx: &mut gpui::TestAppContext) {
    use serde_json::json;

    if !running_alone("pane_header_stack_inset") {
        return;
    }
    let layout = json!({
        "id": "root", "type": "row", "padding": 3, "titlebar": "none",
        "safe_left": { "px": 113 },
        "children": [{ "id": "context", "type": "block", "content": {
            "tab": "active", "pane": { "header": { "content": { "mod": "header-probe" } } }
        } }]
    });
    let (view, cx) = open_window(cx, "header-probe", HEADER_PROBE, layout);
    add_header_test_tab(&view, cx);
    view.update_in(cx, |this, window, cx| {
        let tab = this.model.tab_mut("tab").unwrap();
        assert!(tab.root.split(
            "p1",
            super::Axis::Row,
            crate::model::pane("p3", "t3"),
            "row".into()
        ));
        this.model
            .add_pane_tab("p1", crate::model::pane("p2", "t2"), false)
            .unwrap();
        this.sync(window, cx);
    });
    assert_pane_header_inset(&view, "p1", 110., cx);
    assert_pane_header_inset(&view, "p3", 0., cx);

    view.update_in(cx, |this, window, cx| {
        this.run("pane.tab.next", json!({"pane":"p1"}), window, cx);
    });
    assert_pane_header_inset(&view, "p2", 110., cx);
    assert_pane_header_inset(&view, "p3", 0., cx);
}

#[test]
fn pane_header_mod_receives_safe_left_inset_for_the_shown_panes() {
    in_own_process("pane_header_safe_left");
}

#[gpui::test]
fn pane_header_safe_left(cx: &mut gpui::TestAppContext) {
    use gpui::VisualTestContext;
    use serde_json::json;

    if !running_alone("pane_header_safe_left") {
        return;
    }
    let layout = json!({
        "id": "root", "type": "column", "padding": 0, "titlebar": "none",
        "safe_left": { "px": 113 },
        "children": [
            { "id": "workbench-body", "type": "row", "padding": 3, "gap": 3, "children": [
                { "id": "col-left", "type": "column", "size": { "px": 224 }, "children": [] },
                { "id": "col-main", "type": "column", "children": [
                    { "id": "workbench-header", "type": "block", "size": { "px": 30 },
                      "hidden": true, "content": { "mod": "header-probe" } },
                    { "id": "main-stage", "type": "block", "content": {
                        "tab": "active", "pane": { "lone": true, "gap": 6,
                            "header": { "content": { "mod": "header-probe" } } }
                    } }
                ] }
            ] },
            { "id": "workbench-statusbar", "type": "block", "size": { "px": 18 },
              "content": { "mod": "header-probe" } }
        ]
    });
    let (view, cx) = open_window(cx, "header-probe", HEADER_PROBE, layout.clone());
    add_header_test_tab(&view, cx);

    let check = |pane: &str, expected, cx: &mut VisualTestContext| {
        assert_pane_header_inset(&view, pane, expected, cx);
    };
    let run = |name, args, cx: &mut VisualTestContext| {
        view.update_in(cx, |this, window, cx| this.run(name, args, window, cx));
    };
    let split = |axis, id, address, cx: &mut VisualTestContext| {
        view.update_in(cx, |this, window, cx| {
            let tab = this.model.tab_mut("tab").unwrap();
            assert!(tab.root.split(
                "p1",
                axis,
                crate::model::pane(id, address),
                format!("split-{id}")
            ));
            this.sync(window, cx);
        });
    };

    check("p1", 0., cx);
    run("layout.hide", json!({"id": "col-left"}), cx);
    check("p1", 110., cx);
    run("layout.show", json!({"id": "col-left"}), cx);
    check("p1", 0., cx);
    run("layout.hide", json!({"id": "col-left"}), cx);

    split(super::Axis::Row, "p2", "t2", cx);
    check("p1", 110., cx);
    check("p2", 0., cx);
    split(super::Axis::Column, "p3", "t3", cx);
    check("p1", 110., cx);
    check("p3", 0., cx);
    run("pane.zoom", json!({"pane": "p3"}), cx);
    check("p3", 110., cx);

    run("layout.show", json!({"id": "workbench-header"}), cx);
    check("p3", 0., cx);
    run("layout.hide", json!({"id": "workbench-header"}), cx);
    check("p3", 110., cx);
    let mut bottom = layout;
    bottom["children"][0]["children"][0]["hidden"] = json!(true);
    bottom["children"][0]["children"][1]["children"][1]["content"]["pane"]["header"]["position"] =
        json!("bottom");
    run("layout.set", json!({"layout": bottom}), cx);
    check("p3", 0., cx);
    run("pane.zoom", json!({"pane": "p3"}), cx);
    for pane in ["p1", "p2", "p3"] {
        check(pane, 0., cx);
    }
}

#[test]
fn pane_and_stack_header_drag_preserves_child_mouse_handlers() {
    in_own_process("pane_header_drag");
}

#[gpui::test]
fn pane_header_drag(cx: &mut gpui::TestAppContext) {
    use gpui::{Modifiers, MouseButton, MouseDownEvent, VisualTestContext, point, px};
    use serde_json::json;

    if !running_alone("pane_header_drag") {
        return;
    }
    let mut layout = json!({
        "id": "root", "type": "block", "titlebar": "none",
        "content": { "tab": "active", "pane": { "lone": true, "header": {
            "content": { "mod": "header-probe" }, "height": 30, "window_drag": true
        } } }
    });
    let (view, cx) = open_window(cx, "header-probe", HEADER_PROBE, layout.clone());
    add_header_test_tab(&view, cx);
    view.update_in(cx, |this, window, cx| {
        let tab = this.model.tab_mut("tab").unwrap();
        assert!(tab.root.split(
            "p1",
            super::Axis::Row,
            crate::model::pane("p2", "t2"),
            "split".into()
        ));
        this.sync(window, cx);
    });
    let bounds = |id, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            view.read(cx).bounds.borrow()[id]
        })
    };
    let set_layout = |layout, cx: &mut VisualTestContext| {
        view.update_in(cx, |this, window, cx| {
            this.run("layout.set", json!({"layout": layout}), window, cx)
        });
    };
    let down = |at, cx: &mut VisualTestContext| {
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    };
    let up = |at, cx: &mut VisualTestContext| {
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    };
    let drag_from = |cx: &mut VisualTestContext| view.read_with(cx, |app, _| app.drag_from);

    let pane = bounds("p1", cx);
    let blank = point(pane.left() + px(60.), pane.top() + px(10.));
    down(blank, cx);
    assert_eq!(drag_from(cx), Some(blank), "non-overlay pane header");
    cx.simulate_event(MouseDownEvent {
        position: blank,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    assert_eq!(
        drag_from(cx),
        None,
        "double-click clears pending window drag"
    );
    up(blank, cx);

    let control = point(pane.left() + px(6.), pane.top() + px(6.));
    down(control, cx);
    assert_eq!(
        crate::mods::shared("header.control.pressed"),
        Some(json!(true))
    );
    assert_eq!(drag_from(cx), None, "header control stopped propagation");
    up(control, cx);

    let grip = point(pane.center().x, pane.top() + px(15.));
    cx.simulate_mouse_move(grip, None, Modifiers::default());
    bounds("p1", cx);
    down(grip, cx);
    view.read_with(cx, |app, _| {
        assert!(app.pane_drag.is_some(), "pane grip received the press");
        assert_eq!(app.drag_from, None, "pane grip stopped propagation");
    });
    up(grip, cx);

    for reveal in ["hover", "focus"] {
        layout["content"]["pane"]["header"]["reveal"] = json!(reveal);
        set_layout(layout.clone(), cx);
        let pane = bounds("p1", cx);
        let overlay = point(pane.left() + px(60.), pane.top() + px(10.));
        cx.simulate_mouse_move(overlay, None, Modifiers::default());
        bounds("p1", cx);
        down(overlay, cx);
        assert_eq!(drag_from(cx), None, "{reveal} overlay");
        up(overlay, cx);
    }

    let mut stack = json!({
        "id": "stack", "type": "stack", "titlebar": "none",
        "header": { "content": { "mod": "header-probe" }, "height": 30, "window_drag": true },
        "children": [{ "id": "stage", "type": "block", "content": { "tab": "active" } }]
    });
    for reveal in ["always", "hover", "focus"] {
        stack["header"]["reveal"] = json!(reveal);
        set_layout(stack.clone(), cx);
        let bounds = bounds("stack", cx);
        let blank = point(bounds.left() + px(60.), bounds.top() + px(10.));
        down(blank, cx);
        assert_eq!(
            drag_from(cx),
            (reveal == "always").then_some(blank),
            "{reveal} stack header"
        );
        up(blank, cx);
    }
}
