//! Adapts host events and command replies to the app's transient mod state.

use super::*;
use crate::browser::{BrowserEvent, BrowserManager, CAPABILITIES_KEY};
use std::collections::HashSet;

/// Creates the platform browser manager and its callback receiver.
pub(super) fn platform_manager() -> (BrowserManager, async_channel::Receiver<BrowserEvent>) {
    let (sender, receiver) = async_channel::unbounded::<BrowserEvent>();
    (
        BrowserManager::new(crate::browser::platform_host(sender)),
        receiver,
    )
}

impl AppWindow {
    /// Measures a browser slot in window-content coordinates during prepaint.
    pub(super) fn browser_measure_canvas(
        slot: &str,
        browser_bounds: Rc<RefCell<BTreeMap<String, crate::browser::BrowserRect>>>,
    ) -> Canvas<()> {
        let slot = slot.to_owned();
        canvas(
            move |rect, _, _| {
                browser_bounds.borrow_mut().insert(
                    slot,
                    crate::browser::BrowserRect {
                        x: f64::from(rect.origin.x.as_f32()),
                        y: f64::from(rect.origin.y.as_f32()),
                        width: f64::from(rect.size.width.as_f32()),
                        height: f64::from(rect.size.height.as_f32()),
                    },
                );
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// Reconciles browser geometry and visibility after the current frame prepaint.
    pub(super) fn reconcile_browser_frame(&mut self, window: &mut Window) {
        let bounds = self.browser_bounds.borrow().clone();
        let overlay_visible = self
            .overlays
            .iter()
            .any(|overlay| overlay.kind != OverlayKind::Toast);
        let (updates, errors) =
            self.browser
                .reconcile_frame(&bounds, window.is_visible(), overlay_visible);
        mods::set_ephemeral_many(updates);
        for error in errors {
            tracing::warn!("{error}");
        }
    }

    /// Removes browser instances whose slots are no longer owned by the layout.
    pub(super) fn reconcile_browser_owned(
        &mut self,
        owned: &std::collections::HashMap<String, Instance>,
    ) {
        self.reconcile_browser_owned_with_replacements(owned, &HashSet::new());
    }

    pub(super) fn reconcile_browser_owned_with_replacements(
        &mut self,
        owned: &std::collections::HashMap<String, Instance>,
        replaced: &HashSet<String>,
    ) {
        let owned: HashSet<String> = owned.keys().cloned().collect();
        let (updates, errors) = self
            .browser
            .reconcile_owned_with_replacements(&owned, replaced);
        mods::set_ephemeral_many(updates);
        for error in errors {
            tracing::warn!("{error}");
        }
    }

    /// Removes browser instances whose mod copies were replaced in place.
    pub(super) fn destroy_browser_slots(&mut self, slots: impl IntoIterator<Item = String>) {
        let slots: HashSet<String> = slots.into_iter().collect();
        let (updates, errors) = self.browser.destroy_slots(&slots);
        mods::set_ephemeral_many(updates);
        for error in errors {
            tracing::warn!("{error}");
        }
    }

    /// Publishes browser capabilities and drains host events into transient mod state.
    pub(super) fn start_browser_events(
        &mut self,
        receiver: async_channel::Receiver<BrowserEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        mods::set_ephemeral_many(vec![(
            CAPABILITIES_KEY.into(),
            Some(self.browser.capabilities()),
        )]);
        self._tasks.push(cx.spawn_in(window, async move |this, cx| {
            while let Ok(first) = receiver.recv().await {
                let mut events = vec![first];
                while let Ok(event) = receiver.try_recv() {
                    events.push(event);
                }
                if this
                    .update_in(cx, |this, _, _cx| {
                        let updates = this.browser.apply_events(events);
                        mods::set_ephemeral_many(updates);
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    /// Runs one browser command and returns its JSON success or error response.
    pub(super) fn run_browser(
        &mut self,
        name: &str,
        args: &Value,
        cx: &mut Context<Self>,
    ) -> Value {
        match self.browser.command(name, args) {
            Ok(updates) => {
                mods::set_ephemeral_many(updates);
                cx.notify();
                json!({ "ok": true })
            }
            Err(error) => json!({ "error": error }),
        }
    }

    /// Destroys every browser and removes its transient snapshots during window shutdown.
    pub(super) fn close_browsers(&mut self) {
        let (updates, errors) = self.browser.shutdown();
        mods::set_ephemeral_many(updates);
        for error in errors {
            tracing::warn!("{error}");
        }
    }
}

impl Drop for AppWindow {
    fn drop(&mut self) {
        self.close_browsers();
    }
}
