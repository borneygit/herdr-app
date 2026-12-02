use super::super::{BrowserEvent, BrowserPageState, policy};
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
        fn did_start(&self, web_view: &WKWebView, _navigation: Option<&WKNavigation>) {
            self.emit(web_view, None);
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, web_view: &WKWebView, _navigation: Option<&WKNavigation>) {
            self.emit(web_view, None);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(
            &self,
            web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            self.emit_error(web_view, error.localizedDescription().to_string());
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(
            &self,
            web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            self.emit_error(web_view, error.localizedDescription().to_string());
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn process_terminated(&self, web_view: &WKWebView) {
            self.clear_file_authorization();
            self.emit_error(web_view, "web content process terminated".into());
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
                self.emit(web_view, None);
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

    fn emit(&self, web_view: &WKWebView, error: Option<String>) {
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
                error,
            }
        };
        let _ = self.ivars().events.try_send(BrowserEvent {
            id: self.ivars().id.clone(),
            generation: self.ivars().generation,
            page,
        });
    }

    fn emit_error(&self, web_view: &WKWebView, error: String) {
        self.emit(web_view, Some(error));
    }

    fn navigate_in_place(&self, web_view: &WKWebView, url: &str) {
        // SAFETY: This is called only from main-thread callbacks with a live WKWebView.
        let current_url = url_string(unsafe { web_view.URL() });
        let result = match policy::decide_navigation(current_url.as_deref(), url, true) {
            Ok(policy::NavigationDecision::Allow) => super::load_url(web_view, self, url),
            Ok(policy::NavigationDecision::LoadFile(load)) => self.load_file(web_view, &load),
            Ok(policy::NavigationDecision::Cancel) => Ok(()),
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
        super::load_file(view, load, &request);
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
                let request = self.authorize_file(&load);
                handler.call((WKNavigationActionPolicy::Cancel,));
                match request {
                    Ok(request) => super::load_file(view, &load, &request),
                    Err(error) => self.emit_error(view, error),
                }
            }
            other => {
                handler.call((WKNavigationActionPolicy::Cancel,));
                if let Err(error) = other {
                    self.emit_error(view, error);
                }
            }
        }
    }
}

fn url_string(url: Option<Retained<NSURL>>) -> Option<String> {
    url.and_then(|url| url.absoluteString())
        .map(|url| url.to_string())
}
