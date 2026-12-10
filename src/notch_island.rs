//! Platform-independent Notch Island live-activity state and host seam.

#[cfg(test)]
pub(crate) mod fake;
pub(crate) mod geometry;
mod host;
#[cfg(target_os = "macos")]
mod macos;
mod state;
#[cfg(test)]
mod state_tests;

pub(crate) use host::*;
pub(crate) use state::*;

/// Returns the platform Notch Island host (no-op default on unsupported or unbacked targets).
pub(crate) fn platform_host(
    native_window: bool,
    events: async_channel::Sender<NotchIslandEvent>,
) -> Box<dyn NotchIslandHost> {
    #[cfg(target_os = "macos")]
    if native_window
        && !crate::settings::notch_island_disabled_by_env()
        && let Some(marker) = objc2::MainThreadMarker::new()
    {
        let _ = events;
        return Box::new(macos::MacNotchIslandHost::new(marker));
    }
    let _ = (native_window, events);
    Box::new(NoopNotchIslandHost)
}
