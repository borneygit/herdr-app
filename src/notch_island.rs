//! Platform-independent Notch Island live-activity state and host seam.

#[cfg(test)]
pub(crate) mod fake;
mod host;
mod state;
#[cfg(test)]
mod state_tests;

pub(crate) use host::*;
pub(crate) use state::*;

/// Returns the platform Notch Island host (no-op default on unsupported or unbacked targets).
pub(crate) fn platform_host(
    _events: async_channel::Sender<NotchIslandEvent>,
) -> Box<dyn NotchIslandHost> {
    Box::new(NoopNotchIslandHost)
}
