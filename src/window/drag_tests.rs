#[test]
fn split_snap_respects_alt_and_both_limits() {
    use super::{format_split_hud_ratio, snap_split_ratio};
    assert_eq!(
        snap_split_ratio(101., 200., 24., 176., false),
        (100., 0.5, true)
    );
    assert_eq!(
        snap_split_ratio(101., 200., 24., 176., true),
        (101., 0.505, false)
    );
    assert_eq!(
        snap_split_ratio(101., 200., 101., 176., false),
        (101., 0.505, false)
    );
    assert_eq!(
        snap_split_ratio(99., 200., 24., 99., false),
        (99., 0.495, false)
    );
    assert_eq!(
        snap_split_ratio(104., 200., 24., 176., false),
        (104., 0.52, false)
    );
    assert_eq!(format_split_hud_ratio(0.5), "50% · 50%");
    assert_eq!(format_split_hud_ratio(0.624), "62% · 38%");
    assert_eq!(format_split_hud_ratio(1.), "99% · 1%");
    assert_eq!(format_split_hud_ratio(0.), "1% · 99%");
}

#[test]
fn v4_snap_px_collapse_damping_and_ease_out() {
    use super::{col_anim_ease_out, snap_px_detent};
    assert_eq!(snap_px_detent(228., &[224., 280., 480.], 160., 420., false), (224., true));
    assert_eq!(snap_px_detent(228., &[224., 280., 480.], 160., 420., true), (228., false));
    assert_eq!(snap_px_detent(240., &[224., 280., 480.], 160., 420., false), (240., false));
    assert_eq!(snap_px_detent(224., &[224.], 240., 420., false), (224., false));
    assert!((col_anim_ease_out(0., 200., 0.) - 0.).abs() < 1e-4);
    assert!((col_anim_ease_out(0., 200., 1.) - 200.).abs() < 1e-4);
    assert!(col_anim_ease_out(0., 200., 0.5) > 150., "cubic ease-out moves quickly early");
}

#[test]
fn pane_drag_moves_whole_slots_only_when_the_tab_is_split() {
    in_own_process("pane_drag_slots");
}

#[gpui::test]
fn pane_drag_slots(cx: &mut gpui::TestAppContext) {
    use super::{Axis, Kind};
    use crate::model::{Tab, pane};
    use gpui::{Modifiers, MouseButton, VisualTestContext, point, px, size};
    use serde_json::json;

    if !running_alone("pane_drag_slots") {
        return;
    }
    let layout = json!({"id":"context", "type":"block", "titlebar":"none",
        "content":{"tab":"active"}});
    let (view, cx) = open_window(cx, "unused", "", layout);
    let left = view.update_in(cx, |this, window, cx| {
        this.model
            .add_space("space", "test", "/", Tab::new("tab", "", "p1", "t1"));
        let left = this
            .model
            .add_pane_tab("p1", pane("p2", "t2"), false)
            .unwrap();
        this.sync(window, cx);
        assert!(!this.pane_movable("p1"), "a lone slot gets no drag grip");
        left
    });
    let right = view.update_in(cx, |this, window, cx| {
        assert!(
            this.model
                .split_terminal_unfocused("p1", Axis::Row, "p3", "t3")
        );
        let right = this
            .model
            .add_pane_tab("p3", pane("p4", "t4"), false)
            .unwrap();
        this.sync(window, cx);
        right
    });
    cx.simulate_resize(size(px(640.), px(360.)));

    let drag = |cx: &mut VisualTestContext, top_edge: bool| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let (start, end) = view.read_with(cx, |this, _| {
            let bounds = this.bounds.borrow();
            let (source, target) = (bounds["p1"], bounds["p3"]);
            let start = point(source.center().x, source.top() + px(9.));
            let end = if top_edge {
                point(target.center().x, target.top() + target.size.height * 0.1)
            } else {
                target.center()
            };
            (start, end)
        });
        let modifiers = Modifiers::default();
        cx.simulate_mouse_move(start, None, modifiers);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(end, MouseButton::Left, modifiers);
        cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
    };
    let check_slots = |cx: &mut VisualTestContext, axis, expected: [&str; 2]| {
        view.read_with(cx, |this, _| {
            let root = &this.model.active_tab().unwrap().root;
            let split = root.parent_of(&left).unwrap();
            assert_eq!(split.axis(), Some(axis));
            assert_eq!(
                split
                    .children()
                    .iter()
                    .map(|n| n.id.as_str())
                    .collect::<Vec<_>>(),
                expected,
            );
            for (id, panes) in [(&left, ["p1", "p2"]), (&right, ["p3", "p4"])] {
                let slot = root.find(id).unwrap();
                assert!(matches!(slot.kind, Kind::Stack { .. }));
                assert!(slot.children().iter().all(super::Node::is_pane));
                assert_eq!(this.model.pane_tabs(panes[0]).unwrap(), panes);
                assert_eq!(slot.active_child().unwrap().id, panes[0]);
            }
        });
    };
    drag(cx, false);
    check_slots(cx, Axis::Row, [&right, &left]);
    drag(cx, true);
    check_slots(cx, Axis::Column, [&left, &right]);
}

#[test]
fn bsp_split_hud_tracks_pointer_drags_until_release() {
    in_own_process("split_hud_drag");
}

#[gpui::test]
fn split_hud_drag(cx: &mut gpui::TestAppContext) {
    use gpui::{Background, Modifiers, MouseButton, VisualTestContext, point, px, size};
    use serde_json::json;
    if !running_alone("split_hud_drag") {
        return;
    }
    let (view, cx) = open_window(
        cx,
        "unused",
        "",
        json!({
            "id": "chrome", "type": "row", "titlebar": "none",
            "children": [
                { "id": "sidebar", "type": "block", "content": { "mod": "unused" } },
                { "id": "tabs", "type": "block", "content": {
                    "tab": "active", "pane": { "split_hud": true, "gap": 8 }
                } }
            ]
        }),
    );
    view.update_in(cx, |this, window, cx| {
        let mut tab = crate::model::Tab::new("tab", "test", "a", "t1");
        assert!(tab.root.split(
            "a",
            super::Axis::Row,
            crate::model::pane("b", "t2"),
            "split".into(),
        ));
        this.model.add_space("sp", "work", "/tmp", tab);
        this.documents.entry(String::new()).or_default().available = true;
        this.sync(window, cx);
    });
    cx.simulate_resize(size(px(900.), px(400.)));
    let draw = |cx: &mut VisualTestContext| cx.update(|window, cx| window.draw(cx).clear(cx));
    let hud = |cx: &VisualTestContext| {
        view.read_with(cx, |this, _| this.drag.as_ref().and_then(|drag| drag.hud.clone()))
    };
    draw(cx);

    // The layout's own weighted divider can land near half without snapping.
    let edge = view.read_with(cx, |this, _| this.bounds.borrow()["sidebar"].right());
    let start = point(edge - px(1.), px(80.));
    let end = point(edge + px(6.), start.y);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    view.read_with(cx, |this, _| {
        let drag = this.drag.as_ref().unwrap();
        assert!(!drag.is_split_hud);
        assert!(drag.hud.is_none());
        let sizes: Vec<_> = this
            .chrome
            .children()
            .iter()
            .map(|child| child.size)
            .collect();
        assert_ne!(sizes[0], sizes[1]);
    });
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    draw(cx);

    for alt in [false, true] {
        let (a, b) = view.read_with(cx, |this, _| {
            let bounds = this.bounds.borrow();
            (bounds["a"], bounds["b"])
        });
        let start = point((a.right() + b.left()) / 2., a.center().y);
        let end = point(a.left() + (a.size.width + b.size.width) * 0.51, start.y);
        let modifiers = Modifiers {
            alt,
            ..Modifiers::default()
        };
        cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(end, MouseButton::Left, modifiers);
        let observed = hud(cx).expect("BSP divider has a HUD during the drag");
        assert_eq!(observed.snapped, !alt);
        assert!((observed.ratio - if alt { 0.51 } else { 0.5 }).abs() < 0.001);
        draw(cx);
        cx.update(|window, _| {
            let fill: Background = super::c("popover").opacity(0.94).into();
            assert!(
                window
                    .painted_quads()
                    .iter()
                    .any(|quad| quad.background == fill)
            );
        });

        // The pill lies over the pointer. Moving and releasing there still resize and finish.
        cx.simulate_mouse_move(end - point(px(1.), px(0.)), MouseButton::Left, modifiers);
        let final_hud = hud(cx).unwrap();
        assert_eq!(final_hud.snapped, !alt);
        cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
        view.read_with(cx, |this, _| {
            assert!(this.drag.is_none());
            let tab = this.model.active_tab().unwrap();
            let weights = tab
                .root
                .children()
                .iter()
                .map(super::pane_size::weight)
                .collect::<Vec<_>>();
            assert!((weights[0] / (weights[0] + weights[1]) - final_hud.ratio).abs() < 0.001);
        });
        draw(cx);
    }
}

#[test]
fn dividers_follow_the_current_layout() {
    in_own_process("divider_interaction");
}

#[gpui::test]
fn divider_interaction(cx: &mut gpui::TestAppContext) {
    use gpui::{point, px, size, Background, Modifiers, MouseButton, VisualTestContext};
    use serde_json::json;
    if !running_alone("divider_interaction") { return; }

    let layout = |left: f32| json!({
        "id": "split", "type": "row", "titlebar": "none",
        "divider": { "color": "#00000000", "hover": "#2266aa", "active": "#cc3399" },
        "children": [
            { "id": "left", "type": "block", "size": { "px": left }, "content": { "mod": "divider-probe" } },
            { "id": "right", "type": "column", "divider": { "color": "#00000000", "hover": "#22aa66" }, "children": [
                { "id": "top", "type": "block", "size": { "px": 100 }, "content": { "mod": "divider-probe" } },
                { "id": "bottom", "type": "block", "content": { "mod": "divider-probe" } }
            ] }
        ]
    });
    let (view, cx) = open_window(cx, "divider-probe", "export default () => null;", layout(120.0));
    std::fs::write(crate::mods::app_dir().join("layouts/other.json"), layout(160.0).to_string()).unwrap();
    cx.simulate_resize(size(px(400.0), px(240.0)));

    let draw = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    };
    let active_line = |cx: &mut VisualTestContext| {
        draw(cx);
        cx.update(|window, _| {
            let color: Background = gpui::rgb(0xcc3399).into();
            window.painted_quads().iter().any(|quad| quad.background == color)
        })
    };
    let hovered = |cx: &mut VisualTestContext| {
        draw(cx);
        view.read_with(cx, |this, _| this.divider_hover.iter().any(|(id, index)| id == "split" && *index == 0))
    };
    let switch = |name, cx: &mut VisualTestContext| {
        view.update_in(cx, |this, window, cx| this.switch_layout(Some(name), window, cx));
    };

    draw(cx);
    let edge = point(px(119.0), px(90.0));
    cx.simulate_mouse_move(edge, None, Modifiers::default());
    assert!(hovered(cx));
    cx.simulate_mouse_move(point(px(122.0), px(100.0)), None, Modifiers::default());
    draw(cx);
    assert_eq!(view.read_with(cx, |this, _| this.divider_hover.len()), 2, "both handles cover the junction");
    cx.simulate_mouse_move(edge, None, Modifiers::default());
    switch("test", cx);
    assert!(hovered(cx), "reselecting the layout must keep hover under the stationary pointer");

    view.update_in(cx, |this, window, cx| this.run("layout.hide", json!({ "id": "right" }), window, cx));
    draw(cx);
    let elsewhere = point(px(200.0), px(90.0));
    cx.simulate_mouse_move(elsewhere, None, Modifiers::default());
    view.update_in(cx, |this, window, cx| this.run("layout.show", json!({ "id": "right" }), window, cx));
    assert!(!hovered(cx), "showing the divider again away from the pointer must clear its highlight");
    cx.simulate_mouse_move(edge, None, Modifiers::default());
    assert!(hovered(cx), "the shown divider still responds to hover");

    cx.simulate_mouse_down(edge, MouseButton::Left, Modifiers::default());
    assert!(active_line(cx), "the active color appears before the first drag motion");
    switch("other", cx);
    assert!(!active_line(cx), "the new layout's divider cannot inherit the old drag");
    cx.simulate_mouse_move(elsewhere, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(elsewhere, MouseButton::Left, Modifiers::default());
    assert_eq!(
        view.read_with(cx, |this, _| this.chrome.children()[0].size),
        Some(super::Span::Px { px: 160.0 }),
        "the remainder of that gesture cannot resize the new layout",
    );
}

#[test]
fn pane_split_dividers_highlight_on_hover_and_drag() {
    in_own_process("pane_split_divider_interaction");
}

#[gpui::test]
fn pane_split_divider_interaction(cx: &mut gpui::TestAppContext) {
    use gpui::{Background, Modifiers, MouseButton, VisualTestContext, point, px, size};
    use serde_json::json;
    if !running_alone("pane_split_divider_interaction") {
        return;
    }
    let (view, cx) = open_window(
        cx,
        "unused",
        "",
        json!({
            "id": "chrome", "type": "row", "titlebar": "none",
            "children": [
                { "id": "sidebar", "type": "block", "size": { "px": 160 }, "content": { "mod": "unused" } },
                { "id": "tabs", "type": "block", "content": {
                    "tab": "active",
                    "pane": {
                        "background": "background",
                        "divider": {
                            "width": 1,
                            "color": "#00000000",
                            "hover": "#2266aa",
                            "active": "#cc3399"
                        }
                    }
                } }
            ]
        }),
    );
    view.update_in(cx, |this, window, cx| {
        let mut tab = crate::model::Tab::new("tab", "test", "a", "t1");
        assert!(tab.root.split(
            "a",
            super::Axis::Column,
            crate::model::pane("b", "t2"),
            "split".into(),
        ));
        this.model.add_space("sp", "work", "/tmp", tab);
        this.documents.entry(String::new()).or_default().available = true;
        this.sync(window, cx);
    });
    cx.simulate_resize(size(px(800.), px(400.)));

    let draw = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    };
    let has_color = |hex: u32, cx: &mut VisualTestContext| {
        draw(cx);
        cx.update(|window, _| {
            let color: Background = gpui::rgb(hex).into();
            window.painted_quads().iter().any(|quad| quad.background == color)
        })
    };

    draw(cx);
    assert!(!has_color(0x2266aa, cx), "hover color must stay hidden at rest");
    assert!(!has_color(0xcc3399, cx), "active color must stay hidden at rest");

    let (a, b, sidebar_right) = view.read_with(cx, |this, _| {
        let bounds = this.bounds.borrow();
        (bounds["a"], bounds["b"], bounds["sidebar"].right())
    });
    let mid = point(a.center().x, (a.bottom() + b.top()) / 2.);
    cx.simulate_mouse_move(mid, None, Modifiers::default());
    assert!(has_color(0x2266aa, cx), "hovering the internal split divider paints hover color");
    assert!(
        view.read_with(cx, |this, _| this.divider_hover.contains(&("split".into(), 0))),
        "hovering the internal split divider tracks divider_hover",
    );

    cx.simulate_mouse_down(mid, MouseButton::Left, Modifiers::default());
    assert!(has_color(0xcc3399, cx), "pressing the internal split divider paints active color");

    let away = point(a.center().x, a.top() + px(20.));
    cx.simulate_mouse_up(away, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(away, None, Modifiers::default());
    assert!(
        view.read_with(cx, |this, _| this.divider_hover.is_empty()),
        "moving away clears divider_hover",
    );
    assert!(!has_color(0x2266aa, cx));
    assert!(!has_color(0xcc3399, cx));

    // Outer chrome boundary has no divider configured, so it must stay unhighlighted.
    cx.simulate_mouse_move(point(sidebar_right, px(80.)), None, Modifiers::default());
    assert!(!has_color(0x2266aa, cx));
    assert!(!has_color(0xcc3399, cx));
    assert!(view.read_with(cx, |this, _| this.divider_hover.is_empty()));
}

#[test]
fn dragging_squeezed_layout_blocks_never_crashes() {
    in_own_process("squeezed_layout_drag");
}

#[gpui::test]
fn squeezed_layout_drag(cx: &mut gpui::TestAppContext) {
    use gpui::{point, px, size};
    use serde_json::json;
    if !running_alone("squeezed_layout_drag") { return; }
    let block = |id: &str, height: f32| json!({
        "id": id, "type": "block", "size": {"px": height}, "content": {"mod": "drag-probe"}
    });
    let layout = json!({"id": "root", "type": "row", "children": [
        {"id": "sidebar", "type": "column", "size": {"px": 268}, "resizable": false, "children": [
            block("brand", 46.0), block("button", 52.0),
            {"id": "lists", "type": "column", "divider": {"width": 1, "color": "border"}, "children": [
                block("heading", 34.0),
                {"id": "stack", "type": "stack", "children": [
                    {"id": "list", "type": "block", "content": {"mod": "drag-probe"}}
                ]},
                block("zero1", 0.0), block("zero2", 0.0), block("zero3", 0.0), block("zero4", 0.0), block("zero5", 0.0)
            ]},
            block("pendientes", 200.0), block("vistas", 46.0)
        ]}
    ]});
    let (view, cx) = open_window(cx, "drag-probe", "export default () => null;", layout.clone());
    for height in [800.0, 380.0, 344.0, 300.0] {
        cx.simulate_resize(size(px(900.0), px(height)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        view.update(cx, |this, _| {
            for (container, count) in [("sidebar", 4), ("lists", 6)] {
                for index in 0..count {
                    for y in [-2000.0, 0.0, 2000.0] {
                        this.chrome = serde_json::from_value(layout.clone()).unwrap();
                        let parent = this.chrome.find(container).unwrap();
                        let a = &parent.children()[index];
                        let b = &parent.children()[index + 1];
                        let bounds = this.bounds.borrow();
                        let total = f32::from(bounds[&a.id].size.height + bounds[&b.id].size.height) / super::settings::zoom();
                        drop(bounds);
                        let before = serde_json::to_value(parent).unwrap();
                        this.drag = Some(super::Drag {
                            container: container.into(),
                            index,
                            axis: super::Axis::Column,
                            is_split_hud: false,
                            hud: None,
                            collapsing: None,
                            pre_drag: Vec::new(),
                        });
                        this.drag_to(point(px(100.0), px(y)), false);
                        let after = this.chrome.find(container).unwrap();
                        if container == "sidebar" || total <= 48.0 {
                            assert_eq!(serde_json::to_value(after).unwrap(), before, "{container}[{index}], height {height}");
                        } else {
                            for child in &after.children()[index..=index + 1] {
                                if let Some(super::Span::Px { px }) = child.size {
                                    assert!(px >= 0.0 && px <= total, "{}: {px} out of {total}", child.id);
                                }
                            }
                        }
                    }
                }
            }
            this.drag = None;
        });
    }
}

#[test]
fn divider_drags_respect_only_the_sizes_they_write() {
    in_own_process("divider_option_sizes");
}

#[gpui::test]
fn divider_option_sizes(cx: &mut gpui::TestAppContext) {
    use gpui::{Modifiers, MouseButton, VisualTestContext, point, px, size};
    use serde_json::json;
    if !running_alone("divider_option_sizes") { return; }

    let layout = json!({
        "id":"split", "type":"row", "titlebar":"none",
        "options":{"panel":{"kind":"switch","label":"Panel width","default":true,
            "set":{"on":{"panel":{"size":{"px":100}}}}}},
        "children":[
            {"id":"sidebar","type":"block","size":{"px":120},"content":{"mod":"divider-probe"}},
            {"id":"panel","type":"block","size":{"px":80},"content":{"mod":"divider-probe"}},
            {"id":"main","type":"block","content":{"mod":"divider-probe"}}
        ]
    });
    let (view, cx) = open_window(cx, "divider-probe", "export default () => null;", layout);
    cx.simulate_resize(size(px(600.0), px(240.0)));
    let drag = |cx: &mut VisualTestContext, id| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let edge = view.read_with(cx, |this, _| this.bounds.borrow()[id].right());
        let start = point(edge - px(1.0), px(90.0));
        let end = point(edge + px(40.0), px(90.0));
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    };

    // Both sides are fixed widths. The divider writes the earlier one.
    drag(cx, "sidebar");
    let changed = super::read_state("test");
    assert_eq!(changed.nodes["sidebar"].size, Some(super::Span::Px { px: 160.0 }));
    assert!(!changed.nodes.contains_key("panel"));
    view.read_with(cx, |this, _| {
        assert_eq!(this.shown_chrome().find("panel").unwrap().size, Some(super::Span::Px { px: 100.0 }));
        assert_eq!(this.chrome.find("panel").unwrap().size, Some(super::Span::Px { px: 80.0 }));
    });

    // The next divider would write the bound panel's width.
    drag(cx, "panel");
    assert_eq!(super::read_state("test"), changed);
}

fn open_workbench<'a>(
    cx: &'a mut gpui::TestAppContext,
    bound: Option<(&str, f32)>,
) -> (gpui::Entity<super::AppWindow>, &'a mut gpui::VisualTestContext) {
    let mut layout = json!({
        "id": "workbench", "type": "row", "titlebar": "none", "gap": 3,
        "children": [
            { "id": "col-left", "type": "block", "size": { "px": 60 }, "content": { "mod": "divider-probe" } },
            { "id": "col-main", "type": "block", "content": { "mod": "divider-probe" } },
            { "id": "col-detail", "type": "block", "size": { "px": 500 }, "min": 320, "max": 900,
              "content": { "mod": "divider-probe" } },
            { "id": "col-right", "type": "block", "size": { "px": 300 }, "min": 240, "max": 640,
              "content": { "mod": "divider-probe" } }
        ]
    });
    if let Some((id, px)) = bound {
        layout["options"] = json!({
            "bound": { "kind": "switch", "label": "Column width", "default": true,
                "set": { "on": { id: { "size": { "px": px } } } } }
        });
    }
    let (view, cx) = open_window(cx, "divider-probe", "export default () => null;", layout);
    cx.simulate_resize(size(px(1300.0), px(400.0)));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    (view, cx)
}

#[test]
fn workbench_right_divider_tracks_pointer_and_respects_bounds() {
    in_own_process("workbench_right_divider");
}

#[gpui::test]
fn workbench_right_divider(cx: &mut gpui::TestAppContext) {
    use gpui::{Modifiers, MouseButton, VisualTestContext};
    if !running_alone("workbench_right_divider") {
        return;
    }
    let (view, cx) = open_workbench(cx, None);
    let drag = |cx: &mut VisualTestContext, total: f32, steps: &[(f32, f32, f32)]| {
        let (edge, detail_left, main_w) = view.read_with(cx, |this, _| {
            let bounds = this.bounds.borrow();
            let detail = bounds["col-detail"];
            (detail.right(), detail.left(), bounds["col-main"].size.width)
        });
        let start = point(edge, px(90.0));
        let modifiers = Modifiers::default();
        cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
        let mut end = start;
        for &(delta, detail, right) in steps {
            end.x = edge + px(delta);
            cx.simulate_mouse_move(end, MouseButton::Left, modifiers);
            cx.update(|window, cx| window.draw(cx).clear(cx));
            view.read_with(cx, |this, _| {
                let children = this.chrome.children();
                assert_eq!(
                    children[2].size,
                    Some(super::Span::Px { px: detail }),
                    "detail size after moving {delta}px",
                );
                assert_eq!(
                    children[3].size,
                    Some(super::Span::Px { px: right }),
                    "right size after moving {delta}px",
                );
                assert_eq!(children[1].size, None);
                assert_eq!(children[0].size, Some(super::Span::Px { px: 60.0 }));
                let bounds = this.bounds.borrow();
                let drawn_detail = bounds["col-detail"];
                let drawn_right = bounds["col-right"];
                assert_eq!(drawn_detail.left(), detail_left);
                assert_eq!(bounds["col-main"].size.width, main_w);
                assert_eq!(drawn_detail.size.width, px(detail));
                assert_eq!(drawn_right.size.width, px(right));
                assert_eq!(drawn_detail.size.width + drawn_right.size.width, px(total));
                if edge + px(delta) == detail_left + px(detail) {
                    assert_eq!(drawn_detail.right(), end.x);
                }
            });
        }
        cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
    };
    drag(
        cx,
        800.0,
        &[
            (-20.0, 480.0, 320.0),
            (-45.0, 455.0, 345.0),
            (35.0, 535.0, 265.0),
            (100.0, 560.0, 240.0),
            (-180.0, 320.0, 480.0),
            (0.0, 500.0, 300.0),
        ],
    );

    // Dragging past col-detail min (320px) cascades spare width from col-main into col-right.
    {
        let (edge, main_w) = view.read_with(cx, |this, _| {
            let bounds = this.bounds.borrow();
            (bounds["col-detail"].right(), bounds["col-main"].size.width)
        });
        let start = point(edge, px(90.0));
        let end = point(edge - px(250.0), px(90.0));
        let modifiers = Modifiers::default();
        cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(end, MouseButton::Left, modifiers);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        view.read_with(cx, |this, _| {
            let children = this.chrome.children();
            assert_eq!(children[2].size, Some(super::Span::Px { px: 320.0 }));
            assert_eq!(children[3].size, Some(super::Span::Px { px: 550.0 }));
            assert_eq!(this.bounds.borrow()["col-main"].size.width, main_w - px(70.0));
        });
        cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
        view.update_in(cx, |this, window, cx| {
            this.run("layout.resize", json!({ "id": "col-detail", "px": 500 }), window, cx);
            this.run("layout.resize", json!({ "id": "col-right", "px": 300 }), window, cx);
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    cx.simulate_resize(size(px(1600.0), px(400.0)));
    view.update_in(cx, |this, window, cx| {
        this.run(
            "layout.resize",
            json!({ "id": "col-detail", "px": 800 }),
            window,
            cx,
        );
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    // With total 1100px, col-right max (640px) clamps col-detail to 460px without moving col-main.
    drag(
        cx,
        1100.0,
        &[(-100.0, 700.0, 400.0), (-400.0, 460.0, 640.0), (-400.0, 460.0, 640.0)],
    );
}

#[test]
fn workbench_detail_divider_respects_both_size_limits() {
    in_own_process("workbench_detail_divider");
}

#[gpui::test]
fn workbench_detail_divider(cx: &mut gpui::TestAppContext) {
    use gpui::{Modifiers, MouseButton};
    if !running_alone("workbench_detail_divider") {
        return;
    }
    let (view, cx) = open_workbench(cx, None);
    let edge = view.read_with(cx, |this, _| this.bounds.borrow()["col-main"].right());
    let start = point(edge, px(90.0));
    let modifiers = Modifiers::default();
    cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
    let mut end = start;
    for (delta, detail) in [(510.0, 320.0), (-420.0, 900.0)] {
        end.x = edge + px(delta);
        cx.simulate_mouse_move(end, MouseButton::Left, modifiers);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        view.read_with(cx, |this, _| {
            assert_eq!(
                this.chrome.children()[2].size,
                Some(super::Span::Px { px: detail }),
                "detail size after moving {delta}px",
            );
            assert_eq!(
                this.chrome.children()[3].size,
                Some(super::Span::Px { px: 300.0 }),
                "right size stays unchanged when dragging col-main|col-detail",
            );
            assert_eq!(this.bounds.borrow()["col-detail"].size.width, px(detail));
        });
    }
    cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
}

#[test]
fn workbench_option_bound_right_disables_divider_drag() {
    in_own_process("workbench_bound_right");
}

#[gpui::test]
fn workbench_bound_right(cx: &mut gpui::TestAppContext) {
    use gpui::{Modifiers, MouseButton};
    if !running_alone("workbench_bound_right") {
        return;
    }
    let (view, cx) = open_workbench(cx, Some(("col-right", 350.0)));
    let (edge, main_w) = view.read_with(cx, |this, _| {
        let bounds = this.bounds.borrow();
        (bounds["col-detail"].right(), bounds["col-main"].size.width)
    });
    let start = point(edge, px(90.0));
    let end = point(edge - px(40.0), start.y);
    let modifiers = Modifiers::default();
    cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
    cx.simulate_mouse_move(end, MouseButton::Left, modifiers);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
    view.read_with(cx, |this, _| {
        let bounds = this.bounds.borrow();
        assert_eq!(bounds["col-detail"].right(), edge);
        assert_eq!(bounds["col-main"].size.width, main_w);
        assert_eq!(bounds["col-detail"].size.width, px(500.0));
        assert_eq!(bounds["col-right"].size.width, px(350.0));
    });
    assert!(super::read_state("test").nodes.is_empty());
}

#[test]
fn workbench_option_bound_detail_disables_right_divider_drag() {
    in_own_process("workbench_bound_detail");
}

#[gpui::test]
fn workbench_bound_detail(cx: &mut gpui::TestAppContext) {
    use gpui::{Modifiers, MouseButton};
    if !running_alone("workbench_bound_detail") {
        return;
    }
    let (view, cx) = open_workbench(cx, Some(("col-detail", 460.0)));
    let (edge, main_w) = view.read_with(cx, |this, _| {
        let bounds = this.bounds.borrow();
        (bounds["col-detail"].right(), bounds["col-main"].size.width)
    });
    let start = point(edge, px(90.0));
    let end = point(edge - px(40.0), start.y);
    let modifiers = Modifiers::default();
    cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
    cx.simulate_mouse_move(end, MouseButton::Left, modifiers);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
    view.read_with(cx, |this, _| {
        let bounds = this.bounds.borrow();
        assert_eq!(bounds["col-detail"].right(), edge);
        assert_eq!(bounds["col-main"].size.width, main_w);
        assert_eq!(bounds["col-detail"].size.width, px(460.0));
        assert_eq!(bounds["col-right"].size.width, px(300.0));
    });
    assert!(super::read_state("test").nodes.is_empty());
}

#[test]
fn workbench_animated_column_commands_do_not_panic_outside_render() {
    in_own_process("workbench_animated_column_commands");
}

#[gpui::test]
fn workbench_animated_column_commands(cx: &mut gpui::TestAppContext) {
    if !running_alone("workbench_animated_column_commands") {
        return;
    }
    let (view, cx) = open_workbench(cx, None);

    view.update_in(cx, |this, window, cx| {
        this.run("layout.hide", json!({ "id": "col-left", "animate": true }), window, cx);
        assert!(this.col_anims.get("col-left").is_some_and(|a| a.hide_on_finish));
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    // Reversing a hide right away cancels it (or animates back open if it already moved).
    view.update_in(cx, |this, window, cx| {
        this.run("layout.show", json!({ "id": "col-left", "animate": true }), window, cx);
        assert!(this.chrome.find("col-left").is_some_and(|n| !n.hidden));
        assert!(this.col_anims.get("col-left").is_none_or(|a| !a.hide_on_finish));
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    // Showing a fully hidden column starts an expand animation without panicking.
    view.update_in(cx, |this, window, cx| {
        this.run("layout.hide", json!({ "id": "col-left" }), window, cx);
        assert!(this.chrome.find("col-left").is_some_and(|n| n.hidden));
        this.run("layout.show", json!({ "id": "col-left", "animate": true }), window, cx);
        assert!(this.col_anims.get("col-left").is_some_and(|a| !a.hide_on_finish));
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    view.update_in(cx, |this, window, cx| {
        this.run("layout.toggle", json!({ "id": "col-right", "animate": true }), window, cx);
        assert!(this.col_anims.get("col-right").is_some_and(|a| a.hide_on_finish));
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    view.update_in(cx, |this, window, cx| {
        this.run("layout.resize", json!({ "id": "col-detail", "px": 420, "animate": true }), window, cx);
        assert_eq!(this.col_anims.get("col-detail").map(|a| a.target_px), Some(420.0));
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    view.update_in(cx, |this, _, _| {
        this.col_anims.clear();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    view.update_in(cx, |this, window, cx| {
        this.run("layout.show", json!({ "id": "col-detail", "animate": true }), window, cx);
        assert!(!this.col_anims.contains_key("col-detail"));
    });
}

fn open_vertical_dock_deck(
    cx: &mut gpui::TestAppContext,
) -> (gpui::Entity<super::AppWindow>, &mut gpui::VisualTestContext) {
    let layout = json!({
        "id": "deck",
        "type": "column",
        "titlebar": "none",
        "safe_left": { "px": 72, "macos": 72 },
        "divider": { "width": 1, "handle_width": 9 },
        "children": [
            {
                "id": "workspace",
                "type": "row",
                "divider": { "width": 1, "handle_width": 9 },
                "children": [
                    {
                        "id": "sidebar",
                        "type": "block",
                        "size": { "px": 224 },
                        "default_size": 260,
                        "min": 160,
                        "max": 420,
                        "content": { "mod": "anim-probe" }
                    },
                    {
                        "id": "main",
                        "type": "block",
                        "min": 320,
                        "content": { "mod": "anim-probe" }
                    },
                    {
                        "id": "right-panel",
                        "type": "block",
                        "size": { "px": 280 },
                        "default_size": 300,
                        "min": 200,
                        "max": 520,
                        "content": { "mod": "anim-probe" }
                    }
                ]
            },
            {
                "id": "bottom-dock",
                "type": "block",
                "size": { "px": 396 },
                "default_size": 280,
                "min": 120,
                "max": 600,
                "content": { "mod": "anim-probe" }
            }
        ]
    });
    let (view, cx) = open_window(cx, "anim-probe", "export default () => null;", layout);
    cx.simulate_resize(size(px(1440.0), px(900.0)));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    (view, cx)
}

fn clear_anims_and_draw(
    view: &gpui::Entity<super::AppWindow>,
    cx: &mut gpui::VisualTestContext,
) {
    view.update_in(cx, |this, _, _| {
        this.col_anims.clear();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn zoom_to_120(view: &gpui::Entity<super::AppWindow>, cx: &mut gpui::VisualTestContext) {
    view.update_in(cx, |this, window, cx| {
        this.col_anims.clear();
        this.run("app.zoom_in", json!({}), window, cx);
        this.run("app.zoom_in", json!({}), window, cx);
        assert!(
            (crate::settings::zoom() - 1.2).abs() < 1e-4,
            "zoom={}",
            crate::settings::zoom()
        );
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

#[test]
fn column_axis_toggle_show_hide_animations_measure_height() {
    in_own_process("column_axis_toggle_show_hide");
}

#[gpui::test]
fn column_axis_toggle_show_hide(cx: &mut gpui::TestAppContext) {
    use std::time::{Duration, Instant};
    if !running_alone("column_axis_toggle_show_hide") {
        return;
    }
    let (view, cx) = open_vertical_dock_deck(cx);

    // Confirm realistic asymmetric bounds: full window width (~1440) vs configured height (396).
    view.read_with(cx, |this, _| {
        let dock = this.bounds.borrow()["bottom-dock"];
        assert!(
            (f32::from(dock.size.width) - 1440.0).abs() < 1.0,
            "dock width={:?}",
            dock.size.width
        );
        assert!(
            (f32::from(dock.size.height) - 396.0).abs() < 1.0,
            "dock height={:?}",
            dock.size.height
        );
    });

    // 1. Collapsing visible Axis::Column dock seeds from rendered height (396), never width (1440).
    view.update_in(cx, |this, window, cx| {
        this.run("layout.toggle", json!({ "id": "bottom-dock", "animate": true }), window, cx);
        let anim = this.col_anims.get("bottom-dock").expect("collapse animation started");
        assert!((anim.from - 396.0).abs() < 1.0, "collapse from={} expected ~396.0", anim.from);
        assert_eq!(anim.to, 0.0);
        assert_eq!(anim.target_px, 396.0);
        assert!(anim.hide_on_finish);
    });

    // 2. Reversing mid-flight continues from the active interpolated height instead of resetting.
    view.update_in(cx, |this, window, cx| {
        let anim = this.col_anims.get_mut("bottom-dock").expect("in-flight collapse");
        anim.start = Instant::now() - Duration::from_millis(100);
        let mid = anim.current();
        assert!(
            mid > 10.0 && mid < 380.0,
            "mid-flight extent should be strictly interior, got {mid}"
        );
        this.run("layout.toggle", json!({ "id": "bottom-dock", "animate": true }), window, cx);
        let reversed = this.col_anims.get("bottom-dock").expect("reversed expand animation");
        assert!(
            (reversed.from - mid).abs() < 5.0,
            "reversed from={} expected ~{mid}",
            reversed.from
        );
        assert_eq!(reversed.to, 396.0);
        assert_eq!(reversed.target_px, 396.0);
        assert!(!reversed.hide_on_finish);
    });

    // 3. Showing an already-visible dock at its target height must not start a bogus width->height animation.
    clear_anims_and_draw(&view, cx);
    view.update_in(cx, |this, window, cx| {
        this.run("layout.show", json!({ "id": "bottom-dock", "animate": true }), window, cx);
        assert!(
            !this.col_anims.contains_key("bottom-dock"),
            "already-visible dock at 396px should not animate"
        );
    });

    // 4. Expanding a hidden Axis::Column dock starts from 0 to its configured height (396).
    view.update_in(cx, |this, window, cx| {
        this.run("layout.hide", json!({ "id": "bottom-dock" }), window, cx);
        assert!(this.chrome.find("bottom-dock").is_some_and(|n| n.hidden));
        this.run("layout.show", json!({ "id": "bottom-dock", "animate": true }), window, cx);
        let anim = this.col_anims.get("bottom-dock").expect("expand animation started");
        assert_eq!(anim.from, 0.0);
        assert_eq!(anim.to, 396.0);
        assert_eq!(anim.target_px, 396.0);
        assert!(!anim.hide_on_finish);
    });

    // 5. Clamped min height (px 60 < min 120) proves layout.hide reads painted height (120),
    //    not fallback target_px (60) and not width (1440).
    view.update_in(cx, |this, window, cx| {
        this.run("layout.resize", json!({ "id": "bottom-dock", "px": 60 }), window, cx);
    });
    clear_anims_and_draw(&view, cx);
    view.update_in(cx, |this, window, cx| {
        let dock = this.bounds.borrow()["bottom-dock"];
        assert!(
            (f32::from(dock.size.height) - 120.0).abs() < 1.0,
            "clamped dock height={:?}",
            dock.size.height
        );
        this.run("layout.hide", json!({ "id": "bottom-dock", "animate": true }), window, cx);
        let anim = this.col_anims.get("bottom-dock").expect("clamped hide animation");
        assert!((anim.from - 120.0).abs() < 1.0, "clamped hide from={} expected ~120.0", anim.from);
        assert_eq!(anim.to, 0.0);
        assert_eq!(anim.target_px, 60.0);
        assert!(anim.hide_on_finish);
    });

    // 6. Missing cached bounds on the same clamped node fall back cleanly to target_px (60).
    view.update_in(cx, |this, window, cx| {
        this.col_anims.clear();
        this.bounds.borrow_mut().remove("bottom-dock");
        this.run("layout.hide", json!({ "id": "bottom-dock", "animate": true }), window, cx);
        let anim = this.col_anims.get("bottom-dock").expect("fallback hide animation");
        assert_eq!(anim.from, 60.0);
        assert_eq!(anim.to, 0.0);
        assert_eq!(anim.target_px, 60.0);
        assert!(anim.hide_on_finish);
    });
}

#[test]
fn column_axis_resize_and_divider_reset_measure_height_across_zoom() {
    in_own_process("column_axis_resize_and_reset");
}

#[gpui::test]
fn column_axis_resize_and_reset(cx: &mut gpui::TestAppContext) {
    use gpui::{MouseButton, MouseDownEvent};
    use std::time::{Duration, Instant};
    if !running_alone("column_axis_resize_and_reset") {
        return;
    }
    let (view, cx) = open_vertical_dock_deck(cx);

    // 1. Programmatic animated layout.resize at zoom 1.0 seeds from height (396), not width (1440).
    view.update_in(cx, |this, window, cx| {
        this.run(
            "layout.resize",
            json!({ "id": "bottom-dock", "px": 320, "animate": true }),
            window,
            cx,
        );
        let anim = this.col_anims.get("bottom-dock").expect("resize animation started");
        assert!((anim.from - 396.0).abs() < 1.0, "resize from={} expected ~396.0", anim.from);
        assert_eq!(anim.to, 320.0);
        assert_eq!(anim.target_px, 320.0);
        assert!(!anim.hide_on_finish);
    });

    // 2. Interrupting an in-flight resize continues from the active interpolated height.
    view.update_in(cx, |this, window, cx| {
        let anim = this.col_anims.get_mut("bottom-dock").expect("in-flight resize");
        anim.start = Instant::now() - Duration::from_millis(100);
        let mid = anim.current();
        assert!(
            mid > 322.0 && mid < 394.0,
            "mid-flight resize should be strictly between 320 and 396, got {mid}"
        );
        this.run(
            "layout.resize",
            json!({ "id": "bottom-dock", "px": 360, "animate": true }),
            window,
            cx,
        );
        let next = this.col_anims.get("bottom-dock").expect("interrupted resize animation");
        assert!(
            (next.from - mid).abs() < 5.0,
            "interrupted resize from={} expected ~{mid}",
            next.from
        );
        assert_eq!(next.to, 360.0);
        assert_eq!(next.target_px, 360.0);
    });

    // 3. Double-clicking the horizontal divider resets bottom-dock to default_size (280) from height (360).
    clear_anims_and_draw(&view, cx);
    let divider_pos = view.read_with(cx, |this, _| {
        let bounds = this.bounds.borrow();
        let workspace = bounds["workspace"];
        let dock = bounds["bottom-dock"];
        assert!(
            (f32::from(dock.size.height) - 360.0).abs() < 1.0,
            "dock height before reset={:?}",
            dock.size.height
        );
        point(workspace.center().x, workspace.bottom())
    });
    cx.simulate_event(MouseDownEvent {
        position: divider_pos,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    view.read_with(cx, |this, _| {
        let anim = this.col_anims.get("bottom-dock").expect("double-click reset animation");
        assert!(
            (anim.from - 360.0).abs() < 1.0,
            "double-click reset from={} expected ~360.0",
            anim.from
        );
        assert_eq!(anim.to, 280.0);
        assert_eq!(anim.target_px, 280.0);
        assert!(!anim.hide_on_finish);
    });

    // 4. Non-default zoom (1.2x): bounds.size.height is 280 * 1.2 = 336; measured extent divides by zoom.
    zoom_to_120(&view, cx);
    view.update_in(cx, |this, window, cx| {
        let dock = this.bounds.borrow()["bottom-dock"];
        assert!(
            (f32::from(dock.size.height) - 336.0).abs() < 1.5,
            "scaled dock height={:?}",
            dock.size.height
        );
        this.run(
            "layout.resize",
            json!({ "id": "bottom-dock", "px": 200, "animate": true }),
            window,
            cx,
        );
        let anim = this.col_anims.get("bottom-dock").expect("zoomed resize animation");
        assert!(
            (anim.from - 280.0).abs() < 1.0,
            "zoomed resize from={} expected ~280.0",
            anim.from
        );
        assert_eq!(anim.to, 200.0);
        assert_eq!(anim.target_px, 200.0);
    });

    // 5. Non-default zoom (1.2x) toggle/hide also divides measured height by zoom.
    clear_anims_and_draw(&view, cx);
    view.update_in(cx, |this, window, cx| {
        let dock = this.bounds.borrow()["bottom-dock"];
        assert!(
            (f32::from(dock.size.height) - 240.0).abs() < 1.5,
            "scaled dock height={:?}",
            dock.size.height
        );
        this.run("layout.hide", json!({ "id": "bottom-dock", "animate": true }), window, cx);
        let anim = this.col_anims.get("bottom-dock").expect("zoomed hide animation");
        assert!((anim.from - 200.0).abs() < 1.0, "zoomed hide from={} expected ~200.0", anim.from);
        assert_eq!(anim.to, 0.0);
        assert!(anim.hide_on_finish);
    });

    // 6. Clamped min height at 1.2x (px 60 < min 120 -> painted 144px) separates
    //    height/zoom (120) from old_px fallback (60), unscaled height (144), and width/zoom (1200).
    view.update_in(cx, |this, window, cx| {
        this.run("layout.resize", json!({ "id": "bottom-dock", "px": 60 }), window, cx);
    });
    clear_anims_and_draw(&view, cx);
    view.update_in(cx, |this, window, cx| {
        let dock = this.bounds.borrow()["bottom-dock"];
        assert!(
            (f32::from(dock.size.height) - 144.0).abs() < 1.5,
            "scaled clamped dock height={:?}",
            dock.size.height
        );
        this.run(
            "layout.resize",
            json!({ "id": "bottom-dock", "px": 200, "animate": true }),
            window,
            cx,
        );
        let anim = this.col_anims.get("bottom-dock").expect("clamped zoomed resize animation");
        assert!(
            (anim.from - 120.0).abs() < 1.0,
            "clamped zoomed resize from={} expected ~120.0",
            anim.from
        );
        assert_eq!(anim.to, 200.0);
        assert_eq!(anim.target_px, 200.0);
    });

    // 7. Missing cached bounds fall back cleanly to old_px (200) on layout.resize.
    view.update_in(cx, |this, window, cx| {
        this.col_anims.clear();
        this.bounds.borrow_mut().remove("bottom-dock");
        this.run(
            "layout.resize",
            json!({ "id": "bottom-dock", "px": 310, "animate": true }),
            window,
            cx,
        );
        let anim = this.col_anims.get("bottom-dock").expect("fallback resize animation");
        assert_eq!(anim.from, 200.0);
        assert_eq!(anim.to, 310.0);
        assert_eq!(anim.target_px, 310.0);
    });

    // 8. Flex Axis::Column child (workspace, old_px == None) starts animated layout.resize
    //    from painted height / zoom rather than skipping via target_px fallback or reading width.
    clear_anims_and_draw(&view, cx);
    view.update_in(cx, |this, window, cx| {
        let ws = this.bounds.borrow()["workspace"];
        let expected = f32::from(ws.size.height) / 1.2;
        assert!(
            (expected - 400.0).abs() > 20.0 && (expected - 1200.0).abs() > 100.0,
            "expected workspace height/zoom ({expected}) to be distinct from target (400) and width/zoom (1200)"
        );
        this.run(
            "layout.resize",
            json!({ "id": "workspace", "px": 400, "animate": true }),
            window,
            cx,
        );
        let anim = this.col_anims.get("workspace").expect("flex workspace resize animation");
        assert!(
            (anim.from - expected).abs() < 1.0,
            "workspace resize from={} expected ~{expected}",
            anim.from
        );
        assert_eq!(anim.to, 400.0);
        assert_eq!(anim.target_px, 400.0);
    });
}

#[test]
fn row_axis_toggle_and_resize_continue_measuring_width_across_zoom() {
    in_own_process("row_axis_toggle_and_resize");
}

#[gpui::test]
fn row_axis_toggle_and_resize(cx: &mut gpui::TestAppContext) {
    use gpui::{MouseButton, MouseDownEvent};
    if !running_alone("row_axis_toggle_and_resize") {
        return;
    }
    let (view, cx) = open_vertical_dock_deck(cx);

    // Confirm asymmetric horizontal sidebar & right-panel bounds (width != height).
    view.read_with(cx, |this, _| {
        let bounds = this.bounds.borrow();
        let sidebar = bounds["sidebar"];
        let right = bounds["right-panel"];
        assert!(
            (f32::from(sidebar.size.width) - 224.0).abs() < 1.0,
            "sidebar width={:?}",
            sidebar.size.width
        );
        assert!(
            (f32::from(sidebar.size.height) - 503.0).abs() < 2.0,
            "sidebar height={:?}",
            sidebar.size.height
        );
        assert!(
            (f32::from(right.size.width) - 280.0).abs() < 1.0,
            "right width={:?}",
            right.size.width
        );
        assert!(
            (f32::from(right.size.height) - 503.0).abs() < 2.0,
            "right height={:?}",
            right.size.height
        );
    });

    // 1. Axis::Row sidebar toggle, show, and right-panel hide continue measuring width.
    view.update_in(cx, |this, window, cx| {
        this.run("layout.toggle", json!({ "id": "sidebar", "animate": true }), window, cx);
        let anim = this.col_anims.get("sidebar").expect("sidebar collapse animation");
        assert!(
            (anim.from - 224.0).abs() < 1.0,
            "sidebar collapse from={} expected ~224.0",
            anim.from
        );
        assert_eq!(anim.to, 0.0);
        assert!(anim.hide_on_finish);

        this.run("layout.hide", json!({ "id": "sidebar" }), window, cx);
        this.run("layout.show", json!({ "id": "sidebar", "animate": true }), window, cx);
        let expand = this.col_anims.get("sidebar").expect("sidebar expand animation");
        assert_eq!(expand.from, 0.0);
        assert_eq!(expand.to, 224.0);
        assert!(!expand.hide_on_finish);

        this.run("layout.hide", json!({ "id": "right-panel", "animate": true }), window, cx);
        let right_anim = this.col_anims.get("right-panel").expect("right-panel hide animation");
        assert!(
            (right_anim.from - 280.0).abs() < 1.0,
            "right-panel hide from={} expected ~280.0",
            right_anim.from
        );
        assert_eq!(right_anim.to, 0.0);
        assert!(right_anim.hide_on_finish);
    });

    // 2. Animated layout.resize and vertical-divider double-click reset measure width.
    clear_anims_and_draw(&view, cx);
    view.update_in(cx, |this, window, cx| {
        this.run(
            "layout.resize",
            json!({ "id": "sidebar", "px": 300, "animate": true }),
            window,
            cx,
        );
        let anim = this.col_anims.get("sidebar").expect("sidebar resize animation");
        assert!(
            (anim.from - 224.0).abs() < 1.0,
            "sidebar resize from={} expected ~224.0",
            anim.from
        );
        assert_eq!(anim.to, 300.0);
    });
    clear_anims_and_draw(&view, cx);
    let sidebar_divider = view.read_with(cx, |this, _| {
        let sidebar = this.bounds.borrow()["sidebar"];
        assert!(
            (f32::from(sidebar.size.width) - 300.0).abs() < 1.0,
            "sidebar width={:?}",
            sidebar.size.width
        );
        point(sidebar.right(), sidebar.center().y)
    });
    cx.simulate_event(MouseDownEvent {
        position: sidebar_divider,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    view.read_with(cx, |this, _| {
        let anim = this.col_anims.get("sidebar").expect("sidebar double-click reset animation");
        assert!(
            (anim.from - 300.0).abs() < 1.0,
            "sidebar reset from={} expected ~300.0",
            anim.from
        );
        assert_eq!(anim.to, 260.0);
        assert_eq!(anim.target_px, 260.0);
    });

    // 3. Non-default zoom (1.2x) scales Axis::Row measured width consistently, including clamped min.
    zoom_to_120(&view, cx);
    view.update_in(cx, |this, window, cx| {
        let sidebar = this.bounds.borrow()["sidebar"];
        assert!(
            (f32::from(sidebar.size.width) - 312.0).abs() < 1.5,
            "scaled sidebar width={:?}",
            sidebar.size.width
        );
        this.run("layout.resize", json!({ "id": "sidebar", "px": 80 }), window, cx);
    });
    clear_anims_and_draw(&view, cx);
    view.update_in(cx, |this, window, cx| {
        let sidebar = this.bounds.borrow()["sidebar"];
        assert!(
            (f32::from(sidebar.size.width) - 192.0).abs() < 1.5,
            "scaled clamped sidebar width={:?}",
            sidebar.size.width
        );
        this.run(
            "layout.resize",
            json!({ "id": "sidebar", "px": 200, "animate": true }),
            window,
            cx,
        );
        let anim = this.col_anims.get("sidebar").expect("zoomed clamped sidebar resize");
        assert!(
            (anim.from - 160.0).abs() < 1.0,
            "zoomed clamped sidebar resize from={} expected ~160.0",
            anim.from
        );
        assert_eq!(anim.to, 200.0);
    });
    clear_anims_and_draw(&view, cx);
    view.update_in(cx, |this, window, cx| {
        this.run("layout.toggle", json!({ "id": "sidebar", "animate": true }), window, cx);
        let anim = this.col_anims.get("sidebar").expect("zoomed sidebar toggle");
        assert!(
            (anim.from - 200.0).abs() < 1.0,
            "zoomed sidebar toggle from={} expected ~200.0",
            anim.from
        );
        assert_eq!(anim.to, 0.0);
        assert!(anim.hide_on_finish);
    });

    // 4. Root node with no parent falls back to measuring width / zoom (1440 / 1.2 = 1200, not height 750).
    view.update_in(cx, |this, window, cx| {
        this.run("layout.resize", json!({ "id": "deck", "px": 900, "animate": true }), window, cx);
        let anim = this.col_anims.get("deck").expect("root fallback resize");
        assert!(
            (anim.from - 1200.0).abs() < 1.0,
            "root fallback from={} expected ~1200.0",
            anim.from
        );
        assert_eq!(anim.to, 900.0);
    });
}

#[test]
fn workbench_sidebars_drag_past_min_and_auto_collapse_on_release() {
    in_own_process("workbench_collapse_drag");
}

#[gpui::test]
fn workbench_collapse_drag(cx: &mut gpui::TestAppContext) {
    use gpui::{Modifiers, MouseButton, VisualTestContext};
    if !running_alone("workbench_collapse_drag") {
        return;
    }
    let layout = json!({
        "id": "workbench", "type": "row", "titlebar": "none", "gap": 3,
        "divider": { "width": 0, "handle_width": 13, "grip": true, "snap_px": [224, 280, 480], "hud": true },
        "children": [
            { "id": "col-left", "type": "block", "size": { "px": 224 }, "min": 160, "max": 420,
              "collapse_below": 140, "content": { "mod": "divider-probe" } },
            { "id": "col-main", "type": "block", "min": 440, "content": { "mod": "divider-probe" } },
            { "id": "col-detail", "type": "block", "hidden": true, "size": { "px": 480 }, "min": 280, "max": 900,
              "content": { "mod": "divider-probe" } },
            { "id": "col-right", "type": "block", "size": { "px": 280 }, "min": 200, "max": 640,
              "collapse_below": 180, "content": { "mod": "divider-probe" } }
        ]
    });
    let (view, cx) = open_window(cx, "divider-probe", "export default () => null;", layout);
    cx.simulate_resize(size(px(1400.0), px(400.0)));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let modifiers = Modifiers::default();

    let drag_left = |cx: &mut VisualTestContext, target_x: f32, release: bool| {
        let (start_x, left_x) = view.read_with(cx, |this, _| {
            let b = this.bounds.borrow()["col-left"];
            (b.right(), b.left())
        });
        let start = point(start_x, px(90.0));
        let end = point(left_x + px(target_x), px(90.0));
        cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(end, MouseButton::Left, modifiers);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let live_w = view.read_with(cx, |this, _| this.bounds.borrow()["col-left"].size.width);
        if release {
            cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        (live_w, end)
    };

    // 1. Left column clamps visually at min (160) while pointer crosses collapse_below (140).
    let (w80, _) = drag_left(cx, 80.0, false);
    assert_eq!(w80, px(160.0), "col-left must visually clamp at min");
    let end_recover = view.read_with(cx, |this, _| {
        assert_eq!(this.drag.as_ref().and_then(|d| d.collapsing.as_deref()), Some("col-left"));
        point(this.bounds.borrow()["col-left"].left() + px(210.0), px(90.0))
    });
    // Dragging back above min cancels collapse.
    cx.simulate_mouse_move(end_recover, MouseButton::Left, modifiers);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    view.read_with(cx, |this, _| {
        assert_eq!(this.drag.as_ref().and_then(|d| d.collapsing.as_deref()), None);
    });
    cx.simulate_mouse_up(end_recover, MouseButton::Left, modifiers);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    view.read_with(cx, |this, _| {
        assert!(!this.chrome.find("col-left").unwrap().hidden);
    });

    // Releasing inside [collapse_below, min) stays visually clamped at min (160) without hiding.
    let (w150, _) = drag_left(cx, 150.0, true);
    assert_eq!(w150, px(160.0));
    view.read_with(cx, |this, _| {
        let left = this.chrome.find("col-left").unwrap();
        assert!(!left.hidden);
        assert_eq!(left.size, Some(super::Span::Px { px: 160.0 }));
    });

    // Dragging left to 224 then below collapse_below (40px) keeps visual width at min (160), hides col-left, and restores pre-drag size.
    view.update_in(cx, |this, window, cx| {
        this.run("layout.resize", json!({ "id": "col-left", "px": 224 }), window, cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let (w40, _) = drag_left(cx, 40.0, true);
    assert_eq!(w40, px(160.0));
    view.read_with(cx, |this, _| {
        let left = this.chrome.find("col-left").unwrap();
        assert!(left.hidden, "col-left must hide when released below collapse_below");
        assert_eq!(left.size, Some(super::Span::Px { px: 224.0 }));
    });

    // 2. Right column with col-detail hidden (After mode): clamps visually at min (200), collapses at 40px.
    let drag_right = |cx: &mut VisualTestContext, prev_id: &str, target_w: f32, release: bool| {
        let (start_x, total) = view.read_with(cx, |this, _| {
            let bounds = this.bounds.borrow();
            let prev = bounds[prev_id];
            let right = bounds["col-right"];
            (prev.right(), prev.size.width + right.size.width)
        });
        let start = point(start_x, px(90.0));
        let end = point(start_x + (total - px(target_w)) - view.read_with(cx, |this, _| this.bounds.borrow()[prev_id].size.width), px(90.0));
        cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(end, MouseButton::Left, modifiers);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let live_w = view.read_with(cx, |this, _| this.bounds.borrow()["col-right"].size.width);
        if release {
            cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        live_w
    };
    let rw190 = drag_right(cx, "col-main", 190.0, true);
    assert_eq!(rw190, px(200.0), "col-right (After) must visually clamp at min");
    view.read_with(cx, |this, _| {
        let right = this.chrome.find("col-right").unwrap();
        assert!(!right.hidden);
        assert_eq!(right.size, Some(super::Span::Px { px: 200.0 }));
    });

    view.update_in(cx, |this, window, cx| {
        this.run("layout.resize", json!({ "id": "col-right", "px": 280 }), window, cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let rw40 = drag_right(cx, "col-main", 40.0, true);
    assert_eq!(rw40, px(200.0), "col-right (After) must visually clamp at min below collapse_below");
    view.read_with(cx, |this, _| {
        let right = this.chrome.find("col-right").unwrap();
        assert!(right.hidden, "col-right (After) must hide when released below collapse_below");
        assert_eq!(right.size, Some(super::Span::Px { px: 280.0 }));
    });

    // 3. Right column with col-detail visible (BothPx / has_left_flex mode).
    view.update_in(cx, |this, window, cx| {
        this.run("layout.show", json!({ "id": "col-detail" }), window, cx);
        this.run("layout.show", json!({ "id": "col-right" }), window, cx);
        this.run("layout.resize", json!({ "id": "col-detail", "px": 480 }), window, cx);
        this.run("layout.resize", json!({ "id": "col-right", "px": 280 }), window, cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let rw190_both = drag_right(cx, "col-detail", 190.0, true);
    assert_eq!(rw190_both, px(200.0), "col-right (BothPx) must visually clamp at min");
    view.read_with(cx, |this, _| {
        let right = this.chrome.find("col-right").unwrap();
        let detail = this.chrome.find("col-detail").unwrap();
        assert!(!right.hidden);
        assert_eq!(right.size, Some(super::Span::Px { px: 200.0 }));
        assert_eq!(detail.size, Some(super::Span::Px { px: 560.0 }));
    });

    view.update_in(cx, |this, window, cx| {
        this.run("layout.resize", json!({ "id": "col-detail", "px": 480 }), window, cx);
        this.run("layout.resize", json!({ "id": "col-right", "px": 280 }), window, cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let rw40_both = drag_right(cx, "col-detail", 40.0, true);
    assert_eq!(rw40_both, px(200.0), "col-right (BothPx) must visually clamp at min below collapse_below");
    view.read_with(cx, |this, _| {
        let right = this.chrome.find("col-right").unwrap();
        let detail = this.chrome.find("col-detail").unwrap();
        assert!(right.hidden, "col-right (BothPx) must hide when released below collapse_below");
        assert_eq!(right.size, Some(super::Span::Px { px: 280.0 }));
        assert_eq!(detail.size, Some(super::Span::Px { px: 480.0 }));
    });
}

#[test]
fn workbench_drag_ignores_mid_drag_layout_resize() {
    in_own_process("workbench_mid_drag_resize_guard");
}

#[gpui::test]
fn workbench_mid_drag_resize_guard(cx: &mut gpui::TestAppContext) {
    use gpui::{Modifiers, MouseButton};
    if !running_alone("workbench_mid_drag_resize_guard") {
        return;
    }
    let layout = json!({
        "id": "workbench", "type": "row", "titlebar": "none", "gap": 3,
        "divider": { "width": 0, "handle_width": 13, "grip": true, "snap_px": [224, 280, 480], "hud": true },
        "children": [
            { "id": "col-left", "type": "block", "size": { "px": 224 }, "min": 160, "max": 420,
              "collapse_below": 140, "content": { "mod": "divider-probe" } },
            { "id": "col-main", "type": "block", "min": 440, "content": { "mod": "divider-probe" } },
            { "id": "col-right", "type": "block", "size": { "px": 280 }, "min": 200, "max": 640,
              "collapse_below": 180, "content": { "mod": "divider-probe" } }
        ]
    });
    let (view, cx) = open_window(cx, "divider-probe", "export default () => null;", layout);
    cx.simulate_resize(size(px(1400.0), px(400.0)));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let modifiers = Modifiers::default();

    let (start_x, left_x) = view.read_with(cx, |this, _| {
        let b = this.bounds.borrow()["col-left"];
        (b.right(), b.left())
    });
    let start = point(start_x, px(90.0));
    let dragged = point(left_x + px(300.0), px(90.0));
    cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
    cx.simulate_mouse_move(dragged, MouseButton::Left, modifiers);
    cx.update(|window, cx| window.draw(cx).clear(cx));

    view.update_in(cx, |this, window, cx| {
        assert_eq!(this.window_json(window)["dragging"], json!(true));
        this.run("layout.resize", json!({ "id": "col-left", "px": 224 }), window, cx);
        this.run("layout.hide", json!({ "id": "col-left" }), window, cx);
        let left = this.chrome.find("col-left").unwrap();
        assert_eq!(left.size, Some(super::Span::Px { px: 300.0 }), "mid-drag layout.resize must be ignored");
        assert!(!left.hidden, "mid-drag layout.hide must be ignored");
    });

    // Also guard below-min collapse drag against mid-drag commands (visual width stays clamped at min).
    let collapsed = point(left_x + px(120.0), px(90.0));
    cx.simulate_mouse_move(collapsed, MouseButton::Left, modifiers);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    view.update_in(cx, |this, window, cx| {
        assert_eq!(this.window_json(window)["dragging"], json!(true));
        this.run("layout.resize", json!({ "id": "col-left", "px": 224 }), window, cx);
        this.run("layout.hide", json!({ "id": "col-left" }), window, cx);
        let left = this.chrome.find("col-left").unwrap();
        assert_eq!(left.size, Some(super::Span::Px { px: 160.0 }));
        assert!(!left.hidden);
    });

    // Release back at 300px so drag ends without auto-collapsing.
    cx.simulate_mouse_move(dragged, MouseButton::Left, modifiers);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.simulate_mouse_up(dragged, MouseButton::Left, modifiers);
    cx.update(|window, cx| window.draw(cx).clear(cx));

    view.update_in(cx, |this, window, cx| {
        assert_eq!(this.window_json(window)["dragging"], json!(false));
        assert_eq!(this.chrome.find("col-left").unwrap().size, Some(super::Span::Px { px: 300.0 }));
        this.run("layout.resize", json!({ "id": "col-left", "px": 224 }), window, cx);
        assert_eq!(this.chrome.find("col-left").unwrap().size, Some(super::Span::Px { px: 224.0 }));
        this.run("layout.hide", json!({ "id": "col-left" }), window, cx);
        assert!(this.chrome.find("col-left").unwrap().hidden);
    });
}

#[test]
fn workbench_dynamic_content_min_width_stops_drag_without_config() {
    in_own_process("workbench_dynamic_content_min_drag");
}

#[gpui::test]
fn workbench_dynamic_content_min_drag(cx: &mut gpui::TestAppContext) {
    use gpui::{Modifiers, MouseButton};
    if !running_alone("workbench_dynamic_content_min_drag") {
        return;
    }
    let layout = json!({
        "id": "workbench", "type": "row", "titlebar": "none", "gap": 3,
        "divider": { "width": 0, "handle_width": 13, "grip": true, "snap_px": [224, 280], "hud": true },
        "children": [
            { "id": "col-left", "type": "column", "size": { "px": 280 }, "max": 420,
              "collapse_below": 140,
              "children": [{ "id": "sidebar-mod", "type": "block", "content": { "mod": "divider-probe" } }] },
            { "id": "col-main", "type": "block", "min": 440, "content": { "mod": "divider-probe" } }
        ]
    });
    // Header: pl(78) + 26 + 4 + 26 + 4 + 26 + 4 + 26 + pr(8) = 202px (marked preserve_min_width).
    // Footer: 320px wide (NOT marked preserve_min_width -> must be ignored).
    let script = r#"
        import { View, div } from "gpui-kit";
        import { h_flex, v_flex } from "gpui-base";
        export default class Probe extends View {
            render() {
                const icon = () => div().w(26).h(26).flex_none();
                return v_flex().size_full()
                    .child(h_flex().id("hdr").h(40).flex_none().preserve_min_width()
                        .pl(78).pr(8).items_center().justify_between().gap(4)
                        .child(icon()).child(icon()).child(icon()).child(icon()))
                    .child(h_flex().id("ftr").h(28).flex_none().child(div().w(320).h(20).flex_none()));
            }
        }
    "#;
    let (view, cx) = open_window(cx, "divider-probe", script, layout);
    cx.simulate_resize(size(px(1400.0), px(400.0)));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.update(|window, cx| window.draw(cx).clear(cx));

    // Confirm measured content_min_width is ~202px (ignoring unmarked 320px footer) and column keeps full 280px width.
    let measured = view.read_with(cx, |this, _| {
        let col = this.chrome.find("col-left").unwrap();
        let min_w = this.effective_min(col, super::Axis::Row);
        let live_w = this.bounds.borrow()["col-left"].size.width;
        (min_w, live_w)
    });
    assert!((measured.0 - 202.0).abs() <= 2.0, "expected ~202px dynamic min, got {}", measured.0);
    assert_eq!(measured.1, px(280.0), "column must remain at 280px and not shrink to min");

    let modifiers = Modifiers::default();
    let drag_to_x = |cx: &mut gpui::VisualTestContext, target_x: f32, release: bool| {
        let (start_x, left_x) = view.read_with(cx, |this, _| {
            let b = this.bounds.borrow()["col-left"];
            (b.right(), b.left())
        });
        let start = point(start_x, px(90.0));
        let end = point(left_x + px(target_x), px(90.0));
        cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(end, MouseButton::Left, modifiers);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let live_w = view.read_with(cx, |this, _| this.bounds.borrow()["col-left"].size.width);
        let collapsing = view.read_with(cx, |this, _| this.drag.as_ref().and_then(|d| d.collapsing.clone()));
        if release {
            cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        (live_w, collapsing)
    };

    // Dragging to 170px (> collapse_below 140, < dynamic min 202) clamps at ~202px and does NOT collapse.
    let (w170, collapse170) = drag_to_x(cx, 170.0, true);
    assert!((f32::from(w170) - 202.0).abs() <= 2.0, "expected clamp near 202px, got {w170:?}");
    assert_eq!(collapse170, None);
    view.read_with(cx, |this, _| {
        assert!(!this.chrome.find("col-left").unwrap().hidden);
    });

    // Reset to 280px, then drag to 100px (< collapse_below 140): visually clamped at ~202px, hides on release, restores 280px.
    view.update_in(cx, |this, window, cx| {
        this.run("layout.resize", json!({ "id": "col-left", "px": 280 }), window, cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let (w100, collapse100) = drag_to_x(cx, 100.0, true);
    assert!((f32::from(w100) - 202.0).abs() <= 2.0, "expected clamp near 202px during collapse drag, got {w100:?}");
    assert_eq!(collapse100.as_deref(), Some("col-left"));
    view.read_with(cx, |this, _| {
        let left = this.chrome.find("col-left").unwrap();
        assert!(left.hidden, "col-left must hide when released below collapse_below");
        assert_eq!(left.size, Some(super::Span::Px { px: 280.0 }));
    });
}

#[test]
fn rigid_anim_extent_keeps_content_at_target_or_min() {
    assert_eq!(super::rigid_anim_extent(224.0, 144.0, 0.0), 224.0);
    assert_eq!(super::rigid_anim_extent(224.0, 144.0, 50.0), 224.0);
    assert_eq!(super::rigid_anim_extent(224.0, 260.0, 50.0), 260.0);
    assert_eq!(super::rigid_anim_extent(224.0, 144.0, 240.0), 240.0);
}

#[test]
fn pane_header_window_drag_is_opt_in_and_roundtrips() {
    use crate::layout::Header;
    use serde_json::json;

    for props in [
        json!({"content": "tabs"}),
        json!({"content": "tabs", "window_drag": false}),
    ] {
        let header: Header = serde_json::from_value(props).unwrap();
        assert_eq!(
            serde_json::to_value(header).unwrap(),
            json!({"content": "tabs"})
        );
    }

    let props = json!({"content": "tabs", "window_drag": true});
    let header: Header = serde_json::from_value(props.clone()).unwrap();
    assert_eq!(serde_json::to_value(header).unwrap(), props);
}

#[test]
fn compute_safe_left_insets_tracks_expand_collapse_and_zoom() {
    use crate::layout::{Node, Padding, SafeLeft};
    let make_root = |hidden: &[&str]| {
        let mut cols = Vec::new();
        for (id, sz) in [
            ("col-left", Some(super::Span::Px { px: 224.0 })),
            ("col-main", None),
            ("col-detail", Some(super::Span::Px { px: 480.0 })),
            ("col-right", Some(super::Span::Px { px: 280.0 })),
        ] {
            let mut n = Node::container(id, super::Axis::Column, vec![]);
            n.size = sz;
            n.hidden = hidden.contains(&id);
            cols.push(n);
        }
        let mut root = Node::container("root", super::Axis::Row, cols);
        root.padding = Some(Padding::All(3.0));
        root.gap = Some(3.0);
        root.safe_left = Some(SafeLeft { px: 45.0, macos: Some(113.0) });
        root
    };
    let map_of = |pairs: Vec<(String, f32)>| pairs.into_iter().collect::<std::collections::HashMap<_, _>>();
    let mins = std::collections::HashMap::new();
    let measured = std::collections::HashMap::new();

    // Expanded (col-left = 224): col-left gets 110, col-main gets 0.
    let expanded = map_of(super::compute_safe_left_insets(&make_root(&["col-detail", "col-right"]), 113.0, 1.0, &std::collections::HashMap::new(), &mins, &measured));
    assert_eq!(expanded["col-left"], 110.0);
    assert_eq!(expanded["col-main"], 0.0);

    // Hidden (col-left hidden): col-main gets 110.
    let hidden = map_of(super::compute_safe_left_insets(&make_root(&["col-left", "col-detail", "col-right"]), 113.0, 1.0, &std::collections::HashMap::new(), &mins, &measured));
    assert_eq!(hidden["col-main"], 110.0);

    // Mid-expand animation: col-main content left edge stays pinned at 113px while v in [0, 107].
    for (v, expected_main) in [(0.0, 107.0), (50.0, 57.0), (97.0, 10.0), (107.0, 0.0), (150.0, 0.0)] {
        let mut anim = std::collections::HashMap::new();
        anim.insert("col-left".to_owned(), v);
        let mid = map_of(super::compute_safe_left_insets(&make_root(&["col-detail", "col-right"]), 113.0, 1.0, &anim, &mins, &measured));
        assert_eq!(mid["col-left"], 110.0);
        assert_eq!(mid["col-main"], expected_main, "at anim v={v}");
        if v <= 107.0 {
            assert_eq!(3.0 + v + 3.0 + mid["col-main"], 113.0, "continuity at v={v}");
        }
    }

    // Zoomed col-detail and zoomed col-right become index 0 -> 110.
    let z_detail = map_of(super::compute_safe_left_insets(&make_root(&["col-left", "col-main", "col-right"]), 113.0, 1.0, &std::collections::HashMap::new(), &mins, &measured));
    assert_eq!(z_detail["col-detail"], 110.0);
    let z_right = map_of(super::compute_safe_left_insets(&make_root(&["col-left", "col-main", "col-detail"]), 113.0, 1.0, &std::collections::HashMap::new(), &mins, &measured));
    assert_eq!(z_right["col-right"], 110.0);

    // Zoom 1.25: root padding scales to 3.75 -> col-left gets 109.25.
    let zoomed = map_of(super::compute_safe_left_insets(&make_root(&["col-detail", "col-right"]), 113.0, 1.25, &std::collections::HashMap::new(), &mins, &measured));
    assert!((zoomed["col-left"] - 109.25).abs() < 1e-4);
}

#[test]
fn compute_safe_left_insets_follows_workbench_body_below_root_column() {
    use crate::layout::{Node, Padding};
    use serde_json::json;
    use std::collections::HashMap;

    let mut root: Node = serde_json::from_value(json!({
        "id": "root", "type": "column", "padding": 0,
        "children": [
            { "id": "workbench-body", "type": "row", "padding": 3, "gap": 3,
              "children": [
                  { "id": "col-left", "type": "column", "size": { "px": 50 }, "children": [] },
                  { "id": "col-main", "type": "column", "children": [] }
              ] },
            { "id": "workbench-statusbar", "type": "block", "content": { "mod": "status" } }
        ]
    }))
    .unwrap();
    let insets = |root: &Node, zoom| {
        let empty = HashMap::new();
        super::compute_safe_left_insets(root, 113.0, zoom, &empty, &empty, &empty)
    };
    let expected = |left, main| vec![("col-left".into(), left), ("col-main".into(), main)];
    assert_eq!(insets(&root, 1.0), expected(110.0, 57.0));
    assert_eq!(insets(&root, 1.25), expected(109.25, 43.0));

    root.padding = Some(Padding::All(4.0));
    assert_eq!(insets(&root, 1.25), expected(104.25, 38.0));
    root.find_mut("col-left").unwrap().hidden = true;
    assert_eq!(insets(&root, 1.0), vec![("col-main".into(), 106.0)]);
}

#[test]
fn compute_safe_right_insets_tracks_expand_collapse_zoom_and_animation() {
    use crate::layout::{Node, Padding, SafeRight};
    use std::collections::HashMap;

    let make_root = |hidden: &[&str]| {
        let mut cols = Vec::new();
        for (id, sz) in [
            ("col-left", Some(super::Span::Px { px: 224.0 })),
            ("col-main", None),
            ("col-detail", Some(super::Span::Px { px: 480.0 })),
            ("col-right", Some(super::Span::Px { px: 280.0 })),
        ] {
            let mut n = Node::container(id, super::Axis::Column, vec![]);
            n.size = sz;
            n.hidden = hidden.contains(&id);
            cols.push(n);
        }
        let mut root = Node::container("root", super::Axis::Row, cols);
        root.padding = Some(Padding::All(3.0));
        root.gap = Some(3.0);
        root.safe_right = Some(SafeRight { px: 44.0, macos: Some(44.0) });
        root
    };
    let map_of = |pairs: Vec<(String, f32)>| pairs.into_iter().collect::<HashMap<_, _>>();
    let empty = HashMap::new();

    // Expanded (col-right = 280): col-right gets 41, col-main and col-left get 0.
    let expanded = map_of(super::compute_safe_right_insets(
        &make_root(&["col-detail"]),
        44.0,
        1.0,
        &empty,
        &empty,
        &HashMap::from([("col-main".to_owned(), 500.0)]),
    ));
    assert_eq!(expanded["col-right"], 41.0);
    assert_eq!(expanded["col-main"], 0.0);
    assert_eq!(expanded["col-left"], 0.0);

    // Hidden right column: col-main becomes rightmost -> gets 41; wide col-main shields col-left.
    let hidden = map_of(super::compute_safe_right_insets(
        &make_root(&["col-detail", "col-right"]),
        44.0,
        1.0,
        &empty,
        &empty,
        &HashMap::from([("col-main".to_owned(), 500.0)]),
    ));
    assert_eq!(hidden["col-main"], 41.0);
    assert_eq!(hidden["col-left"], 0.0);

    // Narrow flexible rightmost column spills remaining clearance leftward using measured width.
    let narrow_spill = map_of(super::compute_safe_right_insets(
        &make_root(&["col-detail", "col-right"]),
        44.0,
        1.0,
        &empty,
        &empty,
        &HashMap::from([("col-main".to_owned(), 20.0)]),
    ));
    assert_eq!(narrow_spill["col-main"], 41.0);
    assert_eq!(narrow_spill["col-left"], 18.0);

    // Mid-collapse/expand animation on col-right: col-main's right clearance stays continuous.
    for (v, expected_main) in [(0.0, 38.0), (12.0, 26.0), (28.0, 10.0), (38.0, 0.0), (100.0, 0.0)] {
        let anim = HashMap::from([("col-right".to_owned(), v)]);
        let mid = map_of(super::compute_safe_right_insets(
            &make_root(&["col-detail"]),
            44.0,
            1.0,
            &anim,
            &empty,
            &HashMap::from([("col-main".to_owned(), 500.0)]),
        ));
        assert_eq!(mid["col-right"], 41.0);
        assert_eq!(mid["col-main"], expected_main, "at anim v={v}");
        assert_eq!(mid["col-left"], 0.0, "wide col-main keeps col-left clear at v={v}");
        if v <= 38.0 {
            assert_eq!(3.0 + v + 3.0 + mid["col-main"], 44.0, "continuity at v={v}");
        }
    }

    // Zoomed single columns (only col-left or only col-detail visible) receive full right clearance.
    let z_left = map_of(super::compute_safe_right_insets(
        &make_root(&["col-main", "col-detail", "col-right"]),
        44.0,
        1.0,
        &empty,
        &empty,
        &empty,
    ));
    assert_eq!(z_left["col-left"], 41.0);
    let z_detail = map_of(super::compute_safe_right_insets(
        &make_root(&["col-left", "col-main", "col-right"]),
        44.0,
        1.0,
        &empty,
        &empty,
        &empty,
    ));
    assert_eq!(z_detail["col-detail"], 41.0);

    // Effective minimum clamps fixed pixel width when resolving right sibling extent.
    let mut narrow_right = make_root(&["col-left", "col-detail"]);
    narrow_right.find_mut("col-right").unwrap().size = Some(super::Span::Px { px: 20.0 });
    let mins = HashMap::from([("col-right".to_owned(), 32.0)]);
    let clamped = map_of(super::compute_safe_right_insets(
        &narrow_right,
        44.0,
        1.0,
        &empty,
        &mins,
        &empty,
    ));
    assert_eq!(clamped["col-right"], 41.0);
    assert_eq!(clamped["col-main"], 6.0);

    // Display zoom 1.25: padding (3.75), gap (3.75), and fixed px (20*1.25=25) scale; clearance stays 44.
    let zoomed = map_of(super::compute_safe_right_insets(
        &narrow_right,
        44.0,
        1.25,
        &empty,
        &empty,
        &empty,
    ));
    assert!((zoomed["col-right"] - 40.25).abs() < 1e-4);
    assert!((zoomed["col-main"] - 11.5).abs() < 1e-4);

    // Non-positive or non-finite clearance produces zero for all visible columns.
    for bad in [0.0, -8.0, f32::NAN] {
        let zeroed = super::compute_safe_right_insets(
            &make_root(&["col-detail"]),
            bad,
            1.0,
            &empty,
            &empty,
            &empty,
        );
        assert_eq!(
            zeroed,
            vec![
                ("col-left".into(), 0.0),
                ("col-main".into(), 0.0),
                ("col-right".into(), 0.0),
            ],
            "clearance={bad}"
        );
    }
}

#[test]
fn compute_safe_right_insets_follows_workbench_body_below_root_column() {
    use crate::layout::{Node, Padding};
    use serde_json::json;
    use std::collections::HashMap;

    let mut root: Node = serde_json::from_value(json!({
        "id": "root", "type": "column", "padding": 0,
        "children": [
            { "id": "top-bar", "type": "block", "hidden": true, "content": { "mod": "bar" } },
            { "id": "workbench-body", "type": "row", "padding": 3, "gap": 3,
              "children": [
                  { "id": "col-main", "type": "column", "children": [] },
                  { "id": "col-right", "type": "column", "size": { "px": 20 }, "children": [] }
              ] },
            { "id": "workbench-statusbar", "type": "block", "content": { "mod": "status" } }
        ]
    }))
    .unwrap();
    let insets = |root: &Node, zoom| {
        let empty = HashMap::new();
        super::compute_safe_right_insets(root, 44.0, zoom, &empty, &empty, &empty)
    };
    let expected = |main, right| vec![("col-main".into(), main), ("col-right".into(), right)];
    assert_eq!(insets(&root, 1.0), expected(18.0, 41.0));
    assert_eq!(insets(&root, 1.25), expected(11.5, 40.25));

    root.padding = Some(Padding::All(4.0));
    assert_eq!(insets(&root, 1.25), expected(6.5, 35.25));
    root.find_mut("col-right").unwrap().hidden = true;
    assert_eq!(insets(&root, 1.0), vec![("col-main".into(), 37.0)]);

    // Revealing a top block above the row covers the top edge -> no top horizontal row.
    root.find_mut("top-bar").unwrap().hidden = false;
    assert!(insets(&root, 1.0).is_empty());
}

#[test]
fn only_visible_top_edge_reaches_a_pane_header() {
    use super::top_edge_offset_in_column;
    use crate::layout::Node;
    use serde_json::json;

    let mut layout = json!({
        "id": "col-main", "type": "column", "children": [
            { "id": "workbench-header", "type": "block", "content": { "mod": "header" } },
            { "id": "stack", "type": "stack", "active": "top-row", "children": [
                { "id": "inactive", "type": "block", "content": { "tab": "active" } },
                { "id": "top-row", "type": "row", "gap": 5, "divider": { "width": 2 }, "children": [
                    { "id": "main-stage", "type": "block", "content": { "tab": "active" } },
                    { "id": "second-stage", "type": "block", "content": { "tab": "active" } }
                ] }
            ] }
        ]
    });
    let root = |value| serde_json::from_value::<Node>(value).unwrap();
    let offset = |node: &Node, id: &str| top_edge_offset_in_column(node, id, 1.0, &|_| 40.);
    assert_eq!(offset(&root(layout.clone()), "main-stage"), None);

    layout["children"][0]["hidden"] = json!(true);
    let visible = root(layout.clone());
    assert_eq!(offset(&visible, "main-stage"), Some(0.));
    assert_eq!(offset(&visible, "second-stage"), Some(47.));
    assert_eq!(offset(&visible, "inactive"), None);
    assert_eq!(offset(&visible, "workbench-header"), None);

    let stack_header = &mut layout["children"][1]["header"];
    *stack_header = json!({ "content": "tabs" });
    assert_eq!(offset(&root(layout.clone()), "main-stage"), None);

    layout["children"][1]["header"]["reveal"] = json!("hover");
    assert_eq!(offset(&root(layout.clone()), "main-stage"), Some(0.));
    layout["children"][1]["header"] = json!({ "content": "tabs", "position": "bottom" });
    assert_eq!(offset(&root(layout), "main-stage"), Some(0.));
}

#[test]
fn only_visible_top_right_edge_reaches_a_pane_header() {
    use super::{SafeEdge, top_edge_offset_in_column_for_edge};
    use crate::layout::Node;
    use serde_json::json;

    let mut layout = json!({
        "id": "col-main", "type": "column", "children": [
            { "id": "workbench-header", "type": "block", "content": { "mod": "header" } },
            { "id": "stack", "type": "stack", "active": "top-row", "children": [
                { "id": "inactive", "type": "block", "content": { "tab": "active" } },
                { "id": "top-row", "type": "row", "gap": 5, "divider": { "width": 2 }, "children": [
                    { "id": "main-stage", "type": "block", "content": { "tab": "active" } },
                    { "id": "mid-stage", "type": "block", "content": { "tab": "active" } },
                    { "id": "hidden-right", "type": "block", "hidden": true, "content": { "mod": "hidden" } },
                    { "id": "far-right", "type": "block", "content": { "mod": "aside" } }
                ] }
            ] }
        ]
    });
    let root = |value| serde_json::from_value::<Node>(value).unwrap();
    let width_of = |node: &Node| match node.id.as_str() {
        "mid-stage" => 30.0,
        "far-right" => 40.0,
        _ => 50.0,
    };
    let offset = |node: &Node, id: &str, zoom: f32| {
        top_edge_offset_in_column_for_edge(node, id, zoom, &width_of, SafeEdge::Right)
    };

    // Visible vertical sibling above blocks the top edge.
    assert_eq!(offset(&root(layout.clone()), "main-stage", 1.0), None);
    assert_eq!(offset(&root(layout.clone()), "mid-stage", 1.0), None);

    // Hiding the top sibling exposes the nested row; only visible rightward siblings count.
    layout["children"][0]["hidden"] = json!(true);
    let visible = root(layout.clone());
    assert_eq!(offset(&visible, "far-right", 1.0), Some(0.0));
    assert_eq!(offset(&visible, "mid-stage", 1.0), Some(47.0));
    assert_eq!(offset(&visible, "main-stage", 1.0), Some(84.0));
    assert_eq!(offset(&visible, "inactive", 1.0), None);
    assert_eq!(offset(&visible, "workbench-header", 1.0), None);
    assert_eq!(offset(&visible, "hidden-right", 1.0), None);

    // Horizontal padding along the path scales with display zoom.
    let mut padded = layout.clone();
    padded["padding"] = json!(6);
    padded["children"][1]["children"][1]["padding"] = json!(4);
    padded["children"][1]["children"][1]["children"][0]["padding"] = json!(2);
    let padded_node = root(padded);
    assert_eq!(offset(&padded_node, "mid-stage", 1.25), Some(61.25));
    assert_eq!(offset(&padded_node, "main-stage", 1.25), Some(102.5));

    // Non-overlay top stack header covers the top edge; overlay and bottom headers do not.
    layout["children"][1]["header"] = json!({ "content": "tabs" });
    assert_eq!(offset(&root(layout.clone()), "main-stage", 1.0), None);
    assert_eq!(offset(&root(layout.clone()), "mid-stage", 1.0), None);

    layout["children"][1]["header"]["reveal"] = json!("hover");
    assert_eq!(offset(&root(layout.clone()), "mid-stage", 1.0), Some(47.0));

    layout["children"][1]["header"]["reveal"] = json!("focus");
    assert_eq!(offset(&root(layout.clone()), "mid-stage", 1.0), Some(47.0));

    layout["children"][1]["header"] = json!({ "content": "tabs", "position": "bottom" });
    assert_eq!(offset(&root(layout.clone()), "mid-stage", 1.0), Some(47.0));

    // Hidden root column never exposes a top-edge target.
    layout["hidden"] = json!(true);
    assert_eq!(offset(&root(layout), "mid-stage", 1.0), None);
}

#[test]
fn pane_safe_left_insets_follow_the_shown_bsp_top_edge() {
    use super::compute_pane_safe_left_insets;
    use crate::layout::{Axis, Node};
    use crate::model::{Tab, pane};
    use std::collections::HashMap;

    let a = pane("a", "term-a");
    let b = pane("b", "term-b");
    let c = pane("c", "term-c");
    let d = pane("d", "term-d");
    let row = Node::container("row", Axis::Row, vec![a.clone(), b.clone()]);
    let column = Node::container("column", Axis::Column, vec![a.clone(), c.clone()]);
    let grid = Node::container(
        "grid",
        Axis::Row,
        vec![
            column.clone(),
            Node::container("right", Axis::Column, vec![b, d]),
        ],
    );
    let insets = |shown: &Node, root: &Node, widths: &[(&str, f32)]| {
        let widths = widths
            .iter()
            .map(|(id, width)| (id.to_string(), *width))
            .collect();
        compute_pane_safe_left_insets(shown, &root.panes(), 110.0, 6.0, &widths)
            .into_iter()
            .collect::<HashMap<_, _>>()
    };
    let expected = |pairs: &[(&str, f32)]| {
        pairs
            .iter()
            .map(|(id, width)| (id.to_string(), *width))
            .collect::<HashMap<_, _>>()
    };
    assert_eq!(insets(&a, &a, &[]), expected(&[("a", 110.0)]));
    assert_eq!(
        insets(&row, &row, &[("a", 200.0)]),
        expected(&[("a", 110.0), ("b", 0.0)])
    );
    assert_eq!(
        insets(&row, &row, &[("a", 40.0)]),
        expected(&[("a", 110.0), ("b", 64.0)])
    );
    assert_eq!(
        insets(&row, &row, &[]),
        expected(&[("a", 110.0), ("b", 0.0)])
    );
    assert_eq!(
        insets(&column, &column, &[]),
        expected(&[("a", 110.0), ("c", 0.0)])
    );
    assert_eq!(
        insets(&grid, &grid, &[("column", 40.0)]),
        expected(&[("a", 110.0), ("b", 64.0), ("c", 0.0), ("d", 0.0)]),
    );

    let mut tab = Tab::new("tab", "", "a", "term-a");
    tab.root = grid;
    tab.zoomed = Some("d".into());
    assert_eq!(
        insets(tab.shown(), &tab.root, &[]),
        expected(&[("a", 0.0), ("b", 0.0), ("c", 0.0), ("d", 110.0)]),
    );
}

#[test]
fn pane_safe_right_insets_follow_the_shown_bsp_top_edge() {
    use super::{
        SafeEdge, compute_pane_safe_edge_insets, compute_tab_pane_safe_edge_insets,
    };
    use crate::layout::{Axis, Node, PaneFrame};
    use crate::model::{Tab, pane};
    use serde_json::json;
    use std::collections::HashMap;

    let a = pane("a", "term-a");
    let b = pane("b", "term-b");
    let c = pane("c", "term-c");
    let d = pane("d", "term-d");
    let e = pane("e", "term-e");
    let row = Node::container("row", Axis::Row, vec![a.clone(), b.clone()]);
    let column = Node::container("column", Axis::Column, vec![a.clone(), c.clone()]);
    let grid = Node::container(
        "grid",
        Axis::Row,
        vec![
            column.clone(),
            Node::container("right", Axis::Column, vec![b.clone(), d]),
        ],
    );
    let insets = |shown: &Node, root: &Node, col_inset: f32, widths: &[(&str, f32)]| {
        let widths = widths
            .iter()
            .map(|(id, width)| (id.to_string(), *width))
            .collect();
        compute_pane_safe_edge_insets(
            shown,
            &root.panes(),
            col_inset,
            6.0,
            &widths,
            SafeEdge::Right,
        )
        .into_iter()
        .collect::<HashMap<_, _>>()
    };
    let expected = |pairs: &[(&str, f32)]| {
        pairs
            .iter()
            .map(|(id, width)| (id.to_string(), *width))
            .collect::<HashMap<_, _>>()
    };

    // Single pane on top edge receives full clearance.
    assert_eq!(insets(&a, &a, 44.0, &[]), expected(&[("a", 44.0)]));

    // Wide rightmost pane absorbs full clearance; leftward pane receives zero.
    assert_eq!(
        insets(&row, &row, 44.0, &[("b", 200.0)]),
        expected(&[("a", 0.0), ("b", 44.0)])
    );

    // Narrow rightmost pane (20px + 6px gap = 26px) spills 18px leftward to `a`.
    assert_eq!(
        insets(&row, &row, 44.0, &[("b", 20.0)]),
        expected(&[("a", 18.0), ("b", 44.0)])
    );

    // Before first measurement, fallback width prevents premature spillover to `a`.
    assert_eq!(
        insets(&row, &row, 44.0, &[]),
        expected(&[("a", 0.0), ("b", 44.0)])
    );

    // Vertical split: only the top-row pane gets clearance; lower-row pane gets zero.
    assert_eq!(
        insets(&column, &column, 44.0, &[]),
        expected(&[("a", 44.0), ("c", 0.0)])
    );

    // 2x2 grid: top-rightmost `b` gets full clearance; narrow right column spills to `a` only;
    // lower-row `c` and `d` always receive zero.
    assert_eq!(
        insets(&grid, &grid, 44.0, &[("right", 200.0)]),
        expected(&[("a", 0.0), ("b", 44.0), ("c", 0.0), ("d", 0.0)])
    );
    assert_eq!(
        insets(&grid, &grid, 44.0, &[("right", 20.0)]),
        expected(&[("a", 18.0), ("b", 44.0), ("c", 0.0), ("d", 0.0)])
    );

    // Non-positive or non-finite clearance produces zero on all panes.
    assert_eq!(
        insets(&row, &row, 0.0, &[("b", 20.0)]),
        expected(&[("a", 0.0), ("b", 0.0)])
    );
    assert_eq!(
        insets(&row, &row, f32::NAN, &[("b", 20.0)]),
        expected(&[("a", 0.0), ("b", 0.0)])
    );

    // Pane stack in the top-right slot routes clearance strictly to its active tab.
    let mut stack_tab = Tab::new("tab-stack", "", "a", "term-a");
    stack_tab.root = row.clone();
    stack_tab
        .root
        .add_pane_tab("b", e, "stack-right".into(), false)
        .expect("pane stack created on b");
    assert_eq!(
        insets(stack_tab.shown(), &stack_tab.root, 44.0, &[("stack-right", 200.0)]),
        expected(&[("a", 0.0), ("b", 44.0), ("e", 0.0)])
    );
    stack_tab.root.activate_path("e");
    assert_eq!(
        insets(stack_tab.shown(), &stack_tab.root, 44.0, &[("stack-right", 200.0)]),
        expected(&[("a", 0.0), ("b", 0.0), ("e", 44.0)])
    );

    // Zoomed lower-row pane receives full clearance while other panes receive zero.
    let mut tab = Tab::new("tab", "", "a", "term-a");
    tab.root = grid;
    tab.zoomed = Some("c".into());
    assert_eq!(
        insets(tab.shown(), &tab.root, 44.0, &[]),
        expected(&[("a", 0.0), ("b", 0.0), ("c", 44.0), ("d", 0.0)])
    );

    // Bottom pane headers and covered contexts receive zero clearance on every pane.
    let top_frame: PaneFrame = serde_json::from_value(json!({
        "lone": true,
        "gap": 6,
        "header": { "position": "top", "content": { "mod": "pane" } }
    }))
    .unwrap();
    let bottom_frame: PaneFrame = serde_json::from_value(json!({
        "lone": true,
        "gap": 6,
        "header": { "position": "bottom", "content": { "mod": "pane" } }
    }))
    .unwrap();
    let empty_widths = HashMap::new();
    let tab_insets = |frame: Option<(&PaneFrame, f32)>| -> HashMap<_, _> {
        compute_tab_pane_safe_edge_insets(&tab, frame, 1.0, &empty_widths, SafeEdge::Right)
            .into_iter()
            .collect()
    };
    assert_eq!(
        tab_insets(Some((&top_frame, 44.0))),
        expected(&[("a", 0.0), ("b", 0.0), ("c", 44.0), ("d", 0.0)])
    );

    assert_eq!(
        tab_insets(Some((&bottom_frame, 44.0))),
        expected(&[("a", 0.0), ("b", 0.0), ("c", 0.0), ("d", 0.0)])
    );

    assert_eq!(
        tab_insets(None),
        expected(&[("a", 0.0), ("b", 0.0), ("c", 0.0), ("d", 0.0)])
    );
}
