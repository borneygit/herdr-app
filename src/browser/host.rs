//! Host contract: operations run on the UI thread, callbacks enqueue snapshots.

use serde_json::{Value, json};
use std::{ffi::c_void, path::PathBuf, ptr::NonNull, sync::mpsc};

pub(crate) type BrowserReply = mpsc::Sender<Value>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EvalWorld {
    Isolated,
    Page,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EvalRequest {
    pub script: String,
    pub timeout_ms: u64,
    pub world: EvalWorld,
}

pub(crate) const CAPABILITIES_KEY: &str = "browser.capabilities";

pub(crate) fn state_key(id: &str) -> String {
    format!("browser.state.{id}")
}

pub(crate) fn host_platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "macos",
        "linux" => "linux",
        "windows" => "windows",
        _ => "other",
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BrowserCapabilities {
    pub supported: bool,
    pub platform: &'static str,
    pub reason: Option<String>,
}

impl BrowserCapabilities {
    pub fn value(&self) -> Value {
        json!({"supported": self.supported, "platform": self.platform, "reason": self.reason})
    }
}

/// A rectangle in window-content coordinates, measured in logical pixels.
/// The origin is the top-left corner of the window content area.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct BrowserRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BrowserPageState {
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct BrowserInsets {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum HiddenReason {
    Overlay,
    Hidden,
    SlotHidden,
    WindowHidden,
}

impl HiddenReason {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Overlay => "overlay",
            Self::Hidden => "hidden",
            Self::SlotHidden => "slot-hidden",
            Self::WindowHidden => "window-hidden",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BrowserInstanceState {
    pub id: String,
    pub slot: String,
    pub page: BrowserPageState,
    pub error: Option<String>,
    pub visible: bool,
    pub hidden_reason: Option<HiddenReason>,
}

impl BrowserInstanceState {
    pub fn value(&self) -> Value {
        json!({
            "id": self.id, "slot": self.slot, "url": self.page.url, "title": self.page.title,
            "loading": self.page.loading, "canGoBack": self.page.can_go_back,
            "canGoForward": self.page.can_go_forward, "error": self.error,
            "visible": self.visible, "hiddenReason": self.hidden_reason.map(HiddenReason::name)
        })
    }
}

/// Error changes are independent of property snapshots. Navigation IDs are opaque to the reducer.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BrowserPageUpdate {
    Keep,
    Set(String),
    Started(usize),
    Finished(usize),
    Failed(usize, String),
    ProcessTerminated,
}

/// A page snapshot with explicit error and navigation lifecycle semantics.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BrowserEvent {
    pub id: String,
    pub generation: u64,
    pub page: BrowserPageState,
    pub update: BrowserPageUpdate,
}

/// Hosts create hidden instances. Failure must leave the previous instance intact.
/// Native delegates may only enqueue events, never call window/mod code directly.
pub(crate) trait BrowserHost {
    fn capabilities(&self) -> BrowserCapabilities;
    fn create(&mut self, id: &str, generation: u64, url: &str) -> Result<(), String>;
    fn destroy(&mut self, id: &str) -> Result<(), String>;
    fn navigate(&mut self, id: &str, url: &str) -> Result<(), String>;
    fn back(&mut self, id: &str) -> Result<(), String>;
    fn forward(&mut self, id: &str) -> Result<(), String>;
    fn reload(&mut self, id: &str) -> Result<(), String>;
    fn stop(&mut self, id: &str) -> Result<(), String>;
    fn sync_frame(&mut self, id: &str, rect: BrowserRect, visible: bool) -> Result<(), String>;
    fn focus(&mut self, id: &str) -> Result<(), String>;
    #[allow(dead_code)] // Native hosts may not need a blur operation until focus routing uses it.
    fn blur(&mut self, id: &str) -> Result<(), String>;
    fn native_view(&self, _id: &str) -> Option<NonNull<c_void>> {
        None
    }
    fn eval(&mut self, _id: &str, _request: EvalRequest, reply: BrowserReply) {
        let _ = reply.send(json!({ "error": "browser.eval is not supported on this platform" }));
    }
    fn screenshot(&mut self, _id: &str, _path: PathBuf, reply: BrowserReply) {
        let _ =
            reply.send(json!({ "error": "browser.screenshot is not supported on this platform" }));
    }
}
