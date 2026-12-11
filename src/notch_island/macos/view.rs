//! CoreGraphics/AppKit NSView rendering Notch Island compact wings, floating pill, and peek banner.

use super::icons::MacIconCache;
use crate::notch_island::geometry::{
    DisplayStyle, IslandLayout, PeekLayout, format_peek_subtitle, hit_test_peek, peek_header_label,
};
use crate::notch_island::{GroupStatus, NotchIslandEvent, PeekItem};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained, runtime::AnyObject,
};
use objc2_app_kit::{
    NSBezierPath, NSColor, NSCompositingOperation, NSEvent, NSFont, NSFontAttributeName,
    NSFontWeightRegular, NSFontWeightSemibold, NSForegroundColorAttributeName, NSImage,
    NSLineBreakMode, NSMutableParagraphStyle, NSParagraphStyleAttributeName, NSResponder,
    NSStringDrawing, NSStringDrawingOptions, NSStringNSExtendedStringDrawing, NSView,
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
    top_status: Option<GroupStatus>,
    active_parent_count: usize,
    peek: PeekItem,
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
}

pub(super) struct NotchIslandViewIvars {
    state: RefCell<RenderState>,
    ram_icon: Option<Retained<NSImage>>,
    events: async_channel::Sender<NotchIslandEvent>,
    icon_cache: RefCell<MacIconCache>,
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

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let pt = self.convertPoint_fromView(event.locationInWindow(), None);
            let state = self.ivars().state.borrow();
            if let RenderState::Peeking(peeking) = &*state
                && hit_test_peek(&peeking.layout, pt.x, pt.y)
            {
                let _ = self.ivars().events.try_send(NotchIslandEvent::FocusAgent {
                    address: peeking.peek.address.clone(),
                });
            }
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty_rect: NSRect) {
            let state = self.ivars().state.borrow();
            match &*state {
                RenderState::Hidden => {}
                RenderState::Compact {
                    layout,
                    top_status,
                    active_parent_count,
                } => {
                    if *active_parent_count == 0 {
                        return;
                    }
                    draw_background(layout);
                    draw_left_wing(layout, *top_status, self.ivars().ram_icon.as_deref(), None);
                    draw_right_wing(layout, *active_parent_count);
                }
                RenderState::Peeking(peeking) => {
                    if peeking.active_parent_count == 0 {
                        return;
                    }
                    draw_background(&peeking.layout.island);
                    draw_left_wing(
                        &peeking.layout.island,
                        peeking.top_status.or(Some(GroupStatus::Blocked)),
                        self.ivars().ram_icon.as_deref(),
                        Some(peek_header_label(&peeking.peek)),
                    );
                    draw_right_wing(&peeking.layout.island, peeking.active_parent_count);
                    draw_peek_divider(&peeking.layout);
                    let mut cache = self.ivars().icon_cache.borrow_mut();
                    draw_peek_row(&peeking.layout, &peeking.peek, &mut cache);
                }
            }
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
            ram_icon: load_ram_icon(),
            events,
            icon_cache: RefCell::new(MacIconCache::new(svg_renderer)),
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
            *state = match layout {
                Some(layout) if active_parent_count > 0 => RenderState::Compact {
                    layout,
                    top_status,
                    active_parent_count,
                },
                _ => RenderState::Hidden,
            };
        }
        self.setNeedsDisplay(true);
    }

    pub(super) fn update_peek(
        &self,
        layout: PeekLayout,
        top_status: Option<GroupStatus>,
        active_parent_count: usize,
        peek: PeekItem,
    ) {
        {
            let mut state = self.ivars().state.borrow_mut();
            *state = if active_parent_count > 0 {
                RenderState::Peeking(Box::new(PeekingState {
                    layout,
                    top_status,
                    active_parent_count,
                    peek,
                }))
            } else {
                RenderState::Hidden
            };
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
    let x0 = layout.lower_rect.x + 12.0;
    let x1 = layout.lower_rect.max_x() - 12.0;
    if x1 <= x0 {
        return;
    }
    let y = layout.lower_rect.y + 0.25;
    let divider = NSBezierPath::bezierPath();
    divider.moveToPoint(NSPoint::new(x0, y));
    divider.lineToPoint(NSPoint::new(x1, y));
    divider.setLineWidth(0.5);
    NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.10).setStroke();
    divider.stroke();
}

fn draw_peek_row(layout: &PeekLayout, peek: &PeekItem, icon_cache: &mut MacIconCache) {
    let row = layout.peek_row_rect;
    let tile_x = row.x;
    let tile_y = row.y + (row.height - PEEK_TILE_SIZE) * 0.5;
    let tile_rect = NSRect::new(
        NSPoint::new(tile_x, tile_y),
        NSSize::new(PEEK_TILE_SIZE, PEEK_TILE_SIZE),
    );

    let cached_icon = icon_cache.get_or_load(peek.app.as_deref(), PEEK_BRAND_ICON_SIZE);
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
        PEEK_TILE_RADIUS,
        PEEK_TILE_RADIUS,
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
                tile_x + (PEEK_TILE_SIZE - PEEK_BRAND_ICON_SIZE) * 0.5,
                tile_y + (PEEK_TILE_SIZE - PEEK_BRAND_ICON_SIZE) * 0.5,
            ),
            NSSize::new(PEEK_BRAND_ICON_SIZE, PEEK_BRAND_ICON_SIZE),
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

    // Bottom-right 8x8 semantic blocked dot with 1.5pt #000000 cutout ring.
    let dot_x = tile_x + PEEK_TILE_SIZE - PEEK_CORNER_DOT_SIZE + 2.0;
    let dot_y = tile_y + PEEK_TILE_SIZE - PEEK_CORNER_DOT_SIZE + 2.0;
    let ring_size = PEEK_CORNER_DOT_SIZE + 2.0 * PEEK_CORNER_RING_PAD;
    let ring_rect = NSRect::new(
        NSPoint::new(dot_x - PEEK_CORNER_RING_PAD, dot_y - PEEK_CORNER_RING_PAD),
        NSSize::new(ring_size, ring_size),
    );
    NSColor::blackColor().setFill();
    NSBezierPath::bezierPathWithOvalInRect(ring_rect).fill();

    let dot_rect = NSRect::new(
        NSPoint::new(dot_x, dot_y),
        NSSize::new(PEEK_CORNER_DOT_SIZE, PEEK_CORNER_DOT_SIZE),
    );
    status_color(GroupStatus::Blocked).setFill();
    NSBezierPath::bezierPathWithOvalInRect(dot_rect).fill();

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

fn draw_truncated_line(
    text: &str,
    font: &NSFont,
    color: &NSColor,
    x: f64,
    y: f64,
    max_width: f64,
    band_height: f64,
) {
    let single_line = text.replace(['\r', '\n'], " ");
    let label = NSString::from_str(&single_line);
    let paragraph = NSMutableParagraphStyle::new();
    paragraph.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);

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
        let line_h = line_size.height.min(band_height).max(1.0);
        let draw_y = y + (band_height - line_h) * 0.5;
        let rect = NSRect::new(NSPoint::new(x, draw_y), NSSize::new(max_width, line_h));
        label.drawWithRect_options_attributes_context(
            rect,
            NSStringDrawingOptions::UsesLineFragmentOrigin
                | NSStringDrawingOptions::TruncatesLastVisibleLine,
            Some(&attrs),
            None,
        );
    }
}
