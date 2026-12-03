//! Pure frame geometry and browser visibility decisions.

use super::{BrowserInsets, BrowserRect, HiddenReason};

/// Applies non-negative browser chrome insets to a measured slot rectangle.
/// A rectangle with no remaining area is hidden for this frame.
pub(crate) fn content_rect(rect: BrowserRect, insets: BrowserInsets) -> Option<BrowserRect> {
    let width = rect.width - insets.left - insets.right;
    let height = rect.height - insets.top - insets.bottom;
    (width > 0.0 && height > 0.0).then_some(BrowserRect {
        x: rect.x + insets.left,
        y: rect.y + insets.top,
        width,
        height,
    })
}

/// Chooses the public visibility reason in its documented priority order.
pub(crate) fn hidden_reason(
    window_visible: bool,
    overlay_visible: bool,
    instance_hidden: bool,
    slot_painted: bool,
    content_visible: bool,
) -> Option<HiddenReason> {
    if !window_visible {
        Some(HiddenReason::WindowHidden)
    } else if overlay_visible {
        Some(HiddenReason::Overlay)
    } else if instance_hidden {
        Some(HiddenReason::Hidden)
    } else if !slot_painted || !content_visible {
        Some(HiddenReason::SlotHidden)
    } else {
        None
    }
}
