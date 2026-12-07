//! Owns instances and rejects callbacks from destroyed or replaced generations.

use super::geometry::{content_rect, hidden_reason};
use super::policy;
use super::{
    BrowserEvent, BrowserHost, BrowserInsets, BrowserInstanceState, BrowserPageState,
    BrowserPageUpdate, BrowserRect, BrowserReply, EvalRequest, HiddenReason, args, state_key,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::{ffi::c_void, ptr::NonNull};

type Updates = Vec<(String, Option<Value>)>;

struct Instance {
    generation: u64,
    state: BrowserInstanceState,
    insets: BrowserInsets,
    hidden: bool,
    sent_frame: Option<(BrowserRect, bool)>,
    last_sync_error: Option<String>,
    pending_destroy: bool,
    active_navigation: Option<usize>,
}

pub(crate) struct BrowserManager {
    host: Box<dyn BrowserHost>,
    instances: BTreeMap<String, Instance>,
    generation: u64,
}

impl BrowserManager {
    pub fn new(host: Box<dyn BrowserHost>) -> Self {
        Self {
            host,
            instances: BTreeMap::new(),
            generation: 0,
        }
    }

    pub fn capabilities(&self) -> Value {
        self.host.capabilities().value()
    }

    pub fn list(&self) -> Value {
        let browsers: Vec<Value> = self
            .instances
            .values()
            .filter(|instance| !instance.pending_destroy)
            .map(|instance| instance.state.value())
            .collect();
        json!({ "browsers": browsers })
    }

    pub fn eval(&mut self, arguments: &Value, reply: BrowserReply) {
        let request = match self.prepare_eval(arguments) {
            Ok(request) => request,
            Err(error) => {
                let _ = reply.send(json!({ "error": error }));
                return;
            }
        };
        let (id, eval_request) = request;
        let preview = script_preview(&eval_request.script, 100);
        tracing::debug!(id = %id, world = ?eval_request.world, timeout_ms = eval_request.timeout_ms, preview = %preview, "browser.eval");
        self.host.eval(&id, eval_request, reply);
    }

    pub fn screenshot(&mut self, arguments: &Value, reply: BrowserReply) {
        let request = match self.prepare_screenshot(arguments) {
            Ok(request) => request,
            Err(error) => {
                let _ = reply.send(json!({ "error": error }));
                return;
            }
        };
        let (id, path) = request;
        self.host.screenshot(&id, path, reply);
    }

    fn prepare_eval(&self, arguments: &Value) -> Result<(String, EvalRequest), String> {
        let id = args::id(arguments)?;
        let script = args::script(arguments)?;
        let timeout_ms = args::timeout_ms(arguments)?;
        let world = args::eval_world(arguments)?;
        self.require_supported()?;
        let instance = self
            .instances
            .get(id)
            .ok_or_else(|| format!("unknown browser id {id:?}"))?;
        if instance.pending_destroy {
            return Err(format!("browser {id:?} is pending destruction"));
        }
        Ok((
            id.to_owned(),
            EvalRequest {
                script: script.to_owned(),
                timeout_ms,
                world,
            },
        ))
    }

    fn prepare_screenshot(&self, arguments: &Value) -> Result<(String, std::path::PathBuf), String> {
        let id = args::id(arguments)?;
        let path = args::screenshot_path(arguments)?;
        self.require_supported()?;
        let instance = self
            .instances
            .get(id)
            .ok_or_else(|| format!("unknown browser id {id:?}"))?;
        if instance.pending_destroy {
            return Err(format!("browser {id:?} is pending destruction"));
        }
        if !instance.state.visible {
            let reason = instance
                .state
                .hidden_reason
                .map(HiddenReason::name)
                .unwrap_or("not-laid-out");
            return Err(format!(
                "browser {id:?} is hidden ({reason}); show or focus it before taking a screenshot"
            ));
        }
        Ok((id.to_owned(), path))
    }

    pub fn has_slot(&self, slot: &str) -> bool {
        self.instances
            .values()
            .any(|instance| !instance.pending_destroy && instance.state.slot == slot)
    }

    pub fn active_instances(&self) -> impl Iterator<Item = (&str, u64)> {
        self.instances.iter().filter_map(|(id, instance)| {
            (!instance.pending_destroy).then_some((id.as_str(), instance.generation))
        })
    }

    pub fn slot_instances(&self, slot: &str) -> impl Iterator<Item = (&str, u64)> {
        self.instances.iter().filter_map(move |(id, instance)| {
            (!instance.pending_destroy && !instance.hidden && instance.state.slot == slot)
                .then_some((id.as_str(), instance.generation))
        })
    }

    pub fn is_hidden(&self, id: &str) -> bool {
        self.instances.get(id).is_some_and(|instance| instance.hidden)
    }

    pub fn slot(&self, id: &str) -> Option<&str> {
        self.instances
            .get(id)
            .map(|instance| instance.state.slot.as_str())
    }

    pub fn insets(&self, id: &str) -> Option<BrowserInsets> {
        self.instances.get(id).map(|instance| instance.insets)
    }

    pub fn native_view(&self, id: &str) -> Option<NonNull<c_void>> {
        self.host.native_view(id)
    }

    pub fn generation(&self, id: &str) -> Option<u64> {
        self.instances.get(id).map(|instance| instance.generation)
    }

    pub fn pending_destroy(&self, id: &str) -> bool {
        self.instances
            .get(id)
            .is_some_and(|instance| instance.pending_destroy)
    }

    fn require_supported(&self) -> Result<(), String> {
        let capabilities = self.host.capabilities();
        if capabilities.supported {
            return Ok(());
        }
        Err(capabilities
            .reason
            .unwrap_or_else(|| format!("browser is not supported on {}", capabilities.platform)))
    }

    /// Validates before invoking the host. A rejected operation leaves state unchanged.
    /// Page state after navigation comes exclusively from host events.
    pub fn command(&mut self, name: &str, arguments: &Value) -> Result<Updates, String> {
        let id = args::id(arguments)?;
        if name == "browser.attach" {
            return self.attach(id, arguments);
        }
        self.require_supported()?;
        let require_instance = || {
            self.instances
                .contains_key(id)
                .then_some(())
                .ok_or_else(|| format!("unknown browser id {id:?}"))
        };
        if name == "browser.navigate" {
            let url = args::string(arguments, "url")?;
            let url_policy = policy::prepare_command_url(url)?;
            require_instance()?;
            url_policy.finish()?;
            self.host.navigate(id, url)?;
            return Ok(Vec::new());
        }
        require_instance()?;
        match name {
            "browser.back" => self.host.back(id)?,
            "browser.forward" => self.host.forward(id)?,
            "browser.reload" => self.host.reload(id)?,
            "browser.stop" => self.host.stop(id)?,
            "browser.focus" => {
                let instance = self.instances.get(id).expect("instance checked above");
                if instance.pending_destroy {
                    return Err(format!("browser {id:?} is pending destruction"));
                }
                if !instance.state.visible {
                    return Err(format!("browser {id:?} is not visible"));
                }
                self.host.focus(id)?;
            }
            "browser.destroy" => {
                self.host.destroy(id)?;
                self.instances.remove(id);
                return Ok(vec![(state_key(id), None)]);
            }
            _ => return Err(format!("unknown browser command {name:?}")),
        }
        Ok(Vec::new())
    }

    fn attach(&mut self, id: &str, arguments: &Value) -> Result<Updates, String> {
        let slot = args::slot(arguments)?;
        self.require_supported()?;
        let url = if arguments.get("url").is_some() {
            args::string(arguments, "url")?
        } else {
            "about:blank"
        };
        let url_policy = policy::prepare_command_url(url)?;
        let insets = args::insets(arguments)?;
        let hidden = args::hidden(arguments)?;
        url_policy.finish()?;
        if self.instances.contains_key(id) {
            return self.rebind(id, slot, url, insets, hidden, arguments.get("url").is_some());
        }
        let hidden = hidden.unwrap_or(false);
        self.generation = self
            .generation
            .checked_add(1)
            .ok_or("browser generation exhausted")?;
        self.host.create(id, self.generation, url)?;
        let state = BrowserInstanceState {
            id: id.into(),
            slot: slot.into(),
            page: BrowserPageState {
                url: url.into(),
                ..Default::default()
            },
            error: None,
            visible: false,
            hidden_reason: Some(if hidden {
                HiddenReason::Hidden
            } else {
                HiddenReason::SlotHidden
            }),
        };
        let updates = vec![(state_key(id), Some(state.value()))];
        self.instances.insert(
            id.into(),
            Instance {
                generation: self.generation,
                state,
                insets,
                hidden,
                sent_frame: None,
                last_sync_error: None,
                pending_destroy: false,
                active_navigation: None,
            },
        );
        Ok(updates)
    }

    fn rebind(
        &mut self,
        id: &str,
        slot: &str,
        url: &str,
        insets: BrowserInsets,
        hidden: Option<bool>,
        navigate: bool,
    ) -> Result<Updates, String> {
        if navigate {
            self.host.navigate(id, url)?;
        }
        let instance = self.instances.get_mut(id).expect("instance checked above");
        let next_hidden = hidden.unwrap_or(instance.hidden);
        let slot_changed = instance.state.slot != slot;
        let hidden_changed = instance.hidden != next_hidden;
        instance.insets = insets;
        instance.hidden = next_hidden;
        instance.last_sync_error = None;
        instance.pending_destroy = false;
        if !slot_changed && !hidden_changed {
            return Ok(Vec::new());
        }
        if slot_changed {
            instance.state.slot = slot.into();
        }
        instance.state.visible = false;
        instance.state.hidden_reason = Some(if next_hidden {
            HiddenReason::Hidden
        } else {
            HiddenReason::SlotHidden
        });
        Ok(vec![(state_key(id), Some(instance.state.value()))])
    }

    /// Reconciles measured slot bounds and visibility at the end of a frame.
    pub fn reconcile_frame(
        &mut self,
        bounds: &BTreeMap<String, BrowserRect>,
        window_visible: bool,
        overlay_visible: bool,
    ) -> (Updates, Vec<String>) {
        let mut updates = Vec::new();
        let mut errors = Vec::new();
        for (id, instance) in &mut self.instances {
            let measured = (!instance.pending_destroy && !instance.hidden)
                .then(|| bounds.get(&instance.state.slot).copied())
                .flatten();
            let rect = measured.and_then(|rect| content_rect(rect, instance.insets));
            let reason = hidden_reason(
                window_visible,
                overlay_visible,
                instance.hidden,
                measured.is_some(),
                rect.is_some(),
            );
            let visible = reason.is_none();
            let frame = rect
                .map(|rect| (rect, visible))
                .or_else(|| instance.sent_frame.map(|(rect, _)| (rect, false)));
            let accepted = instance.sync_frame(&mut *self.host, id, frame, &mut errors);
            if accepted
                && (instance.state.visible != visible || instance.state.hidden_reason != reason)
            {
                instance.state.visible = visible;
                instance.state.hidden_reason = reason;
                updates.push((state_key(id), Some(instance.state.value())));
            }
        }
        (updates, errors)
    }

    /// Destroys instances whose slots are no longer owned by the layout.
    pub fn reconcile_owned(&mut self, owned: &HashSet<String>) -> (Updates, Vec<String>) {
        self.reconcile_owned_with_replacements(owned, &HashSet::new())
    }

    /// Reconciles ownership and slots whose loaded mod identity changed in one pass.
    pub fn reconcile_owned_with_replacements(
        &mut self,
        owned: &HashSet<String>,
        replaced: &HashSet<String>,
    ) -> (Updates, Vec<String>) {
        let gone: Vec<String> = self
            .instances
            .iter()
            .filter(|(_, instance)| {
                instance.pending_destroy
                    || !owned.contains(&instance.state.slot)
                    || replaced.contains(&instance.state.slot)
            })
            .map(|(id, _)| id.clone())
            .collect();
        self.destroy_ids(gone)
    }

    /// Destroys instances occupying slots whose mod identity was replaced.
    pub fn destroy_slots(&mut self, slots: &HashSet<String>) -> (Updates, Vec<String>) {
        let ids: Vec<String> = self
            .instances
            .iter()
            .filter(|(_, instance)| slots.contains(&instance.state.slot))
            .map(|(id, _)| id.clone())
            .collect();
        self.destroy_ids(ids)
    }

    fn destroy_ids(&mut self, ids: impl IntoIterator<Item = String>) -> (Updates, Vec<String>) {
        let mut updates = Vec::new();
        let mut errors = Vec::new();
        for id in ids {
            let result = self.host.destroy(&id);
            match result {
                Ok(()) => {
                    self.instances.remove(&id);
                    updates.push((state_key(&id), None));
                }
                Err(error) => {
                    if let Some(instance) = self.instances.get_mut(&id) {
                        instance.pending_destroy = true;
                    }
                    errors.push(format!("browser {id:?}: {error}"));
                }
            }
        }
        (updates, errors)
    }

    /// Coalesces a received batch to each instance's final changed snapshot.
    pub fn apply_events(&mut self, events: impl IntoIterator<Item = BrowserEvent>) -> Updates {
        let mut before = BTreeMap::new();
        for event in events {
            let Some(instance) = self.instances.get_mut(&event.id) else {
                continue;
            };
            if event.generation != instance.generation {
                continue;
            }
            if let BrowserPageUpdate::Finished(id) | BrowserPageUpdate::Failed(id, _) =
                &event.update
                && instance.active_navigation != Some(*id)
            {
                continue;
            }
            before
                .entry(event.id)
                .or_insert_with(|| instance.state.value());
            instance.state.page = event.page;
            instance.apply_page_update(event.update);
        }
        before
            .into_iter()
            .filter_map(|(id, old)| {
                let value = self.instances.get(&id)?.state.value();
                (old != value).then(|| (state_key(&id), Some(value)))
            })
            .collect()
    }

    /// Removes all transient state and attempts every native teardown, even on errors.
    pub fn shutdown(&mut self) -> (Updates, Vec<String>) {
        let mut updates = Vec::new();
        let mut errors = Vec::new();
        for (id, _) in std::mem::take(&mut self.instances) {
            if let Err(error) = self.host.destroy(&id) {
                errors.push(format!("browser {id:?}: {error}"))
            }
            updates.push((state_key(&id), None));
        }
        (updates, errors)
    }
}

fn script_preview(script: &str, max_chars: usize) -> String {
    let single_line: String = script
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .take(max_chars)
        .collect();
    single_line.trim().to_owned()
}

impl Instance {
    fn apply_page_update(&mut self, update: BrowserPageUpdate) {
        match update {
            BrowserPageUpdate::Keep => {}
            BrowserPageUpdate::Set(error) => self.state.error = Some(error),
            BrowserPageUpdate::Started(id) => {
                self.active_navigation = Some(id);
                self.state.error = None;
            }
            BrowserPageUpdate::Finished(_) => {
                self.active_navigation = None;
                self.state.error = None;
            }
            BrowserPageUpdate::Failed(_, error) => {
                self.active_navigation = None;
                self.state.error = Some(error);
            }
            BrowserPageUpdate::ProcessTerminated => {
                self.active_navigation = None;
                self.state.error = Some("web content process terminated".into());
            }
        }
    }

    fn sync_frame(
        &mut self,
        host: &mut dyn BrowserHost,
        id: &str,
        frame: Option<(BrowserRect, bool)>,
        errors: &mut Vec<String>,
    ) -> bool {
        let Some((rect, visible)) = frame else {
            return true;
        };
        if self.sent_frame == Some((rect, visible)) {
            self.last_sync_error = None;
            return true;
        }
        match host.sync_frame(id, rect, visible) {
            Ok(()) => {
                self.sent_frame = Some((rect, visible));
                self.last_sync_error = None;
                true
            }
            Err(error) => {
                if self.last_sync_error.as_deref() != Some(error.as_str()) {
                    errors.push(format!("browser {id:?}: {error}"));
                    self.last_sync_error = Some(error);
                }
                false
            }
        }
    }
}

impl Drop for BrowserManager {
    fn drop(&mut self) {
        // BrowserSurface closes first and logs teardown errors.
        let _ = self.shutdown();
    }
}
