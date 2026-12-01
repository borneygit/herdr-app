//! Default host until a native implementation is installed for this platform.

use super::{host_platform, BrowserCapabilities, BrowserHost, BrowserRect};

pub(super) struct UnsupportedBrowserHost;

impl UnsupportedBrowserHost {
    fn unavailable(&self) -> Result<(), String> {
        Err(format!(
            "browser is not supported on {}",
            host_platform()
        ))
    }
}

impl BrowserHost for UnsupportedBrowserHost {
    fn capabilities(&self) -> BrowserCapabilities {
        BrowserCapabilities {
            supported: false,
            platform: host_platform(),
            reason: self.unavailable().err(),
        }
    }

    fn create(&mut self, _id: &str, _generation: u64, _url: &str) -> Result<(), String> {
        self.unavailable()
    }
    fn destroy(&mut self, _id: &str) -> Result<(), String> {
        self.unavailable()
    }
    fn navigate(&mut self, _id: &str, _url: &str) -> Result<(), String> {
        self.unavailable()
    }
    fn back(&mut self, _id: &str) -> Result<(), String> {
        self.unavailable()
    }
    fn forward(&mut self, _id: &str) -> Result<(), String> {
        self.unavailable()
    }
    fn reload(&mut self, _id: &str) -> Result<(), String> {
        self.unavailable()
    }
    fn stop(&mut self, _id: &str) -> Result<(), String> {
        self.unavailable()
    }
    fn sync_frame(&mut self, _id: &str, _rect: BrowserRect, _visible: bool) -> Result<(), String> {
        self.unavailable()
    }
    fn focus(&mut self, _id: &str) -> Result<(), String> {
        self.unavailable()
    }
    fn blur(&mut self, _id: &str) -> Result<(), String> {
        self.unavailable()
    }
}
