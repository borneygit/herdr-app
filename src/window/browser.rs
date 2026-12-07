//! Owns native browser attachments, slot geometry, and transient mod state.

use super::*;
use crate::browser::{BrowserEvent, BrowserManager, BrowserRect, CAPABILITIES_KEY};

struct BrowserView {
    generation: u64,
    view: NativeView,
}

pub(super) struct FrameVisibility {
    pub window_visible: bool,
    pub overlay_visible: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum BrowserFocusEffect {
    None,
    FocusedBrowser,
    HiddenFocusedBrowser,
}

pub(super) struct BrowserSurface {
    manager: BrowserManager,
    bounds: Rc<RefCell<BTreeMap<String, BrowserRect>>>,
    views: HashMap<String, BrowserView>,
    failed_views: HashMap<String, u64>,
    events_task: Option<Task<()>>,
}

impl BrowserSurface {
    pub(super) fn new(manager: BrowserManager) -> Self {
        Self {
            manager,
            bounds: Default::default(),
            views: HashMap::new(),
            failed_views: HashMap::new(),
            events_task: None,
        }
    }

    /// Creates the surface and its platform callback receiver.
    pub(super) fn for_window(window: &Window) -> (Self, async_channel::Receiver<BrowserEvent>) {
        let (sender, receiver) = async_channel::unbounded::<BrowserEvent>();
        // Linux has no browser host or raw-window-handle dependency; test windows also fail this probe.
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        let native_window = raw_window_handle::HasWindowHandle::window_handle(window).is_ok();
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let native_window = {
            let _ = window;
            false
        };
        let host = crate::browser::platform_host(native_window, sender);
        (Self::new(BrowserManager::new(host)), receiver)
    }

    pub(super) fn clear_bounds(&self) {
        self.bounds.borrow_mut().clear();
    }

    /// Measures a browser slot in window-content coordinates during prepaint.
    pub(super) fn measure_slot(&self, slot: &str) -> Option<Canvas<()>> {
        if !self.manager.has_slot(slot) {
            return None;
        }
        let slot = slot.to_owned();
        let bounds = self.bounds.clone();
        Some(
            canvas(
                move |rect, window, _| {
                    let rect = rect.intersect(&window.content_mask().bounds);
                    if rect.is_empty() {
                        return;
                    }
                    bounds.borrow_mut().insert(
                        slot,
                        BrowserRect {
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
            .size_full(),
        )
    }

    /// Reconciles browser geometry and visibility after the current frame prepaint.
    pub(super) fn reconcile_frame(&mut self, visibility: FrameVisibility) {
        let bounds = self.bounds.borrow().clone();
        let (updates, errors) = self.manager.reconcile_frame(
            &bounds,
            visibility.window_visible,
            visibility.overlay_visible,
        );
        Self::publish(updates, errors);
    }

    /// Removes browser instances whose slots are no longer owned by the layout.
    pub(super) fn reconcile_owned(&mut self, owned: impl IntoIterator<Item = String>) {
        let owned: HashSet<String> = owned.into_iter().collect();
        let (updates, errors) = self.manager.reconcile_owned(&owned);
        self.finish_ownership_change(updates, errors);
    }

    /// Also removes browsers whose owning mod copies were replaced in place.
    pub(super) fn reconcile_owned_with_replacements(
        &mut self,
        owned: impl IntoIterator<Item = String>,
        replaced: &HashSet<String>,
    ) {
        let owned: HashSet<String> = owned.into_iter().collect();
        let (updates, errors) = self
            .manager
            .reconcile_owned_with_replacements(&owned, replaced);
        self.finish_ownership_change(updates, errors);
    }

    /// Removes browser instances whose mod copies were replaced in place.
    pub(super) fn destroy_slots(&mut self, slots: impl IntoIterator<Item = String>) {
        let slots: HashSet<String> = slots.into_iter().collect();
        let (updates, errors) = self.manager.destroy_slots(&slots);
        self.finish_ownership_change(updates, errors);
    }

    fn finish_ownership_change(
        &mut self,
        updates: Vec<(String, Option<Value>)>,
        errors: Vec<String>,
    ) {
        Self::publish(updates, errors);
        self.prune_views();
    }

    fn publish(updates: Vec<(String, Option<Value>)>, errors: impl IntoIterator<Item = String>) {
        if !updates.is_empty() {
            mods::set_ephemeral_many(updates);
        }
        for error in errors {
            tracing::warn!("{error}");
        }
    }

    /// Publishes browser capabilities and drains host events into transient mod state.
    pub(super) fn start_events(
        &mut self,
        receiver: async_channel::Receiver<BrowserEvent>,
        window: &mut Window,
        cx: &mut Context<AppWindow>,
    ) {
        Self::publish(
            vec![(CAPABILITIES_KEY.into(), Some(self.manager.capabilities()))],
            [],
        );
        self.events_task = Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok(first) = receiver.recv().await {
                let mut events = vec![first];
                while let Ok(event) = receiver.try_recv() {
                    events.push(event);
                }
                if this
                    .update_in(cx, |this, _, _cx| {
                        this.browser.apply_events(events);
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    pub(super) fn apply_events(&mut self, events: Vec<BrowserEvent>) {
        let updates = self.manager.apply_events(events);
        Self::publish(updates, []);
    }

    /// Runs a command or delegates its reply to the host; returns any window-level focus effect.
    pub(super) fn run_command(
        &mut self,
        window: &mut Window,
        name: &str,
        args: &Value,
        reply: &mut Option<std::sync::mpsc::Sender<Value>>,
        cx: &mut Context<AppWindow>,
    ) -> (Option<Value>, BrowserFocusEffect) {
        match name {
            "browser.list" => return (Some(self.manager.list()), BrowserFocusEffect::None),
            "browser.eval" => {
                let Some(tx) = reply.take() else {
                    return (
                        Some(json!({
                            "error": "browser.eval: control-only command; use `herdr-app do browser.eval`"
                        })),
                        BrowserFocusEffect::None,
                    );
                };
                self.manager.eval(args, tx);
                return (None, BrowserFocusEffect::None);
            }
            "browser.screenshot" => {
                let Some(tx) = reply.take() else {
                    return (
                        Some(json!({
                            "error": "browser.screenshot: control-only command; use `herdr-app do browser.screenshot`"
                        })),
                        BrowserFocusEffect::None,
                    );
                };
                self.manager.screenshot(args, tx);
                return (None, BrowserFocusEffect::None);
            }
            _ => {}
        }
        let updates = match self.manager.command(name, args) {
            Ok(updates) => updates,
            Err(error) => return (Some(json!({ "error": error })), BrowserFocusEffect::None),
        };
        Self::publish(updates, []);
        self.sync_views(window, cx);
        let mut focus_effect = BrowserFocusEffect::None;
        if let Some(id) = args.get("id").and_then(Value::as_str)
            && let Some(browser_view) = self.views.get(id)
        {
            if name == "browser.focus" {
                browser_view.view.focus_handle(cx).focus(window, cx);
                focus_effect = BrowserFocusEffect::FocusedBrowser;
            } else if name == "browser.attach"
                && self.manager.is_hidden(id)
                && browser_view.view.focus_handle(cx).is_focused(window)
            {
                focus_effect = BrowserFocusEffect::HiddenFocusedBrowser;
            }
        }
        cx.notify();
        (Some(json!({ "ok": true })), focus_effect)
    }

    /// Releases native attachments before shutting down the browser host and clearing snapshots.
    pub(super) fn close(&mut self) {
        self.events_task = None;
        self.views.clear();
        self.failed_views.clear();
        let (updates, errors) = self.manager.shutdown();
        Self::publish(updates, errors);
    }

    /// Attaches each live generation once; failed attachments are logged once and retried only for a new generation.
    pub(super) fn sync_views(&mut self, window: &mut Window, cx: &mut Context<AppWindow>) {
        self.prune_views();
        let desired: Vec<_> = self
            .manager
            .active_instances()
            .filter_map(|(id, generation)| {
                self.manager
                    .native_view(id)
                    .map(|view| (id.to_owned(), generation, view))
            })
            .collect();
        for (id, generation, pointer) in desired {
            if self.views.contains_key(&id) || self.failed_views.get(&id) == Some(&generation) {
                continue;
            }
            // SAFETY: At attachment time the host owns a live, standalone NSView for
            // this generation. GPUI retains it for the NativeView's lifetime and
            // exclusively controls its hierarchy, frame, and hidden state.
            // BrowserSurface::close releases all attachments before shutting down the window's
            // browser host. TestWindow never dereferences its placeholder pointer.
            let view = match unsafe { NativeView::new(pointer, window, cx) } {
                Ok(view) => view,
                Err(error) => {
                    tracing::warn!(%id, generation, %error, "browser native view attachment failed");
                    self.failed_views.insert(id, generation);
                    continue;
                }
            };
            view.set_background(c("background"), cx);
            #[cfg(target_os = "macos")]
            crate::macos::reserve_browser_actions(&view);
            self.views.insert(id, BrowserView { generation, view });
        }
    }

    /// Releases attachments and failed attempts when their generation disappears or enters pending destruction.
    fn prune_views(&mut self) {
        let live = |id: &str, generation: u64| {
            self.manager.generation(id) == Some(generation)
                && !self.manager.pending_destroy(id)
                && self.manager.native_view(id).is_some()
        };
        self.views.retain(|id, view| live(id, view.generation));
        self.failed_views
            .retain(|id, generation| live(id, *generation));
    }

    pub(super) fn native_children(&self, slot: &str, overlay_visible: bool) -> Vec<Div> {
        if overlay_visible {
            return Vec::new();
        }
        self.manager
            .slot_instances(slot)
            .filter_map(|(id, _)| {
                let insets = self.manager.insets(id)?;
                let browser_view = self.views.get(id)?;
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

    /// Distinguishes no focused view from a focused view whose slot is no longer available.
    pub(super) fn focused_browser(&self, window: &Window, cx: &App) -> Option<Option<&str>> {
        let id = self.views.iter().find_map(|(id, browser_view)| {
            (!self.manager.is_hidden(id) && browser_view.view.focus_handle(cx).is_focused(window))
                .then_some(id)
        })?;
        Some(self.manager.slot(id))
    }

    #[cfg(test)]
    pub(super) fn focused_slot(&self, window: &Window, cx: &App) -> Option<&str> {
        self.focused_browser(window, cx).flatten()
    }

    #[cfg(test)]
    pub(super) fn has_measured_bounds(&self, slot: &str) -> bool {
        self.bounds.borrow().contains_key(slot)
    }

    #[cfg(test)]
    pub(super) fn is_view_focused(&self, id: &str, window: &Window, cx: &App) -> bool {
        self.views
            .get(id)
            .is_some_and(|browser_view| browser_view.view.focus_handle(cx).is_focused(window))
    }
}

impl Drop for BrowserSurface {
    fn drop(&mut self) {
        self.close();
    }
}

impl AppWindow {
    pub(super) fn run_browser_command(
        &mut self,
        window: &mut Window,
        name: &str,
        args: &Value,
        reply: &mut Option<std::sync::mpsc::Sender<Value>>,
        cx: &mut Context<Self>,
    ) -> Option<Value> {
        let (response, focus_effect) = self.browser.run_command(window, name, args, reply, cx);
        match focus_effect {
            BrowserFocusEffect::None => {}
            BrowserFocusEffect::FocusedBrowser => self.focused_block = None,
            BrowserFocusEffect::HiddenFocusedBrowser => self.focus.focus(window, cx),
        }
        response
    }

    pub(super) fn has_blocking_overlay(&self) -> bool {
        self.overlays
            .iter()
            .any(|overlay| overlay.kind != OverlayKind::Toast)
    }

    pub(super) fn reconcile_browser_frame(&mut self, window: &Window) {
        let overlay_visible = self.has_blocking_overlay();
        self.browser.reconcile_frame(FrameVisibility {
            window_visible: window.is_visible(),
            overlay_visible,
        });
    }

    pub(super) fn sync_browser_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slot) = self.browser.focused_browser(window, cx) else {
            return;
        };
        let mut focus_changed = self.focused_block.take().is_some();
        if let Some(slot) = slot {
            let pane = pane_presentation::pane_id_from_view_slot(slot);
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
