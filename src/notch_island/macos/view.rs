//! CoreGraphics/AppKit NSView rendering Notch Island compact wings and floating pill.

use crate::notch_island::GroupStatus;
use crate::notch_island::geometry::{DisplayStyle, IslandLayout};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained, runtime::AnyObject,
};
use objc2_app_kit::{
    NSBezierPath, NSColor, NSCompositingOperation, NSFont, NSFontAttributeName,
    NSFontWeightSemibold, NSForegroundColorAttributeName, NSImage, NSResponder, NSStringDrawing,
    NSView,
};
use objc2_foundation::{
    NSAttributedStringKey, NSData, NSDictionary, NSObject, NSPoint, NSRect, NSSize, NSString,
};
use std::cell::RefCell;

const HERDR_RAM_ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/herdr-ui-icon-clean.png");
const BEZIER_KAPPA: f64 = 0.552_284_749_8;
const WING_ICON_SIZE: f64 = 18.0;
const WING_LEFT_PAD: f64 = 12.0;
const WING_ICON_DOT_GAP: f64 = 7.0;
const WING_DOT_SIZE: f64 = 6.0;
const WING_RIGHT_PAD: f64 = 13.0;
const WING_COUNT_FONT_SIZE: f64 = 13.0;

#[derive(Default)]
struct CompactRenderState {
    layout: Option<IslandLayout>,
    top_status: Option<GroupStatus>,
    active_parent_count: usize,
}

pub(super) struct NotchIslandViewIvars {
    state: RefCell<CompactRenderState>,
    ram_icon: Option<Retained<NSImage>>,
}

define_class!(
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = NotchIslandViewIvars]
    pub(super) struct NotchIslandView;

    impl NotchIslandView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty_rect: NSRect) {
            let state = self.ivars().state.borrow();
            let Some(layout) = state.layout else {
                return;
            };
            if state.active_parent_count == 0 {
                return;
            }
            draw_background(&layout);
            draw_left_wing(&layout, state.top_status, self.ivars().ram_icon.as_deref());
            draw_right_wing(&layout, state.active_parent_count);
        }
    }
);

impl NotchIslandView {
    pub(super) fn new(frame: NSRect, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(NotchIslandViewIvars {
            state: RefCell::new(CompactRenderState::default()),
            ram_icon: load_ram_icon(),
        });
        // SAFETY: MainThreadMarker guarantees main-thread AppKit view initialization.
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    pub(super) fn update_compact(
        &self,
        layout: Option<IslandLayout>,
        top_status: Option<GroupStatus>,
        active_parent_count: usize,
    ) {
        {
            let mut state = self.ivars().state.borrow_mut();
            state.layout = layout;
            state.top_status = top_status;
            state.active_parent_count = active_parent_count;
        }
        self.setNeedsDisplay(true);
    }
}

fn load_ram_icon() -> Option<Retained<NSImage>> {
    let data = NSData::with_bytes(HERDR_RAM_ICON_PNG);
    NSImage::initWithData(NSImage::alloc(), &data)
}

fn status_color(status: GroupStatus) -> Retained<NSColor> {
    match status {
        GroupStatus::Blocked => {
            NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 69.0 / 255.0, 58.0 / 255.0, 1.0)
        }
        GroupStatus::Done => NSColor::colorWithSRGBRed_green_blue_alpha(
            48.0 / 255.0,
            209.0 / 255.0,
            88.0 / 255.0,
            1.0,
        ),
        GroupStatus::Working => {
            NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 159.0 / 255.0, 10.0 / 255.0, 1.0)
        }
    }
}

fn draw_background(layout: &IslandLayout) {
    let w = layout.panel_frame.width;
    let h = layout.panel_frame.height;
    match layout.style {
        DisplayStyle::Notched {
            shoulder_radius,
            bottom_radius,
            ..
        } => {
            let s = shoulder_radius.min(w * 0.5).min(h);
            let r = bottom_radius
                .min((h - s).max(0.0))
                .min((layout.body_rect.width * 0.5).max(0.0));
            let sk = s * BEZIER_KAPPA;
            let rk = r * BEZIER_KAPPA;

            let path = NSBezierPath::bezierPath();
            path.moveToPoint(NSPoint::new(0.0, 0.0));
            path.lineToPoint(NSPoint::new(w, 0.0));
            path.curveToPoint_controlPoint1_controlPoint2(
                NSPoint::new(w - s, s),
                NSPoint::new(w - sk, 0.0),
                NSPoint::new(w - s, s - sk),
            );
            path.lineToPoint(NSPoint::new(w - s, h - r));
            path.curveToPoint_controlPoint1_controlPoint2(
                NSPoint::new(w - s - r, h),
                NSPoint::new(w - s, h - r + rk),
                NSPoint::new(w - s - r + rk, h),
            );
            path.lineToPoint(NSPoint::new(s + r, h));
            path.curveToPoint_controlPoint1_controlPoint2(
                NSPoint::new(s, h - r),
                NSPoint::new(s + r - rk, h),
                NSPoint::new(s, h - r + rk),
            );
            path.lineToPoint(NSPoint::new(s, s));
            path.curveToPoint_controlPoint1_controlPoint2(
                NSPoint::new(0.0, 0.0),
                NSPoint::new(s, s - sk),
                NSPoint::new(sk, 0.0),
            );
            path.closePath();

            NSColor::blackColor().setFill();
            path.fill();
        }
        DisplayStyle::FloatingPill { corner_radius } => {
            let rect = NSRect::new(
                NSPoint::new(0.5, 0.5),
                NSSize::new((w - 1.0).max(0.0), (h - 1.0).max(0.0)),
            );
            let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                rect,
                corner_radius,
                corner_radius,
            );
            NSColor::blackColor().setFill();
            path.fill();

            path.setLineWidth(0.5);
            let border = NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.14);
            border.setStroke();
            path.stroke();
        }
    }
}

fn draw_left_wing(
    layout: &IslandLayout,
    top_status: Option<GroupStatus>,
    ram_icon: Option<&NSImage>,
) {
    let wing = layout.left_wing_rect;
    let icon_x = wing.x + WING_LEFT_PAD;
    let icon_y = wing.y + (wing.height - WING_ICON_SIZE) * 0.5;
    if icon_x + WING_ICON_SIZE <= wing.max_x()
        && let Some(icon) = ram_icon
    {
        let icon_rect = NSRect::new(
            NSPoint::new(icon_x, icon_y),
            NSSize::new(WING_ICON_SIZE, WING_ICON_SIZE),
        );
        // SAFETY: Called inside NSView::drawRect: on the main thread with a valid NSImage
        // and no hints dictionary; `respect_context_is_flipped = true` keeps upright orientation.
        unsafe {
            icon.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
                icon_rect,
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
                NSCompositingOperation::SourceOver,
                1.0,
                true,
                None,
            );
        }
    }

    if let Some(status) = top_status {
        let dot_x = icon_x + WING_ICON_SIZE + WING_ICON_DOT_GAP;
        if dot_x + WING_DOT_SIZE <= wing.max_x() {
            let dot_y = wing.y + (wing.height - WING_DOT_SIZE) * 0.5;
            let dot_rect = NSRect::new(
                NSPoint::new(dot_x, dot_y),
                NSSize::new(WING_DOT_SIZE, WING_DOT_SIZE),
            );
            let dot = NSBezierPath::bezierPathWithOvalInRect(dot_rect);
            status_color(status).setFill();
            dot.fill();
        }
    }
}

fn draw_right_wing(layout: &IslandLayout, active_parent_count: usize) {
    let wing = layout.right_wing_rect;
    let label = NSString::from_str(&active_parent_count.to_string());
    // SAFETY: `NSFontWeightSemibold`, `NSFontAttributeName`, and `NSForegroundColorAttributeName`
    // are immutable AppKit extern constants; `NSDictionary` keys/values match NSStringDrawing contract.
    unsafe {
        let font = NSFont::monospacedDigitSystemFontOfSize_weight(
            WING_COUNT_FONT_SIZE,
            NSFontWeightSemibold,
        );
        let color = NSColor::whiteColor();
        let keys: [&NSAttributedStringKey; 2] =
            [NSFontAttributeName, NSForegroundColorAttributeName];
        let values: [&AnyObject; 2] = [&*font, &*color];
        let attrs = NSDictionary::from_slices(&keys, &values);
        let size = label.sizeWithAttributes(Some(&attrs));
        let text_x = (wing.max_x() - WING_RIGHT_PAD - size.width).max(wing.x + 4.0);
        let text_y = wing.y + (wing.height - size.height) * 0.5;
        label.drawAtPoint_withAttributes(NSPoint::new(text_x, text_y), Some(&attrs));
    }
}
