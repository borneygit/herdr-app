//! Owns instances and rejects callbacks from destroyed or replaced generations.

use super::{args, state_key, BrowserEvent, BrowserHost, BrowserInsets, BrowserInstanceState, HiddenReason, BrowserPageState};
use serde_json::Value;
use std::collections::BTreeMap;

type Updates = Vec<(String, Option<Value>)>;

struct Instance {
    generation: u64,
    state: BrowserInstanceState,
    #[allow(dead_code)] // Retained for the upcoming frame reconciler.
    insets: BrowserInsets,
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
        let url = if name == "browser.navigate" {
            Some(args::url(arguments)?)
        } else {
            None
        };
        self.require_supported()?;
        if !self.instances.contains_key(id) {
            return Err(format!("unknown browser id {id:?}"));
        }
        match name {
            "browser.navigate" => self
                .host
                .navigate(id, url.expect("navigate validated its URL"))?,
            "browser.back" => self.host.back(id)?,
            "browser.forward" => self.host.forward(id)?,
            "browser.reload" => self.host.reload(id)?,
            "browser.stop" => self.host.stop(id)?,
            "browser.focus" => self.host.focus(id)?,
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
        let url = if arguments.get("url").is_some() {
            args::url(arguments)?
        } else {
            "about:blank"
        };
        let insets = args::insets(arguments)?;
        self.require_supported()?;
        if self.instances.contains_key(id) {
            if arguments.get("url").is_some() {
                self.host.navigate(id, url)?;
            }
            let instance = self.instances.get_mut(id).expect("instance checked above");
            instance.insets = insets;
            if instance.state.slot == slot {
                return Ok(Vec::new());
            }
            instance.state.slot = slot.into();
            instance.state.visible = false;
            instance.state.hidden_reason = Some(HiddenReason::SlotHidden);
            return Ok(vec![(state_key(id), Some(instance.state.value()))]);
        }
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
            visible: false,
            hidden_reason: Some(HiddenReason::SlotHidden),
        };
        let updates = vec![(state_key(id), Some(state.value()))];
        self.instances.insert(
            id.into(),
            Instance {
                generation: self.generation,
                state,
                insets,
            },
        );
        Ok(updates)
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
            before
                .entry(event.id)
                .or_insert_with(|| instance.state.value());
            let state = &mut instance.state;
            state.page = event.page;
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

impl Drop for BrowserManager {
    fn drop(&mut self) {
        // AppWindow::drop calls shutdown first and logs teardown errors.
        let _ = self.shutdown();
    }
}
