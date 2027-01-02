#[test]
fn right_anchored_pinned_floats_render_occlude_and_resist_drag() {
    in_own_process("right_anchored_pinned_floats");
}

#[gpui::test]
fn right_anchored_pinned_floats(cx: &mut gpui::TestAppContext) {
    use gpui::{Background, Modifiers, MouseButton, VisualTestContext, point, px, size};
    use serde_json::json;

    if !running_alone("right_anchored_pinned_floats") {
        return;
    }

    let script = r##"
import { View, div } from "gpui-kit";
import { props, setShared } from "herdr";

export default class FloatProbe extends View {
  render() {
    const p = props();
    if (p.role === "underlay") {
      return div()
        .id("underlay-" + p.id)
        .size_full()
        .on_mouse_down("left", () => setShared("underlay.down", true))
        .on_hover((hovered) => {
          if (hovered) setShared("underlay.hovered", true);
        });
    }
    return div()
      .id("pin-" + p.id)
      .w(p.w)
      .h(p.h)
      .bg(p.bg);
  }
}
"##;

    let layout = json!({
        "id": "root",
        "type": "row",
        "titlebar": "none",
        "window_drag": true,
        "colors": { "popover": "#ff00ff" },
        "background": "#112233",
        "floating": [
            {
                "id": "right-pin",
                "at_right": [12.0, 6.0],
                "at_right_macos": [20.0, 10.0],
                "content": { "mod": "float-probe", "props": { "role": "pin", "id": "right", "w": 32, "h": 24, "bg": "#33aa55" } }
            },
            {
                "id": "right-fallback",
                "at_right": [64.0, 14.0],
                "content": { "mod": "float-probe", "props": { "role": "pin", "id": "fallback", "w": 28, "h": 20, "bg": "#3355aa" } }
            },
            {
                "id": "left-pin",
                "at": [13.0, 10.0],
                "at_macos": [81.0, 10.0],
                "content": { "mod": "float-probe", "props": { "role": "pin", "id": "left", "w": 26, "h": 22, "bg": "#aa5533" } }
            }
        ],
        "children": [
            {
                "id": "main",
                "type": "block",
                "content": { "mod": "float-probe", "props": { "role": "underlay", "id": "main" } },
                "floating": [
                    {
                        "id": "main-pin",
                        "at_right": [10.0, 8.0],
                        "content": { "mod": "float-probe", "props": { "role": "pin", "id": "main", "w": 24, "h": 18, "bg": "#aa33aa" } }
                    }
                ]
            },
            {
                "id": "side",
                "type": "block",
                "size": { "px": 260 },
                "content": { "mod": "float-probe", "props": { "role": "underlay", "id": "side" } }
            }
        ]
    });

    let (view, cx) = open_window(cx, "float-probe", script, layout);
    let draw = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    };
    let macos = cfg!(target_os = "macos");
    let expected_right = if macos {
        (20.0_f32, 10.0_f32)
    } else {
        (12.0_f32, 6.0_f32)
    };
    let expected_left = if macos {
        (81.0_f32, 10.0_f32)
    } else {
        (13.0_f32, 10.0_f32)
    };

    for (w, h) in [(800.0_f32, 500.0_f32), (1120.0, 640.0), (560.0, 360.0)] {
        cx.simulate_resize(size(px(w), px(h)));
        draw(cx);
        draw(cx);

        cx.update(|window, cx| {
            let app = view.read(cx);
            let bounds = app.bounds.borrow();
            let root = bounds["root"];
            let main = bounds["main"];
            assert_eq!(root.size.width, px(w), "window resized to {w}x{h}");
            assert!(
                main.right() < root.right(),
                "main owner is narrower than root"
            );

            let right_pin = bounds[&super::floats::slot("right-pin")];
            assert_eq!(
                root.right() - right_pin.right(),
                px(expected_right.0),
                "right-pin x at {w}x{h}"
            );
            assert_eq!(
                right_pin.top() - root.top(),
                px(expected_right.1),
                "right-pin y at {w}x{h}"
            );
            assert_eq!(
                right_pin.size,
                size(px(32.0), px(24.0)),
                "right-pin renders chromeless"
            );

            let right_fb = bounds[&super::floats::slot("right-fallback")];
            assert_eq!(
                root.right() - right_fb.right(),
                px(64.0),
                "right-fallback x at {w}x{h}"
            );
            assert_eq!(
                right_fb.top() - root.top(),
                px(14.0),
                "right-fallback y at {w}x{h}"
            );
            assert_eq!(right_fb.size, size(px(28.0), px(20.0)));

            let main_pin = bounds[&super::floats::slot("main-pin")];
            assert_eq!(
                main.right() - main_pin.right(),
                px(10.0),
                "main-pin anchors to owner top-right at {w}x{h}"
            );
            assert_eq!(
                main_pin.top() - main.top(),
                px(8.0),
                "main-pin y at {w}x{h}"
            );
            assert_eq!(main_pin.size, size(px(24.0), px(18.0)));

            let left_pin = bounds[&super::floats::slot("left-pin")];
            assert_eq!(
                left_pin.left() - root.left(),
                px(expected_left.0),
                "left-pin x unchanged at {w}x{h}"
            );
            assert_eq!(
                left_pin.top() - root.top(),
                px(expected_left.1),
                "left-pin y unchanged at {w}x{h}"
            );
            assert_eq!(left_pin.size, size(px(26.0), px(22.0)));

            let scale = window.scale_factor();
            let center = right_pin.center().scale(scale);
            let popover_bg: Background = super::c("popover").into();
            let pin_bg: Background = gpui::rgb(0x33aa55).into();
            let quads = window.painted_quads();
            assert!(
                quads
                    .iter()
                    .any(|q| q.bounds.contains(&center) && q.background == pin_bg),
                "right-pin content painted at measured bounds"
            );
            assert!(
                !quads
                    .iter()
                    .any(|q| q.bounds.contains(&center) && q.background == popover_bg),
                "right-pin must not paint a popover chrome frame"
            );

            let status = app.float_status();
            assert_eq!(
                status["right-pin"]["bounds"],
                json!([
                    f32::from(right_pin.origin.x),
                    f32::from(right_pin.origin.y),
                    f32::from(right_pin.size.width),
                    f32::from(right_pin.size.height),
                ])
            );
        });
    }

    let (right_center, unoccluded) = view.read_with(cx, |this, _| {
        let bounds = this.bounds.borrow();
        let rp = bounds[&super::floats::slot("right-pin")];
        (
            rp.center(),
            point(rp.left() - px(24.0), rp.bottom() + px(24.0)),
        )
    });

    crate::mods::set_shared("underlay.down".into(), json!(false));
    crate::mods::set_shared("underlay.hovered".into(), json!(false));

    // Pointer hover and press over the right-anchored pinned float must be
    // occluded from underlying controls and window_drag.
    cx.simulate_mouse_move(right_center, None, Modifiers::default());
    draw(cx);
    assert_eq!(crate::mods::shared("underlay.hovered"), Some(json!(false)));

    cx.simulate_mouse_down(right_center, MouseButton::Left, Modifiers::default());
    assert_eq!(crate::mods::shared("underlay.down"), Some(json!(false)));
    view.read_with(cx, |this, _| {
        assert_eq!(
            this.drag_from, None,
            "right-pinned float occludes root window_drag"
        );
        assert!(
            this.float_drag.is_none(),
            "pressing a right-pinned float must not start FloatDrag"
        );
    });

    // Dragging away from the right-anchored pinned float must not start an edge-float drag.
    let drag_target = point(px(40.0), px(200.0));
    cx.simulate_mouse_move(drag_target, MouseButton::Left, Modifiers::default());
    view.read_with(cx, |this, _| {
        assert!(
            this.float_drag.is_none(),
            "dragging a right-pinned float must not start FloatDrag"
        );
        assert!(
            this.float_reveal.is_empty(),
            "pinned floats are excluded from drawer reveal"
        );
        assert!(
            this.float_hover.is_empty(),
            "pinned floats are excluded from edge-float hover"
        );
    });
    cx.simulate_mouse_up(drag_target, MouseButton::Left, Modifiers::default());

    // Direct float_press must also refuse pinned floats.
    view.update(cx, |this, _| {
        this.float_press("right-pin", "root", right_center);
        assert!(
            this.float_drag.is_none(),
            "float_press must ignore pinned floats"
        );
    });

    // Clicking/hovering outside the pinned float still reaches the underlay.
    crate::mods::set_shared("underlay.down".into(), json!(false));
    crate::mods::set_shared("underlay.hovered".into(), json!(false));
    cx.simulate_mouse_move(unoccluded, None, Modifiers::default());
    draw(cx);
    cx.simulate_mouse_down(unoccluded, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(unoccluded, MouseButton::Left, Modifiers::default());
    assert_eq!(crate::mods::shared("underlay.hovered"), Some(json!(true)));
    assert_eq!(crate::mods::shared("underlay.down"), Some(json!(true)));

    // Collapsing the right column keeps root's right-pinned float stationary
    // while the nested `main` owner's right-pinned float tracks `main`.
    view.update(cx, |this, cx| {
        this.chrome_mut().find_mut("side").unwrap().hidden = true;
        this.refresh_option_projection();
        cx.notify();
    });
    draw(cx);
    draw(cx);
    view.read_with(cx, |this, _| {
        let bounds = this.bounds.borrow();
        let root = bounds["root"];
        let main = bounds["main"];
        let right_pin = bounds[&super::floats::slot("right-pin")];
        let main_pin = bounds[&super::floats::slot("main-pin")];
        assert_eq!(main.right(), root.right());
        assert_eq!(root.right() - right_pin.right(), px(expected_right.0));
        assert_eq!(right_pin.top() - root.top(), px(expected_right.1));
        assert_eq!(main.right() - main_pin.right(), px(10.0));
        assert_eq!(main_pin.top() - main.top(), px(8.0));
    });

    // If a live reload pins a float mid-drag, float_release must neither mutate
    // its edge/align nor enqueue an unused snap animation.
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let fb_center = this.bounds.borrow()[&super::floats::slot("right-fallback")].center();
            let fb = this.chrome_mut().find_float_mut("right-fallback").unwrap();
            let saved_at_right = fb.at_right.take();
            let before = (fb.edge, fb.align);
            this.float_press("right-fallback", "root", fb_center);
            this.float_move(drag_target, true, cx);
            assert!(this.float_drag.is_some());
            this.chrome_mut()
                .find_float_mut("right-fallback")
                .unwrap()
                .at_right = saved_at_right;
            assert!(this.float_release(drag_target, window, cx));
            let after = this.chrome_mut().find_float_mut("right-fallback").unwrap();
            assert_eq!((after.edge, after.align), before);
            assert!(
                this.float_anims.is_empty(),
                "mid-drag pinned float must not enqueue a snap animation"
            );
        });
    });

    // No pinned float position state is persisted.
    let saved = super::read_state("test");
    for id in ["right-pin", "right-fallback", "main-pin", "left-pin"] {
        assert!(
            !saved.floats.contains_key(id),
            "pinned float {id} must not persist position state"
        );
    }
}
