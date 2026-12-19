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
        view.read_with(cx, |this, _| this.drag.as_ref().and_then(|drag| drag.hud))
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
            (-250.0, 320.0, 480.0),
            (0.0, 500.0, 300.0),
        ],
    );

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
