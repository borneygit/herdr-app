//! Adapts host events and command replies to the app's transient mod state.

use super::*;
use crate::browser::{BrowserEvent, BrowserManager, CAPABILITIES_KEY};

/// Creates the platform browser manager and its callback receiver.
pub(super) fn platform_manager() -> (BrowserManager, async_channel::Receiver<BrowserEvent>) {
    let (sender, receiver) = async_channel::unbounded::<BrowserEvent>();
    (
        BrowserManager::new(crate::browser::platform_host(sender)),
        receiver,
    )
}

impl AppWindow {
    fn publish_browser(&mut self, updates: Vec<(String, Option<Value>)>, _cx: &mut Context<Self>) {
        mods::set_ephemeral_many(updates);
    }

    /// Publishes browser capabilities and drains host events into transient mod state.
    pub(super) fn start_browser_events(
        &mut self,
        receiver: async_channel::Receiver<BrowserEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.publish_browser(
            vec![(
                CAPABILITIES_KEY.into(),
                Some(self.browser.capabilities()),
            )],
            cx,
        );
        self._tasks.push(cx.spawn_in(window, async move |this, cx| {
            while let Ok(first) = receiver.recv().await {
                let mut events = vec![first];
                while let Ok(event) = receiver.try_recv() {
                    events.push(event);
                }
                if this
                    .update_in(cx, |this, _, cx| {
                        let updates = this.browser.apply_events(events);
                        this.publish_browser(updates, cx);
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
                self.publish_browser(updates, cx);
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
