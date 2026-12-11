//! Main-thread 120Hz display-synced frame pacer (`CADisplayLink` on macOS 14+, `NSTimer` fallback).

use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
    rc::Retained,
    runtime::AnyObject,
    sel,
};
use objc2_app_kit::NSView;
use objc2_foundation::{NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSTimer};
use std::rc::Rc;

const FALLBACK_FRAME_INTERVAL_SECS: f64 = 1.0 / 120.0;

struct FrameTargetIvars {
    callback: Rc<dyn Fn()>,
}

define_class!(
    // SAFETY: `NSObject` has no special subclassing requirements.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = FrameTargetIvars]
    struct FrameTarget;

    unsafe impl NSObjectProtocol for FrameTarget {}

    impl FrameTarget {
        #[unsafe(method(onFrame:))]
        fn on_frame(&self, _sender: &AnyObject) {
            // Retain self across the callback in case the callback drops/stops `FramePacer`
            // and releases the link's or timer's strong reference to `self`.
            let target = self.retain();
            (target.ivars().callback)();
        }
    }
);

impl FrameTarget {
    fn new(mtm: MainThreadMarker, callback: Rc<dyn Fn()>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(FrameTargetIvars { callback });
        // SAFETY: `NSObject`'s `init` is its designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

enum PacerBackend {
    DisplayLink(Retained<AnyObject>),
    Timer(Retained<NSTimer>),
}

#[derive(Default)]
pub(super) struct FramePacer {
    backend: Option<PacerBackend>,
    _target: Option<Retained<FrameTarget>>,
}

impl FramePacer {
    pub(super) fn is_running(&self) -> bool {
        self.backend.is_some()
    }

    pub(super) fn start(
        &mut self,
        view: &NSView,
        mtm: MainThreadMarker,
        callback: impl Fn() + 'static,
    ) {
        if self.backend.is_some() {
            return;
        }
        let target = FrameTarget::new(mtm, Rc::new(callback));
        let target_obj: &AnyObject = &target;
        let run_loop = NSRunLoop::mainRunLoop();

        // macOS 14+: prefer view-owned `CADisplayLink` synced to ProMotion / panel display rate.
        let has_display_link: bool =
            unsafe { msg_send![view, respondsToSelector: sel!(displayLinkWithTarget:selector:)] };
        if has_display_link {
            // SAFETY: Checked `respondsToSelector:` on main thread; `target` implements `onFrame:`.
            let link: Option<Retained<AnyObject>> = unsafe {
                msg_send![view, displayLinkWithTarget: target_obj, selector: sel!(onFrame:)]
            };
            if let Some(link) = link {
                // SAFETY: `NSRunLoopCommonModes` keeps frame ticks running during tracking/menus.
                unsafe {
                    let _: () = msg_send![&*link, addToRunLoop: &*run_loop, forMode: NSRunLoopCommonModes];
                }
                self.backend = Some(PacerBackend::DisplayLink(link));
                self._target = Some(target);
                return;
            }
        }

        // Fallback for macOS < 14 (or unattached view): 120Hz repeating timer on common modes.
        // SAFETY: `target` implements `onFrame:` on main thread and is invalidated before drop.
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                FALLBACK_FRAME_INTERVAL_SECS,
                target_obj,
                sel!(onFrame:),
                None,
                true,
            )
        };
        // SAFETY: Registering the timer on `NSRunLoopCommonModes` prevents pause during tracking.
        unsafe {
            run_loop.addTimer_forMode(&timer, NSRunLoopCommonModes);
        }
        self.backend = Some(PacerBackend::Timer(timer));
        self._target = Some(target);
    }

    pub(super) fn stop(&mut self) {
        if let Some(backend) = self.backend.take() {
            match backend {
                PacerBackend::DisplayLink(link) => {
                    // SAFETY: `CADisplayLink::invalidate` detaches from all run loops on main thread.
                    unsafe {
                        let _: () = msg_send![&*link, invalidate];
                    }
                }
                PacerBackend::Timer(timer) => {
                    timer.invalidate();
                }
            }
        }
        self._target = None;
    }
}

impl Drop for FramePacer {
    fn drop(&mut self) {
        self.stop();
    }
}
