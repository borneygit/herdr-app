//! Host contract for Notch Island: UI-thread snapshots out, queued user events in.

use super::NotchIslandSnapshot;

/// User interactions and dismissal actions emitted by a native Notch Island host.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))] // Constructed by macOS host in #24-#26.
pub(crate) enum NotchIslandEvent {
    HoverEnter,
    HoverLeave,
    ClickWings,
    ClickOutside,
    Escape,
    FocusAgent { address: String },
    DismissDone { address: String },
    MarkAllDoneSeen,
}

/// Platform UI boundary for Notch Island; implementations run only on the UI thread.
pub(crate) trait NotchIslandHost {
    fn publish(&mut self, snapshot: &NotchIslandSnapshot);
    fn shutdown(&mut self);
}

/// Zero-cost no-op host used on non-macOS platforms and when native surface is disabled.
pub(crate) struct NoopNotchIslandHost;

impl NotchIslandHost for NoopNotchIslandHost {
    fn publish(&mut self, _snapshot: &NotchIslandSnapshot) {}

    fn shutdown(&mut self) {}
}
