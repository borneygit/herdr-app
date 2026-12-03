use super::super::{BrowserEvent, BrowserPageState, BrowserPageUpdate, policy};
use block2::DynBlock;
use objc2::{
    DefinedClass, MainThreadOnly, define_class, msg_send, rc::Retained, runtime::AnyObject,
};
use objc2_foundation::{
    NSDictionary, NSError, NSKeyValueChangeKey, NSKeyValueObservingOptions, NSObject,
    NSObjectNSKeyValueObserverRegistration, NSObjectProtocol, NSString, NSURL,
};
use objc2_web_kit::{
    WKNavigation, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate,
    WKNavigationType, WKUIDelegate, WKWebView, WKWebViewConfiguration, WKWindowFeatures,
};
use std::{cell::RefCell, ffi::c_void, ptr};

const OBSERVED_KEYS: [&str; 5] = ["URL", "title", "loading", "canGoBack", "canGoForward"];
const URL_ERROR_CANCELLED: isize = -999;
const FRAME_LOAD_INTERRUPTED_BY_POLICY_CHANGE: isize = 102;
const LOCAL_FILE_NAVIGATION_DENIED: &str = "web pages cannot navigate to local file URLs";

pub struct DelegateIvars {
    id: String,
    generation: u64,
    events: async_channel::Sender<BrowserEvent>,
    file_gate: RefCell<policy::FileNavigationGate>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DelegateIvars]
    pub struct Delegate;

    // SAFETY: Delegate inherits NSObject and its protocol implementation.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: Selectors and parameter types match WKNavigationDelegate.
    // WebKit invokes these callbacks on the main thread.
    unsafe impl WKNavigationDelegate for Delegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_policy(
            &self,
            web_view: &WKWebView,
            navigation_action: &WKNavigationAction,
            decision_handler: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            // SAFETY: WebKit supplies live action/frame objects on Delegate's main thread.
            let (request, target_frame, navigation_type) = unsafe {
                (
                    navigation_action.request(),
                    navigation_action.targetFrame(),
                    navigation_action.navigationType(),
                )
            };
            let Some(target_url) = url_string(request.URL()) else {
                decision_handler.call((WKNavigationActionPolicy::Cancel,));
                self.emit_error(web_view, "navigation request has no URL".into());
                return;
            };
            if target_frame.is_none() {
                decision_handler.call((WKNavigationActionPolicy::Cancel,));
                self.navigate_in_place(web_view, &target_url);
                return;
            }
            // SAFETY: The retained frame and borrowed web view are live on the main thread.
            let (main_frame, current_url) = unsafe {
                (
                    target_frame.as_ref().is_some_and(|frame| frame.isMainFrame()),
                    url_string(web_view.URL()),
                )
            };
            let kind = match navigation_type {
                WKNavigationType::BackForward => policy::NavigationKind::BackForward,
                WKNavigationType::Reload => policy::NavigationKind::Reload,
                _ => policy::NavigationKind::Ordinary,
            };
            let decision = self.ivars().file_gate.borrow_mut().decide(
                current_url.as_deref(), &target_url, main_frame, kind,
            );
            self.finish_decision(web_view, decision, decision_handler);
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn did_start(&self, web_view: &WKWebView, navigation: Option<&WKNavigation>) {
            self.emit(web_view, BrowserPageUpdate::Started(navigation_id(navigation)));
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, web_view: &WKWebView, navigation: Option<&WKNavigation>) {
            self.emit(web_view, BrowserPageUpdate::Finished(navigation_id(navigation)));
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(
            &self,
            web_view: &WKWebView,
            navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            self.navigation_failed(web_view, navigation, error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(
            &self,
            web_view: &WKWebView,
            navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            self.navigation_failed(web_view, navigation, error);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn process_terminated(&self, web_view: &WKWebView) {
            self.clear_file_authorization();
            self.emit(web_view, BrowserPageUpdate::ProcessTerminated);
        }
    }

    // SAFETY: The selector matches WKUIDelegate; nil transfers no new view.
    unsafe impl WKUIDelegate for Delegate {
        #[unsafe(method_id(
            webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:
        ))]
        fn create_web_view(
            &self,
            web_view: &WKWebView,
            _configuration: &WKWebViewConfiguration,
            navigation_action: &WKNavigationAction,
            _window_features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            // SAFETY: WebKit lends a valid navigation action for this main-thread callback.
            let request = unsafe { navigation_action.request() };
            let url = url_string(request.URL());
            if let Some(url) = url {
                self.navigate_in_place(web_view, &url);
            } else {
                self.emit_error(web_view, "new-window request has no URL".into());
            }
            None
        }
    }

    impl Delegate {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe_value(
            &self,
            _key_path: Option<&NSString>,
            object: Option<&AnyObject>,
            _change: Option<&NSDictionary<NSKeyValueChangeKey, AnyObject>>,
            _context: *mut c_void,
        ) {
            if let Some(web_view) = object.and_then(|object| object.downcast_ref::<WKWebView>()) {
                self.emit(web_view, BrowserPageUpdate::Keep);
            }
        }
    }
);

impl Delegate {
    pub fn new(
        id: &str,
        generation: u64,
        events: async_channel::Sender<BrowserEvent>,
        marker: objc2::MainThreadMarker,
    ) -> Retained<Self> {
        let this = Self::alloc(marker).set_ivars(DelegateIvars {
            id: id.into(),
            generation,
            events,
            file_gate: RefCell::default(),
        });
        // SAFETY: NSObject's init initializes the allocated subclass after its Rust ivars are set.
        unsafe { msg_send![super(this), init] }
    }

    pub fn observe(&self, web_view: &WKWebView) {
        for key in OBSERVED_KEYS {
            // SAFETY: These WKWebView KVO keys exist. The host retains both objects and
            // removes each observer before release. Null context is unused.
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

    pub fn remove_observers(&self, web_view: &WKWebView) {
        for key in OBSERVED_KEYS {
            // SAFETY: Each registration is removed exactly once while both objects
            // remain alive on the main thread.
            unsafe { web_view.removeObserver_forKeyPath(self, &NSString::from_str(key)) };
        }
    }

    fn emit(&self, web_view: &WKWebView, update: BrowserPageUpdate) {
        // SAFETY: Callbacks and host calls provide a live WKWebView on its main thread.
        // These getters only snapshot state.
        let page = unsafe {
            BrowserPageState {
                url: url_string(web_view.URL()).unwrap_or_default(),
                title: web_view
                    .title()
                    .map(|title| title.to_string())
                    .unwrap_or_default(),
                loading: web_view.isLoading(),
                can_go_back: web_view.canGoBack(),
                can_go_forward: web_view.canGoForward(),
            }
        };
        let _ = self.ivars().events.try_send(BrowserEvent {
            id: self.ivars().id.clone(),
            generation: self.ivars().generation,
            page,
            update,
        });
    }

    fn emit_error(&self, web_view: &WKWebView, error: String) {
        self.emit(web_view, BrowserPageUpdate::Set(error));
    }

    fn navigation_failed(
        &self,
        web_view: &WKWebView,
        navigation: Option<&WKNavigation>,
        error: &NSError,
    ) {
        if is_navigation_interruption(&error.domain().to_string(), error.code()) {
            return;
        }
        self.emit(
            web_view,
            BrowserPageUpdate::Failed(
                navigation_id(navigation),
                error.localizedDescription().to_string(),
            ),
        );
    }

    fn navigate_in_place(&self, web_view: &WKWebView, url: &str) {
        // SAFETY: This is called only from main-thread callbacks with a live WKWebView.
        let current_url = url_string(unsafe { web_view.URL() });
        let result = match policy::decide_navigation(current_url.as_deref(), url, true) {
            Ok(policy::NavigationDecision::Allow) => super::load_url(web_view, self, url),
            Ok(policy::NavigationDecision::LoadFile(load)) => self.load_file(web_view, &load),
            Ok(policy::NavigationDecision::Cancel) => Err(LOCAL_FILE_NAVIGATION_DENIED.into()),
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            self.emit_error(web_view, error);
        }
    }

    pub fn clear_file_authorization(&self) {
        self.ivars().file_gate.borrow_mut().clear();
    }

    fn authorize_file(&self, load: &policy::FileLoad) -> Result<Retained<NSURL>, String> {
        let request = NSURL::URLWithString(&NSString::from_str(&load.request_url))
            .ok_or_else(|| "file URL could not be represented as NSURL".to_owned())?;
        let normalized = url_string(Some(request.clone()))
            .ok_or_else(|| "file URL has no absolute string".to_owned())?;
        self.ivars().file_gate.borrow_mut().authorize(&normalized);
        Ok(request)
    }

    pub fn load_file(&self, view: &WKWebView, load: &policy::FileLoad) -> Result<(), String> {
        let request = self.authorize_file(load)?;
        if !super::load_file(view, load, &request) {
            self.clear_file_authorization();
            return Err("WebKit could not start the file navigation".into());
        }
        Ok(())
    }

    fn finish_decision(
        &self,
        view: &WKWebView,
        decision: Result<policy::NavigationDecision, String>,
        handler: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
    ) {
        match decision {
            Ok(policy::NavigationDecision::Allow) => {
                handler.call((WKNavigationActionPolicy::Allow,))
            }
            Ok(policy::NavigationDecision::LoadFile(load)) => {
                handler.call((WKNavigationActionPolicy::Cancel,));
                if let Err(error) = self.load_file(view, &load) {
                    self.emit_error(view, error);
                }
            }
            Ok(policy::NavigationDecision::Cancel) => {
                handler.call((WKNavigationActionPolicy::Cancel,));
                self.emit_error(view, LOCAL_FILE_NAVIGATION_DENIED.into());
            }
            Err(error) => {
                handler.call((WKNavigationActionPolicy::Cancel,));
                self.emit_error(view, error);
            }
        }
    }
}

/// WebKit may pass nil for some history loads. Zero keeps those distinct from no active load.
fn navigation_id(navigation: Option<&WKNavigation>) -> usize {
    navigation.map_or(0, |navigation| ptr::from_ref(navigation).addr())
}

/// Policy interruptions include replacing a file request with an authorized local load.
fn is_navigation_interruption(domain: &str, code: isize) -> bool {
    matches!(
        (domain, code),
        ("NSURLErrorDomain", URL_ERROR_CANCELLED)
            | ("WebKitErrorDomain", FRAME_LOAD_INTERRUPTED_BY_POLICY_CHANGE)
    )
}

fn url_string(url: Option<Retained<NSURL>>) -> Option<String> {
    url.and_then(|url| url.absoluteString())
        .map(|url| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::is_navigation_interruption;

    #[test]
    fn only_known_navigation_interruptions_are_ignored() {
        assert!(is_navigation_interruption("NSURLErrorDomain", -999));
        assert!(is_navigation_interruption("WebKitErrorDomain", 102));
        for (domain, code) in [
            ("NSURLErrorDomain", -1004),
            ("NSURLErrorDomain", -1003),
            ("NSURLErrorDomain", 102),
            ("WebKitErrorDomain", -999),
            ("WKErrorDomain", 102),
        ] {
            assert!(!is_navigation_interruption(domain, code));
        }
    }
}
