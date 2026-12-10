//! Window-level Notch Island surface: bridges model sync, timers, and host events.

use super::*;
use crate::notch_island::{
    NotchIslandEngine, NotchIslandEvent, NotchIslandHost, NotchIslandSnapshot, ParentGroup,
    collect_parent_groups,
};

pub(super) struct NotchIslandSurface {
    engine: NotchIslandEngine,
    host: Box<dyn NotchIslandHost>,
    last_published: Option<NotchIslandSnapshot>,
    events_task: Option<Task<()>>,
    timer_task: Option<Task<()>>,
    shutdown_done: bool,
}

impl NotchIslandSurface {
    pub(super) fn for_window() -> (Self, async_channel::Receiver<NotchIslandEvent>) {
        let (sender, receiver) = async_channel::unbounded::<NotchIslandEvent>();
        let host = crate::notch_island::platform_host(sender);
        (Self::with_host(host), receiver)
    }

    pub(super) fn with_host(host: Box<dyn NotchIslandHost>) -> Self {
        Self {
            engine: NotchIslandEngine::default(),
            host,
            last_published: None,
            events_task: None,
            timer_task: None,
            shutdown_done: false,
        }
    }

    pub(super) fn start_events(
        &mut self,
        receiver: async_channel::Receiver<NotchIslandEvent>,
        window: &mut Window,
        cx: &mut Context<AppWindow>,
    ) {
        self.events_task = Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok(first) = receiver.recv().await {
                let mut events = vec![first];
                while let Ok(event) = receiver.try_recv() {
                    events.push(event);
                }
                if this
                    .update_in(cx, |this, window, cx| {
                        for event in events {
                            this.handle_notch_island_event(event, window, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn publish_if_changed(&mut self) {
        let snapshot = self.engine.snapshot();
        if self.last_published.as_ref() != Some(&snapshot) {
            self.host.publish(&snapshot);
            self.last_published = Some(snapshot);
        }
    }

    fn arm_timer(&mut self, cx: &mut Context<AppWindow>) {
        self.timer_task = None;
        let Some(deadline) = self.engine.next_deadline() else {
            return;
        };
        let delay = deadline.saturating_duration_since(cx.background_executor().now());
        self.timer_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| this.tick_notch_island(cx));
        }));
    }

    pub(super) fn sync_and_publish(
        &mut self,
        groups: Vec<ParentGroup>,
        enabled: bool,
        app_active: bool,
        allow_peek: bool,
        cx: &mut Context<AppWindow>,
    ) {
        let now = cx.background_executor().now();
        self.engine
            .sync(groups, enabled, app_active, allow_peek, now);
        self.publish_if_changed();
        self.arm_timer(cx);
    }

    pub(super) fn shutdown(&mut self) {
        self.events_task = None;
        self.timer_task = None;
        if !self.shutdown_done {
            self.shutdown_done = true;
            self.host.shutdown();
        }
    }
}

impl Drop for NotchIslandSurface {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl AppWindow {
    pub(super) fn sync_notch_island(&mut self, cx: &mut Context<Self>) {
        let groups = collect_parent_groups(&self.model, &self.live, &home());
        let enabled = self.person.notch_island_enabled();
        self.notch_island.sync_and_publish(
            groups,
            enabled,
            self.window_active,
            self.listed_once,
            cx,
        );
    }

    pub(super) fn tick_notch_island(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        self.notch_island.engine.tick(now);
        self.notch_island.publish_if_changed();
        self.notch_island.arm_timer(cx);
    }

    pub(crate) fn shutdown_notch_island(&mut self) {
        self.notch_island.shutdown();
    }

    fn mark_agent_seen(&mut self, addr: &str, cx: &mut Context<Self>) -> bool {
        if self.model.status(addr) != Some("done") {
            return false;
        }
        let mut changed = self.model.mark_seen(&[addr.to_owned()]);
        if let Some(agent) = self.model.agents.get(addr) {
            let turn = agent.turn;
            let live_agent = self.live.contains_key(addr);
            let needs_turn = agent.seen_turn.is_some_and(|s| s < turn)
                || (turn > 0 && live_agent && agent.seen_turn.is_none());
            if needs_turn {
                changed |= self.model.set_turn(addr, turn, Some(turn));
                self.written_seen.insert(addr.to_owned(), turn);
                if live_agent {
                    let core = self.core.clone();
                    let addr = addr.to_owned();
                    cx.background_executor()
                        .spawn(async move {
                            let params = json!({
                                "terminal": addr,
                                "labels": { "herdr.seen": turn.to_string() },
                            });
                            if let Err(e) = core.call("terminal.label", params) {
                                tracing::warn!("seen label for {addr}: {e:#}");
                            }
                        })
                        .detach();
                }
            }
        }
        changed
    }

    fn handle_notch_island_event(
        &mut self,
        event: NotchIslandEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            NotchIslandEvent::HoverEnter => {
                let now = cx.background_executor().now();
                self.notch_island.engine.on_hover_enter(now);
                self.notch_island.publish_if_changed();
                self.notch_island.arm_timer(cx);
            }
            NotchIslandEvent::HoverLeave => {
                let now = cx.background_executor().now();
                self.notch_island.engine.on_hover_leave(now);
                self.notch_island.publish_if_changed();
                self.notch_island.arm_timer(cx);
            }
            NotchIslandEvent::ClickWings => {
                self.notch_island.engine.on_click_wings();
                self.notch_island.publish_if_changed();
                self.notch_island.arm_timer(cx);
            }
            NotchIslandEvent::ClickOutside | NotchIslandEvent::Escape => {
                self.notch_island.engine.on_collapse_immediate();
                self.notch_island.publish_if_changed();
                self.notch_island.arm_timer(cx);
            }
            NotchIslandEvent::FocusAgent { address } => {
                self.notch_island.engine.on_collapse_immediate();
                self.notch_island.arm_timer(cx);
                cx.activate(true);
                window.activate_window();
                if self.model.status(&address) == Some("done") {
                    self.mark_agent_seen(&address, cx);
                }
                if self.model.pane_of(&address).is_none() {
                    let root = self.root_agent(&address);
                    if let Some(pane) = self.model.pane_of(&root) {
                        self.model.focus_pane(&pane);
                    }
                }
                if self.live.contains_key(&address) {
                    self.run("agent.focus", json!({ "terminal": address }), window, cx);
                } else if self.model.pane_of(&address).is_some() {
                    self.focus_agent(&address);
                    self.sync(window, cx);
                } else {
                    self.sync(window, cx);
                }
            }
            NotchIslandEvent::DismissDone { address } => {
                if self.mark_agent_seen(&address, cx) {
                    self.sync(window, cx);
                }
            }
            NotchIslandEvent::MarkAllDoneSeen => {
                let addrs = self.notch_island.engine.done_addresses();
                let mut changed = false;
                for addr in addrs {
                    changed |= self.mark_agent_seen(&addr, cx);
                }
                if changed {
                    self.sync(window, cx);
                }
            }
        }
    }
}
