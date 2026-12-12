//! Platform-independent Notch Island live-activity state and host seam.

#[cfg(test)]
pub(crate) mod fake;
pub(crate) mod geometry;
mod host;
pub(crate) mod icons;
#[cfg(target_os = "macos")]
mod macos;
pub(crate) mod motion;
mod state;
#[cfg(test)]
mod state_tests;
pub(crate) mod title;

pub(crate) use host::*;
pub(crate) use state::*;

/// Returns the platform Notch Island host (no-op default on unsupported or unbacked targets).
pub(crate) fn platform_host(
    native_window: bool,
    events: async_channel::Sender<NotchIslandEvent>,
    svg_renderer: gpui::SvgRenderer,
) -> Box<dyn NotchIslandHost> {
    #[cfg(target_os = "macos")]
    if native_window
        && !crate::settings::notch_island_disabled_by_env()
        && let Some(marker) = objc2::MainThreadMarker::new()
    {
        return Box::new(macos::MacNotchIslandHost::new(marker, events, svg_renderer));
    }
    let _ = (native_window, events, svg_renderer);
    Box::new(NoopNotchIslandHost)
}

/// Activates the application and raises/deminiaturizes the main Herdr window on macOS.
pub(crate) fn raise_main_window(window: &gpui::Window) {
    #[cfg(target_os = "macos")]
    macos::raise_main_window(window);
    #[cfg(not(target_os = "macos"))]
    let _ = window;
}
