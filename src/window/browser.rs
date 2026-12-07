//! Adapts host events and command replies to the app's transient mod state.

use super::*;
use crate::browser::{BrowserEvent, BrowserManager, CAPABILITIES_KEY};
use std::collections::HashSet;

pub(super) struct BrowserView {
    pub generation: u64,
    pub view: NativeView,
}

/// Creates the platform browser manager and its callback receiver.
pub(super) fn platform_manager(
    window: &Window,
) -> (BrowserManager, async_channel::Receiver<BrowserEvent>) {
    let (sender, receiver) = async_channel::unbounded::<BrowserEvent>();
    // Linux has no browser host or raw-window-handle dependency; test windows also fail this probe.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    let native_window = raw_window_handle::HasWindowHandle::window_handle(window).is_ok();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let native_window = {
        let _ = window;
        false
    };
    (
        BrowserManager::new(crate::browser::platform_host(native_window, sender)),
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
            move |rect, window, _| {
                let rect = rect.intersect(&window.content_mask().bounds);
                if rect.is_empty() {
                    return;
                }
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
        let overlay_visible = self.has_blocking_overlay();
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
        self.prune_browser_views();
        for error in errors {
            tracing::warn!("{error}");
        }
    }

    /// Removes browser instances whose mod copies were replaced in place.
    pub(super) fn destroy_browser_slots(&mut self, slots: impl IntoIterator<Item = String>) {
        let slots: HashSet<String> = slots.into_iter().collect();
        let (updates, errors) = self.browser.destroy_slots(&slots);
        mods::set_ephemeral_many(updates);
        self.prune_browser_views();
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

    /// Runs one browser command, either returning a JSON response immediately or delegating `reply` to an async host operation.
    pub(super) fn run_browser(
        &mut self,
        window: &mut Window,
        name: &str,
        args: &Value,
        reply: &mut Option<std::sync::mpsc::Sender<Value>>,
        cx: &mut Context<Self>,
    ) -> Option<Value> {
        match name {
            "browser.list" => return Some(self.browser.list()),
            "browser.eval" => {
                let Some(tx) = reply.take() else {
                    return Some(json!({
                        "error": "browser.eval: control-only command; use `herdr-app do browser.eval`"
                    }));
                };
                self.browser.eval(args, tx);
                return None;
            }
            "browser.screenshot" => {
                let Some(tx) = reply.take() else {
                    return Some(json!({
                        "error": "browser.screenshot: control-only command; use `herdr-app do browser.screenshot`"
                    }));
                };
                self.browser.screenshot(args, tx);
                return None;
            }
            _ => {}
        }
        Some(match self.browser.command(name, args) {
            Ok(updates) => {
                mods::set_ephemeral_many(updates);
                self.sync_browser_views(window, cx);
                if let Some(id) = args.get("id").and_then(Value::as_str)
                    && let Some(browser_view) = self.browser_views.get(id)
                {
                    if name == "browser.focus" {
                        browser_view.view.focus_handle(cx).focus(window, cx);
                        self.focused_block = None;
                    } else if name == "browser.attach"
                        && self.browser.is_hidden(id)
                        && browser_view.view.focus_handle(cx).is_focused(window)
                    {
                        self.focus.focus(window, cx);
                    }
                }
                cx.notify();
                json!({ "ok": true })
            }
            Err(error) => json!({ "error": error }),
        })
    }

    /// Releases native attachments before shutting down the browser host and clearing snapshots.
    pub(super) fn close_browsers(&mut self) {
        self.browser_views.clear();
        self.failed_browser_views.clear();
        let (updates, errors) = self.browser.shutdown();
        mods::set_ephemeral_many(updates);
        for error in errors {
            tracing::warn!("{error}");
        }
    }

    /// Attaches each live generation once; failed attachments are logged once and retried only for a new generation.
    pub(super) fn sync_browser_views(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prune_browser_views();
        let desired: Vec<_> = self
            .browser
            .active_instances()
            .filter_map(|(id, generation)| {
                self.browser
                    .native_view(id)
                    .map(|view| (id.to_owned(), generation, view))
            })
            .collect();
        for (id, generation, pointer) in desired {
            if self.browser_views.contains_key(&id)
                || self.failed_browser_views.get(&id) == Some(&generation)
            {
                continue;
            }
            // SAFETY: At attachment time the host owns a live, standalone NSView for
            // this generation. GPUI retains it for the NativeView's lifetime and
            // exclusively controls its hierarchy, frame, and hidden state.
            // close_browsers releases all attachments before shutting down the window's
            // browser host. TestWindow never dereferences its placeholder pointer.
            let view = match unsafe { NativeView::new(pointer, window, cx) } {
                Ok(view) => view,
                Err(error) => {
                    tracing::warn!(%id, generation, %error, "browser native view attachment failed");
                    self.failed_browser_views.insert(id, generation);
                    continue;
                }
            };
            view.set_background(c("background"), cx);
            #[cfg(target_os = "macos")]
            crate::macos::reserve_browser_actions(&view);
            self.browser_views
                .insert(id, BrowserView { generation, view });
        }
    }

    /// Releases attachments and failed attempts when their generation disappears or enters pending destruction.
    pub(super) fn prune_browser_views(&mut self) {
        let live = |id: &str, generation: u64| {
            self.browser.generation(id) == Some(generation)
                && !self.browser.pending_destroy(id)
                && self.browser.native_view(id).is_some()
        };
        self.browser_views
            .retain(|id, view| live(id, view.generation));
        self.failed_browser_views
            .retain(|id, generation| live(id, *generation));
    }

    pub(super) fn has_blocking_overlay(&self) -> bool {
        self.overlays
            .iter()
            .any(|overlay| overlay.kind != OverlayKind::Toast)
    }

    pub(super) fn browser_native_children(&self, slot: &str) -> Vec<Div> {
        if self.has_blocking_overlay() {
            return Vec::new();
        }
        self.browser
            .slot_instances(slot)
            .filter_map(|(id, _)| {
                let insets = self.browser.insets(id)?;
                let browser_view = self.browser_views.get(id)?;
                Some(
                    div()
                        .absolute()
                        .top(px(insets.top as f32))
                        .right(px(insets.right as f32))
                        .bottom(px(insets.bottom as f32))
                        .left(px(insets.left as f32))
                        .child(browser_view.view.clone()),
                )
            })
            .collect()
    }

    pub(super) fn sync_browser_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let native_focus = self.browser_views.iter().find_map(|(id, browser_view)| {
            (!self.browser.is_hidden(id) && browser_view.view.focus_handle(cx).is_focused(window))
                .then_some(id.clone())
        });
        let Some(id) = native_focus else {
            return;
        };
        let mut focus_changed = self.focused_block.take().is_some();
        if let Some(slot) = self.browser.slot(&id).map(str::to_owned) {
            let pane = pane_presentation::pane_id_from_view_slot(&slot);
            if (self.model.tab_of(pane).is_some()
                || terminal_block(self.shown_chrome(), Some(pane)).is_some())
                && self.focused_pane.as_deref() != Some(pane)
            {
                self.model.focus_pane(pane);
                self.focused_pane = Some(pane.to_owned());
                self.synced_model_pane = self.model.focused_pane();
                focus_changed = true;
            }
        }
        if focus_changed {
            self.publish(cx);
        }
    }
}

impl Drop for AppWindow {
    fn drop(&mut self) {
        // close_browsers detaches GPUI native views before shutting down their host.
        self.close_browsers();
    }
}
