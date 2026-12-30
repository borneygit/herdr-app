//! Native macOS popup windows for script-opened `WKWebView` flows (such as OAuth).

use super::super::policy;
use super::config;
use super::dialogs;
use super::download::{self, DownloadRegistry};
use block2::DynBlock;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, ProtocolObject},
};
use objc2_app_kit::{NSBackingStoreType, NSWindow, NSWindowDelegate, NSWindowStyleMask};
use objc2_foundation::{
    NSArray, NSDictionary, NSKeyValueChangeKey, NSKeyValueObservingOptions, NSNotification,
    NSObject, NSObjectNSKeyValueObserverRegistration, NSObjectProtocol, NSPoint, NSRect, NSSize,
    NSString, NSURL, NSURLRequest,
};
use objc2_web_kit::{
    WKDownload, WKFrameInfo, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate,
    WKNavigationResponse, WKNavigationResponsePolicy, WKNavigationType, WKOpenPanelParameters,
    WKUIDelegate, WKWebView, WKWebViewConfiguration, WKWindowFeatures,
};
use std::{cell::RefCell, ffi::c_void, ptr, rc::Rc};

const OBSERVED_KEYS: [&str; 2] = ["title", "URL"];
const LOCAL_FILE_NAVIGATION_DENIED: &str = "web pages cannot navigate to local file URLs";
const DEFAULT_POPUP_WIDTH: f64 = 520.0;
const DEFAULT_POPUP_HEIGHT: f64 = 680.0;
const MIN_POPUP_WIDTH: f64 = 360.0;
const MIN_POPUP_HEIGHT: f64 = 420.0;
const MAX_POPUP_WIDTH: f64 = 1200.0;
const MAX_POPUP_HEIGHT: f64 = 960.0;
const MAX_POPUPS_PER_PARENT: usize = 4;

#[derive(Default)]
struct PopupStore {
    next_id: u64,
    popups: Vec<PopupEntry>,
}

struct PopupEntry {
    popup_id: u64,
    parent_id: String,
    window: Retained<NSWindow>,
    view: Retained<WKWebView>,
    delegate: Retained<PopupDelegate>,
}

impl PopupEntry {
    fn teardown(self, close_window: bool) -> Retained<PopupDelegate> {
        self.delegate.remove_observers(&self.view);
        // SAFETY: All retained AppKit/WebKit objects are live on the main thread.
        // Clearing delegates before closing prevents re-entrant callbacks and dangling weak refs.
        unsafe {
            self.view.stopLoading();
            self.view.setNavigationDelegate(None);
            self.view.setUIDelegate(None);
            self.window.setDelegate(None);
            self.window.setContentView(None);
            if close_window {
                self.window.close();
            }
        }
        self.delegate
    }
}

#[derive(Clone)]
pub(super) struct PopupRegistry {
    store: Rc<RefCell<PopupStore>>,
    downloads: DownloadRegistry,
}

impl PopupRegistry {
    pub(super) fn new(downloads: DownloadRegistry) -> Self {
        Self {
            store: Rc::new(RefCell::new(PopupStore::default())),
            downloads,
        }
    }

    pub(super) fn open(
        &self,
        parent_id: &str,
        parent_view: &WKWebView,
        configuration: &WKWebViewConfiguration,
        features: &WKWindowFeatures,
        initial_url: Option<&str>,
        marker: MainThreadMarker,
    ) -> Option<Retained<WKWebView>> {
        let popup_id = {
            let mut store = self.store.borrow_mut();
            let active_for_parent = store
                .popups
                .iter()
                .filter(|entry| entry.parent_id == parent_id)
                .count();
            if active_for_parent >= MAX_POPUPS_PER_PARENT {
                return None;
            }
            store.next_id += 1;
            store.next_id
        };

        // SAFETY: MainThreadMarker guarantees main-thread access to WebKit and AppKit.
        let (requested_w, requested_h) = unsafe {
            (
                features.width().map(|value| value.doubleValue()),
                features.height().map(|value| value.doubleValue()),
            )
        };
        let (width, height) = popup_content_size(requested_w, requested_h);
        let parent_frame = parent_view.window().map(|win| win.frame());
        let frame = popup_frame_centered(parent_frame, width, height);

        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable;
        // SAFETY: MainThreadMarker guarantees main-thread AppKit construction.
        // setReleasedWhenClosed(false) keeps NSWindow memory owned solely by Retained<NSWindow>.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(marker),
                frame,
                style,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        if parent_frame.is_none() {
            window.center();
        }
        window.setTitle(&NSString::from_str(&format_popup_title(None, initial_url)));

        // SAFETY: WebKit requires child popups to be initialized with the exact configuration
        // passed to createWebViewWithConfiguration: so window.opener and postMessage remain linked.
        let view = unsafe {
            WKWebView::initWithFrame_configuration(
                WKWebView::alloc(marker),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
                configuration,
            )
        };
        config::configure_web_view(&view);
        let delegate = PopupDelegate::new(
            popup_id,
            parent_id,
            self.clone(),
            self.downloads.clone(),
            marker,
        );
        delegate.observe(&view);
        // SAFETY: Delegate implements WKNavigationDelegate, WKUIDelegate, and NSWindowDelegate
        // and is retained inside PopupEntry until teardown clears all weak delegate pointers.
        unsafe {
            view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            view.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        }
        window.setContentView(Some(&view));
        window.makeKeyAndOrderFront(None);
        window.makeFirstResponder(Some(&view));

        let returned = view.clone();
        self.store.borrow_mut().popups.push(PopupEntry {
            popup_id,
            parent_id: parent_id.to_owned(),
            window,
            view,
            delegate,
        });
        Some(returned)
    }

    pub(super) fn close_popup(
        &self,
        popup_id: u64,
        close_window: bool,
    ) -> Option<Retained<PopupDelegate>> {
        let entry = {
            let mut store = self.store.borrow_mut();
            let index = store
                .popups
                .iter()
                .position(|entry| entry.popup_id == popup_id)?;
            store.popups.swap_remove(index)
        };
        Some(entry.teardown(close_window))
    }

    pub(super) fn close_for_parent(&self, parent_id: &str) {
        let entries: Vec<PopupEntry> = {
            let mut store = self.store.borrow_mut();
            let mut drained = Vec::new();
            let mut index = 0;
            while index < store.popups.len() {
                if store.popups[index].parent_id == parent_id {
                    drained.push(store.popups.swap_remove(index));
                } else {
                    index += 1;
                }
            }
            drained
        };
        for entry in entries {
            let _ = entry.teardown(true);
        }
    }

    pub(super) fn close_all(&self) {
        let entries = std::mem::take(&mut self.store.borrow_mut().popups);
        for entry in entries {
            let _ = entry.teardown(true);
        }
    }
}

pub(super) struct PopupDelegateIvars {
    popup_id: u64,
    parent_id: String,
    registry: PopupRegistry,
    downloads: DownloadRegistry,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = PopupDelegateIvars]
    pub(super) struct PopupDelegate;

    // SAFETY: PopupDelegate inherits NSObject and its protocol implementation.
    unsafe impl NSObjectProtocol for PopupDelegate {}

    // SAFETY: Selectors and parameter types match WKNavigationDelegate on the main thread.
    unsafe impl WKNavigationDelegate for PopupDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_policy(
            &self,
            web_view: &WKWebView,
            navigation_action: &WKNavigationAction,
            decision_handler: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            // SAFETY: WebKit supplies live objects on the main thread.
            let (request, target_frame, navigation_type, current_url) = unsafe {
                (
                    navigation_action.request(),
                    navigation_action.targetFrame(),
                    navigation_action.navigationType(),
                    url_string(web_view.URL()),
                )
            };
            let target_url = url_string(request.URL());
            if download::should_perform_download(navigation_action) {
                let policy = if download::is_download_url_allowed(target_url.as_deref()) {
                    WKNavigationActionPolicy::Download
                } else {
                    WKNavigationActionPolicy::Cancel
                };
                decision_handler.call((policy,));
                return;
            }
            if target_frame.is_none() {
                if navigation_type == WKNavigationType::LinkActivated {
                    decision_handler.call((WKNavigationActionPolicy::Cancel,));
                    if let Some(url) = target_url {
                        navigate_popup_in_place(web_view, current_url.as_deref(), &url);
                    }
                    return;
                }
                let policy = match validate_popup_url(current_url.as_deref(), target_url.as_deref())
                {
                    Ok(()) => WKNavigationActionPolicy::Allow,
                    Err(_) => WKNavigationActionPolicy::Cancel,
                };
                decision_handler.call((policy,));
                return;
            }
            let Some(target_url) = target_url else {
                decision_handler.call((WKNavigationActionPolicy::Cancel,));
                return;
            };
            // SAFETY: The retained frame is live on the main thread.
            let main_frame = unsafe { target_frame.as_ref().is_some_and(|frame| frame.isMainFrame()) };
            let policy = match policy::decide_navigation(current_url.as_deref(), &target_url, main_frame)
            {
                Ok(policy::NavigationDecision::Allow) => WKNavigationActionPolicy::Allow,
                Ok(policy::NavigationDecision::Cancel | policy::NavigationDecision::LoadFile(_))
                | Err(_) => WKNavigationActionPolicy::Cancel,
            };
            decision_handler.call((policy,));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response_policy(
            &self,
            _web_view: &WKWebView,
            navigation_response: &WKNavigationResponse,
            decision_handler: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            let _ = download::decide_navigation_response(navigation_response, decision_handler);
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn action_became_download(
            &self,
            _web_view: &WKWebView,
            _navigation_action: &WKNavigationAction,
            download: &WKDownload,
        ) {
            self.ivars()
                .downloads
                .register(&self.ivars().parent_id, download, self.mtm());
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn response_became_download(
            &self,
            _web_view: &WKWebView,
            _navigation_response: &WKNavigationResponse,
            download: &WKDownload,
        ) {
            self.ivars()
                .downloads
                .register(&self.ivars().parent_id, download, self.mtm());
        }
    }

    // SAFETY: Selectors and parameter types match WKUIDelegate on the main thread.
    unsafe impl WKUIDelegate for PopupDelegate {
        #[unsafe(method_id(
            webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:
        ))]
        fn create_web_view(
            &self,
            web_view: &WKWebView,
            configuration: &WKWebViewConfiguration,
            navigation_action: &WKNavigationAction,
            window_features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            self.handle_create_web_view(web_view, configuration, navigation_action, window_features)
        }

        #[unsafe(method(webViewDidClose:))]
        fn web_view_did_close(&self, _web_view: &WKWebView) {
            let _keep_alive = self.ivars().registry.close_popup(self.ivars().popup_id, true);
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn run_js_alert(
            &self,
            _web_view: &WKWebView,
            message: &NSString,
            frame: &WKFrameInfo,
            completion_handler: &DynBlock<dyn Fn()>,
        ) {
            dialogs::run_js_alert(self.mtm(), message, frame, completion_handler);
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn run_js_confirm(
            &self,
            _web_view: &WKWebView,
            message: &NSString,
            frame: &WKFrameInfo,
            completion_handler: &DynBlock<dyn Fn(Bool)>,
        ) {
            dialogs::run_js_confirm(self.mtm(), message, frame, completion_handler);
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn run_js_prompt(
            &self,
            _web_view: &WKWebView,
            prompt: &NSString,
            default_text: Option<&NSString>,
            frame: &WKFrameInfo,
            completion_handler: &DynBlock<dyn Fn(*mut NSString)>,
        ) {
            dialogs::run_js_prompt(self.mtm(), prompt, default_text, frame, completion_handler);
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn run_open_panel(
            &self,
            _web_view: &WKWebView,
            parameters: &WKOpenPanelParameters,
            _frame: &WKFrameInfo,
            completion_handler: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            dialogs::run_open_panel(self.mtm(), parameters, completion_handler);
        }
    }

    // SAFETY: Selector matches NSWindowDelegate on the main thread.
    unsafe impl NSWindowDelegate for PopupDelegate {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            let _keep_alive = self
                .ivars()
                .registry
                .close_popup(self.ivars().popup_id, false);
        }
    }

    impl PopupDelegate {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe_value(
            &self,
            _key_path: Option<&NSString>,
            object: Option<&AnyObject>,
            _change: Option<&NSDictionary<NSKeyValueChangeKey, AnyObject>>,
            _context: *mut c_void,
        ) {
            let Some(web_view) = object.and_then(|object| object.downcast_ref::<WKWebView>()) else {
                return;
            };
            let Some(window) = web_view.window() else {
                return;
            };
            // SAFETY: KVO delivers on the main thread with a live WKWebView.
            let (title, url) = unsafe {
                (
                    web_view.title().map(|title| title.to_string()),
                    url_string(web_view.URL()),
                )
            };
            let formatted = format_popup_title(title.as_deref(), url.as_deref());
            window.setTitle(&NSString::from_str(&formatted));
        }
    }
);

impl PopupDelegate {
    fn new(
        popup_id: u64,
        parent_id: &str,
        registry: PopupRegistry,
        downloads: DownloadRegistry,
        marker: MainThreadMarker,
    ) -> Retained<Self> {
        let this = Self::alloc(marker).set_ivars(PopupDelegateIvars {
            popup_id,
            parent_id: parent_id.to_owned(),
            registry,
            downloads,
        });
        // SAFETY: NSObject init initializes the subclass after Rust ivars are set.
        unsafe { msg_send![super(this), init] }
    }

    fn handle_create_web_view(
        &self,
        web_view: &WKWebView,
        configuration: &WKWebViewConfiguration,
        navigation_action: &WKNavigationAction,
        window_features: &WKWindowFeatures,
    ) -> Option<Retained<WKWebView>> {
        // SAFETY: WebKit supplies live objects on the main thread.
        let (request, navigation_type, current_url) = unsafe {
            (
                navigation_action.request(),
                navigation_action.navigationType(),
                url_string(web_view.URL()),
            )
        };
        let url = url_string(request.URL());
        if navigation_type == WKNavigationType::LinkActivated {
            if let Some(url) = url {
                navigate_popup_in_place(web_view, current_url.as_deref(), &url);
            }
            return None;
        }
        if validate_popup_url(current_url.as_deref(), url.as_deref()).is_err() {
            return None;
        }
        if let Some(child) = self.ivars().registry.open(
            &self.ivars().parent_id,
            web_view,
            configuration,
            window_features,
            url.as_deref(),
            self.mtm(),
        ) {
            return Some(child);
        }
        if let Some(url) = url {
            navigate_popup_in_place(web_view, current_url.as_deref(), &url);
        }
        None
    }

    fn observe(&self, web_view: &WKWebView) {
        for key in OBSERVED_KEYS {
            // SAFETY: Observed keys exist on WKWebView and are removed in teardown before release.
            unsafe {
                web_view.addObserver_forKeyPath_options_context(
                    self,
                    &NSString::from_str(key),
                    NSKeyValueObservingOptions::New,
                    ptr::null_mut(),
                );
            }
        }
    }

    fn remove_observers(&self, web_view: &WKWebView) {
        for key in OBSERVED_KEYS {
            // SAFETY: Each registration is removed once while both objects remain live.
            unsafe { web_view.removeObserver_forKeyPath(self, &NSString::from_str(key)) };
        }
    }
}

pub(super) fn validate_popup_url(
    current_url: Option<&str>,
    target_url: Option<&str>,
) -> Result<(), String> {
    let Some(target) = target_url.filter(|url| !url.is_empty()) else {
        return Ok(());
    };
    if target.eq_ignore_ascii_case("about:blank") {
        return Ok(());
    }
    match policy::decide_navigation(current_url, target, true) {
        Ok(policy::NavigationDecision::Allow) => Ok(()),
        Ok(policy::NavigationDecision::Cancel | policy::NavigationDecision::LoadFile(_)) => {
            Err(LOCAL_FILE_NAVIGATION_DENIED.into())
        }
        Err(error) => Err(error),
    }
}

fn navigate_popup_in_place(web_view: &WKWebView, current_url: Option<&str>, target_url: &str) {
    if validate_popup_url(current_url, Some(target_url)).is_err() {
        return;
    }
    let Some(url) = NSURL::URLWithString(&NSString::from_str(target_url)) else {
        return;
    };
    let request = NSURLRequest::requestWithURL(&url);
    // SAFETY: Called on the main thread with a live popup WKWebView.
    unsafe { web_view.loadRequest(&request) };
}

fn popup_content_size(width: Option<f64>, height: Option<f64>) -> (f64, f64) {
    let clamp = |value: Option<f64>, default: f64, min: f64, max: f64| match value {
        Some(v) if v.is_finite() && v > 0.0 => v.clamp(min, max),
        _ => default,
    };
    (
        clamp(width, DEFAULT_POPUP_WIDTH, MIN_POPUP_WIDTH, MAX_POPUP_WIDTH),
        clamp(
            height,
            DEFAULT_POPUP_HEIGHT,
            MIN_POPUP_HEIGHT,
            MAX_POPUP_HEIGHT,
        ),
    )
}

fn popup_frame_centered(parent_frame: Option<NSRect>, width: f64, height: f64) -> NSRect {
    let origin = match parent_frame {
        Some(parent) => NSPoint::new(
            parent.origin.x + (parent.size.width - width) / 2.0,
            parent.origin.y + (parent.size.height - height) / 2.0,
        ),
        None => NSPoint::new(0.0, 0.0),
    };
    NSRect::new(origin, NSSize::new(width, height))
}

fn format_popup_title(title: Option<&str>, url: Option<&str>) -> String {
    let title = title.map(str::trim).filter(|t| !t.is_empty());
    let host = url
        .and_then(|raw| url::Url::parse(raw).ok())
        .and_then(|parsed| parsed.host_str().map(str::to_owned));
    match (title, host) {
        (Some(title), Some(host)) if title.contains(&host) => title.to_owned(),
        (Some(title), Some(host)) => format!("{title} - {host}"),
        (Some(title), None) => title.to_owned(),
        (None, Some(host)) => host,
        (None, None) => "Browser".to_owned(),
    }
}

fn url_string(url: Option<Retained<NSURL>>) -> Option<String> {
    url.and_then(|url| url.absoluteString())
        .map(|url| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_url_policy_allows_web_and_blank_but_blocks_file_and_scripts() {
        assert!(validate_popup_url(Some("https://x.com"), None).is_ok());
        assert!(validate_popup_url(Some("https://x.com"), Some("")).is_ok());
        assert!(validate_popup_url(Some("https://x.com"), Some("about:blank")).is_ok());
        assert!(
            validate_popup_url(
                Some("https://x.com"),
                Some("https://accounts.google.com/gsi/select")
            )
            .is_ok()
        );
        assert!(validate_popup_url(Some("https://x.com"), Some("file:///etc/hosts")).is_err());
        assert!(validate_popup_url(Some("file:///tmp/a.html"), Some("file:///etc/hosts")).is_err());
        assert!(validate_popup_url(Some("https://x.com"), Some("javascript:alert(1)")).is_err());
    }

    #[test]
    fn popup_size_clamps_window_features() {
        assert_eq!(popup_content_size(None, None), (520.0, 680.0));
        assert_eq!(popup_content_size(Some(500.0), Some(600.0)), (500.0, 600.0));
        assert_eq!(
            popup_content_size(Some(100.0), Some(9999.0)),
            (360.0, 960.0)
        );
        assert_eq!(
            popup_content_size(Some(f64::NAN), Some(-10.0)),
            (520.0, 680.0)
        );
    }

    #[test]
    fn popup_title_includes_host_for_origin_clarity() {
        assert_eq!(
            format_popup_title(
                Some("Sign In - Google Accounts"),
                Some("https://accounts.google.com/gsi/select?foo=bar")
            ),
            "Sign In - Google Accounts - accounts.google.com"
        );
        assert_eq!(
            format_popup_title(None, Some("https://accounts.google.com/o/oauth2")),
            "accounts.google.com"
        );
        assert_eq!(
            format_popup_title(
                Some("accounts.google.com"),
                Some("https://accounts.google.com")
            ),
            "accounts.google.com"
        );
        assert_eq!(format_popup_title(None, Some("about:blank")), "Browser");
    }

    #[test]
    fn popup_frame_centers_over_parent_window() {
        let parent = NSRect::new(NSPoint::new(100.0, 200.0), NSSize::new(1200.0, 800.0));
        let frame = popup_frame_centered(Some(parent), 520.0, 680.0);
        assert_eq!(frame.origin.x, 440.0);
        assert_eq!(frame.origin.y, 260.0);
        assert_eq!(frame.size.width, 520.0);
        assert_eq!(frame.size.height, 680.0);
    }
}
