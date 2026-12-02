//! Platform-independent browser lifecycle; native hosts only report events.

mod args;
mod geometry;
mod host;
#[cfg(target_os = "macos")]
mod macos;
mod manager;
mod policy;
mod unsupported;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod manager_tests;

pub(crate) use host::*;
pub(crate) use manager::BrowserManager;

pub(crate) fn platform_host(
    native_window: bool,
    events: async_channel::Sender<BrowserEvent>,
) -> Box<dyn BrowserHost> {
    #[cfg(target_os = "macos")]
    if native_window && let Some(marker) = objc2::MainThreadMarker::new() {
        return Box::new(macos::MacWkWebViewHost::new(events, marker));
    }
    let _ = events;
    Box::new(unsupported::UnsupportedBrowserHost)
}
