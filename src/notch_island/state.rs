//! Pure Notch Island aggregation, state machine, and deterministic timer scheduling.

use crate::model::Model;
use crate::notch_island::title::{self, ChildTitleInput, ParentTitleInput};
use serde_json::Value;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

pub(crate) const HOVER_ENTER_DELAY: Duration = Duration::from_millis(120);
pub(crate) const HOVER_LEAVE_DELAY: Duration = Duration::from_millis(300);
pub(crate) const PEEK_DURATION: Duration = Duration::from_millis(3500);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SurfacePhase {
    #[default]
    Hidden,
    Compact,
    Peeking,
    Expanded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum GroupStatus {
    Working,
    Done,
    Blocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AgentStatus {
    Idle,
    Working,
    Done,
    Blocked,
}

impl AgentStatus {
    pub(crate) fn from_model_status(status: Option<&str>) -> Option<Self> {
        match status? {
            "blocked" | "error" => Some(Self::Blocked),
            "done" => Some(Self::Done),
            "working" => Some(Self::Working),
            "idle" => Some(Self::Idle),
            _ => None,
        }
    }

    pub(crate) fn group_status(self) -> Option<GroupStatus> {
        match self {
            Self::Blocked => Some(GroupStatus::Blocked),
            Self::Done => Some(GroupStatus::Done),
            Self::Working => Some(GroupStatus::Working),
            Self::Idle => None,
        }
    }

    pub(crate) fn is_active(self) -> bool {
        self.group_status().is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
pub(crate) struct AgentEntry {
    pub address: String,
    pub parent_address: Option<String>,
    pub app: Option<String>,
    pub name: String,
    pub space_name: String,
    pub tab_name: String,
    pub tab_named: bool,
    pub many_in_space: bool,
    pub status: AgentStatus,
    pub seq: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
pub(crate) struct ParentGroup {
    pub parent: AgentEntry,
    pub children: Vec<AgentEntry>,
    pub group_status: GroupStatus,
    pub latest_seq: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
pub(crate) struct PeekItem {
    pub address: String,
    pub status: GroupStatus,
    pub app: Option<String>,
    pub name: String,
    pub space_name: String,
    pub tab_name: String,
    pub tab_named: bool,
    pub many_in_space: bool,
    pub parent_address: Option<String>,
    pub parent_name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
pub(crate) struct NotchIslandSnapshot {
    pub phase: SurfacePhase,
    pub top_status: Option<GroupStatus>,
    pub active_parent_count: usize,
    pub groups: Vec<ParentGroup>,
    pub peek: Option<PeekItem>,
}

impl ParentGroup {
    pub(crate) fn from_parts(parent: AgentEntry, mut children: Vec<AgentEntry>) -> Option<Self> {
        if !parent.status.is_active() && children.is_empty() {
            return None;
        }
        children.sort_by(|a, b| {
            (
                Reverse(a.status.group_status()),
                Reverse(a.seq),
                a.address.as_str(),
            )
                .cmp(&(
                    Reverse(b.status.group_status()),
                    Reverse(b.seq),
                    b.address.as_str(),
                ))
        });
        let mut group_status = parent.status.group_status();
        let mut latest_seq = if parent.status.is_active() {
            parent.seq
        } else {
            0
        };
        for child in &children {
            if let Some(cs) = child.status.group_status() {
                group_status = Some(match group_status {
                    Some(cur) => cur.max(cs),
                    None => cs,
                });
            }
            latest_seq = latest_seq.max(child.seq);
        }
        Some(Self {
            parent,
            children,
            group_status: group_status?,
            latest_seq,
        })
    }
}

fn live_osc_title<'a>(
    addr: &str,
    live: &'a HashMap<String, Value>,
    live_titles: &'a HashMap<String, String>,
) -> Option<&'a str> {
    live_titles
        .get(addr)
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            live.get(addr)
                .and_then(|r| r.get("title"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        })
}

fn live_label<'a>(addr: &str, live: &'a HashMap<String, Value>, key: &str) -> Option<&'a str> {
    live.get(addr)
        .and_then(|r| r.get("labels"))
        .and_then(|l| l.get(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn live_report_title<'a>(addr: &str, live: &'a HashMap<String, Value>) -> Option<&'a str> {
    live.get(addr)
        .and_then(|r| {
            r.pointer("/report/title")
                .or_else(|| r.pointer("/status/title"))
        })
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn live_app(
    addr: &str,
    agent_app: Option<String>,
    live: &HashMap<String, Value>,
) -> Option<String> {
    agent_app.or_else(|| {
        let rec = live.get(addr)?;
        rec.pointer("/report/app")
            .or_else(|| rec.pointer("/status/app"))
            .or_else(|| rec.pointer("/program/key"))
            .or_else(|| rec.pointer("/program/name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    })
}

fn live_report_msg<'a>(
    addr: &str,
    live: &'a HashMap<String, Value>,
    cached_report_msgs: &'a HashMap<String, String>,
) -> Option<&'a str> {
    live.get(addr)
        .and_then(|r| {
            r.pointer("/report/msg")
                .or_else(|| r.pointer("/status/msg"))
        })
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            cached_report_msgs
                .get(addr)
                .map(String::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
}

struct ManagedPaneSpec<'a> {
    addr: &'a str,
    pane_title: Option<&'a str>,
    space_name: String,
    tab_id: &'a str,
    tab_raw_name: &'a str,
    tab_index: String,
    status: AgentStatus,
}

fn highest_managed_ancestor<'a>(
    start: &'a str,
    live: &'a HashMap<String, Value>,
    managed_agent_addrs: &HashSet<String>,
) -> Option<String> {
    let mut cur = start;
    let mut visited = HashSet::from([start]);
    let mut best: Option<&str> = None;
    for _ in 0..32 {
        let Some(parent) = live
            .get(cur)
            .and_then(|r| r.get("parent"))
            .and_then(Value::as_str)
            .filter(|p| !p.is_empty())
        else {
            break;
        };
        if !visited.insert(parent) {
            break;
        }
        if managed_agent_addrs.contains(parent) {
            best = Some(parent);
        }
        cur = parent;
    }
    best.map(str::to_owned)
}

/// Aggregates active workspace-managed top-level parent agents and their live sub-agents.
pub(crate) fn collect_parent_groups(
    model: &Model,
    live: &HashMap<String, Value>,
    live_titles: &HashMap<String, String>,
    cached_report_msgs: &HashMap<String, String>,
    home: &str,
) -> Vec<ParentGroup> {
    let mut seen_panes = HashSet::new();
    let mut managed_specs = Vec::new();
    let mut managed_addrs = HashSet::new();

    for space in &model.spaces {
        let space_name = model.space_name(space, home);
        for (tab_idx, tab) in space.tabs.iter().enumerate() {
            let tab_index = (tab_idx + 1).to_string();
            for pane in tab.root.panes() {
                let Some(addr) = pane.terminal() else {
                    continue;
                };
                if !seen_panes.insert(addr.to_owned()) {
                    continue;
                }
                let Some(status) = AgentStatus::from_model_status(model.status(addr)) else {
                    continue;
                };
                managed_addrs.insert(addr.to_owned());
                managed_specs.push(ManagedPaneSpec {
                    addr,
                    pane_title: pane.title.as_deref(),
                    space_name: space_name.clone(),
                    tab_id: tab.id.as_str(),
                    tab_raw_name: tab.name.as_str(),
                    tab_index: tab_index.clone(),
                    status,
                });
            }
        }
    }

    let top_specs: Vec<ManagedPaneSpec<'_>> = managed_specs
        .into_iter()
        .filter(|spec| highest_managed_ancestor(spec.addr, live, &managed_addrs).is_none())
        .collect();
    let mut tab_agent_counts: HashMap<&str, usize> = HashMap::new();
    for spec in &top_specs {
        *tab_agent_counts.entry(spec.tab_id).or_insert(0) += 1;
    }

    let mut top_parents: HashMap<String, (AgentEntry, Vec<AgentEntry>)> = HashMap::new();
    for spec in top_specs {
        let agent = model.agents.get(spec.addr);
        let app = live_app(spec.addr, agent.and_then(|a| a.app.clone()), live);
        let seq = agent.map_or(0, |a| a.seq);
        let many_in_tab = tab_agent_counts.get(spec.tab_id).copied().unwrap_or(0) > 1;
        let tab_explicit = (!spec.tab_raw_name.trim().is_empty()
            && !title::is_agent_identity(spec.tab_raw_name, app.as_deref()))
        .then_some(spec.tab_raw_name.trim());
        let tab_named = tab_explicit.is_some();
        let tab_name = tab_explicit
            .map(str::to_owned)
            .unwrap_or_else(|| spec.tab_index.clone());
        let rec = live.get(spec.addr);
        let task_name = live_label(spec.addr, live, "task.name");
        let herdr_title = live_label(spec.addr, live, "herdr.title");
        let herdr_title_source = live_label(spec.addr, live, "herdr.title_source");
        let herdr_title_agent = live_label(spec.addr, live, "herdr.title_agent");
        let herdr_session = live_label(spec.addr, live, "herdr.session");
        let report_title = live_report_title(spec.addr, live);
        let report_msg = live_report_msg(spec.addr, live, cached_report_msgs);
        let raw_osc_title = live_osc_title(spec.addr, live, live_titles);
        let live_name = rec.and_then(|r| r.get("name")).and_then(Value::as_str);
        let live_template = rec.and_then(|r| r.get("template")).and_then(Value::as_str);
        let status_state = model
            .status(spec.addr)
            .or_else(|| rec.and_then(|r| r.get("status")).and_then(Value::as_str));
        let name = title::resolve_parent_title(ParentTitleInput {
            addr: spec.addr,
            app: app.as_deref(),
            task_name,
            pane_title: spec.pane_title,
            tab_explicit_name: tab_explicit,
            tab_fallback_index: &spec.tab_index,
            many_in_tab,
            herdr_title,
            herdr_title_source,
            herdr_title_agent,
            herdr_session,
            report_title,
            report_msg,
            status_state,
            raw_osc_title,
            live_name,
            live_template,
            space_name: &spec.space_name,
        });
        top_parents.insert(
            spec.addr.to_owned(),
            (
                AgentEntry {
                    address: spec.addr.to_owned(),
                    parent_address: None,
                    app,
                    name,
                    space_name: spec.space_name,
                    tab_name,
                    tab_named,
                    many_in_space: false,
                    status: spec.status,
                    seq,
                },
                Vec::new(),
            ),
        );
    }

    for addr in live.keys() {
        if top_parents.contains_key(addr) {
            continue;
        }
        let Some(status) = AgentStatus::from_model_status(model.status(addr)) else {
            continue;
        };
        if !status.is_active() {
            continue;
        }
        let Some(root_addr) = highest_managed_ancestor(addr, live, &managed_addrs) else {
            continue;
        };
        let Some((root_entry, children)) = top_parents.get_mut(&root_addr) else {
            continue;
        };
        let agent = model.agents.get(addr);
        let app = live_app(addr, agent.and_then(|a| a.app.clone()), live);
        let seq = agent.map_or(0, |a| a.seq);
        let rec = live.get(addr);
        let task_name = live_label(addr, live, "task.name");
        let herdr_title = live_label(addr, live, "herdr.title");
        let herdr_title_source = live_label(addr, live, "herdr.title_source");
        let herdr_title_agent = live_label(addr, live, "herdr.title_agent");
        let herdr_session = live_label(addr, live, "herdr.session");
        let report_title = live_report_title(addr, live);
        let report_msg = live_report_msg(addr, live, cached_report_msgs);
        let raw_osc_title = live_osc_title(addr, live, live_titles);
        let live_name = rec.and_then(|r| r.get("name")).and_then(Value::as_str);
        let live_template = rec.and_then(|r| r.get("template")).and_then(Value::as_str);
        let status_state = model
            .status(addr)
            .or_else(|| rec.and_then(|r| r.get("status")).and_then(Value::as_str));
        let name = title::resolve_child_title(ChildTitleInput {
            addr,
            app: app.as_deref(),
            task_name,
            live_name,
            herdr_title,
            herdr_title_source,
            herdr_title_agent,
            herdr_session,
            report_title,
            report_msg,
            status_state,
            raw_osc_title,
            live_template,
        });
        children.push(AgentEntry {
            address: addr.to_owned(),
            parent_address: Some(root_addr),
            app,
            name,
            space_name: root_entry.space_name.clone(),
            tab_name: root_entry.tab_name.clone(),
            tab_named: root_entry.tab_named,
            many_in_space: false,
            status,
            seq,
        });
    }

    let mut groups: Vec<ParentGroup> = top_parents
        .into_values()
        .filter_map(|(parent, children)| ParentGroup::from_parts(parent, children))
        .collect();

    let mut space_counts: HashMap<String, usize> = HashMap::new();
    for group in &groups {
        let key = group.parent.space_name.trim().to_owned();
        if !key.is_empty() {
            *space_counts.entry(key).or_insert(0) += 1;
        }
    }
    for group in &mut groups {
        let many_in_space = space_counts
            .get(group.parent.space_name.trim())
            .copied()
            .unwrap_or(0)
            > 1;
        group.parent.many_in_space = many_in_space;
        for child in &mut group.children {
            child.many_in_space = many_in_space;
        }
    }

    groups.sort_by(|a, b| {
        (
            Reverse(a.group_status),
            Reverse(a.latest_seq),
            a.parent.address.as_str(),
        )
            .cmp(&(
                Reverse(b.group_status),
                Reverse(b.latest_seq),
                b.parent.address.as_str(),
            ))
    });
    groups
}

fn peek_item(entry: &AgentEntry, status: GroupStatus, parent_name: Option<&str>) -> PeekItem {
    PeekItem {
        address: entry.address.clone(),
        status,
        app: entry.app.clone(),
        name: entry.name.clone(),
        space_name: entry.space_name.clone(),
        tab_name: entry.tab_name.clone(),
        tab_named: entry.tab_named,
        many_in_space: entry.many_in_space,
        parent_address: entry.parent_address.clone(),
        parent_name: parent_name.map(str::to_owned),
    }
}

fn peekable_items(groups: &[ParentGroup]) -> HashMap<String, (GroupStatus, u64, PeekItem)> {
    let mut out = HashMap::new();
    for group in groups {
        match group.parent.status {
            AgentStatus::Blocked => {
                out.insert(
                    group.parent.address.clone(),
                    (
                        GroupStatus::Blocked,
                        group.parent.seq,
                        peek_item(&group.parent, GroupStatus::Blocked, None),
                    ),
                );
            }
            AgentStatus::Done => {
                out.insert(
                    group.parent.address.clone(),
                    (
                        GroupStatus::Done,
                        group.parent.seq,
                        peek_item(&group.parent, GroupStatus::Done, None),
                    ),
                );
            }
            AgentStatus::Working | AgentStatus::Idle => {}
        }
        for child in &group.children {
            match child.status {
                AgentStatus::Blocked => {
                    out.insert(
                        child.address.clone(),
                        (
                            GroupStatus::Blocked,
                            child.seq,
                            peek_item(child, GroupStatus::Blocked, Some(&group.parent.name)),
                        ),
                    );
                }
                AgentStatus::Done => {
                    out.insert(
                        child.address.clone(),
                        (
                            GroupStatus::Done,
                            child.seq,
                            peek_item(child, GroupStatus::Done, Some(&group.parent.name)),
                        ),
                    );
                }
                AgentStatus::Working | AgentStatus::Idle => {}
            }
        }
    }
    out
}

/// Pure state machine and timer tracker for Notch Island surface transitions.
#[derive(Debug, Default)]
pub(crate) struct NotchIslandEngine {
    enabled: bool,
    app_active: bool,
    phase: SurfacePhase,
    groups: Vec<ParentGroup>,
    peek: Option<PeekItem>,
    prev_peekable: HashMap<String, GroupStatus>,
    pointer_inside: bool,
    hovered: bool,
    hover_enter_at: Option<Instant>,
    hover_leave_at: Option<Instant>,
    peek_expires_at: Option<Instant>,
}

impl NotchIslandEngine {
    fn clear_transient_timers(&mut self) {
        self.hover_enter_at = None;
        self.hover_leave_at = None;
        self.peek_expires_at = None;
        self.peek = None;
    }

    fn reset_hidden(&mut self) {
        self.phase = SurfacePhase::Hidden;
        self.pointer_inside = false;
        self.hovered = false;
        self.clear_transient_timers();
    }

    pub(crate) fn sync(
        &mut self,
        groups: Vec<ParentGroup>,
        enabled: bool,
        app_active: bool,
        allow_peek: bool,
        now: Instant,
    ) {
        let peekable = peekable_items(&groups);
        let newly_peekable = peekable
            .iter()
            .filter(|(addr, (status, _, _))| self.prev_peekable.get(*addr) != Some(status))
            .max_by(|(addr_a, (st_a, seq_a, _)), (addr_b, (st_b, seq_b, _))| {
                (*st_a, *seq_a, addr_a.as_str()).cmp(&(*st_b, *seq_b, addr_b.as_str()))
            })
            .map(|(_, (_, _, item))| item.clone());

        self.prev_peekable = peekable
            .iter()
            .map(|(addr, (status, _, _))| (addr.clone(), *status))
            .collect();
        self.groups = groups;
        self.enabled = enabled;
        self.app_active = app_active;

        if !self.enabled || self.groups.is_empty() {
            self.reset_hidden();
            return;
        }
        if self.phase == SurfacePhase::Expanded || self.hovered {
            self.phase = SurfacePhase::Expanded;
            self.peek = None;
            self.peek_expires_at = None;
            return;
        }
        if !self.app_active
            && allow_peek
            && let Some(item) = newly_peekable
        {
            let can_preempt = self.phase != SurfacePhase::Peeking
                || self.peek.as_ref().is_none_or(|cur| {
                    let cur_still_valid = peekable
                        .get(&cur.address)
                        .is_some_and(|(st, _, _)| *st == cur.status);
                    !cur_still_valid || item.status >= cur.status
                });
            if can_preempt {
                self.phase = SurfacePhase::Peeking;
                self.peek = Some(item);
                self.peek_expires_at = Some(now + PEEK_DURATION);
                return;
            }
        }
        if self.phase == SurfacePhase::Peeking
            && !self.app_active
            && let Some(cur) = self.peek.as_ref()
            && let Some((st, _, refreshed)) = peekable.get(&cur.address)
            && *st == cur.status
        {
            self.peek = Some(refreshed.clone());
            return;
        }
        self.phase = SurfacePhase::Compact;
        self.peek = None;
        self.peek_expires_at = None;
    }

    pub(crate) fn on_hover_enter(&mut self, now: Instant) {
        if !self.enabled || self.groups.is_empty() || self.phase == SurfacePhase::Hidden {
            return;
        }
        self.pointer_inside = true;
        self.hover_leave_at = None;
        if self.phase == SurfacePhase::Expanded {
            self.hovered = true;
            self.hover_enter_at = None;
        } else if self.hover_enter_at.is_none() {
            self.hover_enter_at = Some(now + HOVER_ENTER_DELAY);
        }
    }

    pub(crate) fn on_hover_leave(&mut self, now: Instant) {
        self.pointer_inside = false;
        self.hover_enter_at = None;
        if self.phase == SurfacePhase::Expanded {
            self.hover_leave_at = Some(now + HOVER_LEAVE_DELAY);
        }
    }

    pub(crate) fn on_click_wings(&mut self) {
        if !self.enabled || self.groups.is_empty() {
            self.reset_hidden();
            return;
        }
        self.clear_transient_timers();
        self.phase = SurfacePhase::Expanded;
    }

    pub(crate) fn on_collapse_immediate(&mut self) {
        self.pointer_inside = false;
        self.hovered = false;
        self.clear_transient_timers();
        self.phase = if self.enabled && !self.groups.is_empty() {
            SurfacePhase::Compact
        } else {
            SurfacePhase::Hidden
        };
    }

    pub(crate) fn tick(&mut self, now: Instant) {
        if !self.enabled || self.groups.is_empty() {
            self.reset_hidden();
            return;
        }
        if self.hover_enter_at.is_some_and(|t| t <= now) {
            self.hover_enter_at = None;
            self.hover_leave_at = None;
            self.peek_expires_at = None;
            self.peek = None;
            self.hovered = true;
            self.phase = SurfacePhase::Expanded;
        }
        if self.hover_leave_at.is_some_and(|t| t <= now) {
            self.hover_leave_at = None;
            self.hovered = false;
            if self.phase == SurfacePhase::Expanded {
                self.phase = SurfacePhase::Compact;
            }
        }
        if !self.pointer_inside && self.peek_expires_at.is_some_and(|t| t <= now) {
            self.peek_expires_at = None;
            self.peek = None;
            if self.phase == SurfacePhase::Peeking {
                self.phase = SurfacePhase::Compact;
            }
        }
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        let peek_deadline = (!self.pointer_inside)
            .then_some(self.peek_expires_at)
            .flatten();
        [self.hover_enter_at, self.hover_leave_at, peek_deadline]
            .into_iter()
            .flatten()
            .min()
    }

    pub(crate) fn done_addresses(&self) -> Vec<String> {
        let mut out = Vec::new();
        for group in &self.groups {
            if group.parent.status == AgentStatus::Done {
                out.push(group.parent.address.clone());
            }
            for child in &group.children {
                if child.status == AgentStatus::Done {
                    out.push(child.address.clone());
                }
            }
        }
        out
    }

    pub(crate) fn snapshot(&self) -> NotchIslandSnapshot {
        if self.phase == SurfacePhase::Hidden {
            return NotchIslandSnapshot::default();
        }
        NotchIslandSnapshot {
            phase: self.phase,
            top_status: self.groups.first().map(|g| g.group_status),
            active_parent_count: self.groups.len(),
            groups: self.groups.clone(),
            peek: (self.phase == SurfacePhase::Peeking)
                .then(|| self.peek.clone())
                .flatten(),
        }
    }
}
