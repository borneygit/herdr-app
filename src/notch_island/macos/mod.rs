//! macOS AppKit NSPanel host and display-configuration observer for Notch Island.

mod panel;
mod view;

use self::panel::NotchIslandPanel;
use self::view::NotchIslandView;
use crate::notch_island::geometry::{
    DisplayStyle, Rect, ScreenMetrics, compute_compact_layout, select_screen,
};
use crate::notch_island::{NotchIslandHost, NotchIslandSnapshot, SurfacePhase};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
    runtime::AnyObject,
};
use objc2_app_kit::{NSApplicationDidChangeScreenParametersNotification, NSScreen};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObject, NSPoint, NSRect, NSSize};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

pub(super) struct ScreenObserverIvars {
    inner: Weak<RefCell<HostInner>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ScreenObserverIvars]
    pub(super) struct ScreenObserver;

    impl ScreenObserver {
        #[unsafe(method(screenParametersChanged:))]
        fn screen_parameters_changed(&self, _notification: &NSNotification) {
            if let Some(inner) = self.ivars().inner.upgrade() {
                inner.borrow_mut().apply_current(self.mtm());
            }
        }
    }
);

impl ScreenObserver {
    fn new(inner: Weak<RefCell<HostInner>>, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ScreenObserverIvars { inner });
        // SAFETY: NSObject init initializes the observer after Rust ivars are set.
        unsafe { msg_send![super(this), init] }
    }
}

struct HostInner {
    panel: Retained<NotchIslandPanel>,
    view: Retained<NotchIslandView>,
    last_snapshot: NotchIslandSnapshot,
    shutdown_done: bool,
}

impl HostInner {
    fn hide(&mut self) {
        self.view.update_compact(None, None, 0);
        self.panel.setIgnoresMouseEvents(true);
        self.panel.orderOut(None);
    }

    fn apply_current(&mut self, mtm: MainThreadMarker) {
        if self.shutdown_done {
            return;
        }
        let snapshot = &self.last_snapshot;
        if snapshot.phase == SurfacePhase::Hidden || snapshot.active_parent_count == 0 {
            self.hide();
            return;
        }
        let screens = query_screens(mtm);
        let Some(screen) = select_screen(&screens) else {
            self.hide();
            return;
        };
        let layout = compute_compact_layout(screen);
        let panel_rect = to_ns_rect(layout.panel_frame);
        let local_rect = NSRect::new(NSPoint::new(0.0, 0.0), panel_rect.size);
        let has_shadow = matches!(layout.style, DisplayStyle::FloatingPill { .. });

        self.view.update_compact(
            Some(layout),
            snapshot.top_status,
            snapshot.active_parent_count,
        );
        self.panel.setFrame_display(panel_rect, true);
        self.view.setFrame(local_rect);
        self.panel.setHasShadow(has_shadow);
        if has_shadow {
            self.panel.invalidateShadow();
        }
        self.panel.setIgnoresMouseEvents(false);
        self.panel.orderFrontRegardless();
    }

    fn shutdown(&mut self) {
        if self.shutdown_done {
            return;
        }
        self.shutdown_done = true;
        self.hide();
        self.panel.setContentView(None);
        self.panel.close();
    }
}

pub(crate) struct MacNotchIslandHost {
    mtm: MainThreadMarker,
    inner: Rc<RefCell<HostInner>>,
    observer: Retained<ScreenObserver>,
}

impl MacNotchIslandHost {
    pub(crate) fn new(mtm: MainThreadMarker) -> Self {
        let initial_rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(176.0, 32.0));
        let panel = NotchIslandPanel::new(initial_rect, mtm);
        let view = NotchIslandView::new(initial_rect, mtm);
        panel.setContentView(Some(&view));

        let inner = Rc::new(RefCell::new(HostInner {
            panel,
            view,
            last_snapshot: NotchIslandSnapshot::default(),
            shutdown_done: false,
        }));
        let observer = ScreenObserver::new(Rc::downgrade(&inner), mtm);
        let center = NSNotificationCenter::defaultCenter();
        // SAFETY: `observer` implements `screenParametersChanged:` on the main thread,
        // `NSApplicationDidChangeScreenParametersNotification` is a valid AppKit notification name,
        // and `shutdown()` removes `observer` before `MacNotchIslandHost` drops.
        unsafe {
            center.addObserver_selector_name_object(
                &observer,
                objc2::sel!(screenParametersChanged:),
                Some(NSApplicationDidChangeScreenParametersNotification),
                None,
            );
        }
        Self {
            mtm,
            inner,
            observer,
        }
    }
}

impl NotchIslandHost for MacNotchIslandHost {
    fn publish(&mut self, snapshot: &NotchIslandSnapshot) {
        let mut inner = self.inner.borrow_mut();
        inner.last_snapshot = snapshot.clone();
        inner.apply_current(self.mtm);
    }

    fn shutdown(&mut self) {
        let center = NSNotificationCenter::defaultCenter();
        let observer: &AnyObject = &self.observer;
        // SAFETY: `observer` is a valid NSObject registered on `defaultCenter()` (safe to call idempotently).
        unsafe {
            center.removeObserver(observer);
        }
        self.inner.borrow_mut().shutdown();
    }
}

impl Drop for MacNotchIslandHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn to_rect(rect: NSRect) -> Rect {
    Rect::new(
        rect.origin.x,
        rect.origin.y,
        rect.size.width,
        rect.size.height,
    )
}

fn to_ns_rect(rect: Rect) -> NSRect {
    NSRect::new(
        NSPoint::new(rect.x, rect.y),
        NSSize::new(rect.width, rect.height),
    )
}

fn query_screens(mtm: MainThreadMarker) -> Vec<ScreenMetrics> {
    let screens = NSScreen::screens(mtm);
    let main_screen = NSScreen::mainScreen(mtm);
    screens
        .iter()
        .map(|screen| {
            let is_main = main_screen
                .as_deref()
                .is_some_and(|main| std::ptr::eq(main, &*screen));
            ScreenMetrics {
                frame: to_rect(screen.frame()),
                visible_frame: to_rect(screen.visibleFrame()),
                safe_area_top: screen.safeAreaInsets().top,
                aux_top_left: to_rect(screen.auxiliaryTopLeftArea()),
                aux_top_right: to_rect(screen.auxiliaryTopRightArea()),
                is_main,
            }
        })
        .collect()
}
