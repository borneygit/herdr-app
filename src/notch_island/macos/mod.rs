//! macOS AppKit NSPanel host, outside-click monitors, and window activation for Notch Island.

mod icons;
mod panel;
mod view;

use self::panel::NotchIslandPanel;
use self::view::NotchIslandView;
use crate::notch_island::geometry::{
    DisplayStyle, Rect, ScreenMetrics, compute_compact_layout, compute_peek_layout, select_screen,
};
use crate::notch_island::{NotchIslandEvent, NotchIslandHost, NotchIslandSnapshot, SurfacePhase};
use block2::RcBlock;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
    runtime::AnyObject,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions,
    NSApplicationDidChangeScreenParametersNotification, NSEvent, NSEventMask, NSRunningApplication,
    NSScreen, NSView, NSWindow,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObject, NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::RefCell;
use std::ptr::NonNull;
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
    events: async_channel::Sender<NotchIslandEvent>,
    self_weak: Weak<RefCell<HostInner>>,
    global_monitor: Option<Retained<AnyObject>>,
    local_monitor: Option<Retained<AnyObject>>,
    last_snapshot: NotchIslandSnapshot,
    shutdown_done: bool,
}

impl HostInner {
    fn install_outside_click_monitors(&mut self, mtm: MainThreadMarker) {
        if self.global_monitor.is_some() && self.local_monitor.is_some() {
            return;
        }
        let mask =
            NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown;

        if self.global_monitor.is_none() {
            let weak = self.self_weak.clone();
            let events = self.events.clone();
            let block = RcBlock::new(move |_event: NonNull<NSEvent>| {
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                let Ok(guard) = inner.try_borrow() else {
                    return;
                };
                let frame = guard.panel.frame();
                let pt = NSEvent::mouseLocation();
                let inside = pt.x >= frame.origin.x
                    && pt.x <= frame.origin.x + frame.size.width
                    && pt.y >= frame.origin.y
                    && pt.y <= frame.origin.y + frame.size.height;
                if !inside {
                    let _ = events.try_send(NotchIslandEvent::ClickOutside);
                }
            });
            self.global_monitor =
                NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &block);
        }

        if self.local_monitor.is_none() {
            let weak = self.self_weak.clone();
            let events = self.events.clone();
            let block = RcBlock::new(move |event_ptr: NonNull<NSEvent>| -> *mut NSEvent {
                // SAFETY: AppKit passes a valid non-null NSEvent pointer to the local monitor block.
                let event = unsafe { event_ptr.as_ref() };
                if let Some(inner) = weak.upgrade()
                    && let Ok(guard) = inner.try_borrow()
                {
                    let panel_win: &NSWindow = &guard.panel;
                    let event_win = event.window(mtm);
                    let is_our_panel = event_win
                        .as_deref()
                        .is_some_and(|w| std::ptr::eq(w, panel_win));
                    if !is_our_panel {
                        let _ = events.try_send(NotchIslandEvent::ClickOutside);
                    }
                }
                event_ptr.as_ptr()
            });
            // SAFETY: The block always returns `event_ptr.as_ptr()`, which is the valid incoming NSEvent,
            // and never swallows clicks inside Herdr.
            self.local_monitor =
                unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
        }
    }

    fn remove_outside_click_monitors(&mut self) {
        if let Some(monitor) = self.global_monitor.take() {
            // SAFETY: `monitor` was returned by `addGlobalMonitorForEventsMatchingMask:handler:`.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
        if let Some(monitor) = self.local_monitor.take() {
            // SAFETY: `monitor` was returned by `addLocalMonitorForEventsMatchingMask:handler:`.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
    }

    fn hide(&mut self) {
        self.remove_outside_click_monitors();
        self.view.update_compact(None, None, 0);
        self.panel.setIgnoresMouseEvents(true);
        self.panel.orderOut(None);
    }

    fn apply_current(&mut self, mtm: MainThreadMarker) {
        if self.shutdown_done {
            return;
        }
        let phase = self.last_snapshot.phase;
        let top_status = self.last_snapshot.top_status;
        let active_parent_count = self.last_snapshot.active_parent_count;
        let peek = self.last_snapshot.peek.clone();
        if phase == SurfacePhase::Hidden || active_parent_count == 0 {
            self.hide();
            return;
        }
        let screens = query_screens(mtm);
        let Some(screen) = select_screen(&screens) else {
            self.hide();
            return;
        };

        if phase == SurfacePhase::Peeking
            && let Some(peek) = peek
        {
            let peek_layout = compute_peek_layout(screen);
            let panel_rect = to_ns_rect(peek_layout.island.panel_frame);
            let local_rect = NSRect::new(NSPoint::new(0.0, 0.0), panel_rect.size);
            let has_shadow = matches!(peek_layout.island.style, DisplayStyle::FloatingPill { .. });

            self.view
                .update_peek(peek_layout, top_status, active_parent_count, peek);
            self.panel.setFrame_display(panel_rect, true);
            self.view.setFrame(local_rect);
            self.panel.setHasShadow(has_shadow);
            if has_shadow {
                self.panel.invalidateShadow();
            }
            self.panel.setIgnoresMouseEvents(false);
            self.panel.orderFrontRegardless();
            self.install_outside_click_monitors(mtm);
            return;
        }

        self.remove_outside_click_monitors();
        let layout = compute_compact_layout(screen);
        let panel_rect = to_ns_rect(layout.panel_frame);
        let local_rect = NSRect::new(NSPoint::new(0.0, 0.0), panel_rect.size);
        let has_shadow = matches!(layout.style, DisplayStyle::FloatingPill { .. });

        self.view
            .update_compact(Some(layout), top_status, active_parent_count);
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
    pub(crate) fn new(
        mtm: MainThreadMarker,
        events: async_channel::Sender<NotchIslandEvent>,
        svg_renderer: gpui::SvgRenderer,
    ) -> Self {
        let initial_rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(176.0, 32.0));
        let panel = NotchIslandPanel::new(initial_rect, mtm);
        let view = NotchIslandView::new(initial_rect, events.clone(), svg_renderer, mtm);
        panel.setContentView(Some(&view));

        let inner = Rc::new(RefCell::new(HostInner {
            panel,
            view,
            events,
            self_weak: Weak::new(),
            global_monitor: None,
            local_monitor: None,
            last_snapshot: NotchIslandSnapshot::default(),
            shutdown_done: false,
        }));
        inner.borrow_mut().self_weak = Rc::downgrade(&inner);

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

pub(crate) fn raise_main_window(window: &gpui::Window) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return;
    };

    let app = NSApplication::sharedApplication(mtm);
    app.unhide(None);
    #[allow(deprecated)]
    {
        let running = NSRunningApplication::currentApplication();
        let _ = running.activateWithOptions(
            NSApplicationActivationOptions::ActivateAllWindows
                | NSApplicationActivationOptions::ActivateIgnoringOtherApps,
        );
        app.activateIgnoringOtherApps(true);
    }

    // SAFETY: `appkit.ns_view` came from GPUI's live AppKit window handle on the main thread
    // and points to a valid `NSView` for the lifetime of `window`.
    let ns_view: &NSView = unsafe { appkit.ns_view.cast::<NSView>().as_ref() };
    if let Some(ns_window) = ns_view.window() {
        if ns_window.isMiniaturized() {
            ns_window.deminiaturize(None);
        }
        ns_window.makeKeyAndOrderFront(None);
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
                safe_area_top: screen.safeAreaInsets().top,
                aux_top_left: to_rect(screen.auxiliaryTopLeftArea()),
                aux_top_right: to_rect(screen.auxiliaryTopRightArea()),
                is_main,
            }
        })
        .collect()
}
