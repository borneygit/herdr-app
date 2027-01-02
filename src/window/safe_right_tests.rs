const SAFE_RIGHT_PROBE: &str = r##"
import { View, div } from "gpui-kit";
import { h_flex } from "gpui-base";
import { props } from "herdr";

export default class SafeRightWindowProbe extends View {
  constructor() {
    super();
    this.renderCount = 0;
  }

  render() {
    this.renderCount += 1;
    const p = props();
    return h_flex()
      .size_full()
      .justify_between()
      .pl(6)
      .pr(8)
      .safe_left_inset()
      .safe_right_inset()
      .child(div().size(12).flex_none().bg(p.leftColor))
      .child(div().flex_1().child(`rc:${this.renderCount}`))
      .child(div().size(12).flex_none().bg(p.rightColor));
  }
}
"##;

fn assert_slot_insets(
    view: &gpui::Entity<super::AppWindow>,
    bounds_id: &str,
    markers: (u32, u32),
    expected: (f32, f32),
    label: &str,
    cx: &mut gpui::VisualTestContext,
) {
    let (left_hex, right_hex) = markers;
    let (expected_left, expected_right) = expected;
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        let app = view.read(cx);
        let scale = window.scale_factor();
        let owner = app.bounds.borrow()[bounds_id].scale(scale);
        let quads = window.painted_quads();
        let left_bg: gpui::Background = gpui::rgb(left_hex).into();
        let right_bg: gpui::Background = gpui::rgb(right_hex).into();
        let left_marker = quads
            .iter()
            .find(|q| q.background == left_bg && owner.contains(&q.bounds.center()))
            .unwrap_or_else(|| {
                panic!("{label}: missing left marker #{left_hex:06x} in {bounds_id}")
            });
        let right_marker = quads
            .iter()
            .find(|q| q.background == right_bg && owner.contains(&q.bounds.center()))
            .unwrap_or_else(|| {
                panic!("{label}: missing right marker #{right_hex:06x} in {bounds_id}")
            });
        let left_inset = (left_marker.bounds.left() - owner.left()).0 / scale;
        let right_inset = (owner.right() - right_marker.bounds.right()).0 / scale;
        assert!(
            (left_inset - expected_left).abs() < 0.5,
            "{label}: left inset={left_inset}, expected {expected_left}"
        );
        assert!(
            (right_inset - expected_right).abs() < 0.5,
            "{label}: right inset={right_inset}, expected {expected_right}"
        );
    });
}

fn slot_render_count(
    view: &gpui::Entity<super::AppWindow>,
    slot: &str,
    cx: &mut gpui::VisualTestContext,
) -> u32 {
    cx.update(|_, cx| {
        let app = view.read(cx);
        let root = app.copies[slot]
            .root
            .as_ref()
            .unwrap_or_else(|| panic!("missing ShellRoot for slot {slot}"));
        let script_view: gpui::Entity<herdr_shell::ScriptView> = root
            .read(cx)
            .content()
            .clone()
            .downcast()
            .expect("ScriptView");
        let tree = script_view
            .read(cx)
            .snapshot()
            .expect("snapshot")
            .debug_tree();
        for line in tree.lines() {
            if let Some((_, rest)) = line.split_once("\"rc:") {
                let count = rest.split_once('"').map(|(v, _)| v).unwrap_or(rest);
                return count.parse().expect("numeric render count");
            }
        }
        panic!("missing rc text node for {slot}:\n{tree}");
    })
}

#[test]
fn safe_right_mod_blocks_and_stack_headers_track_right_edge_cover_and_anim() {
    in_own_process("safe_right_window_rendering");
}

#[gpui::test]
fn safe_right_window_rendering(cx: &mut gpui::TestAppContext) {
    use gpui::{px, size};
    use serde_json::json;

    if !running_alone("safe_right_window_rendering") {
        return;
    }

    let layout = json!({
        "id": "root",
        "type": "column",
        "titlebar": "none",
        "safe_left": { "px": 76, "macos": 76 },
        "safe_right": { "px": 44, "macos": 44 },
        "children": [
            {
                "id": "top-bar",
                "type": "block",
                "size": { "px": 28 },
                "hidden": true,
                "content": { "mod": "sr-probe", "props": { "leftColor": "#1010aa", "rightColor": "#10aa10" } }
            },
            {
                "id": "top-row-cover",
                "type": "row",
                "size": { "px": 28 },
                "hidden": true,
                "children": [
                    {
                        "id": "cover-mod",
                        "type": "block",
                        "content": { "mod": "sr-probe", "props": { "leftColor": "#1166cc", "rightColor": "#22cc44" } }
                    }
                ]
            },
            {
                "id": "body",
                "type": "row",
                "padding": 3,
                "divider": { "width": 3 },
                "children": [
                    {
                        "id": "col-center",
                        "type": "stack",
                        "active": "center-body",
                        "header": {
                            "content": { "mod": "sr-probe", "props": { "leftColor": "#06b6d4", "rightColor": "#fa06db" } }
                        },
                        "children": [
                            {
                                "id": "center-body",
                                "type": "block",
                                "content": { "mod": "sr-probe", "props": { "leftColor": "#336699", "rightColor": "#aa22ff" } }
                            }
                        ]
                    },
                    {
                        "id": "col-right",
                        "type": "column",
                        "size": { "px": 220 },
                        "children": [
                            {
                                "id": "right-head",
                                "type": "block",
                                "size": { "px": 32 },
                                "content": { "mod": "sr-probe", "props": { "leftColor": "#0088ff", "rightColor": "#ff1155" } }
                            },
                            {
                                "id": "right-body",
                                "type": "block",
                                "content": { "mod": "sr-probe", "props": { "leftColor": "#229988", "rightColor": "#ff8811" } }
                            }
                        ]
                    }
                ]
            }
        ]
    });

    let (view, cx) = open_window(cx, "sr-probe", SAFE_RIGHT_PROBE, layout);
    cx.simulate_resize(size(px(800.), px(420.)));

    // 1. Right column visible (220px): right-head gets 44 - 3 = 41px; lower right-body and
    //    leftward col-center#header & center-body stay at base pr(8).
    assert_slot_insets(
        &view,
        "right-head",
        (0x0088ff, 0xff1155),
        (6.0, 41.0),
        "initial right-head",
        cx,
    );
    assert_slot_insets(
        &view,
        "right-body",
        (0x229988, 0xff8811),
        (6.0, 8.0),
        "initial right-body covered",
        cx,
    );
    assert_slot_insets(
        &view,
        "col-center",
        (0x06b6d4, 0xfa06db),
        (73.0, 8.0),
        "initial center stack header",
        cx,
    );
    assert_slot_insets(
        &view,
        "center-body",
        (0x336699, 0xaa22ff),
        (73.0, 8.0),
        "initial center body beneath top header",
        cx,
    );

    let before_hide_rc = slot_render_count(&view, "col-center#header", cx);
    assert!(before_hide_rc >= 1, "stack header rendered on mount");

    // 2. Hide col-right: col-center#header now spans both top-left and top-right edges.
    view.update_in(cx, |app, window, cx| {
        app.run("layout.hide", json!({ "id": "col-right" }), window, cx);
    });
    assert_slot_insets(
        &view,
        "col-center",
        (0x06b6d4, 0xfa06db),
        (73.0, 41.0),
        "col-right hidden center header",
        cx,
    );
    assert_slot_insets(
        &view,
        "center-body",
        (0x336699, 0xaa22ff),
        (73.0, 8.0),
        "col-right hidden center body stays covered",
        cx,
    );
    assert_eq!(
        slot_render_count(&view, "col-center#header", cx),
        before_hide_rc,
        "hiding right sibling updates inset with zero QuickJS re-execution"
    );

    // 3. Show col-right: col-center#header resets back to base pr(8); right-head regains 41px.
    view.update_in(cx, |app, window, cx| {
        app.run("layout.show", json!({ "id": "col-right" }), window, cx);
    });
    assert_slot_insets(
        &view,
        "col-center",
        (0x06b6d4, 0xfa06db),
        (73.0, 8.0),
        "col-right restored center header",
        cx,
    );
    assert_slot_insets(
        &view,
        "right-head",
        (0x0088ff, 0xff1155),
        (6.0, 41.0),
        "col-right restored right-head",
        cx,
    );

    // 4. Show top-bar (Block cover): top_safe_row becomes None and resets body columns to base pr(8).
    view.update_in(cx, |app, window, cx| {
        app.run("layout.show", json!({ "id": "top-bar" }), window, cx);
    });
    assert_slot_insets(
        &view,
        "right-head",
        (0x0088ff, 0xff1155),
        (6.0, 8.0),
        "block-covered right-head",
        cx,
    );
    assert_slot_insets(
        &view,
        "col-center",
        (0x06b6d4, 0xfa06db),
        (6.0, 8.0),
        "block-covered center header",
        cx,
    );

    view.update_in(cx, |app, window, cx| {
        app.run("layout.hide", json!({ "id": "top-bar" }), window, cx);
    });
    assert_slot_insets(
        &view,
        "right-head",
        (0x0088ff, 0xff1155),
        (6.0, 41.0),
        "block-uncovered right-head",
        cx,
    );

    // 5. Show top-row-cover (Row cover): covering row takes 44px; lower body row resets to base pr(8).
    view.update_in(cx, |app, window, cx| {
        app.run("layout.show", json!({ "id": "top-row-cover" }), window, cx);
    });
    assert_slot_insets(
        &view,
        "cover-mod",
        (0x1166cc, 0x22cc44),
        (76.0, 44.0),
        "covering top row receives full clearance",
        cx,
    );
    assert_slot_insets(
        &view,
        "right-head",
        (0x0088ff, 0xff1155),
        (6.0, 8.0),
        "row-covered right-head resets",
        cx,
    );

    view.update_in(cx, |app, window, cx| {
        app.run("layout.hide", json!({ "id": "top-row-cover" }), window, cx);
    });
    assert_slot_insets(
        &view,
        "right-head",
        (0x0088ff, 0xff1155),
        (6.0, 41.0),
        "row-uncovered right-head",
        cx,
    );

    // 6. Mid-animation col_anims on col-right (narrow width 14px):
    //    col-right gets 41px and col-center#header gets 44 - (3 + 14 + 3) = 24px with zero JS re-run.
    let before_anim_rc = slot_render_count(&view, "col-center#header", cx);
    view.update_in(cx, |app, _window, cx| {
        app.col_anims.insert(
            "col-right".into(),
            super::ColAnim {
                from: 14.0,
                to: 14.0,
                target_px: 220.0,
                start: std::time::Instant::now(),
                duration_ms: 10_000.0,
                hide_on_finish: false,
            },
        );
        cx.notify();
    });
    assert_slot_insets(
        &view,
        "col-center",
        (0x06b6d4, 0xfa06db),
        (73.0, 24.0),
        "mid-animation spillover to center header",
        cx,
    );
    assert_eq!(
        slot_render_count(&view, "col-center#header", cx),
        before_anim_rc,
        "mid-animation safe_right updates must not re-run QuickJS"
    );
}

#[test]
fn safe_right_bottom_stack_header_gets_zero_while_top_active_child_clears() {
    in_own_process("safe_right_bottom_stack_header");
}

#[gpui::test]
fn safe_right_bottom_stack_header(cx: &mut gpui::TestAppContext) {
    use gpui::{px, size};
    use serde_json::json;

    if !running_alone("safe_right_bottom_stack_header") {
        return;
    }

    let layout = json!({
        "id": "root",
        "type": "row",
        "padding": 3,
        "titlebar": "none",
        "safe_right": { "px": 44, "macos": 44 },
        "children": [
            {
                "id": "right-stack",
                "type": "stack",
                "active": "active-mod",
                "header": {
                    "position": "bottom",
                    "content": { "mod": "sr-probe", "props": { "leftColor": "#557700", "rightColor": "#ddaa00" } }
                },
                "children": [
                    {
                        "id": "active-mod",
                        "type": "block",
                        "content": { "mod": "sr-probe", "props": { "leftColor": "#005577", "rightColor": "#11aaee" } }
                    }
                ]
            }
        ]
    });

    let (view, cx) = open_window(cx, "sr-probe", SAFE_RIGHT_PROBE, layout);
    cx.simulate_resize(size(px(640.), px(360.)));

    assert_slot_insets(
        &view,
        "right-stack",
        (0x557700, 0xddaa00),
        (6.0, 8.0),
        "bottom stack header stays at base pr(8)",
        cx,
    );
    assert_slot_insets(
        &view,
        "active-mod",
        (0x005577, 0x11aaee),
        (6.0, 41.0),
        "top-right active child receives 41px clearance",
        cx,
    );
}

#[test]
fn safe_right_nested_row_and_column_padding_distribute_right_to_left() {
    in_own_process("safe_right_nested_row_and_padding");
}

#[gpui::test]
fn safe_right_nested_row_and_padding(cx: &mut gpui::TestAppContext) {
    use gpui::{px, size};
    use serde_json::json;

    if !running_alone("safe_right_nested_row_and_padding") {
        return;
    }

    let layout = json!({
        "id": "root",
        "type": "row",
        "padding": 4,
        "titlebar": "none",
        "safe_right": { "px": 60, "macos": 60 },
        "children": [
            {
                "id": "col-main",
                "type": "column",
                "padding": 6,
                "children": [
                    {
                        "id": "nested-row",
                        "type": "row",
                        "gap": 4,
                        "children": [
                            {
                                "id": "nested-left",
                                "type": "block",
                                "content": { "mod": "sr-probe", "props": { "leftColor": "#1166aa", "rightColor": "#ee7711" } }
                            },
                            {
                                "id": "nested-narrow-spacer",
                                "type": "column",
                                "size": { "px": 30 },
                                "min": 30,
                                "children": []
                            },
                            {
                                "id": "nested-far-right",
                                "type": "block",
                                "hidden": true,
                                "size": { "px": 120 },
                                "min": 120,
                                "content": { "mod": "sr-probe", "props": { "leftColor": "#22aa66", "rightColor": "#cc3399" } }
                            }
                        ]
                    }
                ]
            }
        ]
    });

    let (view, cx) = open_window(cx, "sr-probe", SAFE_RIGHT_PROBE, layout);
    cx.simulate_resize(size(px(640.), px(360.)));

    // Root pad 4 + col-main pad 6 => 50px available to nested-row.
    // nested-narrow-spacer is 30px + 4px gap => nested-left gets 50 - 34 = 16px.
    assert_slot_insets(
        &view,
        "nested-left",
        (0x1166aa, 0xee7711),
        (6.0, 16.0),
        "nested left sibling receives remaining spillover after right spacer + gap",
        cx,
    );

    // Showing a 120px right sibling absorbs the full 50px and resets nested-left to base pr(8).
    view.update_in(cx, |app, window, cx| {
        app.run(
            "layout.show",
            json!({ "id": "nested-far-right" }),
            window,
            cx,
        );
    });
    assert_slot_insets(
        &view,
        "nested-far-right",
        (0x22aa66, 0xcc3399),
        (6.0, 50.0),
        "wide nested right sibling receives 50px clearance after root + column padding",
        cx,
    );
    assert_slot_insets(
        &view,
        "nested-left",
        (0x1166aa, 0xee7711),
        (6.0, 8.0),
        "nested left sibling resets to base pr(8) once right sibling absorbs clearance",
        cx,
    );
}

#[test]
fn pane_header_mod_receives_safe_right_inset_across_splits_zoom_cover_and_bottom() {
    in_own_process("pane_header_safe_right_splits");
}

#[gpui::test]
fn pane_header_safe_right_splits(cx: &mut gpui::TestAppContext) {
    use gpui::VisualTestContext;
    use serde_json::json;

    if !running_alone("pane_header_safe_right_splits") {
        return;
    }

    let layout = json!({
        "id": "root",
        "type": "column",
        "padding": 0,
        "titlebar": "none",
        "safe_left": { "px": 76, "macos": 76 },
        "safe_right": { "px": 44, "macos": 44 },
        "children": [
            {
                "id": "workbench-body",
                "type": "row",
                "padding": 3,
                "gap": 3,
                "children": [
                    { "id": "col-left", "type": "column", "size": { "px": 180 }, "children": [] },
                    {
                        "id": "col-main",
                        "type": "column",
                        "children": [
                            {
                                "id": "workbench-header",
                                "type": "block",
                                "size": { "px": 30 },
                                "hidden": true,
                                "content": {
                                    "mod": "sr-probe",
                                    "props": { "leftColor": "#1010aa", "rightColor": "#10aa10" }
                                }
                            },
                            {
                                "id": "main-stage",
                                "type": "block",
                                "content": {
                                    "tab": "active",
                                    "pane": {
                                        "lone": true,
                                        "gap": 6,
                                        "header": {
                                            "content": {
                                                "mod": "sr-probe",
                                                "props": { "leftColor": "#0088ff", "rightColor": "#ff1155" }
                                            }
                                        }
                                    }
                                }
                            }
                        ]
                    },
                    { "id": "col-right", "type": "column", "size": { "px": 180 }, "children": [] }
                ]
            },
            {
                "id": "workbench-statusbar",
                "type": "block",
                "size": { "px": 18 },
                "content": {
                    "mod": "sr-probe",
                    "props": { "leftColor": "#336699", "rightColor": "#aa22ff" }
                }
            }
        ]
    });

    let (view, cx) = open_window(cx, "sr-probe", SAFE_RIGHT_PROBE, layout.clone());
    add_header_test_tab(&view, cx);
    cx.simulate_resize(gpui::size(gpui::px(900.), gpui::px(420.)));

    let check = |pane: &str, expected: (f32, f32), label: &str, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            assert!(
                view.read(cx).copies[&format!("{pane}#frame")]
                    .root
                    .is_some(),
                "{label}: missing #frame root for {pane}"
            );
        });
        assert_slot_insets(&view, pane, (0x0088ff, 0xff1155), expected, label, cx);
    };
    let run = |name, args, cx: &mut VisualTestContext| {
        view.update_in(cx, |this, window, cx| this.run(name, args, window, cx));
    };
    let split = |target: &str, axis, id: &str, address: &str, cx: &mut VisualTestContext| {
        view.update_in(cx, |this, window, cx| {
            let tab = this.model.tab_mut("tab").unwrap();
            assert!(tab.root.split(
                target,
                axis,
                crate::model::pane(id, address),
                format!("split-{id}")
            ));
            this.sync(window, cx);
        });
    };

    // Initial: both side columns visible -> p1 stays at base pl(6) / pr(8).
    check("p1", (6.0, 8.0), "initial both side columns visible", cx);

    let initial_rc = slot_render_count(&view, "p1#frame", cx);
    // Hide col-right -> p1#frame gets 44 - 3 = 41px right clearance with zero JS re-run.
    run("layout.hide", json!({ "id": "col-right" }), cx);
    check("p1", (6.0, 41.0), "col-right hidden", cx);
    assert_eq!(
        slot_render_count(&view, "p1#frame", cx),
        initial_rc,
        "hiding col-right must not re-run pane header QuickJS"
    );

    // Hide col-left too -> p1#frame gets both safe_left (73) and safe_right (41).
    run("layout.hide", json!({ "id": "col-left" }), cx);
    check("p1", (73.0, 41.0), "both side columns hidden", cx);

    // Show col-right -> safe_right resets to 8 while safe_left remains 73 undisturbed.
    run("layout.show", json!({ "id": "col-right" }), cx);
    check(
        "p1",
        (73.0, 8.0),
        "col-right restored preserves safe_left",
        cx,
    );

    // Mid-animation col_anims on col-right (narrow 14px + 3px pad + 3px gap = 20px):
    // p1#frame receives 44 - 20 = 24px right clearance with zero JS re-run.
    let before_anim_rc = slot_render_count(&view, "p1#frame", cx);
    view.update_in(cx, |app, _window, cx| {
        app.col_anims.insert(
            "col-right".into(),
            super::ColAnim {
                from: 14.0,
                to: 14.0,
                target_px: 180.0,
                start: std::time::Instant::now(),
                duration_ms: 10_000.0,
                hide_on_finish: false,
            },
        );
        cx.notify();
    });
    check(
        "p1",
        (73.0, 24.0),
        "mid-animation spillover into p1#frame",
        cx,
    );
    assert_eq!(
        slot_render_count(&view, "p1#frame", cx),
        before_anim_rc,
        "mid-animation pane header inset must not re-run QuickJS"
    );
    view.update_in(cx, |app, _window, cx| {
        app.col_anims.remove("col-right");
        cx.notify();
    });

    // Hide col-right again and test horizontal + vertical BSP splits.
    run("layout.hide", json!({ "id": "col-right" }), cx);
    split("p1", super::Axis::Row, "p2", "t2", cx);
    check(
        "p1",
        (73.0, 8.0),
        "hsplit left pane keeps safe_left only",
        cx,
    );
    check(
        "p2",
        (6.0, 41.0),
        "hsplit right pane gets safe_right only",
        cx,
    );

    split("p2", super::Axis::Column, "p3", "t3", cx);
    check("p1", (73.0, 8.0), "vsplit top-left pane unchanged", cx);
    check(
        "p2",
        (6.0, 41.0),
        "vsplit top-right pane keeps safe_right",
        cx,
    );
    check(
        "p3",
        (6.0, 8.0),
        "vsplit bottom-right pane gets zero inset",
        cx,
    );

    // Zoom lower-row pane p3 -> receives both safe_left and safe_right.
    run("pane.zoom", json!({ "pane": "p3" }), cx);
    check("p3", (73.0, 41.0), "zoomed pane gets both edge insets", cx);

    // Showing workbench-header above main-stage covers p3#frame and clears both insets.
    run("layout.show", json!({ "id": "workbench-header" }), cx);
    assert_slot_insets(
        &view,
        "workbench-header",
        (0x1010aa, 0x10aa10),
        (73.0, 41.0),
        "covering workbench-header takes both insets",
        cx,
    );
    check(
        "p3",
        (6.0, 8.0),
        "covered pane header clears both insets",
        cx,
    );

    run("layout.hide", json!({ "id": "workbench-header" }), cx);
    check(
        "p3",
        (73.0, 41.0),
        "uncovered zoomed pane regains insets",
        cx,
    );

    // Bottom pane headers receive zero safe_left and zero safe_right (zoomed and split).
    let mut bottom = layout;
    bottom["children"][0]["children"][0]["hidden"] = json!(true);
    bottom["children"][0]["children"][2]["hidden"] = json!(true);
    bottom["children"][0]["children"][1]["children"][1]["content"]["pane"]["header"]["position"] =
        json!("bottom");
    run("layout.set", json!({ "layout": bottom }), cx);
    check(
        "p3",
        (6.0, 8.0),
        "zoomed bottom pane header gets zero inset",
        cx,
    );

    run("pane.zoom", json!({ "pane": "p3" }), cx);
    for pane in ["p1", "p2", "p3"] {
        check(pane, (6.0, 8.0), &format!("split bottom header {pane}"), cx);
    }
}

#[test]
fn pane_header_safe_right_follows_pane_stack_tabs_and_nested_rows() {
    in_own_process("pane_header_safe_right_stack_and_nested");
}

#[gpui::test]
fn pane_header_safe_right_stack_and_nested(cx: &mut gpui::TestAppContext) {
    use serde_json::json;

    if !running_alone("pane_header_safe_right_stack_and_nested") {
        return;
    }

    let layout = json!({
        "id": "root",
        "type": "row",
        "padding": 3,
        "titlebar": "none",
        "safe_left": { "px": 76, "macos": 76 },
        "safe_right": { "px": 113, "macos": 113 },
        "children": [
            {
                "id": "col-main",
                "type": "column",
                "padding": 6,
                "children": [
                    {
                        "id": "stage-row",
                        "type": "row",
                        "gap": 5,
                        "divider": { "width": 2 },
                        "children": [
                            {
                                "id": "main-stage",
                                "type": "block",
                                "content": {
                                    "tab": "active",
                                    "pane": {
                                        "lone": true,
                                        "gap": 6,
                                        "header": {
                                            "content": {
                                                "mod": "sr-probe",
                                                "props": { "leftColor": "#0088ff", "rightColor": "#ff1155" }
                                            }
                                        }
                                    }
                                }
                            },
                            {
                                "id": "right-nav",
                                "type": "block",
                                "size": { "px": 36 },
                                "min": 40,
                                "content": {
                                    "mod": "sr-probe",
                                    "props": { "leftColor": "#22aa66", "rightColor": "#cc3399" }
                                }
                            }
                        ]
                    }
                ]
            }
        ]
    });

    let (view, cx) = open_window(cx, "sr-probe", SAFE_RIGHT_PROBE, layout);
    add_header_test_tab(&view, cx);
    cx.simulate_resize(gpui::size(gpui::px(760.), gpui::px(360.)));

    // root pad 3 + col-main pad 6 + right-nav (min 40) + sep (5 + 2) = 56 => 113 - 56 = 57px.
    // safe_left stays 76 - 3 = 73px (leftmost child in stage-row).
    assert_slot_insets(
        &view,
        "p1",
        (0x0088ff, 0xff1155),
        (73.0, 57.0),
        "nested row reduces pane header safe_right by rightward sibling",
        cx,
    );

    // Hide right-nav => right clearance rises to 113 - 3 - 6 = 104px.
    view.update_in(cx, |app, window, cx| {
        app.run("layout.hide", json!({ "id": "right-nav" }), window, cx);
    });
    assert_slot_insets(
        &view,
        "p1",
        (0x0088ff, 0xff1155),
        (73.0, 104.0),
        "hiding rightward sibling restores full column-padded safe_right",
        cx,
    );

    // Split horizontally into [p1, p2] and stack p3 onto p2 in the top-right slot.
    view.update_in(cx, |this, window, cx| {
        let tab = this.model.tab_mut("tab").unwrap();
        assert!(tab.root.split(
            "p1",
            super::Axis::Row,
            crate::model::pane("p2", "t2"),
            "row".into()
        ));
        this.model
            .add_pane_tab("p2", crate::model::pane("p3", "t3"), false)
            .unwrap();
        this.sync(window, cx);
    });
    assert_slot_insets(
        &view,
        "p1",
        (0x0088ff, 0xff1155),
        (73.0, 8.0),
        "left split keeps safe_left only",
        cx,
    );
    assert_slot_insets(
        &view,
        "p2",
        (0x0088ff, 0xff1155),
        (6.0, 104.0),
        "active top-right pane stack tab gets full safe_right",
        cx,
    );

    // Switch active tab in the top-right pane stack from p2 -> p3.
    view.update_in(cx, |this, window, cx| {
        this.run("pane.tab.next", json!({ "pane": "p2" }), window, cx);
    });
    assert_slot_insets(
        &view,
        "p1",
        (0x0088ff, 0xff1155),
        (73.0, 8.0),
        "left split unaffected by right stack tab switch",
        cx,
    );
    assert_slot_insets(
        &view,
        "p3",
        (0x0088ff, 0xff1155),
        (6.0, 104.0),
        "newly active top-right stack tab inherits safe_right immediately",
        cx,
    );
}
