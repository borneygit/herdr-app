//! Platform-independent browser lifecycle; native hosts only report events.

mod args;
mod geometry;
mod host;
mod manager;
mod unsupported;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod manager_tests;

pub(crate) use host::*;
pub(crate) use manager::BrowserManager;

pub(crate) fn platform_host(_events: async_channel::Sender<BrowserEvent>) -> Box<dyn BrowserHost> {
    Box::new(unsupported::UnsupportedBrowserHost)
}
