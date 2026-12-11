//! macOS AppKit NSPanel host, dismissal monitors, and window activation for Notch Island.

mod icons;
mod pacer;
mod panel;
mod view;

use self::pacer::FramePacer;
use self::panel::NotchIslandPanel;
use self::view::NotchIslandView;
use crate::notch_island::geometry::{
    DisplayStyle, IslandLayout, Rect, ScreenMetrics, compute_compact_layout,
    compute_expanded_layout, compute_peek_layout, select_screen,
};
use crate::notch_island::motion::IslandMotion;
use crate::notch_island::{NotchIslandEvent, NotchIslandHost, NotchIslandSnapshot, SurfacePhase};
use block2::RcBlock;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
    runtime::AnyObject,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions,
    NSApplicationDidChangeScreenParametersNotification, NSEvent, NSEventMask, NSEventType,
    NSRunningApplication, NSScreen, NSView, NSWindow, NSWorkspace,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObject, NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use std::time::Instant;

const ESCAPE_KEY_CODE: u16 = 53;

fn should_emit_escape(phase: SurfacePhase, key_code: u16) -> bool {
    phase == SurfacePhase::Expanded && key_code == ESCAPE_KEY_CODE
}

fn dismiss_monitor_scopes(phase: SurfacePhase) -> (bool, bool) {
    (
        matches!(phase, SurfacePhase::Expanded | SurfacePhase::Peeking),
        phase == SurfacePhase::Expanded,
    )
}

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
            if let Some(inner) = self.ivars().inner.upgrade()
                && let Ok(mut host) = inner.try_borrow_mut()
            {
                host.apply_current(self.mtm());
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
    global_mouse_monitor: Option<Retained<AnyObject>>,
    global_key_monitor: Option<Retained<AnyObject>>,
    local_monitor: Option<Retained<AnyObject>>,
    last_snapshot: NotchIslandSnapshot,
    motion: IslandMotion,
    pacer: FramePacer,
    last_tick: Option<Instant>,
    last_screen_frame: Option<Rect>,
    shutdown_done: bool,
}

impl HostInner {
    fn install_dismiss_monitors(&mut self, mtm: MainThreadMarker, include_global_escape: bool) {
        let mouse_mask =
            NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown;

        if self.global_mouse_monitor.is_none() {
            let weak = self.self_weak.clone();
            let events = self.events.clone();
            let block = RcBlock::new(move |_event: NonNull<NSEvent>| {
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                let Ok(guard) = inner.try_borrow() else {
                    return;
                };
                let frame = to_rect(guard.panel.frame());
                let point = NSEvent::mouseLocation();
                if !frame.contains(point.x, point.y) {
                    let _ = events.try_send(NotchIslandEvent::ClickOutside);
                }
            });
            self.global_mouse_monitor =
                NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mouse_mask, &block);
        }

        if include_global_escape {
            if self.global_key_monitor.is_none() {
                let weak = self.self_weak.clone();
                let events = self.events.clone();
                let block = RcBlock::new(move |event_ptr: NonNull<NSEvent>| {
                    let Some(inner) = weak.upgrade() else {
                        return;
                    };
                    let Ok(guard) = inner.try_borrow() else {
                        return;
                    };
                    // SAFETY: AppKit owns this valid key-down NSEvent throughout the synchronous callback.
                    let event = unsafe { event_ptr.as_ref() };
                    if should_emit_escape(guard.last_snapshot.phase, event.keyCode()) {
                        let _ = events.try_send(NotchIslandEvent::Escape);
                    }
                });
                self.global_key_monitor = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
                    NSEventMask::KeyDown,
                    &block,
                );
            }
        } else if let Some(monitor) = self.global_key_monitor.take() {
            // SAFETY: AppKit returned this token when the global key monitor was installed. It is removed once.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }

        if self.local_monitor.is_none() {
            let weak = self.self_weak.clone();
            let events = self.events.clone();
            let block = RcBlock::new(move |event_ptr: NonNull<NSEvent>| -> *mut NSEvent {
                // SAFETY: AppKit passes a valid non-null NSEvent pointer to the local monitor block.
                let event = unsafe { event_ptr.as_ref() };
                if let Some(inner) = weak.upgrade()
                    && let Ok(guard) = inner.try_borrow()
                    && matches!(
                        guard.last_snapshot.phase,
                        SurfacePhase::Expanded | SurfacePhase::Peeking
                    )
                {
                    if event.r#type() == NSEventType::KeyDown {
                        if should_emit_escape(guard.last_snapshot.phase, event.keyCode()) {
                            let _ = events.try_send(NotchIslandEvent::Escape);
                        }
                        return event_ptr.as_ptr();
                    }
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
            // SAFETY: The block always returns the valid incoming event pointer unchanged,
            // observing Escape and outside clicks without swallowing key input from focused views.
            self.local_monitor = unsafe {
                NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                    mouse_mask | NSEventMask::KeyDown,
                    &block,
                )
            };
        }
    }

    fn remove_dismiss_monitors(&mut self) {
        for monitor in [
            self.global_mouse_monitor.take(),
            self.global_key_monitor.take(),
            self.local_monitor.take(),
        ]
        .into_iter()
        .flatten()
        {
            // SAFETY: AppKit returned these tokens when the monitors were installed. Each is removed once.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
    }

    fn finish_hide(&mut self) {
        self.pacer.stop();
        self.last_tick = None;
        self.motion.reset();
        self.remove_dismiss_monitors();
        self.view.clear_fading_out();
        self.view.set_presentation(None);
        self.view.update_compact(None, None, 0, false);
        self.panel.setAcceptsMouseMovedEvents(false);
        self.panel.setIgnoresMouseEvents(true);
        self.panel.orderOut(None);
    }

    fn begin_hide(&mut self, mtm: MainThreadMarker) {
        if self.shutdown_done || !self.panel.isVisible() || reduce_motion_enabled() {
            self.finish_hide();
            return;
        }
        self.remove_dismiss_monitors();
        self.panel.setAcceptsMouseMovedEvents(false);
        self.panel.setIgnoresMouseEvents(true);
        if !self.motion.start_hide(false) {
            self.finish_hide();
            return;
        }
        // Keep previous rendered wings/content in `fading_out` while shrinking back into the notch.
        self.view.update_compact(None, None, 0, true);
        let pres = self.motion.presentation();
        self.resize_canvas(pres.canvas_frame, false);
        self.view.set_presentation(Some(pres));
        self.ensure_pacer_running(mtm);
    }

    fn ensure_pacer_running(&mut self, mtm: MainThreadMarker) {
        if self.pacer.is_running() {
            return;
        }
        self.last_tick = Some(Instant::now());
        let weak = self.self_weak.clone();
        self.pacer.start(&self.view, mtm, move || {
            if let Some(inner) = weak.upgrade()
                && let Ok(mut host) = inner.try_borrow_mut()
            {
                host.on_animation_tick();
            }
        });
    }

    fn on_animation_tick(&mut self) {
        if self.shutdown_done {
            self.pacer.stop();
            return;
        }
        let now = Instant::now();
        let dt = self
            .last_tick
            .replace(now)
            .map_or(1.0 / 120.0, |prev| now.saturating_duration_since(prev).as_secs_f64());

        let was_hiding = self.motion.is_hiding();
        let still_animating = self.motion.step(dt);
        if !still_animating {
            self.pacer.stop();
            self.last_tick = None;
            if was_hiding {
                self.finish_hide();
                return;
            }
            let pres = self.motion.presentation();
            let has_shadow = matches!(pres.island.style, DisplayStyle::FloatingPill { .. });
            self.resize_canvas(pres.canvas_frame, has_shadow);
            self.view.clear_fading_out();
            self.view.set_presentation(None);
            if self.panel.isVisible() {
                self.view.refresh_hover();
            }
            return;
        }

        let pres = self.motion.presentation();
        self.view.set_presentation(Some(pres));
    }

    fn resize_canvas(&self, rect: Rect, has_shadow: bool) {
        let panel_rect = to_ns_rect(rect);
        let local_rect = NSRect::new(NSPoint::new(0.0, 0.0), panel_rect.size);
        self.panel.setFrame_display(panel_rect, false);
        self.view.setFrame(local_rect);
        self.panel.setHasShadow(has_shadow);
        if has_shadow {
            self.panel.invalidateShadow();
        }
    }

    fn apply_current(&mut self, mtm: MainThreadMarker) {
        if self.shutdown_done {
            return;
        }
        let phase = self.last_snapshot.phase;
        let top_status = self.last_snapshot.top_status;
        let active_parent_count = self.last_snapshot.active_parent_count;
        if phase == SurfacePhase::Hidden || active_parent_count == 0 {
            self.begin_hide(mtm);
            return;
        }
        let screens = query_screens(mtm);
        let Some(screen) = select_screen(&screens) else {
            self.finish_hide();
            return;
        };
        let screen_changed = self
            .last_screen_frame
            .is_some_and(|prev| prev != screen.frame);
        self.last_screen_frame = Some(screen.frame);

        let (layout, effective_phase) = match phase {
            SurfacePhase::Expanded => {
                let groups = self.last_snapshot.groups.clone();
                let expanded = compute_expanded_layout(screen, &groups);
                let layout = expanded.island;
                self.view
                    .update_expanded(expanded, top_status, active_parent_count, groups);
                (layout, SurfacePhase::Expanded)
            }
            SurfacePhase::Peeking if let Some(peek) = self.last_snapshot.peek.clone() => {
                let peek_layout = compute_peek_layout(screen);
                self.view
                    .update_peek(peek_layout, active_parent_count, peek);
                (peek_layout.island, SurfacePhase::Peeking)
            }
            _ => {
                let layout = compute_compact_layout(screen);
                self.view
                    .update_compact(Some(layout), top_status, active_parent_count, true);
                (layout, SurfacePhase::Compact)
            }
        };
        self.motion.transition_to(
            layout,
            effective_phase,
            screen_changed,
            reduce_motion_enabled(),
        );
        self.present(layout, mtm);
        let (install_dismiss, install_escape) = dismiss_monitor_scopes(effective_phase);
        if install_dismiss {
            self.install_dismiss_monitors(mtm, install_escape);
        } else {
            self.remove_dismiss_monitors();
        }
    }

    fn present(&mut self, layout: IslandLayout, mtm: MainThreadMarker) {
        let has_shadow = matches!(layout.style, DisplayStyle::FloatingPill { .. });
        if self.motion.is_animating() {
            let pres = self.motion.presentation();
            self.resize_canvas(pres.canvas_frame, has_shadow);
            self.view.set_presentation(Some(pres));
            self.ensure_pacer_running(mtm);
        } else {
            self.pacer.stop();
            self.last_tick = None;
            self.resize_canvas(layout.panel_frame, has_shadow);
            self.view.clear_fading_out();
            self.view.set_presentation(None);
            if self.panel.isVisible() {
                self.view.refresh_hover();
            }
        }
        self.panel.setIgnoresMouseEvents(false);
        self.panel.setAcceptsMouseMovedEvents(true);
        self.panel.orderFrontRegardless();
    }

    fn shutdown(&mut self) {
        if self.shutdown_done {
            return;
        }
        self.shutdown_done = true;
        self.finish_hide();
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
            global_mouse_monitor: None,
            global_key_monitor: None,
            local_monitor: None,
            last_snapshot: NotchIslandSnapshot::default(),
            motion: IslandMotion::default(),
            pacer: FramePacer::default(),
            last_tick: None,
            last_screen_frame: None,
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

fn reduce_motion_enabled() -> bool {
    let workspace = NSWorkspace::sharedWorkspace();
    // SAFETY: `-[NSWorkspace accessibilityDisplayShouldReduceMotion]` is a safe boolean getter
    // exposed via NSAccessibility category on macOS.
    unsafe { msg_send![&*workspace, accessibilityDisplayShouldReduceMotion] }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_emit_escape_only_when_expanded_and_escape_key() {
        assert!(should_emit_escape(SurfacePhase::Expanded, ESCAPE_KEY_CODE));

        for phase in [
            SurfacePhase::Hidden,
            SurfacePhase::Compact,
            SurfacePhase::Peeking,
        ] {
            assert!(
                !should_emit_escape(phase, ESCAPE_KEY_CODE),
                "Escape must not emit during {phase:?}"
            );
        }

        for phase in [
            SurfacePhase::Hidden,
            SurfacePhase::Compact,
            SurfacePhase::Peeking,
            SurfacePhase::Expanded,
        ] {
            for key_code in [0_u16, 36, 49] {
                assert!(
                    !should_emit_escape(phase, key_code),
                    "non-Escape key {key_code} must not emit during {phase:?}"
                );
            }
        }
    }

    #[test]
    fn dismiss_monitor_scopes_match_surface_phase() {
        assert_eq!(dismiss_monitor_scopes(SurfacePhase::Hidden), (false, false));
        assert_eq!(
            dismiss_monitor_scopes(SurfacePhase::Compact),
            (false, false)
        );
        assert_eq!(dismiss_monitor_scopes(SurfacePhase::Peeking), (true, false));
        assert_eq!(dismiss_monitor_scopes(SurfacePhase::Expanded), (true, true));
    }
}
