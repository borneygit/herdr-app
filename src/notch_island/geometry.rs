//! Pure screen-selection and Notch Island geometry calculations (cross-platform).

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use super::state::{AgentEntry, AgentStatus, GroupStatus, ParentGroup};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub(crate) const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub(crate) const fn max_x(&self) -> f64 {
        self.x + self.width
    }

    pub(crate) const fn max_y(&self) -> f64 {
        self.y + self.height
    }

    pub(crate) fn contains(&self, x: f64, y: f64) -> bool {
        self.width > 0.0
            && self.height > 0.0
            && x >= self.x
            && x <= self.max_x()
            && y >= self.y
            && y <= self.max_y()
    }

    #[cfg(test)]
    pub(crate) const fn center_x(&self) -> f64 {
        self.x + self.width * 0.5
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScreenMetrics {
    pub frame: Rect,
    pub safe_area_top: f64,
    pub aux_top_left: Rect,
    pub aux_top_right: Rect,
    pub is_main: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NotchArea {
    pub camera_left: f64,
    pub camera_right: f64,
    pub camera_width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DisplayStyle {
    Notched {
        camera_safe_rect: Rect,
        shoulder_radius: f64,
        bottom_radius: f64,
    },
    FloatingPill {
        corner_radius: f64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct IslandLayout {
    pub panel_frame: Rect,
    pub body_rect: Rect,
    pub left_wing_rect: Rect,
    pub right_wing_rect: Rect,
    pub style: DisplayStyle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PeekLayout {
    pub island: IslandLayout,
    pub peek_row_rect: Rect,
    pub lower_rect: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ExpandedLayout {
    pub island: IslandLayout,
    pub lower_rect: Rect,
    pub header_action_rect: Option<Rect>,
    pub rows: Vec<ExpandedRowLayout>,
    pub branch_guides: Vec<ChildBranchGuide>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExpandedRowKind {
    Parent {
        group_index: usize,
    },
    Child {
        group_index: usize,
        child_index: usize,
    },
    ChildOverflow {
        group_index: usize,
        hidden_count: usize,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ExpandedRowLayout {
    pub kind: ExpandedRowKind,
    pub rect: Rect,
    pub address: Option<String>,
    pub dismiss_rect: Option<Rect>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ChildBranchGuide {
    pub x: f64,
    pub y_start: f64,
    pub y_end: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ExpandedHit {
    None,
    Wings,
    MarkAllDoneSeen,
    DismissDone { row_index: usize, address: String },
    FocusRow { row_index: usize, address: String },
    Body,
}

pub(crate) const SHOULDER_RADIUS: f64 = 10.0;
pub(crate) const COMPACT_WING_WIDTH: f64 = 52.0;
pub(crate) const NOTCH_BOTTOM_RADIUS: f64 = 14.0;
pub(crate) const MIN_NOTCH_HEIGHT: f64 = 28.0;
pub(crate) const MAX_NOTCH_HEIGHT: f64 = 48.0;
pub(crate) const MIN_CAMERA_WIDTH: f64 = 40.0;
pub(crate) const PILL_WIDTH: f64 = 108.0;
pub(crate) const PILL_HEIGHT: f64 = 30.0;
pub(crate) const PILL_TOP_INSET: f64 = 8.0;
pub(crate) const PEEK_BODY_WIDTH: f64 = 404.0;
pub(crate) const PEEK_LOWER_HEIGHT: f64 = 60.0;
pub(crate) const PEEK_BOTTOM_RADIUS: f64 = 22.0;
pub(crate) const PEEK_ROW_HORIZONTAL_INSET: f64 = 12.0;
pub(crate) const PEEK_ROW_HEIGHT: f64 = 48.0;
pub(crate) const EXPANDED_BODY_WIDTH: f64 = 428.0;
pub(crate) const EXPANDED_BOTTOM_RADIUS: f64 = 24.0;
pub(crate) const EXPANDED_LIST_TOP_PAD: f64 = 10.0;
pub(crate) const EXPANDED_LIST_BOTTOM_PAD: f64 = 12.0;
pub(crate) const EXPANDED_MAX_VISIBLE_CHILDREN: usize = 3;
pub(crate) const EXPANDED_ROW_HORIZONTAL_INSET: f64 = 10.0;
pub(crate) const EXPANDED_PARENT_ROW_HEIGHT: f64 = 46.0;
pub(crate) const EXPANDED_CHILD_ROW_HEIGHT: f64 = 30.0;
pub(crate) const EXPANDED_OVERFLOW_ROW_HEIGHT: f64 = 24.0;
pub(crate) const EXPANDED_CHILD_GAP: f64 = 2.0;
pub(crate) const EXPANDED_GROUP_GAP: f64 = 6.0;
pub(crate) const EXPANDED_CHILD_INDENT: f64 = 24.0;
pub(crate) const EXPANDED_BRANCH_LINE_OFFSET: f64 = 14.0;
pub(crate) const EXPANDED_DISMISS_SIZE: f64 = 20.0;
pub(crate) const EXPANDED_CHILD_DISMISS_SIZE: f64 = 18.0;
pub(crate) const EXPANDED_DISMISS_RIGHT_PAD: f64 = 8.0;

pub(crate) fn select_screen(screens: &[ScreenMetrics]) -> Option<&ScreenMetrics> {
    screens
        .iter()
        .find(|screen| screen.is_main)
        .or_else(|| {
            screens.iter().find(|screen| {
                screen.frame.x <= 0.0
                    && screen.frame.max_x() > 0.0
                    && screen.frame.y <= 0.0
                    && screen.frame.max_y() > 0.0
            })
        })
        .or_else(|| screens.first())
}

pub(crate) fn detect_notch(screen: &ScreenMetrics) -> Option<NotchArea> {
    if screen.safe_area_top <= 0.0
        || screen.aux_top_left.width <= 0.0
        || screen.aux_top_right.width <= 0.0
    {
        return None;
    }
    let camera_left = screen.aux_top_left.max_x();
    let camera_right = screen.aux_top_right.x;
    let camera_width = camera_right - camera_left;
    if camera_width < MIN_CAMERA_WIDTH
        || camera_left < screen.frame.x
        || camera_right > screen.frame.max_x()
    {
        return None;
    }
    Some(NotchArea {
        camera_left,
        camera_right,
        camera_width,
        height: screen
            .safe_area_top
            .clamp(MIN_NOTCH_HEIGHT, MAX_NOTCH_HEIGHT),
    })
}

pub(crate) fn compute_compact_layout(screen: &ScreenMetrics) -> IslandLayout {
    if let Some(notch) = detect_notch(screen) {
        let avail_left = (notch.camera_left - screen.frame.x - SHOULDER_RADIUS).max(0.0);
        let avail_right = (screen.frame.max_x() - notch.camera_right - SHOULDER_RADIUS).max(0.0);
        let wing_width = COMPACT_WING_WIDTH.min(avail_left).min(avail_right);
        let body_width = notch.camera_width + 2.0 * wing_width;
        let panel_width = body_width + 2.0 * SHOULDER_RADIUS;
        let panel_height = notch.height;
        let panel_x = notch.camera_left - wing_width - SHOULDER_RADIUS;
        let panel_y = screen.frame.max_y() - panel_height;

        return IslandLayout {
            panel_frame: Rect::new(panel_x, panel_y, panel_width, panel_height),
            body_rect: Rect::new(SHOULDER_RADIUS, 0.0, body_width, panel_height),
            left_wing_rect: Rect::new(SHOULDER_RADIUS, 0.0, wing_width, panel_height),
            right_wing_rect: Rect::new(
                SHOULDER_RADIUS + wing_width + notch.camera_width,
                0.0,
                wing_width,
                panel_height,
            ),
            style: DisplayStyle::Notched {
                camera_safe_rect: Rect::new(
                    SHOULDER_RADIUS + wing_width,
                    0.0,
                    notch.camera_width,
                    panel_height,
                ),
                shoulder_radius: SHOULDER_RADIUS,
                bottom_radius: NOTCH_BOTTOM_RADIUS,
            },
        };
    }
    let panel_width = PILL_WIDTH.min((screen.frame.width - 16.0).max(0.0));
    let panel_height = PILL_HEIGHT;
    let panel_x = screen.frame.x + (screen.frame.width - panel_width) * 0.5;
    let panel_y = screen.frame.max_y() - PILL_TOP_INSET - panel_height;

    IslandLayout {
        panel_frame: Rect::new(panel_x, panel_y, panel_width, panel_height),
        body_rect: Rect::new(0.0, 0.0, panel_width, panel_height),
        left_wing_rect: Rect::new(0.0, 0.0, panel_width * 0.55, panel_height),
        right_wing_rect: Rect::new(panel_width * 0.55, 0.0, panel_width * 0.45, panel_height),
        style: DisplayStyle::FloatingPill {
            corner_radius: panel_height * 0.5,
        },
    }
}

pub(crate) fn compute_peek_layout(screen: &ScreenMetrics) -> PeekLayout {
    if let Some(notch) = detect_notch(screen) {
        let compact = compute_compact_layout(screen);
        let max_body =
            (screen.frame.width - 2.0 * SHOULDER_RADIUS - 24.0).max(compact.body_rect.width);
        let body_width = PEEK_BODY_WIDTH.min(max_body).max(compact.body_rect.width);
        let panel_width = body_width + 2.0 * SHOULDER_RADIUS;
        let panel_height = notch.height + PEEK_LOWER_HEIGHT;
        let camera_center = (notch.camera_left + notch.camera_right) * 0.5;
        let min_x = screen.frame.x;
        let max_x = (screen.frame.max_x() - panel_width).max(min_x);
        let panel_x = (camera_center - panel_width * 0.5).clamp(min_x, max_x);
        let panel_y = screen.frame.max_y() - panel_height;
        let camera_safe_x =
            (notch.camera_left - panel_x).clamp(SHOULDER_RADIUS, SHOULDER_RADIUS + body_width);
        let camera_safe_rect = Rect::new(camera_safe_x, 0.0, notch.camera_width, notch.height);
        let left_wing_rect = Rect::new(
            SHOULDER_RADIUS,
            0.0,
            (camera_safe_x - SHOULDER_RADIUS).max(0.0),
            notch.height,
        );
        let right_x = camera_safe_rect.max_x();
        let right_wing_rect = Rect::new(
            right_x,
            0.0,
            (SHOULDER_RADIUS + body_width - right_x).max(0.0),
            notch.height,
        );
        let body_rect = Rect::new(SHOULDER_RADIUS, 0.0, body_width, panel_height);
        let lower_rect = Rect::new(SHOULDER_RADIUS, notch.height, body_width, PEEK_LOWER_HEIGHT);
        let row_inset = PEEK_ROW_HORIZONTAL_INSET.min(body_width * 0.5);
        let peek_row_rect = Rect::new(
            lower_rect.x + row_inset,
            lower_rect.y + (PEEK_LOWER_HEIGHT - PEEK_ROW_HEIGHT) * 0.5,
            (body_width - 2.0 * row_inset).max(0.0),
            PEEK_ROW_HEIGHT,
        );
        return PeekLayout {
            island: IslandLayout {
                panel_frame: Rect::new(panel_x, panel_y, panel_width, panel_height),
                body_rect,
                left_wing_rect,
                right_wing_rect,
                style: DisplayStyle::Notched {
                    camera_safe_rect,
                    shoulder_radius: SHOULDER_RADIUS,
                    bottom_radius: PEEK_BOTTOM_RADIUS,
                },
            },
            peek_row_rect,
            lower_rect,
        };
    }

    let panel_width = PEEK_BODY_WIDTH.min((screen.frame.width - 24.0).max(0.0));
    let header_height = PILL_HEIGHT;
    let panel_height = header_height + PEEK_LOWER_HEIGHT;
    let panel_x = screen.frame.x + (screen.frame.width - panel_width) * 0.5;
    let panel_y = screen.frame.max_y() - PILL_TOP_INSET - panel_height;
    let body_rect = Rect::new(0.0, 0.0, panel_width, panel_height);
    let left_wing_rect = Rect::new(0.0, 0.0, panel_width * 0.7, header_height);
    let right_wing_rect = Rect::new(panel_width * 0.7, 0.0, panel_width * 0.3, header_height);
    let lower_rect = Rect::new(0.0, header_height, panel_width, PEEK_LOWER_HEIGHT);
    let row_inset = PEEK_ROW_HORIZONTAL_INSET.min(panel_width * 0.5);
    let peek_row_rect = Rect::new(
        row_inset,
        lower_rect.y + (PEEK_LOWER_HEIGHT - PEEK_ROW_HEIGHT) * 0.5,
        (panel_width - 2.0 * row_inset).max(0.0),
        PEEK_ROW_HEIGHT,
    );

    PeekLayout {
        island: IslandLayout {
            panel_frame: Rect::new(panel_x, panel_y, panel_width, panel_height),
            body_rect,
            left_wing_rect,
            right_wing_rect,
            style: DisplayStyle::FloatingPill {
                corner_radius: PEEK_BOTTOM_RADIUS,
            },
        },
        peek_row_rect,
        lower_rect,
    }
}

pub(crate) fn compute_expanded_layout(
    screen: &ScreenMetrics,
    groups: &[ParentGroup],
) -> ExpandedLayout {
    let content_height = groups
        .iter()
        .map(|group| {
            let count = group.children.len().min(EXPANDED_MAX_VISIBLE_CHILDREN);
            let overflow = if group.children.len() > count {
                EXPANDED_CHILD_GAP + EXPANDED_OVERFLOW_ROW_HEIGHT
            } else {
                0.0
            };
            EXPANDED_PARENT_ROW_HEIGHT
                + count as f64 * (EXPANDED_CHILD_GAP + EXPANDED_CHILD_ROW_HEIGHT)
                + overflow
        })
        .sum::<f64>();
    let lower_height = EXPANDED_LIST_TOP_PAD
        + content_height
        + groups.len().saturating_sub(1) as f64 * EXPANDED_GROUP_GAP
        + EXPANDED_LIST_BOTTOM_PAD;
    let island = expanded_island(screen, lower_height);
    let header_height = island.left_wing_rect.height;
    let has_done = groups.iter().any(|group| {
        group.parent.status == AgentStatus::Done
            || group
                .children
                .iter()
                .any(|child| child.status == AgentStatus::Done)
    });
    let mut layout = ExpandedLayout {
        lower_rect: Rect::new(
            island.body_rect.x,
            header_height,
            island.body_rect.width,
            island.body_rect.height - header_height,
        ),
        header_action_rect: has_done
            .then(|| right_accessory_rect(island.right_wing_rect, 76.0, 22.0, 12.0)),
        island,
        rows: Vec::new(),
        branch_guides: Vec::new(),
    };
    layout.add_groups(groups);
    layout
}

impl ExpandedLayout {
    fn add_groups(&mut self, groups: &[ParentGroup]) {
        let mut y = self.lower_rect.y + EXPANDED_LIST_TOP_PAD;
        for (group_index, group) in groups.iter().enumerate() {
            if !self.push_row(
                ExpandedRowKind::Parent { group_index },
                y,
                EXPANDED_PARENT_ROW_HEIGHT,
                Some(&group.parent),
            ) {
                break;
            }
            y += EXPANDED_PARENT_ROW_HEIGHT;
            if !group.children.is_empty() {
                y = self.add_children(group_index, group, y);
            }
            y += EXPANDED_GROUP_GAP;
        }
    }

    fn add_children(&mut self, group_index: usize, group: &ParentGroup, mut end: f64) -> f64 {
        let start = end + EXPANDED_CHILD_GAP;
        let first_child_index = self.rows.len();
        let count = group.children.len().min(EXPANDED_MAX_VISIBLE_CHILDREN);
        for (child_index, child) in group.children.iter().take(count).enumerate() {
            let y = end + EXPANDED_CHILD_GAP;
            if !self.push_row(
                ExpandedRowKind::Child {
                    group_index,
                    child_index,
                },
                y,
                EXPANDED_CHILD_ROW_HEIGHT,
                Some(child),
            ) {
                break;
            }
            end = y + EXPANDED_CHILD_ROW_HEIGHT;
        }
        let hidden_count = group.children.len() - count;
        let y = end + EXPANDED_CHILD_GAP;
        if hidden_count > 0
            && self.rows.len() - first_child_index == count
            && self.push_row(
                ExpandedRowKind::ChildOverflow {
                    group_index,
                    hidden_count,
                },
                y,
                EXPANDED_OVERFLOW_ROW_HEIGHT,
                None,
            )
        {
            end = y + EXPANDED_OVERFLOW_ROW_HEIGHT;
        }
        if end > start {
            self.branch_guides.push(ChildBranchGuide {
                x: self.lower_rect.x
                    + (EXPANDED_ROW_HORIZONTAL_INSET + EXPANDED_BRANCH_LINE_OFFSET)
                        .min(self.lower_rect.width * 0.5),
                y_start: start,
                y_end: end,
            });
        }
        end
    }

    fn push_row(
        &mut self,
        kind: ExpandedRowKind,
        y: f64,
        height: f64,
        entry: Option<&AgentEntry>,
    ) -> bool {
        if y + height > self.lower_rect.max_y() {
            return false;
        }
        let (indent, dismiss_size) = if matches!(kind, ExpandedRowKind::Parent { .. }) {
            (0.0, EXPANDED_DISMISS_SIZE)
        } else {
            (EXPANDED_CHILD_INDENT, EXPANDED_CHILD_DISMISS_SIZE)
        };
        let inset = EXPANDED_ROW_HORIZONTAL_INSET.min(self.lower_rect.width * 0.5);
        let indent = indent.min(self.lower_rect.width - 2.0 * inset);
        let rect = Rect::new(
            self.lower_rect.x + inset + indent,
            y,
            self.lower_rect.width - 2.0 * inset - indent,
            height,
        );
        let dismiss_rect = entry
            .filter(|entry| entry.status == AgentStatus::Done)
            .map(|_| {
                right_accessory_rect(rect, dismiss_size, dismiss_size, EXPANDED_DISMISS_RIGHT_PAD)
            });
        self.rows.push(ExpandedRowLayout {
            kind,
            rect,
            address: entry.map(|entry| entry.address.clone()),
            dismiss_rect,
        });
        true
    }
}

fn right_accessory_rect(band: Rect, width: f64, height: f64, right_pad: f64) -> Rect {
    let right_pad = right_pad.min((band.width - width).max(0.0));
    let width = width.min(band.width - right_pad);
    let height = height.min(band.height);
    Rect::new(
        band.max_x() - right_pad - width,
        band.y + (band.height - height) * 0.5,
        width,
        height,
    )
}

fn expanded_island(screen: &ScreenMetrics, lower_height: f64) -> IslandLayout {
    if let Some(notch) = detect_notch(screen) {
        let side_space =
            (notch.camera_left - screen.frame.x).min(screen.frame.max_x() - notch.camera_right);
        let shoulder_radius = SHOULDER_RADIUS.min(side_space);
        let max_body = notch.camera_width + 2.0 * (side_space - shoulder_radius);
        let compact_width = compute_compact_layout(screen).body_rect.width;
        let body_width = EXPANDED_BODY_WIDTH.max(compact_width).min(max_body);
        let wing_width = (body_width - notch.camera_width) * 0.5;
        let panel_height = expanded_panel_height(screen, notch.height, lower_height);
        let camera_safe_rect = Rect::new(
            shoulder_radius + wing_width,
            0.0,
            notch.camera_width,
            notch.height,
        );
        return IslandLayout {
            panel_frame: Rect::new(
                notch.camera_left - camera_safe_rect.x,
                screen.frame.max_y() - panel_height,
                body_width + 2.0 * shoulder_radius,
                panel_height,
            ),
            body_rect: Rect::new(shoulder_radius, 0.0, body_width, panel_height),
            left_wing_rect: Rect::new(shoulder_radius, 0.0, wing_width, notch.height),
            right_wing_rect: Rect::new(camera_safe_rect.max_x(), 0.0, wing_width, notch.height),
            style: DisplayStyle::Notched {
                camera_safe_rect,
                shoulder_radius,
                bottom_radius: EXPANDED_BOTTOM_RADIUS,
            },
        };
    }

    let width = EXPANDED_BODY_WIDTH.min(screen.frame.width.max(0.0));
    let height = expanded_panel_height(screen, PILL_HEIGHT, lower_height);
    IslandLayout {
        panel_frame: Rect::new(
            screen.frame.x + (screen.frame.width - width) * 0.5,
            screen.frame.max_y() - PILL_TOP_INSET - height,
            width,
            height,
        ),
        body_rect: Rect::new(0.0, 0.0, width, height),
        left_wing_rect: Rect::new(0.0, 0.0, width * 0.55, PILL_HEIGHT),
        right_wing_rect: Rect::new(width * 0.55, 0.0, width * 0.45, PILL_HEIGHT),
        style: DisplayStyle::FloatingPill {
            corner_radius: EXPANDED_BOTTOM_RADIUS,
        },
    }
}

fn expanded_panel_height(screen: &ScreenMetrics, header_height: f64, lower_height: f64) -> f64 {
    (header_height + lower_height).min((screen.frame.height - 80.0).max(header_height + 64.0))
}

pub(crate) fn peek_header_label(peek: &crate::notch_island::PeekItem) -> &'static str {
    match peek.status {
        GroupStatus::Blocked => "Blocked",
        GroupStatus::Done => "Done",
        GroupStatus::Working => "Working",
    }
}

fn format_place(
    headline: &str,
    space_name: &str,
    tab_name: &str,
    tab_named: bool,
    many_in_space: bool,
) -> String {
    let headline = headline.trim();
    let space = space_name.trim();
    let tab = tab_name.trim();
    let space_repeats = !space.is_empty() && space == headline;
    let tab_repeats = !tab.is_empty() && tab == headline;
    let include_tab = !tab.is_empty() && !tab_repeats && (many_in_space || tab_named);

    if !space.is_empty() && !space_repeats {
        if include_tab {
            format!("{space} / {tab}")
        } else {
            space.to_owned()
        }
    } else if include_tab {
        if tab_named {
            tab.to_owned()
        } else {
            let label = format!("Tab {tab}");
            if label == headline {
                String::new()
            } else {
                label
            }
        }
    } else {
        String::new()
    }
}

pub(crate) fn format_peek_subtitle(peek: &crate::notch_island::PeekItem) -> String {
    let status_note = match peek.status {
        GroupStatus::Done => "Finished",
        GroupStatus::Blocked | GroupStatus::Working => "Needs attention",
    };
    if let Some(parent) = peek
        .parent_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let place = format_place(
            parent,
            &peek.space_name,
            &peek.tab_name,
            peek.tab_named,
            peek.many_in_space,
        );
        if place.is_empty() {
            format!("Under {parent}")
        } else {
            format!("Under {parent} · {place}")
        }
    } else {
        let place = format_place(
            &peek.name,
            &peek.space_name,
            &peek.tab_name,
            peek.tab_named,
            peek.many_in_space,
        );
        if place.is_empty() {
            status_note.to_owned()
        } else {
            format!("{place} · {status_note}")
        }
    }
}

pub(crate) fn hit_test_peek(layout: &PeekLayout, x: f64, y: f64) -> bool {
    hit_test_compact(&layout.island, x, y)
}

pub(crate) fn hit_test_compact(layout: &IslandLayout, x: f64, y: f64) -> bool {
    layout.body_rect.contains(x, y)
}

pub(crate) fn hit_test_expanded(layout: &ExpandedLayout, x: f64, y: f64) -> ExpandedHit {
    if !hit_test_compact(&layout.island, x, y) {
        return ExpandedHit::None;
    }
    if layout
        .header_action_rect
        .is_some_and(|rect| rect.contains(x, y))
    {
        return ExpandedHit::MarkAllDoneSeen;
    }
    if y < layout.lower_rect.y {
        return ExpandedHit::Wings;
    }
    for (row_index, row) in layout.rows.iter().enumerate() {
        let Some(address) = row.address.as_ref() else {
            continue;
        };
        if row.dismiss_rect.is_some_and(|rect| rect.contains(x, y)) {
            return ExpandedHit::DismissDone {
                row_index,
                address: address.clone(),
            };
        }
        if row.rect.contains(x, y) {
            return ExpandedHit::FocusRow {
                row_index,
                address: address.clone(),
            };
        }
    }
    ExpandedHit::Body
}

pub(crate) fn status_label(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::Idle => "Idle",
        AgentStatus::Working => "Working",
        AgentStatus::Done => "Done",
        AgentStatus::Blocked => "Blocked",
    }
}

pub(crate) fn group_status_label(status: GroupStatus) -> &'static str {
    status_label(match status {
        GroupStatus::Working => AgentStatus::Working,
        GroupStatus::Done => AgentStatus::Done,
        GroupStatus::Blocked => AgentStatus::Blocked,
    })
}

pub(crate) fn format_parent_subtitle(group: &ParentGroup) -> Option<String> {
    let place = format_place(
        &group.parent.name,
        &group.parent.space_name,
        &group.parent.tab_name,
        group.parent.tab_named,
        group.parent.many_in_space,
    );
    let count = group.children.len();
    let children = match count {
        0 => None,
        1 => Some("1 sub-agent".to_owned()),
        n => Some(format!("{n} sub-agents")),
    };
    let parts: Vec<&str> = [
        (!place.is_empty()).then_some(place.as_str()),
        children.as_deref(),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

pub(crate) fn format_child_overflow(hidden_count: usize) -> String {
    if hidden_count == 1 {
        "+1 more sub-agent".to_owned()
    } else {
        format!("+{hidden_count} more sub-agents")
    }
}

pub(crate) fn format_expanded_left_header(active_parent_count: usize) -> String {
    format!("{active_parent_count} active")
}

pub(crate) fn expanded_header_action_label() -> &'static str {
    "Mark seen"
}

pub(crate) fn format_expanded_right_summary(groups: &[ParentGroup]) -> String {
    for status in [GroupStatus::Blocked, GroupStatus::Working] {
        let count = groups
            .iter()
            .filter(|group| group.group_status == status)
            .count();
        if count > 0 {
            return format!(
                "{count} {}",
                group_status_label(status).to_ascii_lowercase()
            );
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mbp_14_screen(x: f64, y: f64, is_main: bool) -> ScreenMetrics {
        ScreenMetrics {
            frame: Rect::new(x, y, 1512.0, 982.0),
            safe_area_top: 32.0,
            aux_top_left: Rect::new(x, y + 950.0, 663.0, 32.0),
            aux_top_right: Rect::new(x + 848.0, y + 950.0, 664.0, 32.0),
            is_main,
        }
    }

    fn external_screen(x: f64, y: f64, width: f64, height: f64, is_main: bool) -> ScreenMetrics {
        ScreenMetrics {
            frame: Rect::new(x, y, width, height),
            safe_area_top: 0.0,
            aux_top_left: Rect::new(0.0, 0.0, 0.0, 0.0),
            aux_top_right: Rect::new(0.0, 0.0, 0.0, 0.0),
            is_main,
        }
    }

    #[test]
    fn expanded_drawer_preserves_notched_header_and_floating_anchor() {
        let screen = mbp_14_screen(200.0, 40.0, true);
        let layout = compute_expanded_layout(&screen, &[]);
        let island = layout.island;
        assert_eq!(island.panel_frame.max_y(), screen.frame.max_y());
        assert_eq!(island.body_rect.width, 428.0);
        assert_eq!(island.panel_frame.center_x(), 955.5);
        assert_eq!(layout.lower_rect.y, 32.0);
        let DisplayStyle::Notched {
            camera_safe_rect,
            bottom_radius,
            ..
        } = island.style
        else {
            panic!("expected a notched drawer");
        };
        assert_eq!(bottom_radius, 24.0);
        assert_eq!(island.panel_frame.x + camera_safe_rect.x, 863.0);
        assert_eq!(camera_safe_rect.width, 185.0);
        assert_eq!(camera_safe_rect.height, 32.0);
        assert_eq!(island.left_wing_rect.max_x(), camera_safe_rect.x);
        assert_eq!(island.right_wing_rect.x, camera_safe_rect.max_x());

        let screen = external_screen(-300.0, 50.0, 300.0, 400.0, true);
        let layout = compute_expanded_layout(&screen, &[]);
        assert_eq!(layout.island.panel_frame.max_y(), 442.0);
        assert_eq!(layout.island.panel_frame.center_x(), -150.0);
        assert_eq!(layout.island.body_rect.width, 300.0);
        assert_eq!(layout.lower_rect.y, 30.0);
        assert_eq!(
            layout.island.style,
            DisplayStyle::FloatingPill {
                corner_radius: 24.0
            }
        );
    }

    fn entry(address: &str, status: super::super::AgentStatus) -> super::super::AgentEntry {
        super::super::AgentEntry {
            address: address.into(),
            parent_address: None,
            app: None,
            name: address.into(),
            space_name: "Herdr".into(),
            tab_name: "Core".into(),
            tab_named: true,
            many_in_space: false,
            status,
            seq: 0,
        }
    }

    #[test]
    fn expanded_drawer_groups_three_children_then_summarizes_overflow() {
        use super::super::AgentStatus::{Blocked, Working};
        let screen = mbp_14_screen(0.0, 0.0, true);
        let groups: Vec<_> = (3..=5)
            .map(|count| {
                let children = (0..count)
                    .map(|index| entry(&format!("child-{index}"), Blocked))
                    .collect();
                ParentGroup::from_parts(entry("parent", Working), children).unwrap()
            })
            .collect();
        let layout = compute_expanded_layout(&screen, &groups);
        let mut kinds = Vec::new();
        for group_index in 0..3 {
            kinds.push(ExpandedRowKind::Parent { group_index });
            kinds.extend((0..3).map(|child_index| ExpandedRowKind::Child {
                group_index,
                child_index,
            }));
            if group_index > 0 {
                kinds.push(ExpandedRowKind::ChildOverflow {
                    group_index,
                    hidden_count: group_index,
                });
            }
        }
        assert_eq!(
            layout.rows.iter().map(|row| row.kind).collect::<Vec<_>>(),
            kinds
        );
        assert_eq!(layout.branch_guides.len(), 3);
        assert_eq!(layout.branch_guides[0].y_start, layout.rows[1].rect.y);
        assert_eq!(layout.branch_guides[2].y_end, layout.rows[13].rect.max_y());
        assert_eq!(layout.rows[1].rect.x - layout.rows[0].rect.x, 24.0);

        let short = external_screen(0.0, 0.0, 450.0, 200.0, true);
        let clipped = compute_expanded_layout(&short, &groups);
        assert_eq!(clipped.island.panel_frame.height, 120.0);
        assert_eq!(clipped.rows.len(), 2);
        assert!(
            clipped
                .rows
                .iter()
                .all(|row| row.rect.max_y() <= clipped.lower_rect.max_y())
        );
        assert_eq!(clipped.branch_guides[0].y_end, clipped.rows[1].rect.max_y());
    }

    #[test]
    fn expanded_drawer_only_exposes_dismiss_for_each_done_entry() {
        use super::super::AgentStatus::{Blocked, Done, Idle, Working};
        let screen = mbp_14_screen(0.0, 0.0, true);
        let groups = [
            ParentGroup::from_parts(
                entry("idle-parent", Idle),
                vec![
                    entry("blocked-child", Blocked),
                    entry("done-child", Done),
                    entry("working-child", Working),
                    entry("another-worker", Working),
                ],
            )
            .unwrap(),
            ParentGroup::from_parts(entry("done-parent", Done), Vec::new()).unwrap(),
            ParentGroup::from_parts(entry("working-parent", Working), Vec::new()).unwrap(),
            ParentGroup::from_parts(entry("blocked-parent", Blocked), Vec::new()).unwrap(),
        ];
        let compact = compute_compact_layout(&screen);
        assert!(!hit_test_compact(&compact, 2.0, 5.0));
        let layout = compute_expanded_layout(&screen, &groups);
        assert_eq!(hit_test_expanded(&layout, 2.0, 5.0), ExpandedHit::None);
        assert!(hit_test_compact(
            &compact,
            compact.left_wing_rect.center_x(),
            5.0
        ));
        assert_eq!(
            hit_test_expanded(&layout, layout.island.left_wing_rect.center_x(), 5.0),
            ExpandedHit::Wings
        );
        let action = layout.header_action_rect.unwrap();
        assert!(action.x >= layout.island.right_wing_rect.x);
        assert!(action.max_x() <= layout.island.right_wing_rect.max_x());
        assert_eq!(
            hit_test_expanded(&layout, action.center_x(), action.y + 1.0),
            ExpandedHit::MarkAllDoneSeen
        );
        for (row_index, row) in layout.rows.iter().enumerate() {
            let hit = hit_test_expanded(&layout, row.rect.x + 4.0, row.rect.y + 4.0);
            if let Some(address) = &row.address {
                assert_eq!(
                    hit,
                    ExpandedHit::FocusRow {
                        row_index,
                        address: address.clone()
                    }
                );
            } else {
                assert_eq!(hit, ExpandedHit::Body);
            }
            let is_done = matches!(row.address.as_deref(), Some("done-child" | "done-parent"));
            assert_eq!(row.dismiss_rect.is_some(), is_done);
            if let Some(rect) = row.dismiss_rect {
                assert_eq!(
                    hit_test_expanded(&layout, rect.center_x(), rect.y + 1.0),
                    ExpandedHit::DismissDone {
                        row_index,
                        address: row.address.clone().unwrap()
                    }
                );
            }
        }
        assert!(
            compute_expanded_layout(&screen, &groups[2..])
                .header_action_rect
                .is_none()
        );
        assert!(
            compute_expanded_layout(&screen, &groups[..1])
                .header_action_rect
                .is_some()
        );
    }

    #[test]
    fn select_screen_prefers_main_then_origin_then_first() {
        assert_eq!(select_screen(&[]), None);

        let left_ext = external_screen(-1920.0, 0.0, 1920.0, 1080.0, false);
        let origin_mbp = mbp_14_screen(0.0, 0.0, false);
        let right_main = external_screen(1512.0, 0.0, 2560.0, 1440.0, true);

        let screens_all = [left_ext, origin_mbp, right_main];
        let chosen = select_screen(&screens_all).unwrap();
        assert_eq!(chosen.frame, right_main.frame);

        let screens_no_main = [left_ext, origin_mbp];
        let chosen_origin = select_screen(&screens_no_main).unwrap();
        assert_eq!(chosen_origin.frame, origin_mbp.frame);

        let displaced = external_screen(200.0, 200.0, 1920.0, 1080.0, false);
        let screens_displaced = [left_ext, displaced];
        let chosen_first = select_screen(&screens_displaced).unwrap();
        assert_eq!(chosen_first.frame, left_ext.frame);
    }

    #[test]
    fn detect_notch_extracts_camera_zone_and_rejects_degenerate_screens() {
        let mbp14 = mbp_14_screen(0.0, 0.0, true);
        assert_eq!(
            detect_notch(&mbp14),
            Some(NotchArea {
                camera_left: 663.0,
                camera_right: 848.0,
                camera_width: 185.0,
                height: 32.0,
            })
        );

        let mbp16_offset = ScreenMetrics {
            frame: Rect::new(-1728.0, 120.0, 1728.0, 1117.0),
            safe_area_top: 38.0,
            aux_top_left: Rect::new(-1728.0, 1199.0, 756.0, 38.0),
            aux_top_right: Rect::new(-756.0, 1199.0, 756.0, 38.0),
            is_main: false,
        };
        assert_eq!(
            detect_notch(&mbp16_offset),
            Some(NotchArea {
                camera_left: -972.0,
                camera_right: -756.0,
                camera_width: 216.0,
                height: 38.0,
            })
        );

        let ext = external_screen(0.0, 0.0, 2560.0, 1440.0, true);
        assert_eq!(detect_notch(&ext), None);

        let zero_aux = ScreenMetrics {
            aux_top_left: Rect::new(0.0, 950.0, 0.0, 32.0),
            ..mbp14
        };
        assert_eq!(detect_notch(&zero_aux), None);

        let inverted_aux = ScreenMetrics {
            aux_top_left: Rect::new(0.0, 950.0, 900.0, 32.0),
            aux_top_right: Rect::new(848.0, 950.0, 664.0, 32.0),
            ..mbp14
        };
        assert_eq!(detect_notch(&inverted_aux), None);

        let narrow_camera = ScreenMetrics {
            aux_top_left: Rect::new(0.0, 950.0, 740.0, 32.0),
            aux_top_right: Rect::new(770.0, 950.0, 742.0, 32.0),
            ..mbp14
        };
        assert_eq!(detect_notch(&narrow_camera), None);
    }

    #[test]
    fn compute_compact_layout_frames_notched_camera_zone_across_origins() {
        let mbp14 = mbp_14_screen(0.0, 0.0, true);
        let layout14 = compute_compact_layout(&mbp14);
        assert_eq!(layout14.panel_frame, Rect::new(601.0, 950.0, 309.0, 32.0));
        assert_eq!(layout14.panel_frame.max_y(), mbp14.frame.max_y());
        assert_eq!(layout14.body_rect, Rect::new(10.0, 0.0, 289.0, 32.0));
        assert_eq!(layout14.left_wing_rect, Rect::new(10.0, 0.0, 52.0, 32.0));
        assert_eq!(layout14.right_wing_rect, Rect::new(247.0, 0.0, 52.0, 32.0));
        let DisplayStyle::Notched {
            camera_safe_rect,
            shoulder_radius,
            bottom_radius,
        } = layout14.style
        else {
            panic!("expected notched style");
        };
        assert_eq!(shoulder_radius, SHOULDER_RADIUS);
        assert_eq!(bottom_radius, NOTCH_BOTTOM_RADIUS);
        assert_eq!(camera_safe_rect, Rect::new(62.0, 0.0, 185.0, 32.0));
        assert!(layout14.left_wing_rect.max_x() <= camera_safe_rect.x);
        assert!(layout14.right_wing_rect.x >= camera_safe_rect.max_x());
        assert_eq!(
            layout14.panel_frame.x + camera_safe_rect.x,
            mbp14.aux_top_left.max_x()
        );
        assert_eq!(
            layout14.panel_frame.x + camera_safe_rect.max_x(),
            mbp14.aux_top_right.x
        );

        let mbp16_neg = ScreenMetrics {
            frame: Rect::new(-1728.0, -120.0, 1728.0, 1117.0),
            safe_area_top: 38.0,
            aux_top_left: Rect::new(-1728.0, 959.0, 756.0, 38.0),
            aux_top_right: Rect::new(-756.0, 959.0, 756.0, 38.0),
            is_main: true,
        };
        let layout16 = compute_compact_layout(&mbp16_neg);
        assert_eq!(layout16.panel_frame.max_y(), mbp16_neg.frame.max_y());
        assert_eq!(layout16.panel_frame, Rect::new(-1034.0, 959.0, 340.0, 38.0));
    }

    #[test]
    fn compute_compact_layout_centers_floating_pill_and_clamps_narrow_displays() {
        let ext_right = external_screen(1512.0, -200.0, 2560.0, 1440.0, true);
        let pill = compute_compact_layout(&ext_right);
        assert_eq!(pill.panel_frame, Rect::new(2738.0, 1202.0, 108.0, 30.0));
        assert_eq!(pill.panel_frame.center_x(), ext_right.frame.center_x());
        assert_eq!(
            pill.panel_frame.max_y(),
            ext_right.frame.max_y() - PILL_TOP_INSET
        );
        assert_eq!(pill.body_rect, Rect::new(0.0, 0.0, 108.0, 30.0));
        assert_eq!(
            pill.style,
            DisplayStyle::FloatingPill {
                corner_radius: 15.0
            }
        );
        assert!(pill.left_wing_rect.max_x() <= pill.right_wing_rect.x);

        let narrow_ext = external_screen(-80.0, 0.0, 80.0, 600.0, true);
        let clamped_pill = compute_compact_layout(&narrow_ext);
        assert_eq!(clamped_pill.panel_frame.width, 64.0);
        assert!(clamped_pill.panel_frame.x >= narrow_ext.frame.x);
        assert!(clamped_pill.panel_frame.max_x() <= narrow_ext.frame.max_x());

        let narrow_notched = ScreenMetrics {
            frame: Rect::new(0.0, 0.0, 240.0, 800.0),
            safe_area_top: 32.0,
            aux_top_left: Rect::new(0.0, 768.0, 30.0, 32.0),
            aux_top_right: Rect::new(210.0, 768.0, 30.0, 32.0),
            is_main: true,
        };
        let clamped_notched = compute_compact_layout(&narrow_notched);
        assert!(clamped_notched.panel_frame.x >= narrow_notched.frame.x);
        assert!(clamped_notched.panel_frame.max_x() <= narrow_notched.frame.max_x());
        assert_eq!(clamped_notched.left_wing_rect.width, 20.0);
        assert_eq!(clamped_notched.right_wing_rect.width, 20.0);
    }

    fn peek_fixture_with_status(
        status: GroupStatus,
        space_name: &str,
        tab_name: &str,
        parent_name: Option<&str>,
    ) -> crate::notch_island::PeekItem {
        crate::notch_island::PeekItem {
            address: "agent-1".to_owned(),
            status,
            app: Some("claude-code".to_owned()),
            name: "Fix notch island".to_owned(),
            space_name: space_name.to_owned(),
            tab_name: tab_name.to_owned(),
            tab_named: !tab_name.is_empty(),
            many_in_space: false,
            parent_address: parent_name.map(|_| "parent-0".to_owned()),
            parent_name: parent_name.map(str::to_owned),
        }
    }

    fn peek_fixture(
        space_name: &str,
        tab_name: &str,
        parent_name: Option<&str>,
    ) -> crate::notch_island::PeekItem {
        peek_fixture_with_status(GroupStatus::Blocked, space_name, tab_name, parent_name)
    }

    #[test]
    fn compute_peek_layout_notched_stays_flush_and_preserves_camera_zone() {
        for screen in [
            mbp_14_screen(0.0, 0.0, true),
            ScreenMetrics {
                frame: Rect::new(-1728.0, -120.0, 1728.0, 1117.0),
                safe_area_top: 38.0,
                aux_top_left: Rect::new(-1728.0, 959.0, 756.0, 38.0),
                aux_top_right: Rect::new(-756.0, 959.0, 756.0, 38.0),
                is_main: true,
            },
        ] {
            let notch = detect_notch(&screen).unwrap();
            let peek = compute_peek_layout(&screen);
            assert_eq!(peek.island.panel_frame.max_y(), screen.frame.max_y());
            assert_eq!(peek.island.body_rect.width, PEEK_BODY_WIDTH);
            assert_eq!(
                peek.island.panel_frame.height,
                notch.height + PEEK_LOWER_HEIGHT
            );
            let DisplayStyle::Notched {
                camera_safe_rect,
                shoulder_radius,
                bottom_radius,
            } = peek.island.style
            else {
                panic!("expected notched style");
            };
            assert_eq!(bottom_radius, 22.0);
            assert_eq!(shoulder_radius, SHOULDER_RADIUS);
            assert_eq!(camera_safe_rect.height, notch.height);
            assert_eq!(
                peek.island.panel_frame.x + camera_safe_rect.x,
                notch.camera_left
            );
            assert_eq!(
                peek.island.panel_frame.x + camera_safe_rect.max_x(),
                notch.camera_right
            );
            assert!(peek.island.left_wing_rect.max_x() <= camera_safe_rect.x);
            assert!(peek.island.right_wing_rect.x >= camera_safe_rect.max_x());
            assert_eq!(peek.island.left_wing_rect.height, notch.height);
            assert_eq!(peek.island.right_wing_rect.height, notch.height);
            assert_eq!(
                peek.lower_rect,
                Rect::new(
                    peek.island.body_rect.x,
                    notch.height,
                    peek.island.body_rect.width,
                    PEEK_LOWER_HEIGHT
                )
            );
            assert_eq!(
                peek.peek_row_rect.x,
                peek.island.body_rect.x + PEEK_ROW_HORIZONTAL_INSET
            );
            assert_eq!(
                peek.peek_row_rect.max_x(),
                peek.island.body_rect.max_x() - PEEK_ROW_HORIZONTAL_INSET
            );
            assert_eq!(peek.peek_row_rect.height, PEEK_ROW_HEIGHT);
            assert!(peek.peek_row_rect.y >= peek.lower_rect.y);
            assert!(peek.peek_row_rect.max_y() <= peek.lower_rect.max_y());
        }

        let narrow_notched = ScreenMetrics {
            frame: Rect::new(0.0, 0.0, 240.0, 800.0),
            safe_area_top: 32.0,
            aux_top_left: Rect::new(0.0, 768.0, 30.0, 32.0),
            aux_top_right: Rect::new(210.0, 768.0, 30.0, 32.0),
            is_main: true,
        };
        let compact = compute_compact_layout(&narrow_notched);
        let clamped = compute_peek_layout(&narrow_notched);
        assert!(clamped.island.panel_frame.x >= narrow_notched.frame.x);
        assert!(clamped.island.panel_frame.max_x() <= narrow_notched.frame.max_x());
        assert!(clamped.island.body_rect.width >= compact.body_rect.width);
    }

    #[test]
    fn compute_peek_layout_floating_pill_centers_and_anchors_top_inset() {
        let ext = external_screen(1512.0, -200.0, 2560.0, 1440.0, true);
        let peek = compute_peek_layout(&ext);
        assert_eq!(peek.island.panel_frame.width, PEEK_BODY_WIDTH);
        assert_eq!(
            peek.island.panel_frame.height,
            PILL_HEIGHT + PEEK_LOWER_HEIGHT
        );
        assert_eq!(peek.island.panel_frame.center_x(), ext.frame.center_x());
        assert_eq!(
            peek.island.panel_frame.max_y(),
            ext.frame.max_y() - PILL_TOP_INSET
        );
        assert_eq!(
            peek.island.style,
            DisplayStyle::FloatingPill {
                corner_radius: 22.0
            }
        );
        assert_eq!(
            peek.lower_rect,
            Rect::new(0.0, PILL_HEIGHT, PEEK_BODY_WIDTH, PEEK_LOWER_HEIGHT)
        );
        assert_eq!(peek.peek_row_rect.x, PEEK_ROW_HORIZONTAL_INSET);
        assert_eq!(
            peek.peek_row_rect.max_x(),
            PEEK_BODY_WIDTH - PEEK_ROW_HORIZONTAL_INSET
        );
        assert_eq!(peek.peek_row_rect.height, PEEK_ROW_HEIGHT);

        let narrow_ext = external_screen(0.0, 0.0, 200.0, 800.0, true);
        let clamped = compute_peek_layout(&narrow_ext);
        assert_eq!(clamped.island.panel_frame.width, 176.0);
    }

    #[test]
    fn format_peek_subtitle_handles_parent_subagent_and_empty_places() {
        assert_eq!(
            format_peek_subtitle(&peek_fixture("Herdr", "core", None)),
            "Herdr / core · Needs attention"
        );
        assert_eq!(
            format_peek_subtitle(&peek_fixture("Herdr", "core", Some("Auth Lead"))),
            "Under Auth Lead · Herdr / core"
        );
        assert_eq!(
            format_peek_subtitle(&peek_fixture("Herdr", "", Some("Auth Lead"))),
            "Under Auth Lead · Herdr"
        );
        assert_eq!(
            format_peek_subtitle(&peek_fixture("", "core", None)),
            "core · Needs attention"
        );
        assert_eq!(
            format_peek_subtitle(&peek_fixture("", "", Some("Auth Lead"))),
            "Under Auth Lead"
        );
        assert_eq!(
            format_peek_subtitle(&peek_fixture("", "", None)),
            "Needs attention"
        );
        assert_eq!(
            format_peek_subtitle(&peek_fixture_with_status(
                GroupStatus::Done,
                "Herdr",
                "core",
                None
            )),
            "Herdr / core · Finished"
        );
        assert_eq!(
            format_peek_subtitle(&peek_fixture_with_status(GroupStatus::Done, "", "", None)),
            "Finished"
        );

        // Unnamed tab hides "/ 1" when only one active task is in the space.
        let mut unnamed = peek_fixture_with_status(GroupStatus::Done, "aimcp", "1", None);
        unnamed.tab_named = false;
        assert_eq!(format_peek_subtitle(&unnamed), "aimcp · Finished");

        // When parent fell back to space_name, avoid repeating space_name in peek subtitle.
        let mut fell_back = peek_fixture_with_status(GroupStatus::Done, "aimcp", "1", None);
        fell_back.name = "aimcp".to_owned();
        fell_back.tab_named = false;
        assert_eq!(format_peek_subtitle(&fell_back), "Finished");

        // Sub-agent under a parent that fell back to space_name drops duplicate space_name.
        let mut sub_under_space = peek_fixture("aimcp", "1", Some("aimcp"));
        sub_under_space.tab_named = false;
        assert_eq!(format_peek_subtitle(&sub_under_space), "Under aimcp");
        sub_under_space.many_in_space = true;
        sub_under_space.tab_name = "2".to_owned();
        assert_eq!(
            format_peek_subtitle(&sub_under_space),
            "Under aimcp · Tab 2"
        );
    }

    #[test]
    fn format_parent_subtitle_deduplicates_space_and_tab_places() {
        let mut base = entry("p1", super::super::AgentStatus::Working);
        base.name = "Fix notch island".to_owned();
        base.space_name = "aimcp".to_owned();
        base.tab_name = "1".to_owned();
        base.tab_named = false;
        base.many_in_space = false;

        // Default unnamed tab, single active task in space -> space only.
        assert_eq!(
            format_parent_subtitle(&ParentGroup::from_parts(base.clone(), vec![]).unwrap()),
            Some("aimcp".to_owned())
        );

        // Multiple active tasks in the same space -> include tab index.
        let mut multi = base.clone();
        multi.many_in_space = true;
        multi.tab_name = "2".to_owned();
        assert_eq!(
            format_parent_subtitle(&ParentGroup::from_parts(multi, vec![]).unwrap()),
            Some("aimcp / 2".to_owned())
        );

        // Explicit tab name different from headline -> include tab name.
        let mut custom = base.clone();
        custom.tab_named = true;
        custom.tab_name = "api-refactor".to_owned();
        assert_eq!(
            format_parent_subtitle(&ParentGroup::from_parts(custom, vec![]).unwrap()),
            Some("aimcp / api-refactor".to_owned())
        );

        // Explicit tab name equal to headline -> hide duplicate tab name.
        let mut same_tab = base.clone();
        same_tab.tab_named = true;
        same_tab.tab_name = "Fix notch island".to_owned();
        assert_eq!(
            format_parent_subtitle(&ParentGroup::from_parts(same_tab, vec![]).unwrap()),
            Some("aimcp".to_owned())
        );

        // Headline fell back to space_name: 0 children -> None, with children -> only child count.
        let mut fallback = base.clone();
        fallback.name = "aimcp".to_owned();
        assert_eq!(
            format_parent_subtitle(&ParentGroup::from_parts(fallback.clone(), vec![]).unwrap()),
            None
        );
        let child = entry("c1", super::super::AgentStatus::Working);
        assert_eq!(
            format_parent_subtitle(
                &ParentGroup::from_parts(fallback.clone(), vec![child.clone()]).unwrap()
            ),
            Some("1 sub-agent".to_owned())
        );
        fallback.many_in_space = true;
        fallback.tab_name = "2".to_owned();
        assert_eq!(
            format_parent_subtitle(&ParentGroup::from_parts(fallback, vec![child]).unwrap()),
            Some("Tab 2 · 1 sub-agent".to_owned())
        );
    }

    #[test]
    fn hit_test_peek_matches_body_rect_and_rejects_shoulders() {
        let peek = compute_peek_layout(&mbp_14_screen(0.0, 0.0, true));
        assert!(hit_test_peek(&peek, peek.island.body_rect.x + 1.0, 10.0));
        assert!(hit_test_peek(
            &peek,
            peek.peek_row_rect.center_x(),
            peek.peek_row_rect.y + 10.0
        ));
        assert!(!hit_test_peek(&peek, 2.0, 10.0));
        assert!(!hit_test_peek(
            &peek,
            peek.island.body_rect.max_x() + 2.0,
            10.0
        ));
        assert!(!hit_test_peek(
            &peek,
            peek.island.body_rect.center_x(),
            -1.0
        ));
        assert!(!hit_test_peek(
            &peek,
            peek.island.body_rect.center_x(),
            peek.island.body_rect.max_y() + 1.0
        ));
    }

    #[test]
    fn peek_header_label_stays_concise_for_parent_and_subagent() {
        for peek in [
            peek_fixture("Herdr", "core", None),
            peek_fixture("Herdr", "core", Some("Claude Lead")),
        ] {
            let label = peek_header_label(&peek);
            assert_eq!(label, "Blocked");
            assert!(label.len() <= 8, "label {label:?} exceeds 14\" wing budget");
        }
        for peek in [
            peek_fixture_with_status(GroupStatus::Done, "Herdr", "core", None),
            peek_fixture_with_status(GroupStatus::Done, "Herdr", "core", Some("Claude Lead")),
        ] {
            let label = peek_header_label(&peek);
            assert_eq!(label, "Done");
            assert!(label.len() <= 8, "label {label:?} exceeds 14\" wing budget");
        }
    }
}
