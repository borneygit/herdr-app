//! Headless shell runtime tests for `.safe_right_inset()` and
//! `ShellRoot::set_safe_right_inset`.

use gpui::{
    AppContext as _, Background, Bounds, Entity, Pixels, TestAppContext, VisualTestContext,
    WindowBounds, WindowOptions, bounds, point, px, rgb, size,
};
use herdr_shell::{ScriptView, ShellRoot, ShellRuntime};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "herdr-safe-right-inset-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        Self(dir)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn render_count(tree: &str) -> u32 {
    for line in tree.lines() {
        if let Some((_, rest)) = line.split_once("\"render_count:") {
            let count = rest.split_once('"').map(|(v, _)| v).unwrap_or(rest);
            return count.parse().expect("numeric render_count");
        }
    }
    panic!("missing render_count text node in tree:\n{tree}");
}

fn find_quad_logical(window: &gpui::Window, hex: u32) -> Bounds<Pixels> {
    let target: Background = rgb(hex).into();
    let scale = window.scale_factor();
    let quad = window
        .painted_quads()
        .into_iter()
        .find(|q| q.background == target)
        .unwrap_or_else(|| panic!("missing painted quad for #{hex:06x}"));
    quad.bounds.map(|v| px(v.0 / scale))
}

#[gpui::test]
fn safe_right_inset_applies_max_padding_and_replays_without_js_execution(cx: &mut TestAppContext) {
    cx.update(herdr_shell::init);

    let scratch = ScratchDir::new("replay");
    let script = r##"
import { View, div } from "gpui-kit";
import { h_flex, v_flex } from "gpui-base";

export default class SafeRightProbe extends View {
  constructor() {
    super();
    this.renderCount = 0;
  }

  render() {
    this.renderCount += 1;
    return v_flex()
      .size_full()
      .child(
        h_flex()
          .w_full()
          .h(30)
          .justify_between()
          .pl(10)
          .pr(12)
          .safe_left_inset()
          .safe_right_inset()
          .child(div().w(10).h(20).bg("#0000ff"))
          .child(div().w(20).h(20).bg("#ff0000"))
      )
      .child(
        h_flex()
          .w_full()
          .h(30)
          .justify_end()
          .pr("1.5rem")
          .safe_right_inset()
          .child(div().w(20).h(20).bg("#00ff00"))
      )
      .child(`render_count:${this.renderCount}`);
  }
}
"##;
    std::fs::write(scratch.0.join("main.js"), script).expect("write probe script");

    let runtime = ShellRuntime::new_isolated().expect("isolated shell runtime");
    let window_w = 400.0_f32;
    let window_options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds(
            point(px(0.), px(0.)),
            size(px(window_w), px(160.)),
        ))),
        ..Default::default()
    };
    let window = cx
        .update(|cx| {
            cx.open_window(window_options, |window, cx| {
                runtime
                    .try_load(&scratch.0, window, cx)
                    .expect("probe mod loads")
            })
        })
        .expect("open headless window");

    let mut context = VisualTestContext::from_window(window.into(), cx);
    let root: Entity<ShellRoot> = window.root(&mut context).unwrap();
    let view: Entity<ScriptView> = root.read_with(&context, |r, _| {
        r.content().clone().downcast().expect("ScriptView")
    });

    let draw_and_measure = |ctx: &mut VisualTestContext| -> (u32, f32, f32, f32) {
        ctx.run_until_parked();
        ctx.update(|window, cx| {
            let _ = window.draw(cx);
            let err = view.read(cx).build_error().map(str::to_owned);
            assert!(err.is_none(), "unexpected build error: {err:?}");
            let tree = view
                .read(cx)
                .snapshot()
                .expect("snapshot exists")
                .debug_tree();
            let count = render_count(&tree);
            let left_marker = find_quad_logical(window, 0x0000ff);
            let px_right_marker = find_quad_logical(window, 0xff0000);
            let rem_right_marker = find_quad_logical(window, 0x00ff00);
            (
                count,
                f32::from(left_marker.left()),
                window_w - f32::from(px_right_marker.right()),
                window_w - f32::from(rem_right_marker.right()),
            )
        })
    };

    // Baseline: inset = 0 keeps existing pl(10), pr(12), and pr("1.5rem") (= 24px at 16px rem).
    let (count, left_pad, px_right_pad, rem_right_pad) = draw_and_measure(&mut context);
    assert_eq!(count, 1, "initial mount runs JS render once");
    assert!((left_pad - 10.0).abs() < 0.5, "baseline left={left_pad}");
    assert!(
        (px_right_pad - 12.0).abs() < 0.5,
        "baseline px right={px_right_pad}"
    );
    assert!(
        (rem_right_pad - 24.0).abs() < 0.5,
        "baseline rem right={rem_right_pad}"
    );

    // Host inset smaller than existing pr(12) and pr("1.5rem") keeps existing padding without JS re-run.
    context.update(|_, cx| root.update(cx, |r, cx| r.set_safe_right_inset(8.0, cx)));
    let (count, left_pad, px_right_pad, rem_right_pad) = draw_and_measure(&mut context);
    assert_eq!(count, 1, "host inset update must not re-run JS render");
    assert!((left_pad - 10.0).abs() < 0.5);
    assert!((px_right_pad - 12.0).abs() < 0.5);
    assert!((rem_right_pad - 24.0).abs() < 0.5);

    // Host inset between 12 and 24 raises px right padding to 18 while keeping 1.5rem (24px).
    context.update(|_, cx| root.update(cx, |r, cx| r.set_safe_right_inset(18.0, cx)));
    let (count, left_pad, px_right_pad, rem_right_pad) = draw_and_measure(&mut context);
    assert_eq!(count, 1);
    assert!((left_pad - 10.0).abs() < 0.5);
    assert!((px_right_pad - 18.0).abs() < 0.5, "px_right={px_right_pad}");
    assert!(
        (rem_right_pad - 24.0).abs() < 0.5,
        "rem_right={rem_right_pad}"
    );

    // Host inset larger than both raises both px and rem right padding to 44px without JS re-run.
    context.update(|_, cx| root.update(cx, |r, cx| r.set_safe_right_inset(44.0, cx)));
    let (count, left_pad, px_right_pad, rem_right_pad) = draw_and_measure(&mut context);
    assert_eq!(count, 1, "increasing safe_right_inset must not re-run JS");
    assert!((left_pad - 10.0).abs() < 0.5);
    assert!((px_right_pad - 44.0).abs() < 0.5, "px_right={px_right_pad}");
    assert!(
        (rem_right_pad - 44.0).abs() < 0.5,
        "rem_right={rem_right_pad}"
    );

    // Deadband <= 0.1px is ignored.
    context.update(|_, cx| root.update(cx, |r, cx| r.set_safe_right_inset(44.05, cx)));
    let (count, _, px_right_pad, _) = draw_and_measure(&mut context);
    assert_eq!(count, 1);
    assert!((px_right_pad - 44.0).abs() < 0.02);

    // Updating safe_left_inset works independently alongside safe_right_inset.
    context.update(|_, cx| root.update(cx, |r, cx| r.set_safe_left_inset(30.0, cx)));
    let (count, left_pad, px_right_pad, rem_right_pad) = draw_and_measure(&mut context);
    assert_eq!(count, 1);
    assert!((left_pad - 30.0).abs() < 0.5, "left_pad={left_pad}");
    assert!((px_right_pad - 44.0).abs() < 0.5);
    assert!((rem_right_pad - 44.0).abs() < 0.5);

    // Non-finite / negative values clamp to 0 and restore original right padding while leaving left intact.
    context.update(|_, cx| root.update(cx, |r, cx| r.set_safe_right_inset(f32::NAN, cx)));
    let (count, left_pad, px_right_pad, rem_right_pad) = draw_and_measure(&mut context);
    assert_eq!(count, 1);
    assert!((left_pad - 30.0).abs() < 0.5);
    assert!((px_right_pad - 12.0).abs() < 0.5);
    assert!((rem_right_pad - 24.0).abs() < 0.5);

    context.update(|_, cx| root.update(cx, |r, cx| r.set_safe_right_inset(50.0, cx)));
    let (_, _, px_right_pad, _) = draw_and_measure(&mut context);
    assert!((px_right_pad - 50.0).abs() < 0.5);

    context.update(|_, cx| root.update(cx, |r, cx| r.set_safe_right_inset(-12.0, cx)));
    let (count, left_pad, px_right_pad, rem_right_pad) = draw_and_measure(&mut context);
    assert_eq!(count, 1);
    assert!((left_pad - 30.0).abs() < 0.5);
    assert!((px_right_pad - 12.0).abs() < 0.5);
    assert!((rem_right_pad - 24.0).abs() < 0.5);
}

#[gpui::test]
fn safe_right_inset_is_a_clean_noop_during_static_check(cx: &mut TestAppContext) {
    cx.update(herdr_shell::init);

    let scratch = ScratchDir::new("check");
    let script = r##"
import { View, div } from "gpui-kit";
import { h_flex } from "gpui-base";

export default class CheckProbe extends View {
  render() {
    return h_flex()
      .w_full()
      .pr(8)
      .safe_left_inset()
      .safe_right_inset()
      .child(div().child("ok"));
  }
}
"##;
    std::fs::write(scratch.0.join("main.js"), script).expect("write check probe");

    let runtime = ShellRuntime::new_isolated().expect("isolated shell runtime");
    let window = cx
        .update(|cx| cx.open_window(WindowOptions::default(), |_, cx| cx.new(|_| gpui::Empty)))
        .expect("open check window");

    let tree = cx.update(|cx| {
        window
            .update(cx, |_, window, cx| runtime.check(&scratch.0, window, cx))
            .expect("window update")
            .expect("static check succeeds with .safe_right_inset()")
    });
    assert!(tree.contains("ok"), "checked tree contains child:\n{tree}");
}
