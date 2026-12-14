//! Window-level Notch Island surface: bridges model sync, timers, and host events.

use super::*;
use crate::notch_island::{
    AgentStatus, NotchIslandEngine, NotchIslandEvent, NotchIslandHost, NotchIslandSnapshot,
    ParentGroup, collect_parent_groups,
};

pub(super) struct NotchIslandSurface {
    engine: NotchIslandEngine,
    host: Box<dyn NotchIslandHost>,
    last_published: Option<NotchIslandSnapshot>,
    report_msgs: HashMap<String, String>,
    events_task: Option<Task<()>>,
    timer_task: Option<Task<()>>,
    shutdown_done: bool,
}

impl NotchIslandSurface {
    pub(super) fn for_window(
        window: &Window,
        cx: &App,
    ) -> (Self, async_channel::Receiver<NotchIslandEvent>) {
        let (sender, receiver) = async_channel::unbounded::<NotchIslandEvent>();
        // Test windows lack a native window handle; skip AppKit NSPanel creation in tests.
        #[cfg(target_os = "macos")]
        let native_window = raw_window_handle::HasWindowHandle::window_handle(window).is_ok();
        #[cfg(not(target_os = "macos"))]
        let native_window = {
            let _ = window;
            false
        };
        let host = crate::notch_island::platform_host(native_window, sender, cx.svg_renderer());
        (Self::with_host(host), receiver)
    }

    pub(super) fn with_host(host: Box<dyn NotchIslandHost>) -> Self {
        Self {
            engine: NotchIslandEngine::default(),
            host,
            last_published: None,
            report_msgs: HashMap::new(),
            events_task: None,
            timer_task: None,
            shutdown_done: false,
        }
    }

    pub(super) fn is_noop(&self) -> bool {
        self.host.is_noop()
    }

    pub(super) fn start_events(
        &mut self,
        receiver: async_channel::Receiver<NotchIslandEvent>,
        window: &mut Window,
        cx: &mut Context<AppWindow>,
    ) {
        if self.is_noop() {
            return;
        }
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

    fn apply_transition(
        &mut self,
        cx: &mut Context<AppWindow>,
        mutate: impl FnOnce(&mut NotchIslandEngine, std::time::Instant),
    ) {
        let now = cx.background_executor().now();
        mutate(&mut self.engine, now);
        self.publish_if_changed();
        self.arm_timer(cx);
    }

    pub(super) fn sync_and_publish(
        &mut self,
        groups: Vec<ParentGroup>,
        enabled: bool,
        app_active: bool,
        allow_peek: bool,
        cx: &mut Context<AppWindow>,
    ) {
        self.apply_transition(cx, |engine, now| {
            engine.sync(groups, enabled, app_active, allow_peek, now);
        });
    }

    pub(super) fn tick(&mut self, cx: &mut Context<AppWindow>) {
        self.apply_transition(cx, |engine, now| engine.tick(now));
    }

    pub(super) fn hover_enter(&mut self, cx: &mut Context<AppWindow>) {
        self.apply_transition(cx, |engine, now| engine.on_hover_enter(now));
    }

    pub(super) fn hover_leave(&mut self, cx: &mut Context<AppWindow>) {
        self.apply_transition(cx, |engine, now| engine.on_hover_leave(now));
    }

    pub(super) fn click_wings(&mut self, cx: &mut Context<AppWindow>) {
        self.apply_transition(cx, |engine, _| engine.on_click_wings());
    }

    pub(super) fn collapse_immediate(&mut self, cx: &mut Context<AppWindow>) {
        self.apply_transition(cx, |engine, _| engine.on_collapse_immediate());
    }

    pub(super) fn collapse_before_sync(&mut self, cx: &mut Context<AppWindow>) {
        self.engine.on_collapse_immediate();
        self.arm_timer(cx);
    }

    pub(super) fn done_addresses(&self) -> Vec<String> {
        self.engine.done_addresses()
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
        if self.notch_island.is_noop() {
            return;
        }
        self.notch_island
            .report_msgs
            .retain(|addr, _| self.live.contains_key(addr));
        for (addr, rec) in &self.live {
            let status_word = rec.get("status").and_then(Value::as_str);
            if matches!(status_word, Some("blocked" | "error")) {
                continue;
            }
            if let Some(msg) = rec
                .pointer("/report/msg")
                .or_else(|| rec.pointer("/status/msg"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                self.notch_island
                    .report_msgs
                    .insert(addr.clone(), msg.to_owned());
            }
        }
        let live_titles: HashMap<String, String> = self
            .terms
            .values()
            .filter_map(|slot| {
                let title = slot.view.read(cx).title.clone();
                (!title.is_empty()).then(|| (slot.address.clone(), title))
            })
            .collect();
        let groups = collect_parent_groups(
            &self.model,
            &self.live,
            &live_titles,
            &self.notch_island.report_msgs,
            &home(),
        );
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
        self.notch_island.tick(cx);
    }

    pub(crate) fn shutdown_notch_island(&mut self) {
        self.notch_island.shutdown();
    }

    fn is_agent_done(&self, addr: &str) -> bool {
        AgentStatus::from_model_status(self.model.status(addr)) == Some(AgentStatus::Done)
    }

    fn mark_agent_seen(&mut self, addr: &str, cx: &mut Context<Self>) -> bool {
        if !self.is_agent_done(addr) {
            return false;
        }
        let mut changed = self.model.mark_seen(&[addr.to_owned()]);
        if let Some(agent) = self.model.agents.get(addr) {
            let turn = agent.turn;
            let live_agent = self.live.contains_key(addr);
            let needs_turn = agent.seen_turn.is_some_and(|s| s < turn)
                || (turn > 0 && live_agent && agent.seen_turn.is_none());
            if needs_turn {
                if live_agent {
                    changed |= self.persist_seen_turn(addr, turn, cx);
                } else {
                    changed |= self.model.set_turn(addr, turn, Some(turn));
                    self.written_seen.insert(addr.to_owned(), turn);
                }
            }
        }
        changed
    }

    pub(super) fn handle_notch_island_event(
        &mut self,
        event: NotchIslandEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            NotchIslandEvent::HoverEnter => self.notch_island.hover_enter(cx),
            NotchIslandEvent::HoverLeave => self.notch_island.hover_leave(cx),
            NotchIslandEvent::ClickWings => self.notch_island.click_wings(cx),
            NotchIslandEvent::ClickOutside | NotchIslandEvent::Escape => {
                self.notch_island.collapse_immediate(cx);
            }
            NotchIslandEvent::FocusAgent { address } => {
                self.notch_island.collapse_before_sync(cx);
                crate::notch_island::raise_main_window(window);
                cx.activate(true);
                window.activate_window();
                if self.is_agent_done(&address) {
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
                let addrs = self.notch_island.done_addresses();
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
