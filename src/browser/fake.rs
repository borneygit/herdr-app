//! Recording host for command and event-channel tests; no native SDK required.

use super::{BrowserCapabilities, BrowserEvent, BrowserHost, BrowserRect, host_platform};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    ptr::NonNull,
    rc::Rc,
};

type DestroyObserver = Rc<RefCell<Option<Box<dyn Fn(&str)>>>>;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Call {
    Create {
        id: String,
        generation: u64,
        url: String,
    },
    Destroy(String),
    Navigate(String, String),
    Back(String),
    Forward(String),
    Reload(String),
    Stop(String),
    SyncFrame(String, BrowserRect, bool),
    Focus(String),
    Blur(String),
}

#[derive(Clone)]
pub(crate) struct FakeBrowserHost {
    pub calls: Rc<RefCell<Vec<Call>>>,
    pub fail_next: Rc<RefCell<Option<String>>>,
    native_views: Rc<Cell<bool>>,
    destroy_observer: DestroyObserver,
    events: async_channel::Sender<BrowserEvent>,
}

impl FakeBrowserHost {
    pub fn new(events: async_channel::Sender<BrowserEvent>) -> Self {
        Self {
            calls: Rc::default(),
            fail_next: Rc::default(),
            native_views: Rc::default(),
            destroy_observer: Rc::default(),
            events,
        }
    }

    pub fn enable_native_views(&self) {
        self.native_views.set(true);
    }

    pub fn on_destroy(&self, observer: impl Fn(&str) + 'static) {
        *self.destroy_observer.borrow_mut() = Some(Box::new(observer));
    }

    pub fn emit(&self, event: BrowserEvent) {
        self.events
            .try_send(event)
            .expect("test event receiver is alive");
    }

    fn record(&self, call: Call) -> Result<(), String> {
        self.calls.borrow_mut().push(call);
        self.fail_next.borrow_mut().take().map_or(Ok(()), Err)
    }
}

impl BrowserHost for FakeBrowserHost {
    fn capabilities(&self) -> BrowserCapabilities {
        BrowserCapabilities {
            supported: true,
            platform: host_platform(),
            reason: None,
        }
    }

    fn create(&mut self, id: &str, generation: u64, url: &str) -> Result<(), String> {
        self.record(Call::Create {
            id: id.into(),
            generation,
            url: url.into(),
        })
    }
    fn destroy(&mut self, id: &str) -> Result<(), String> {
        if let Some(observer) = self.destroy_observer.borrow().as_ref() {
            observer(id);
        }
        self.record(Call::Destroy(id.into()))
    }
    fn navigate(&mut self, id: &str, url: &str) -> Result<(), String> {
        self.record(Call::Navigate(id.into(), url.into()))
    }
    fn back(&mut self, id: &str) -> Result<(), String> {
        self.record(Call::Back(id.into()))
    }
    fn forward(&mut self, id: &str) -> Result<(), String> {
        self.record(Call::Forward(id.into()))
    }
    fn reload(&mut self, id: &str) -> Result<(), String> {
        self.record(Call::Reload(id.into()))
    }
    fn stop(&mut self, id: &str) -> Result<(), String> {
        self.record(Call::Stop(id.into()))
    }
    fn sync_frame(&mut self, id: &str, rect: BrowserRect, visible: bool) -> Result<(), String> {
        self.record(Call::SyncFrame(id.into(), rect, visible))
    }
    fn focus(&mut self, id: &str) -> Result<(), String> {
        self.record(Call::Focus(id.into()))
    }
    fn blur(&mut self, id: &str) -> Result<(), String> {
        self.record(Call::Blur(id.into()))
    }

    fn native_view(&self, _id: &str) -> Option<NonNull<c_void>> {
        // TestWindow records attachments without dereferencing this pointer; never enable it for a native platform window.
        self.native_views.get().then(NonNull::dangling)
    }
}
