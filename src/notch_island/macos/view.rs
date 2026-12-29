//! AppKit rendering and pointer interactions for Notch Island.

use super::icons::MacIconCache;
use crate::notch_island::geometry::{
    DisplayStyle, ExpandedHit, ExpandedLayout, ExpandedRowKind, ExpandedRowLayout, IslandLayout,
    PeekLayout, Rect, expanded_header_action_label, format_child_overflow,
    format_expanded_left_header, format_expanded_right_summary, format_parent_subtitle,
    format_peek_subtitle, hit_test_compact, hit_test_expanded, hit_test_peek, peek_header_label,
    status_label,
};
use crate::notch_island::motion::{LowerContentMode, PresentationFrame};
use crate::notch_island::{AgentEntry, GroupStatus, NotchIslandEvent, ParentGroup, PeekItem};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained, runtime::AnyObject,
};
use objc2_app_kit::{
    NSBezierPath, NSColor, NSCompositingOperation, NSEvent, NSFont, NSFontAttributeName,
    NSFontWeightRegular, NSFontWeightSemibold, NSForegroundColorAttributeName, NSGraphicsContext,
    NSImage, NSLineBreakMode, NSMutableParagraphStyle, NSParagraphStyleAttributeName, NSResponder,
    NSStringDrawing, NSStringDrawingOptions, NSStringNSExtendedStringDrawing, NSTextAlignment,
    NSTrackingArea, NSTrackingAreaOptions, NSView,
};
use objc2_foundation::{
    NSAttributedStringKey, NSData, NSDictionary, NSObject, NSPoint, NSRect, NSSize, NSString,
};
use std::cell::RefCell;

const HERDR_RAM_ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/orbit-ui-icon-clean.png");
const BEZIER_KAPPA: f64 = 0.552_284_749_8;
const WING_ICON_SIZE: f64 = 18.0;
const WING_LEFT_PAD: f64 = 12.0;
const WING_ICON_DOT_GAP: f64 = 7.0;
const WING_DOT_SIZE: f64 = 6.0;
const WING_RIGHT_PAD: f64 = 13.0;
const WING_COUNT_FONT_SIZE: f64 = 13.0;
const PEEK_HEADER_LABEL_SIZE: f64 = 11.5;
const PEEK_TILE_SIZE: f64 = 28.0;
const PEEK_TILE_RADIUS: f64 = 7.0;
const PEEK_BRAND_ICON_SIZE: f64 = 18.0;
const PEEK_CORNER_DOT_SIZE: f64 = 8.0;
const PEEK_CORNER_RING_PAD: f64 = 1.5;
const PEEK_TITLE_FONT_SIZE: f64 = 13.0;
const PEEK_SUBTITLE_FONT_SIZE: f64 = 11.5;
const PEEK_CHEVRON_FONT_SIZE: f64 = 15.0;

struct PeekingState {
    layout: PeekLayout,
    active_parent_count: usize,
    peek: PeekItem,
}

struct ExpandedState {
    layout: ExpandedLayout,
    top_status: Option<GroupStatus>,
    active_parent_count: usize,
    groups: Vec<ParentGroup>,
}

#[derive(Default)]
enum RenderState {
    #[default]
    Hidden,
    Compact {
        layout: IslandLayout,
        top_status: Option<GroupStatus>,
        active_parent_count: usize,
    },
    Peeking(Box<PeekingState>),
    Expanded(Box<ExpandedState>),
}

impl RenderState {
    fn island(&self) -> Option<&IslandLayout> {
        match self {
            Self::Hidden => None,
            Self::Compact { layout, .. } => Some(layout),
            Self::Peeking(peeking) => Some(&peeking.layout.island),
            Self::Expanded(expanded) => Some(&expanded.layout.island),
        }
    }

    fn click_event(&self, point: NSPoint, hover: &HoverState) -> Option<NotchIslandEvent> {
        match self {
            Self::Compact { layout, .. } if hit_test_compact(layout, point.x, point.y) => {
                Some(NotchIslandEvent::ClickWings)
            }
            Self::Peeking(peeking) if hit_test_peek(&peeking.layout, point.x, point.y) => {
                Some(NotchIslandEvent::FocusAgent {
                    address: peeking.peek.address.clone(),
                })
            }
            Self::Expanded(expanded) => match hit_test_expanded(&expanded.layout, point.x, point.y)
            {
                ExpandedHit::Wings => Some(NotchIslandEvent::ClickWings),
                ExpandedHit::MarkAllDoneSeen => Some(NotchIslandEvent::MarkAllDoneSeen),
                ExpandedHit::FocusRow { address, .. } => {
                    Some(NotchIslandEvent::FocusAgent { address })
                }
                ExpandedHit::DismissDone { row_index, address }
                    if hover.hovered_row == Some(row_index)
                        && expanded.layout.rows[row_index].dismiss_rect.is_some() =>
                {
                    Some(NotchIslandEvent::DismissDone { address })
                }
                _ => None,
            },
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HoverState {
    pointer_in_body: bool,
    hovered_row: Option<usize>,
    hovered_dismiss: Option<usize>,
    hovered_mark_seen: bool,
}

impl HoverState {
    fn update(
        &mut self,
        state: &RenderState,
        point: Option<NSPoint>,
        allow_enter: bool,
    ) -> Option<NotchIslandEvent> {
        let was_inside = self.pointer_in_body;
        *self = Self::default();
        self.pointer_in_body = state
            .island()
            .zip(point)
            .is_some_and(|(island, point)| hit_test_compact(island, point.x, point.y));
        if let (RenderState::Expanded(expanded), Some(point)) = (state, point) {
            match hit_test_expanded(&expanded.layout, point.x, point.y) {
                ExpandedHit::DismissDone { row_index, .. } => {
                    self.hovered_row = Some(row_index);
                    self.hovered_dismiss = Some(row_index);
                }
                ExpandedHit::FocusRow { row_index, .. } => self.hovered_row = Some(row_index),
                ExpandedHit::MarkAllDoneSeen => self.hovered_mark_seen = true,
                _ => {}
            }
        }
        match (was_inside, self.pointer_in_body) {
            (false, true) if allow_enter => Some(NotchIslandEvent::HoverEnter),
            (true, false) => Some(NotchIslandEvent::HoverLeave),
            _ => None,
        }
    }
}

pub(super) struct NotchIslandViewIvars {
    state: RefCell<RenderState>,
    fading_out: RefCell<Option<RenderState>>,
    presentation: RefCell<Option<PresentationFrame>>,
    ram_icon: Option<Retained<NSImage>>,
    events: async_channel::Sender<NotchIslandEvent>,
    icon_cache: RefCell<MacIconCache>,
    hover: RefCell<HoverState>,
    tracking_area: RefCell<Option<Retained<NSTrackingArea>>>,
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

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            // SAFETY: AppKit invokes this on its main thread, and NSView implements this selector.
            unsafe { msg_send![super(self), updateTrackingAreas] }
            let mut tracking_area = self.ivars().tracking_area.borrow_mut();
            if tracking_area.is_some() {
                return;
            }
            let options = NSTrackingAreaOptions::MouseEnteredAndExited
                | NSTrackingAreaOptions::MouseMoved
                | NSTrackingAreaOptions::ActiveAlways
                | NSTrackingAreaOptions::InVisibleRect;
            // SAFETY: This NSView implements the requested tracking selectors and owns the area.
            let area = unsafe {
                NSTrackingArea::initWithRect_options_owner_userInfo(
                    NSTrackingArea::alloc(), self.bounds(), options, Some(self), None,
                )
            };
            self.addTrackingArea(&area);
            *tracking_area = Some(area);
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            self.update_pointer(self.current_local_pointer(), true);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, _event: &NSEvent) {
            self.update_pointer(self.current_local_pointer(), true);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.update_pointer(self.current_local_pointer(), false);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let point = self.to_target_point(self.convertPoint_fromView(event.locationInWindow(), None));
            let event = self.ivars().state.borrow().click_event(point, &self.ivars().hover.borrow());
            if let Some(event) = event {
                let _ = self.ivars().events.try_send(event);
            }
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty_rect: NSRect) {
            let state = self.ivars().state.borrow();
            let fading_out = self.ivars().fading_out.borrow();
            let pres = self.ivars().presentation.borrow().clone();
            let hover = self.ivars().hover.borrow();
            let mut cache = self.ivars().icon_cache.borrow_mut();
            let ram_icon = self.ivars().ram_icon.as_deref();

            let (anim_island, anim_origin_x, content_dx, wings_alpha, lower_alpha, lower_slide_y, lower_mode) =
                match &pres {
                    Some(p) => (
                        Some(p.island),
                        p.origin_x,
                        p.content_dx,
                        p.wings_alpha,
                        p.lower_alpha,
                        p.lower_slide_y,
                        p.lower_mode,
                    ),
                    None => {
                        let has_lower = matches!(
                            &*state,
                            RenderState::Peeking(_) | RenderState::Expanded(_)
                        );
                        (
                            None,
                            0.0,
                            0.0,
                            1.0,
                            if has_lower { 1.0 } else { 0.0 },
                            0.0,
                            if has_lower {
                                LowerContentMode::Visible
                            } else {
                                LowerContentMode::Hidden
                            },
                        )
                    }
                };

            let bg_island = anim_island.as_ref().or_else(|| state.island());
            let Some(bg_island) = bg_island else {
                return;
            };
            let bg_origin_x = if anim_island.is_some() { anim_origin_x } else { 0.0 };

            let clip_path = draw_background(bg_island, bg_origin_x);
            with_clipped_path(&clip_path, || {
                match &*state {
                    RenderState::Hidden => {
                        // During hide-into-notch animation, draw fading wings from `fading_out`.
                        match &*fading_out {
                            Some(RenderState::Compact {
                                top_status,
                                active_parent_count,
                                ..
                            }) => {
                                with_cg_alpha(wings_alpha, || {
                                    draw_left_wing(bg_island, *top_status, ram_icon, None);
                                    draw_right_wing(bg_island, *active_parent_count);
                                });
                            }
                            Some(RenderState::Peeking(peeking)) => {
                                with_cg_alpha(wings_alpha, || {
                                    draw_left_wing(
                                        bg_island,
                                        Some(peeking.peek.status),
                                        ram_icon,
                                        None,
                                    );
                                    draw_right_wing(bg_island, peeking.active_parent_count);
                                });
                            }
                            Some(RenderState::Expanded(expanded)) => {
                                with_cg_alpha(wings_alpha, || {
                                    draw_left_wing(bg_island, expanded.top_status, ram_icon, None);
                                    draw_right_wing(bg_island, expanded.active_parent_count);
                                });
                            }
                            _ => {}
                        }
                    }
                    RenderState::Compact {
                        top_status,
                        active_parent_count,
                        ..
                    } => {
                        if *active_parent_count == 0 {
                            return;
                        }
                        with_cg_alpha(wings_alpha, || {
                            draw_left_wing(bg_island, *top_status, ram_icon, None);
                            draw_right_wing(bg_island, *active_parent_count);
                        });
                    }
                    RenderState::Peeking(peeking) => {
                        if peeking.active_parent_count == 0 {
                            return;
                        }
                        with_cg_alpha(wings_alpha, || {
                            draw_left_wing(
                                bg_island,
                                Some(peeking.peek.status),
                                ram_icon,
                                None,
                            );
                            draw_right_wing(bg_island, peeking.active_parent_count);
                        });
                        if lower_alpha > 0.01 {
                            with_transparency_layer(lower_alpha, content_dx, lower_slide_y, || {
                                draw_left_wing(
                                    &local_island(&peeking.layout.island),
                                    Some(peeking.peek.status),
                                    None,
                                    Some(peek_header_label(&peeking.peek)),
                                );
                                draw_peek_divider(&peeking.layout);
                                draw_peek_row(&peeking.layout, &peeking.peek, &mut cache);
                            });
                        }
                    }
                    RenderState::Expanded(expanded) => {
                        let local_exp_island = local_island(&expanded.layout.island);
                        with_cg_alpha(wings_alpha, || {
                            draw_left_wing(bg_island, expanded.top_status, ram_icon, None);
                            if lower_alpha < 0.99 {
                                with_cg_alpha(1.0 - lower_alpha, || {
                                    draw_right_wing(bg_island, expanded.active_parent_count);
                                });
                            }
                        });
                        if lower_alpha > 0.01 {
                            with_transparency_layer(lower_alpha, content_dx, lower_slide_y, || {
                                draw_left_wing(
                                    &local_exp_island,
                                    expanded.top_status,
                                    None,
                                    Some(&format_expanded_left_header(
                                        expanded.active_parent_count,
                                    )),
                                );
                                draw_expanded_right_header(expanded, hover.hovered_mark_seen);
                                draw_expanded_lower(expanded, &hover, &mut cache);
                            });
                        }
                    }
                }

                // Rapid fade-out of the previous lower body during collapse.
                if matches!(lower_mode, LowerContentMode::FadingOut)
                    && lower_alpha > 0.01
                    && !matches!(&*state, RenderState::Peeking(_) | RenderState::Expanded(_))
                {
                    match &*fading_out {
                        Some(RenderState::Peeking(peeking)) => {
                            with_transparency_layer(
                                lower_alpha,
                                content_dx,
                                lower_slide_y,
                                || {
                                    draw_peek_divider(&peeking.layout);
                                    draw_peek_row(&peeking.layout, &peeking.peek, &mut cache);
                                },
                            );
                        }
                        Some(RenderState::Expanded(expanded)) => {
                            with_transparency_layer(
                                lower_alpha,
                                content_dx,
                                lower_slide_y,
                                || {
                                    draw_expanded_lower(expanded, &HoverState::default(), &mut cache);
                                },
                            );
                        }
                        _ => {}
                    }
                }
            });
        }
    }
);

impl NotchIslandView {
    pub(super) fn new(
        frame: NSRect,
        events: async_channel::Sender<NotchIslandEvent>,
        svg_renderer: gpui::SvgRenderer,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(NotchIslandViewIvars {
            state: RefCell::new(RenderState::Hidden),
            fading_out: RefCell::new(None),
            presentation: RefCell::new(None),
            ram_icon: load_ram_icon(),
            events,
            icon_cache: RefCell::new(MacIconCache::new(svg_renderer)),
            hover: RefCell::new(HoverState::default()),
            tracking_area: RefCell::new(None),
        });
        // SAFETY: MainThreadMarker guarantees main-thread AppKit view initialization.
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    pub(super) fn set_presentation(&self, frame: Option<PresentationFrame>) {
        let clear_fade = frame
            .as_ref()
            .is_none_or(|f| !matches!(f.lower_mode, LowerContentMode::FadingOut) && !f.wings_alpha.lt(&1.0));
        if clear_fade && matches!(&*self.ivars().state.borrow(), RenderState::Compact { .. }) {
            self.ivars().fading_out.replace(None);
        }
        self.ivars().presentation.replace(frame);
        self.setNeedsDisplay(true);
    }

    pub(super) fn clear_fading_out(&self) {
        self.ivars().fading_out.replace(None);
    }

    pub(super) fn update_compact(
        &self,
        layout: Option<IslandLayout>,
        top_status: Option<GroupStatus>,
        active_parent_count: usize,
        preserve_fading: bool,
    ) {
        {
            let mut state = self.ivars().state.borrow_mut();
            let next = match layout {
                Some(layout) if active_parent_count > 0 => RenderState::Compact {
                    layout,
                    top_status,
                    active_parent_count,
                },
                _ => RenderState::Hidden,
            };
            let prev = std::mem::replace(&mut *state, next);
            if preserve_fading && !matches!(prev, RenderState::Hidden) {
                self.ivars().fading_out.replace(Some(prev));
            } else if !preserve_fading {
                self.ivars().fading_out.replace(None);
            }
        }
        if layout.is_none() || active_parent_count == 0 {
            self.ivars().hover.replace(HoverState::default());
        }
        self.setNeedsDisplay(true);
    }

    pub(super) fn update_peek(
        &self,
        layout: PeekLayout,
        active_parent_count: usize,
        peek: PeekItem,
    ) {
        {
            let mut state = self.ivars().state.borrow_mut();
            *state = if active_parent_count > 0 {
                RenderState::Peeking(Box::new(PeekingState {
                    layout,
                    active_parent_count,
                    peek,
                }))
            } else {
                RenderState::Hidden
            };
        }
        self.ivars().fading_out.replace(None);
        self.setNeedsDisplay(true);
    }

    pub(super) fn update_expanded(
        &self,
        layout: ExpandedLayout,
        top_status: Option<GroupStatus>,
        active_parent_count: usize,
        groups: Vec<ParentGroup>,
    ) {
        self.ivars()
            .state
            .replace(RenderState::Expanded(Box::new(ExpandedState {
                layout,
                top_status,
                active_parent_count,
                groups,
            })));
        self.ivars().fading_out.replace(None);
        self.setNeedsDisplay(true);
    }

    fn to_target_point(&self, point: NSPoint) -> NSPoint {
        if let Some(pres) = &*self.ivars().presentation.borrow() {
            NSPoint::new(point.x - pres.content_dx, point.y)
        } else {
            point
        }
    }

    fn current_local_pointer(&self) -> Option<NSPoint> {
        let window = self.window()?;
        let point = window.convertPointFromScreen(NSEvent::mouseLocation());
        Some(self.to_target_point(self.convertPoint_fromView(point, None)))
    }

    pub(super) fn refresh_hover(&self) {
        self.update_pointer(self.current_local_pointer(), false);
    }

    fn update_pointer(&self, point: Option<NSPoint>, allow_enter: bool) {
        let state = self.ivars().state.borrow();
        let mut hover = self.ivars().hover.borrow_mut();
        let previous = *hover;
        let event = hover.update(&state, point, allow_enter);
        let changed = *hover != previous;
        drop(hover);
        drop(state);
        if changed {
            self.setNeedsDisplay(true);
        }
        if let Some(event) = event {
            let _ = self.ivars().events.try_send(event);
        }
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

fn local_island(layout: &IslandLayout) -> IslandLayout {
    let mut out = *layout;
    out.panel_frame.x = 0.0;
    out.panel_frame.y = 0.0;
    out
}

fn draw_background(layout: &IslandLayout, origin_x: f64) -> Retained<NSBezierPath> {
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
            path.moveToPoint(NSPoint::new(origin_x, 0.0));
            path.lineToPoint(NSPoint::new(origin_x + w, 0.0));
            path.curveToPoint_controlPoint1_controlPoint2(
                NSPoint::new(origin_x + w - s, s),
                NSPoint::new(origin_x + w - sk, 0.0),
                NSPoint::new(origin_x + w - s, s - sk),
            );
            path.lineToPoint(NSPoint::new(origin_x + w - s, h - r));
            path.curveToPoint_controlPoint1_controlPoint2(
                NSPoint::new(origin_x + w - s - r, h),
                NSPoint::new(origin_x + w - s, h - r + rk),
                NSPoint::new(origin_x + w - s - r + rk, h),
            );
            path.lineToPoint(NSPoint::new(origin_x + s + r, h));
            path.curveToPoint_controlPoint1_controlPoint2(
                NSPoint::new(origin_x + s, h - r),
                NSPoint::new(origin_x + s + r - rk, h),
                NSPoint::new(origin_x + s, h - r + rk),
            );
            path.lineToPoint(NSPoint::new(origin_x + s, s));
            path.curveToPoint_controlPoint1_controlPoint2(
                NSPoint::new(origin_x, 0.0),
                NSPoint::new(origin_x + s, s - sk),
                NSPoint::new(origin_x + sk, 0.0),
            );
            path.closePath();

            NSColor::blackColor().setFill();
            path.fill();
            path
        }
        DisplayStyle::FloatingPill { corner_radius } => {
            let rect = NSRect::new(
                NSPoint::new(origin_x + 0.5, 0.5),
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
            path
        }
    }
}

fn with_clipped_path(path: &NSBezierPath, draw: impl FnOnce()) {
    let Some(ctx) = NSGraphicsContext::currentContext() else {
        draw();
        return;
    };
    ctx.saveGraphicsState();
    path.addClip();
    draw();
    ctx.restoreGraphicsState();
}

#[repr(C)]
struct CGContext {
    _private: [u8; 0],
}

// SAFETY: CoreGraphics defines `CGContextRef` as a pointer to the opaque `struct CGContext`,
// whose Objective-C runtime encoding on Apple platforms is `^{CGContext=}`.
unsafe impl objc2::encode::RefEncode for CGContext {
    const ENCODING_REF: objc2::encode::Encoding =
        objc2::encode::Encoding::Pointer(&objc2::encode::Encoding::Struct("CGContext", &[]));
}

unsafe extern "C" {
    fn CGContextSaveGState(c: *mut CGContext);
    fn CGContextRestoreGState(c: *mut CGContext);
    fn CGContextSetAlpha(c: *mut CGContext, alpha: f64);
    fn CGContextBeginTransparencyLayer(c: *mut CGContext, auxiliary_info: *const std::ffi::c_void);
    fn CGContextEndTransparencyLayer(c: *mut CGContext);
    fn CGContextTranslateCTM(c: *mut CGContext, tx: f64, ty: f64);
}

fn current_cg_context() -> Option<*mut CGContext> {
    let ctx = NSGraphicsContext::currentContext()?;
    // SAFETY: `-[NSGraphicsContext CGContext]` returns a valid `CGContextRef` (`^{CGContext=}`)
    // while inside `drawRect:` or an active bitmap graphics context.
    let cg: *mut CGContext = unsafe { msg_send![&*ctx, CGContext] };
    (!cg.is_null()).then_some(cg)
}

fn with_cg_alpha(alpha: f64, draw: impl FnOnce()) {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha >= 0.999 {
        draw();
        return;
    }
    if alpha <= 0.005 {
        return;
    }
    let Some(cg) = current_cg_context() else {
        draw();
        return;
    };
    // SAFETY: `cg` is the live CoreGraphics context of the current AppKit `drawRect:`; save/restore
    // and transparency layer calls are strictly balanced around `draw()`.
    unsafe {
        CGContextSaveGState(cg);
        CGContextSetAlpha(cg, alpha);
        CGContextBeginTransparencyLayer(cg, std::ptr::null());
    }
    draw();
    // SAFETY: Matches `CGContextBeginTransparencyLayer` and `CGContextSaveGState` above.
    unsafe {
        CGContextEndTransparencyLayer(cg);
        CGContextRestoreGState(cg);
    }
}

fn with_transparency_layer(alpha: f64, tx: f64, ty: f64, draw: impl FnOnce()) {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.005 {
        return;
    }
    if alpha >= 0.999 && tx.abs() < 0.01 && ty.abs() < 0.01 {
        draw();
        return;
    }
    let Some(cg) = current_cg_context() else {
        draw();
        return;
    };
    let use_layer = alpha < 0.999;
    // SAFETY: `cg` is the live CoreGraphics context of the current AppKit `drawRect:`; save/restore
    // and optional transparency layer are strictly balanced around `draw()`.
    unsafe {
        CGContextSaveGState(cg);
        CGContextTranslateCTM(cg, tx, ty);
        if use_layer {
            CGContextSetAlpha(cg, alpha);
            CGContextBeginTransparencyLayer(cg, std::ptr::null());
        }
    }
    draw();
    // SAFETY: Matches the matching begin/save calls above.
    unsafe {
        if use_layer {
            CGContextEndTransparencyLayer(cg);
        }
        CGContextRestoreGState(cg);
    }
}

fn draw_left_wing(
    layout: &IslandLayout,
    top_status: Option<GroupStatus>,
    ram_icon: Option<&NSImage>,
    label: Option<&str>,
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

    let mut next_x = icon_x + WING_ICON_SIZE + WING_ICON_DOT_GAP;
    if let Some(status) = top_status
        && next_x + WING_DOT_SIZE <= wing.max_x()
    {
        let dot_y = wing.y + (wing.height - WING_DOT_SIZE) * 0.5;
        let dot_rect = NSRect::new(
            NSPoint::new(next_x, dot_y),
            NSSize::new(WING_DOT_SIZE, WING_DOT_SIZE),
        );
        let dot = NSBezierPath::bezierPathWithOvalInRect(dot_rect);
        status_color(status).setFill();
        dot.fill();
        next_x += WING_DOT_SIZE + 6.0;
    }

    if let Some(text) = label {
        let avail_w = wing.max_x() - next_x - 4.0;
        if avail_w > 4.0 {
            // SAFETY: `NSFontWeightSemibold` is an immutable AppKit extern static constant.
            let font = NSFont::systemFontOfSize_weight(PEEK_HEADER_LABEL_SIZE, unsafe {
                NSFontWeightSemibold
            });
            let color = NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.90);
            draw_truncated_line(text, &font, &color, next_x, wing.y, avail_w, wing.height);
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

fn draw_peek_divider(layout: &PeekLayout) {
    draw_divider(layout.lower_rect);
}

fn draw_divider(lower_rect: Rect) {
    let x0 = lower_rect.x + 12.0;
    let x1 = lower_rect.max_x() - 12.0;
    if x1 <= x0 {
        return;
    }
    let y = lower_rect.y + 0.25;
    let divider = NSBezierPath::bezierPath();
    divider.moveToPoint(NSPoint::new(x0, y));
    divider.lineToPoint(NSPoint::new(x1, y));
    divider.setLineWidth(0.5);
    NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.10).setStroke();
    divider.stroke();
}

#[derive(Clone, Copy)]
struct TileStyle {
    size: f64,
    radius: f64,
    icon_size: f64,
    dot_size: f64,
    ring_pad: f64,
}

const PARENT_TILE: TileStyle = TileStyle {
    size: PEEK_TILE_SIZE,
    radius: PEEK_TILE_RADIUS,
    icon_size: PEEK_BRAND_ICON_SIZE,
    dot_size: PEEK_CORNER_DOT_SIZE,
    ring_pad: PEEK_CORNER_RING_PAD,
};
const CHILD_TILE: TileStyle = TileStyle {
    size: 20.0,
    radius: 5.0,
    icon_size: 13.0,
    dot_size: 6.5,
    ring_pad: 1.0,
};

fn draw_agent_tile(
    tile_x: f64,
    tile_y: f64,
    app: Option<&str>,
    dot_color: &NSColor,
    style: TileStyle,
    icon_cache: &mut MacIconCache,
) {
    let tile_rect = NSRect::new(
        NSPoint::new(tile_x, tile_y),
        NSSize::new(style.size, style.size),
    );

    let cached_icon = icon_cache.get_or_load(app, style.icon_size);
    let tile_rgb = cached_icon.map_or(
        [
            0x1c as f64 / 255.0,
            0x1d as f64 / 255.0,
            0x21 as f64 / 255.0,
        ],
        |c| c.tile_rgb,
    );
    let tile_path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
        tile_rect,
        style.radius,
        style.radius,
    );
    NSColor::colorWithSRGBRed_green_blue_alpha(tile_rgb[0], tile_rgb[1], tile_rgb[2], 1.0)
        .setFill();
    tile_path.fill();
    tile_path.setLineWidth(0.5);
    NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.12).setStroke();
    tile_path.stroke();

    if let Some(cached) = cached_icon {
        let icon_rect = NSRect::new(
            NSPoint::new(
                tile_x + (style.size - style.icon_size) * 0.5,
                tile_y + (style.size - style.icon_size) * 0.5,
            ),
            NSSize::new(style.icon_size, style.icon_size),
        );
        // SAFETY: Called inside NSView::drawRect: on the main thread with a cached NSImage
        // owned by `icon_cache`; `respect_context_is_flipped = true` keeps upright orientation.
        unsafe {
            cached
                .image
                .drawInRect_fromRect_operation_fraction_respectFlipped_hints(
                    icon_rect,
                    NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
                    NSCompositingOperation::SourceOver,
                    1.0,
                    true,
                    None,
                );
        }
    }

    let dot_x = tile_x + style.size - style.dot_size + 2.0;
    let dot_y = tile_y + style.size - style.dot_size + 2.0;
    let ring_size = style.dot_size + 2.0 * style.ring_pad;
    let ring_rect = NSRect::new(
        NSPoint::new(dot_x - style.ring_pad, dot_y - style.ring_pad),
        NSSize::new(ring_size, ring_size),
    );
    NSColor::blackColor().setFill();
    NSBezierPath::bezierPathWithOvalInRect(ring_rect).fill();

    let dot_rect = NSRect::new(
        NSPoint::new(dot_x, dot_y),
        NSSize::new(style.dot_size, style.dot_size),
    );
    dot_color.setFill();
    NSBezierPath::bezierPathWithOvalInRect(dot_rect).fill();
}

fn draw_peek_row(layout: &PeekLayout, peek: &PeekItem, icon_cache: &mut MacIconCache) {
    let row = layout.peek_row_rect;
    let tile_x = row.x;
    let tile_y = row.y + (row.height - PEEK_TILE_SIZE) * 0.5;
    draw_agent_tile(
        tile_x,
        tile_y,
        peek.app.as_deref(),
        &status_color(peek.status),
        PARENT_TILE,
        icon_cache,
    );

    // Right chevron ›.
    let chevron_str = NSString::from_str("›");
    // SAFETY: `NSFontWeightRegular`, `NSFontAttributeName`, and `NSForegroundColorAttributeName`
    // are immutable AppKit constants; attributes dictionary matches NSStringDrawing contract.
    let chev_x = unsafe {
        let font = NSFont::systemFontOfSize_weight(PEEK_CHEVRON_FONT_SIZE, NSFontWeightRegular);
        let color = NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.52);
        let keys: [&NSAttributedStringKey; 2] =
            [NSFontAttributeName, NSForegroundColorAttributeName];
        let values: [&AnyObject; 2] = [&*font, &*color];
        let attrs = NSDictionary::from_slices(&keys, &values);
        let size = chevron_str.sizeWithAttributes(Some(&attrs));
        let x = row.max_x() - size.width;
        let y = row.y + (row.height - size.height) * 0.5 - 1.0;
        chevron_str.drawAtPoint_withAttributes(NSPoint::new(x, y), Some(&attrs));
        x
    };

    // Middle two-line text block (explicitly no progress bar).
    let text_x = tile_x + PEEK_TILE_SIZE + 10.0;
    let text_w = (chev_x - 8.0 - text_x).max(0.0);
    if text_w > 4.0 {
        // SAFETY: `NSFontWeightSemibold` and `NSFontWeightRegular` are immutable AppKit extern static constants.
        let (title_font, subtitle_font) = unsafe {
            (
                NSFont::systemFontOfSize_weight(PEEK_TITLE_FONT_SIZE, NSFontWeightSemibold),
                NSFont::systemFontOfSize_weight(PEEK_SUBTITLE_FONT_SIZE, NSFontWeightRegular),
            )
        };
        let title_color = NSColor::whiteColor();
        let subtitle_color = NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.68);
        let subtitle = format_peek_subtitle(peek);

        let title_h = 17.0;
        let subtitle_h = 15.0;
        let line_gap = 2.0;
        let block_y = row.y + (row.height - (title_h + line_gap + subtitle_h)) * 0.5;
        draw_truncated_line(
            &peek.name,
            &title_font,
            &title_color,
            text_x,
            block_y,
            text_w,
            title_h,
        );
        draw_truncated_line(
            &subtitle,
            &subtitle_font,
            &subtitle_color,
            text_x,
            block_y + title_h + line_gap,
            text_w,
            subtitle_h,
        );
    }
}

fn draw_expanded_lower(
    expanded: &ExpandedState,
    hover: &HoverState,
    icon_cache: &mut MacIconCache,
) {
    let layout = &expanded.layout;
    draw_divider(layout.lower_rect);
    let branches = NSBezierPath::bezierPath();
    for branch in &layout.branch_guides {
        branches.moveToPoint(NSPoint::new(branch.x, branch.y_start));
        branches.lineToPoint(NSPoint::new(branch.x, branch.y_end));
    }
    branches.setLineWidth(1.0);
    white_with_alpha(0.16).setStroke();
    branches.stroke();

    for (index, row) in layout.rows.iter().enumerate() {
        let (entry, subtitle) = match row.kind {
            ExpandedRowKind::Parent { group_index } => {
                let group = &expanded.groups[group_index];
                (&group.parent, format_parent_subtitle(group))
            }
            ExpandedRowKind::Child {
                group_index,
                child_index,
            } => (&expanded.groups[group_index].children[child_index], None),
            ExpandedRowKind::ChildOverflow { hidden_count, .. } => {
                let rect = row.rect;
                draw_truncated_line(
                    &format_child_overflow(hidden_count),
                    &NSFont::systemFontOfSize(11.5),
                    &white_with_alpha(0.54),
                    rect.x + 8.0,
                    rect.y,
                    rect.width - 16.0,
                    rect.height,
                );
                continue;
            }
        };
        draw_expanded_agent_row(row, entry, subtitle.as_deref(), index, hover, icon_cache);
    }
}

fn draw_expanded_right_header(expanded: &ExpandedState, hovered: bool) {
    let layout = &expanded.layout;
    let font = NSFont::systemFontOfSize(11.5);
    if let Some(rect) = layout.header_action_rect {
        fill_rounded(rect, rect.height * 0.5, if hovered { 0.20 } else { 0.10 });
        draw_aligned_line(
            expanded_header_action_label(),
            &font,
            &white_with_alpha(0.90),
            rect,
            NSTextAlignment::Center,
        );
    } else {
        let mut rect = layout.island.right_wing_rect;
        rect.width -= WING_RIGHT_PAD;
        draw_aligned_line(
            &format_expanded_right_summary(&expanded.groups),
            &font,
            &white_with_alpha(0.60),
            rect,
            NSTextAlignment::Right,
        );
    }
}

fn draw_expanded_agent_row(
    row: &ExpandedRowLayout,
    entry: &AgentEntry,
    subtitle: Option<&str>,
    index: usize,
    hover: &HoverState,
    icon_cache: &mut MacIconCache,
) {
    let rect = row.rect;
    let is_parent = matches!(row.kind, ExpandedRowKind::Parent { .. });
    let hovered = hover.hovered_row == Some(index);
    if hovered {
        fill_rounded(rect, if is_parent { 10.0 } else { 8.0 }, 0.09);
    }
    let semantic_color = entry
        .status
        .group_status()
        .map_or_else(|| white_with_alpha(0.60), status_color);
    let tile = if is_parent { PARENT_TILE } else { CHILD_TILE };
    let tile_x = rect.x + 8.0;
    if tile_x + tile.size <= rect.max_x() {
        draw_agent_tile(
            tile_x,
            rect.y + (rect.height - tile.size) * 0.5,
            entry.app.as_deref(),
            &semantic_color,
            tile,
            icon_cache,
        );
    }
    let mut status_right = rect.max_x() - 8.0;
    if hovered && let Some(dismiss) = row.dismiss_rect {
        fill_rounded(
            dismiss,
            dismiss.height * 0.5,
            if hover.hovered_dismiss == Some(index) {
                0.20
            } else {
                0.09
            },
        );
        draw_aligned_line(
            "×",
            &NSFont::systemFontOfSize(15.0),
            &NSColor::whiteColor(),
            dismiss,
            NSTextAlignment::Center,
        );
        status_right = dismiss.x - 6.0;
    }
    let title_x = tile_x + tile.size + 10.0;
    let status_width = (status_right - title_x).clamp(0.0, 52.0);
    let status_rect = Rect::new(
        status_right - status_width,
        rect.y,
        status_width,
        rect.height,
    );
    draw_aligned_line(
        status_label(entry.status),
        &NSFont::systemFontOfSize(11.5),
        &semantic_color,
        status_rect,
        NSTextAlignment::Right,
    );
    let text_width = status_rect.x - 8.0 - title_x;
    // SAFETY: `NSFontWeightSemibold` is an immutable AppKit extern constant.
    let title_font = NSFont::systemFontOfSize_weight(if is_parent { 13.0 } else { 12.0 }, unsafe {
        NSFontWeightSemibold
    });
    let (title_y, title_height) = if let Some(subtitle) = subtitle {
        let title_y = rect.y + (rect.height - 34.0) * 0.5;
        draw_truncated_line(
            subtitle,
            &NSFont::systemFontOfSize(11.5),
            &white_with_alpha(0.62),
            title_x,
            title_y + 19.0,
            text_width,
            15.0,
        );
        (title_y, 17.0)
    } else {
        (rect.y, rect.height)
    };
    draw_truncated_line(
        &entry.name,
        &title_font,
        &NSColor::whiteColor(),
        title_x,
        title_y,
        text_width,
        title_height,
    );
}

fn white_with_alpha(alpha: f64) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, alpha)
}

fn fill_rounded(rect: Rect, radius: f64, alpha: f64) {
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return;
    }
    let radius = radius.min(rect.width * 0.5).min(rect.height * 0.5);
    white_with_alpha(alpha).setFill();
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
        super::to_ns_rect(rect),
        radius,
        radius,
    )
    .fill();
}

fn draw_truncated_line(
    text: &str,
    font: &NSFont,
    color: &NSColor,
    x: f64,
    y: f64,
    max_width: f64,
    band_height: f64,
) {
    draw_aligned_line(
        text,
        font,
        color,
        Rect::new(x, y, max_width, band_height),
        NSTextAlignment::Left,
    );
}

fn draw_aligned_line(
    text: &str,
    font: &NSFont,
    color: &NSColor,
    band: Rect,
    alignment: NSTextAlignment,
) {
    if text.is_empty() || band.width <= 0.0 || band.height <= 0.0 {
        return;
    }
    let single_line = text.replace(['\r', '\n'], " ");
    let label = NSString::from_str(&single_line);
    let paragraph = NSMutableParagraphStyle::new();
    paragraph.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    paragraph.setAlignment(alignment);

    // SAFETY: `NSFontAttributeName`, `NSForegroundColorAttributeName`, and
    // `NSParagraphStyleAttributeName` are immutable AppKit constants, and the values
    // match the expected `NSFont`, `NSColor`, and `NSParagraphStyle` types.
    unsafe {
        let keys: [&NSAttributedStringKey; 3] = [
            NSFontAttributeName,
            NSForegroundColorAttributeName,
            NSParagraphStyleAttributeName,
        ];
        let values: [&AnyObject; 3] = [font, color, &*paragraph];
        let attrs = NSDictionary::from_slices(&keys, &values);
        let line_size = label.sizeWithAttributes(Some(&attrs));
        let line_h = line_size.height.min(band.height).max(1.0);
        let draw_y = band.y + (band.height - line_h) * 0.5;
        let rect = NSRect::new(
            NSPoint::new(band.x, draw_y),
            NSSize::new(band.width, line_h),
        );
        label.drawWithRect_options_attributes_context(
            rect,
            NSStringDrawingOptions::UsesLineFragmentOrigin
                | NSStringDrawingOptions::TruncatesLastVisibleLine,
            Some(&attrs),
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch_island::geometry::{Rect, ScreenMetrics, compute_compact_layout};

    #[test]
    fn notch_island_pointer_refresh_does_not_reenter_after_a_resize() {
        let layout = compute_compact_layout(&ScreenMetrics {
            frame: Rect::new(0.0, 0.0, 1512.0, 982.0),
            safe_area_top: 32.0,
            aux_top_left: Rect::new(0.0, 950.0, 663.0, 32.0),
            aux_top_right: Rect::new(848.0, 950.0, 664.0, 32.0),
            is_main: true,
        });
        let state = RenderState::Compact {
            layout,
            top_status: None,
            active_parent_count: 1,
        };
        let inside = Some(NSPoint::new(layout.left_wing_rect.x + 2.0, 8.0));
        let outside = Some(NSPoint::new(2.0, 8.0));
        let mut hover = HoverState::default();
        assert_eq!(
            hover.update(&state, inside, true),
            Some(NotchIslandEvent::HoverEnter)
        );
        assert_eq!(hover.update(&state, inside, false), None);
        assert_eq!(hover.update(&state, inside, true), None);
        assert_eq!(
            hover.update(&state, outside, true),
            Some(NotchIslandEvent::HoverLeave)
        );
        assert_eq!(hover.update(&state, outside, true), None);
        assert_eq!(hover.update(&state, inside, false), None);
        assert_eq!(hover.update(&state, inside, true), None);
    }

    #[test]
    fn notch_island_drawer_clicks_only_dismiss_a_revealed_control() {
        use crate::notch_island::geometry::compute_expanded_layout;
        use crate::notch_island::{AgentEntry, AgentStatus, ParentGroup};
        let screen = ScreenMetrics {
            frame: Rect::new(0.0, 0.0, 800.0, 600.0),
            safe_area_top: 0.0,
            aux_top_left: Rect::new(0.0, 0.0, 0.0, 0.0),
            aux_top_right: Rect::new(0.0, 0.0, 0.0, 0.0),
            is_main: true,
        };
        let groups = vec![
            ParentGroup::from_parts(
                AgentEntry {
                    address: "done-parent".into(),
                    parent_address: None,
                    app: Some("codex".into()),
                    name: "Fix tests".into(),
                    space_name: "Herdr".into(),
                    tab_name: "Core".into(),
                    tab_named: true,
                    many_in_space: false,
                    status: AgentStatus::Done,
                    seq: 1,
                },
                Vec::new(),
            )
            .unwrap(),
        ];
        let layout = compute_expanded_layout(&screen, &groups);
        let point_in = |rect: Rect| NSPoint::new(rect.center_x(), rect.y + rect.height * 0.5);
        let dismiss = point_in(layout.rows[0].dismiss_rect.unwrap());
        let focus = point_in(layout.rows[0].rect);
        let mark_seen = point_in(layout.header_action_rect.unwrap());
        let wings = point_in(layout.island.left_wing_rect);
        let state = RenderState::Expanded(Box::new(ExpandedState {
            layout,
            groups,
            top_status: Some(GroupStatus::Done),
            active_parent_count: 1,
        }));
        let mut hover = HoverState::default();
        assert_eq!(
            state.click_event(wings, &hover),
            Some(NotchIslandEvent::ClickWings)
        );
        assert_eq!(
            state.click_event(mark_seen, &hover),
            Some(NotchIslandEvent::MarkAllDoneSeen)
        );
        assert_eq!(state.click_event(dismiss, &hover), None);
        assert_eq!(
            state.click_event(focus, &hover),
            Some(NotchIslandEvent::FocusAgent {
                address: "done-parent".into()
            })
        );
        hover.update(&state, Some(dismiss), true);
        assert_eq!(hover.hovered_dismiss, Some(0));
        assert_eq!(
            state.click_event(dismiss, &hover),
            Some(NotchIslandEvent::DismissDone {
                address: "done-parent".into()
            })
        );
        hover.update(&RenderState::Hidden, None, false);
        assert_eq!(hover, HoverState::default());
    }

    #[test]
    fn current_cg_context_matches_objc_cgcontext_encoding() {
        use objc2_app_kit::{NSBitmapImageRep, NSCalibratedRGBColorSpace};

        // SAFETY: Passing `null_mut()` for `planes` instructs AppKit to allocate and own the
        // 4x4 RGBA backing buffer; `NSCalibratedRGBColorSpace` is a valid AppKit constant.
        let rep = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                std::ptr::null_mut(),
                4,
                4,
                8,
                4,
                true,
                false,
                NSCalibratedRGBColorSpace,
                16,
                32,
            )
        }
        .expect("bitmap image rep");
        let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)
            .expect("graphics context for bitmap rep");

        struct RestoreContext(Option<Retained<NSGraphicsContext>>);
        impl Drop for RestoreContext {
            fn drop(&mut self) {
                NSGraphicsContext::setCurrentContext(self.0.as_deref());
            }
        }
        let _restore = RestoreContext(NSGraphicsContext::currentContext());
        NSGraphicsContext::setCurrentContext(Some(&ctx));

        assert!(current_cg_context().is_some());
    }
}
