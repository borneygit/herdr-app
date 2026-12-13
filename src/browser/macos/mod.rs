mod automation;
mod delegate;
mod popup;

use super::{
    BrowserCapabilities, BrowserEvent, BrowserHost, BrowserRect, BrowserReply, EvalRequest,
    host_platform, policy,
};
use delegate::Delegate;
use objc2::{
    MainThreadMarker, MainThreadOnly,
    ffi::NSInteger,
    msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
    sel,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSURL};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration, WKWebsiteDataStore};
use serde_json::json;
use std::{collections::BTreeMap, ffi::c_void, path::PathBuf, ptr::NonNull};

// Verified against Apple WebKit / objc2-web-kit 0.3.2:
// WKInactiveSchedulingPolicySuspend = 0, Throttle = 1, None = 2.
const WK_INACTIVE_SCHEDULING_POLICY_SUSPEND: NSInteger = 0;

pub struct MacWkWebViewHost {
    marker: MainThreadMarker,
    events: async_channel::Sender<BrowserEvent>,
    delegates: BTreeMap<String, Retained<Delegate>>,
    views: BTreeMap<String, Retained<WKWebView>>,
    visible: BTreeMap<String, bool>,
    popups: popup::PopupRegistry,
}

impl MacWkWebViewHost {
    pub fn new(events: async_channel::Sender<BrowserEvent>, marker: MainThreadMarker) -> Self {
        Self {
            marker,
            events,
            delegates: BTreeMap::new(),
            views: BTreeMap::new(),
            visible: BTreeMap::new(),
            popups: popup::PopupRegistry::default(),
        }
    }

    fn view(&self, id: &str) -> Result<&WKWebView, String> {
        self.views
            .get(id)
            .map(|view| &**view)
            .ok_or_else(|| format!("unknown browser id {id:?}"))
    }

    fn install(&mut self, id: &str, generation: u64) -> Retained<WKWebView> {
        // SAFETY: The host's MainThreadMarker confines creation and configuration to the main thread.
        let view = unsafe {
            let configuration = WKWebViewConfiguration::new(self.marker);
            let store = WKWebsiteDataStore::defaultDataStore(self.marker);
            configuration.setWebsiteDataStore(&store);
            // SAFETY: `preferences` is a main-thread `WKPreferences` returned by `WKWebViewConfiguration`;
            // selector availability is checked before calling `setInactiveSchedulingPolicy:` (macOS 14+).
            let preferences: Option<Retained<AnyObject>> = msg_send![&*configuration, preferences];
            if let Some(preferences) = preferences {
                let can_suspend: bool = msg_send![
                    &*preferences,
                    respondsToSelector: sel!(setInactiveSchedulingPolicy:)
                ];
                if can_suspend {
                    let (): () = msg_send![
                        &*preferences,
                        setInactiveSchedulingPolicy: WK_INACTIVE_SCHEDULING_POLICY_SUSPEND
                    ];
                }
            }
            WKWebView::initWithFrame_configuration(
                WKWebView::alloc(self.marker),
                NSRect::new(NSPoint::new(0., 0.), NSSize::new(1., 1.)),
                &configuration,
            )
        };
        let delegate = Delegate::new(
            id,
            generation,
            self.events.clone(),
            self.popups.clone(),
            self.marker,
        );
        // SAFETY: Both protocol implementations match WebKit; the host retains the delegate until both weak delegate properties are cleared.
        unsafe {
            view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            view.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        }
        delegate.observe(&view);
        self.delegates.insert(id.into(), delegate);
        view
    }

    fn teardown(&mut self, id: &str, view: &WKWebView) {
        self.popups.close_for_parent(id);
        // SAFETY: The retained view remains live on the main thread throughout teardown.
        unsafe { view.stopLoading() };
        if let Some(delegate) = self.delegates.remove(id) {
            delegate.remove_observers(view);
            // SAFETY: Clear WebKit's weak delegates before releasing our final strong delegate reference.
            unsafe {
                view.setNavigationDelegate(None);
                view.setUIDelegate(None);
            }
        }
    }
}

pub(super) fn load_url(view: &WKWebView, delegate: &Delegate, value: &str) -> Result<(), String> {
    delegate.clear_file_authorization();
    policy::validate_command_url(value)?;
    let parsed = url::Url::parse(value).map_err(|error| format!("invalid browser URL: {error}"))?;
    if parsed.scheme() == "file" {
        let load = policy::prepare_file_load(&parsed)?;
        return delegate.load_file(view, &load);
    }
    let url = NSURL::URLWithString(&NSString::from_str(value))
        .ok_or_else(|| "browser URL could not be represented as NSURL".to_owned())?;
    let request = objc2_foundation::NSURLRequest::requestWithURL(&url);
    // SAFETY: The host/delegate calls on the main thread with a live view and retained request.
    unsafe { view.loadRequest(&request) };
    Ok(())
}

pub(super) fn load_file(view: &WKWebView, load: &policy::FileLoad, request_url: &NSURL) -> bool {
    let access_url =
        NSURL::fileURLWithPath(&NSString::from_str(&load.read_access.to_string_lossy()));
    // SAFETY: Policy canonicalized the local read scope, the delegate authorized this exact URL, and the live view is confined to the main thread.
    unsafe { view.loadFileURL_allowingReadAccessToURL(request_url, &access_url) }.is_some()
}

impl BrowserHost for MacWkWebViewHost {
    fn capabilities(&self) -> BrowserCapabilities {
        BrowserCapabilities {
            supported: true,
            platform: host_platform(),
            reason: None,
        }
    }

    fn create(&mut self, id: &str, generation: u64, url: &str) -> Result<(), String> {
        let view = self.install(id, generation);
        set_media_suspended(&view, true);
        if let Err(error) = load_url(&view, &self.delegates[id], url) {
            self.teardown(id, &view);
            return Err(error);
        }
        self.views.insert(id.into(), view);
        self.visible.insert(id.into(), false);
        Ok(())
    }

    fn destroy(&mut self, id: &str) -> Result<(), String> {
        self.visible.remove(id);
        let Some(view) = self.views.remove(id) else {
            return Err(format!("unknown browser id {id:?}"));
        };
        self.teardown(id, &view);
        Ok(())
    }

    fn navigate(&mut self, id: &str, url: &str) -> Result<(), String> {
        load_url(self.view(id)?, &self.delegates[id], url)
    }

    fn back(&mut self, id: &str) -> Result<(), String> {
        // SAFETY: view validates the id and returns a retained WKWebView confined to the host's main thread.
        unsafe { self.view(id)?.goBack() };
        Ok(())
    }

    fn forward(&mut self, id: &str) -> Result<(), String> {
        // SAFETY: view validates the id and returns a retained WKWebView confined to the host's main thread.
        unsafe { self.view(id)?.goForward() };
        Ok(())
    }

    fn reload(&mut self, id: &str) -> Result<(), String> {
        // SAFETY: view validates the id and returns a retained WKWebView confined to the host's main thread.
        unsafe { self.view(id)?.reload() };
        Ok(())
    }

    fn stop(&mut self, id: &str) -> Result<(), String> {
        let view = self.view(id)?;
        self.delegates[id].clear_file_authorization();
        // SAFETY: The validated view is retained by the host on the main thread.
        unsafe { view.stopLoading() };
        Ok(())
    }

    fn sync_frame(&mut self, id: &str, _rect: BrowserRect, visible: bool) -> Result<(), String> {
        let view = self.view(id)?;
        if self.visible.get(id).copied() != Some(visible) {
            set_media_suspended(view, !visible);
            self.visible.insert(id.into(), visible);
        }
        Ok(())
    }

    fn focus(&mut self, id: &str) -> Result<(), String> {
        // GPUI NativeView's FocusHandle owns first-responder changes.
        let _ = self.view(id)?;
        Ok(())
    }

    fn blur(&mut self, id: &str) -> Result<(), String> {
        // GPUI NativeView's FocusHandle owns focus restoration when the view is hidden.
        let _ = self.view(id)?;
        Ok(())
    }

    fn native_view(&self, id: &str) -> Option<NonNull<c_void>> {
        self.views
            .get(id)
            .map(|view| NonNull::from(&**view).cast::<c_void>())
    }

    fn eval(&mut self, id: &str, request: EvalRequest, reply: BrowserReply) {
        let Ok(view) = self.view(id) else {
            let _ = reply.send(json!({ "error": format!("unknown browser id {id:?}") }));
            return;
        };
        automation::eval_script(view, self.marker, request, reply);
    }

    fn screenshot(&mut self, id: &str, path: PathBuf, reply: BrowserReply) {
        let Ok(view) = self.view(id) else {
            let _ = reply.send(json!({ "error": format!("unknown browser id {id:?}") }));
            return;
        };
        automation::take_screenshot(view, self.marker, path, reply);
    }
}

impl Drop for MacWkWebViewHost {
    fn drop(&mut self) {
        self.popups.close_all();
        self.visible.clear();
        let views = std::mem::take(&mut self.views);
        for (id, view) in views {
            self.teardown(&id, &view);
        }
        self.delegates.clear();
    }
}

fn set_media_suspended(view: &WKWebView, suspended: bool) {
    // SAFETY: `view` is a live `WKWebView` on the main thread; selector availability is checked before calling (macOS 12+).
    unsafe {
        let supported: bool = msg_send![
            view,
            respondsToSelector: sel!(setAllMediaPlaybackSuspended:completionHandler:)
        ];
        if supported {
            view.setAllMediaPlaybackSuspended_completionHandler(suspended, None);
        }
    }
}
