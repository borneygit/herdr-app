//! Layout primitives: a tree of blocks and containers.
//! A node is a block (terminal, mod, or the active tab) or a
//! container (row, column, stack). Pure data + tree operations, so the
//! rules are testable without a window.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

mod option_sets;
pub(crate) use option_sets::Projection;

/// What a block shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Content {
    Terminal { terminal: String },
    Mod {
        #[serde(rename = "mod")]
        name: String,
        #[serde(default, skip_serializing_if = "Value::is_null")]
        props: Value,
    },
    /// A tab's terminals as it arranges them (`"active"`: the selected one),
    /// each pane wrapped as `pane` says.
    Context {
        /// `context`: 0.1.0's word, in layouts made then.
        #[serde(alias = "context")]
        tab: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pane: Option<Box<PaneFrame>>,
    },
    /// An agent's terminal, full size (`"focused"`: the selected agent).
    Agent { agent: String },
}

/// Which side of its node a floating block sits on. Left/right make it
/// vertical, top/bottom horizontal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Top,
    #[default]
    Right,
    Bottom,
    Left,
}

impl Edge {
    pub fn vertical(self) -> bool {
        matches!(self, Edge::Left | Edge::Right)
    }
}

/// Where along its edge a floating block sits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Start,
    #[default]
    Center,
    End,
}

/// A block floating over a node, snapped to one of its edges (or pinned to
/// fixed coordinates from its owner's top-left when `at` / `at_macos` is set,
/// or top-right when `at_right` / `at_right_macos` is set).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Float {
    pub id: String,
    pub content: Content,
    #[serde(default)]
    pub edge: Edge,
    #[serde(default)]
    pub align: Align,
    /// On a side edge: a drawer showing this many px next to the edge until
    /// hovered, then sliding fully open. None: always fully shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peek: Option<f32>,
    /// Pinned chromeless position `[x, y]` in px from the owner's top-left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f32; 2]>,
    /// Optional macOS override for pinned position `[x, y]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_macos: Option<[f32; 2]>,
    /// Pinned chromeless position `[x, y]` in px from the owner's top-right.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_right: Option<[f32; 2]>,
    /// Optional macOS override for right-anchored pinned position `[x, y]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_right_macos: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
}

/// Resolved pinned placement `[x, y]` in unscaled px from the owner's top corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PinnedAt {
    Left([f32; 2]),
    Right([f32; 2]),
}

impl Float {
    pub fn pinned_at(&self, macos: bool) -> Option<PinnedAt> {
        let left = if macos { self.at_macos.or(self.at) } else { self.at };
        if let Some(pos) = left {
            return Some(PinnedAt::Left(pos));
        }
        let right = if macos { self.at_right_macos.or(self.at_right) } else { self.at_right };
        right.map(PinnedAt::Right)
    }

    /// Whether this float resolves to a pinned position on the target platform.
    pub fn is_pinned_on(&self, macos: bool) -> bool {
        self.pinned_at(macos).is_some()
    }

    /// Whether this float declares any pinned coordinate (for any platform).
    pub fn is_pinned(&self) -> bool {
        self.at.is_some()
            || self.at_macos.is_some()
            || self.at_right.is_some()
            || self.at_right_macos.is_some()
    }
}

/// Root-level horizontal clearance reserved for persistent pinned chrome.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SafeInset {
    pub px: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macos: Option<f32>,
}

pub type SafeLeft = SafeInset;
pub type SafeRight = SafeInset;

impl SafeInset {
    pub fn clearance(self, macos: bool) -> f32 {
        let v = if macos { self.macos.unwrap_or(self.px) } else { self.px };
        if v.is_finite() && v > 0.0 { v } else { 0.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Size {
    Px { px: f32 },
    Weight { weight: f32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    #[serde(default = "one")]
    pub width: f32,
    #[serde(default = "border_token")]
    pub color: String,
}

/// A hidden sibling's edge hot-zone that reveals or expands it on click or inward drag.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EdgeReveal {
    pub edge: Edge,
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
}

/// `hover` shows while the pointer is over a resizable edge, `active` while dragging it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Divider {
    #[serde(default = "one")]
    pub width: f32,
    #[serde(default = "border_token")]
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hover: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle_width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grip: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snap_px: Vec<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hud: Option<bool>,
}

impl Divider {
    pub fn color_for(&self, hovered: bool, dragging: bool) -> &str {
        let active = if dragging { self.active.as_ref().or(self.hover.as_ref()) } else { None };
        let hover = if hovered { self.hover.as_ref() } else { None };
        active.or(hover).unwrap_or(&self.color)
    }
}

fn one() -> f32 {
    1.0
}
fn border_token() -> String {
    "border".into()
}

/// What a node is painted with: a color (theme name or `#rrggbb[aa]`), a
/// two-color gradient at an angle, or an image from the app's home folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Background {
    Color(String),
    Gradient {
        gradient: [String; 2],
        /// Degrees, CSS-style: 180 runs top to bottom.
        #[serde(default = "down")]
        angle: f32,
    },
    Image {
        image: String,
        #[serde(default)]
        fit: Fit,
    },
}

fn down() -> f32 {
    180.0
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    #[default]
    Cover,
    Contain,
}

/// Space inside a node's edge, px: one number, or `[vertical, horizontal]`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Padding {
    All(f32),
    Axes([f32; 2]),
}

impl Padding {
    /// (vertical, horizontal)
    pub fn axes(self) -> (f32, f32) {
        match self {
            Padding::All(v) => (v, v),
            Padding::Axes([y, x]) => (y, x),
        }
    }
}

/// Layout look cascades down the tree: the nearest node setting a field wins.
/// Unset root fields fall back to settings.json.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Look {
    /// A preset or a file in themes/, or one for light and one for dark.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<ThemeChoice>,
    /// Any theme color by name, `#rrggbb` or `#rrggbbaa`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colors: Option<std::collections::BTreeMap<String, String>>,
    /// The terminals' font and size (px at zoom 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    /// The terminals' text weight, 100 to 900.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_weight: Option<u16>,
    /// The terminals' bold text weight, 100 to 900.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_weight_bold: Option<u16>,
    /// Cell height multiplier, 0.8..2 (1 keeps the font's natural rows).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_line_height: Option<f32>,
    /// Cell width multiplier, 0.8..2 (1 keeps the font's natural columns).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_cell_width: Option<f32>,
    /// Wheel and trackpad scroll multiplier, 0.1..5.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_scroll_speed: Option<f32>,
    /// The mods' font.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_font: Option<String>,
    /// Space between a terminal's edge and its text, px: [x, y].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_padding: Option<[f32; 2]>,
    /// 0..1: below 1, what's behind a terminal shows through its background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_opacity: Option<f32>,
}

/// A layout's theme: one name, or a pair the system's appearance (or the
/// person's `appearance`) picks from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ThemeChoice {
    One(String),
    Pair { light: String, dark: String },
}

impl ThemeChoice {
    pub fn pick(&self, dark: bool) -> &str {
        match self {
            ThemeChoice::One(n) => n,
            ThemeChoice::Pair { light, dark: d } => {
                if dark {
                    d
                } else {
                    light
                }
            }
        }
    }
}

/// How a focused node (one containing the focused block) looks instead.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FocusLook {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<Line>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum HeaderContent {
    /// `"tabs"`: Herdr's plain built-in tab strip (fallback).
    Builtin(String),
    Mod {
        #[serde(rename = "mod")]
        name: String,
        #[serde(default, skip_serializing_if = "Value::is_null")]
        props: Value,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub content: HeaderContent,
    /// `always` (default), `hover`, or `focus` (`focused` is an alias).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reveal: Option<String>,
    /// Height in px (default 30).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// `top` (default) or `bottom`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<String>,
    /// Paint the program's background under the header when one is resolved.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub program_background: bool,
    /// Dragging the header moves the window; double-clicking maximizes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub window_drag: bool,
}

impl Header {
    pub fn hover(&self) -> bool {
        self.reveal.as_deref() == Some("hover")
    }

    pub fn focus(&self) -> bool {
        matches!(self.reveal.as_deref(), Some("focus" | "focused"))
    }

    pub fn overlay(&self) -> bool {
        self.hover() || self.focus()
    }

    pub fn bottom(&self) -> bool {
        self.position.as_deref() == Some("bottom")
    }
}

/// How a layout wraps each pane of the tab it shows: a look, and a
/// header mod per pane (told its `pane` and `terminal` in props).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PaneFrame {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<Header>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Background>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unfocused_background: Option<Background>,
    /// `sm`, `md` or `lg`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<Line>,
    /// The border while the pane has focus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<Line>,
    /// Whether to draw the focus line when the tab has one pane or is zoomed (default: true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_lone: Option<bool>,
    /// How much a pane fades while another pane of its tab is selected, 0 to
    /// 1: the terminal's background colour painted over it at that opacity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub veil: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    /// Rounded edges over the square frame, against the tab block's background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corners: Option<Corners>,
    /// Space between panes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<f32>,
    /// Divider drawn between split panes in this tab (when a split container has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub divider: Option<Divider>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub split_hud: bool,
    /// Frame a tab's only pane too (default: only when it's split).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lone: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Kind {
    Block {
        content: Content,
    },
    Row {
        children: Vec<Node>,
    },
    Column {
        children: Vec<Node>,
    },
    Stack {
        children: Vec<Node>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        active: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        header: Option<Header>,
    },
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Who draws the window's title bar (the root node says).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Titlebar {
    /// The system's (on macOS, an empty strip the window buttons sit in).
    #[default]
    System,
    /// None: the layout draws its own, with `window_drag` nodes.
    #[serde(rename = "none")]
    Layout,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClonedFrom {
    pub name: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Corners {
    #[serde(deserialize_with = "corner_radii")]
    pub radii: [f32; 4],
    pub outside: String,
}

fn corner_radii<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<[f32; 4], D::Error> {
    let radii = <[f32; 4]>::deserialize(deserializer)?;
    if radii.iter().any(|r| !r.is_finite() || *r < 0.0) {
        return Err(serde::de::Error::custom("corner radii must be finite and nonnegative"));
    }
    Ok(radii)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct OptionChoice {
    value: String,
    label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum LayoutOption {
    Switch {
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        default: bool,
    },
    Choice {
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        default: String,
        choices: Vec<OptionChoice>,
    },
}

impl LayoutOption {
    fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::Switch { label, .. } | Self::Choice { label, .. } if label.trim().is_empty() => {
                Err("label must not be empty")
            }
            Self::Choice { default, choices, .. } => {
                if !(2..=6).contains(&choices.len()) {
                    return Err("a choice needs two to six values");
                }
                let mut values = BTreeSet::new();
                for choice in choices {
                    if choice.value.trim().is_empty() || choice.label.trim().is_empty() {
                        return Err("choice values and labels must not be empty");
                    }
                    if !values.insert(&choice.value) {
                        return Err("choice values must be unique");
                    }
                }
                if !values.contains(default) {
                    return Err("default must be one of the choice values");
                }
                Ok(())
            }
            Self::Switch { .. } => Ok(()),
        }
    }

    fn resolve(&self, saved: &Value) -> Value {
        match self {
            Self::Switch { default, .. } => Value::Bool(saved.as_bool().unwrap_or(*default)),
            Self::Choice { default, choices, .. } => {
                let value = saved.as_str().filter(|value| choices.iter().any(|choice| choice.value == *value));
                Value::String(value.unwrap_or(default).to_owned())
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct LayoutOptionEntry {
    key: String,
    raw: Value,
    supported: Option<LayoutOption>,
    sets: option_sets::Sets,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LayoutOptions(Vec<LayoutOptionEntry>);

impl Serialize for LayoutOptions {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|entry| (&entry.key, &entry.raw)))
    }
}

fn read_options<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<LayoutOptions>, D::Error> {
    struct OptionsVisitor;

    impl<'de> serde::de::Visitor<'de> for OptionsVisitor {
        type Value = Option<LayoutOptions>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a map of layout options")
        }

        fn visit_map<M: serde::de::MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            use serde::de::Error;
            let mut options = Vec::new();
            let mut keys = BTreeSet::new();
            while let Some(key) = map.next_key::<String>()? {
                let mut bytes = key.bytes();
                if !bytes.next().is_some_and(|b| b.is_ascii_lowercase() || b == b'_')
                    || !bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                {
                    return Err(M::Error::custom(format!("option key {key:?} must match ^[a-z_][a-z0-9_]*$")));
                }
                if key == "__proto__" {
                    return Err(M::Error::custom("option key __proto__ is reserved"));
                }
                if !keys.insert(key.clone()) {
                    return Err(M::Error::custom(format!("duplicate option {key:?}")));
                }
                let raw = map.next_value::<Value>()?;
                let kind = raw.get("kind").and_then(Value::as_str)
                    .ok_or_else(|| M::Error::custom(format!("option {key:?}: kind must be a string")))?;
                let supported = if matches!(kind, "switch" | "choice") {
                    let option = serde_json::from_value::<LayoutOption>(raw.clone())
                        .map_err(|error| M::Error::custom(format!("option {key:?}: {error}")))?;
                    option.validate().map_err(|error| M::Error::custom(format!("option {key:?}: {error}")))?;
                    Some(option)
                } else {
                    None
                };
                let sets = match (raw.get("set"), &supported) {
                    (Some(set), Some(option)) => option_sets::Sets::read(set, option)
                        .map_err(|error| M::Error::custom(format!("option {key:?}: {error}")))?,
                    _ => option_sets::Sets::default(),
                };
                options.push(LayoutOptionEntry { key, raw, supported, sets });
            }
            Ok(Some(LayoutOptions(options)))
        }
    }

    deserializer.deserialize_map(OptionsVisitor)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct Node {
    #[serde(default)]
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloned_from: Option<ClonedFrom>,
    #[serde(default, deserialize_with = "read_options", skip_serializing_if = "Option::is_none")]
    pub(crate) options: Option<LayoutOptions>,
    #[serde(flatten)]
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<Size>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapse_below: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapse_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_command: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    /// A name for people: tab captions use it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Background>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<Line>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corners: Option<Corners>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_ring: Option<Line>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_reveal: Option<EdgeReveal>,
    /// `sm`, `md` or `lg`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding: Option<Padding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<FocusLook>,
    /// Theme, fonts, terminal look for everything inside (cascading).
    #[serde(flatten)]
    pub look: Look,
    /// row/column: space between children.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<f32>,
    /// row/column: one line between children.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub divider: Option<Divider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub movable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resizable: Option<bool>,
    /// Blocks floating over this node.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub floating: Vec<Float>,
    /// Root only: `"system"` (default) or `"none"` (the layout draws its own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub titlebar: Option<Titlebar>,
    /// Root only, macOS with `"titlebar": "none"`: where the window buttons sit, px `[x, y]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub traffic_lights: Option<[f32; 2]>,
    /// Root only: horizontal clearance from the window's left edge reserved for pinned chrome.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safe_left: Option<SafeLeft>,
    /// Root only: horizontal clearance from the window's right edge reserved for pinned chrome.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safe_right: Option<SafeRight>,
    /// Root only: a picture of the layout for the settings screen (svg or png,
    /// relative to the app's folder: `layouts/<name>.svg`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    /// Root only: the terminal right-click menu's mod (default: `menu`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_menu: Option<String>,
    /// Root only: mods that can handle a terminal link, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub link_handlers: Vec<String>,
    /// Root only: the mod that shows notifications (default: `toast`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toast: Option<String>,
    /// Dragging this node moves the window; a double-click maximizes it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub window_drag: bool,
    /// Root only: blur what's behind the window where the system can, so
    /// colors with alpha show the desktop through frosted glass.
    #[serde(default, skip_serializing_if = "is_false")]
    pub window_blur: bool,
}

impl Serialize for Node {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Node::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let node = Node::deserialize(deserializer)?;
        if node.corners.is_some() && matches!(node.kind, Kind::Block { .. }) {
            return Err(serde::de::Error::custom("corners require a row, column or stack"));
        }
        if node.children().iter().any(|child| child.options.is_some()) {
            return Err(serde::de::Error::custom("options are only allowed on the root layout node"));
        }
        node.validate_option_sets().map_err(serde::de::Error::custom)?;
        Ok(node)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Row,
    Column,
}

/// A hidden node with `edge_reveal` paired with its immediate container id.
#[derive(Clone, Copy, Debug)]
pub struct HiddenEdgeReveal<'a> {
    pub parent_id: &'a str,
    pub node: &'a Node,
}

impl Node {
    pub fn new(id: impl Into<String>, kind: Kind) -> Node {
        Node {
            id: id.into(),
            cloned_from: None,
            options: None,
            kind,
            size: None,
            min: None,
            max: None,
            default_size: None,
            collapse_below: None,
            collapse_command: None,
            reset_command: None,
            hidden: false,
            title: None,
            background: None,
            border: None,
            radius: None,
            corners: None,
            focus_ring: None,
            edge_reveal: None,
            shadow: None,
            padding: None,
            focus: None,
            look: Look::default(),
            gap: None,
            divider: None,
            movable: None,
            closable: None,
            resizable: None,
            floating: Vec::new(),
            titlebar: None,
            traffic_lights: None,
            safe_left: None,
            safe_right: None,
            preview: None,
            terminal_menu: None,
            link_handlers: Vec::new(),
            toast: None,
            window_drag: false,
            window_blur: false,
        }
    }

    pub fn block(id: impl Into<String>, content: Content) -> Node {
        Node::new(id, Kind::Block { content })
    }

    pub fn container(id: impl Into<String>, axis: Axis, children: Vec<Node>) -> Node {
        Node::new(id, match axis {
            Axis::Row => Kind::Row { children },
            Axis::Column => Kind::Column { children },
        })
    }

    fn validate_option_sets(&self) -> Result<(), String> {
        for entry in self.option_entries() {
            entry.sets.validate(self).map_err(|error| format!("option {:?}: {error}", entry.key))?;
        }
        Ok(())
    }

    pub fn resolve_options(&self, saved: &Value) -> Value {
        Value::Object(self.option_entries().filter_map(|entry| {
            let option = entry.supported.as_ref()?;
            Some((entry.key.clone(), option.resolve(&saved[&entry.key])))
        }).collect())
    }

    fn option_entries(&self) -> impl Iterator<Item = &LayoutOptionEntry> {
        self.options.iter().flat_map(|options| &options.0)
    }

    pub fn skipped_options(&self) -> impl Iterator<Item = String> {
        self.option_entries().filter(|entry| entry.supported.is_none()).map(|entry| {
            format!("option {:?} skipped: unknown kind {}", entry.key, entry.raw["kind"])
        })
    }

    pub fn children(&self) -> &[Node] {
        match &self.kind {
            Kind::Row { children } | Kind::Column { children } | Kind::Stack { children, .. } => children,
            Kind::Block { .. } => &[],
        }
    }

    pub fn children_mut(&mut self) -> Option<&mut Vec<Node>> {
        match &mut self.kind {
            Kind::Row { children } | Kind::Column { children } | Kind::Stack { children, .. } => Some(children),
            Kind::Block { .. } => None,
        }
    }

    pub fn axis(&self) -> Option<Axis> {
        match self.kind {
            Kind::Row { .. } => Some(Axis::Row),
            Kind::Column { .. } => Some(Axis::Column),
            _ => None,
        }
    }

    pub fn content(&self) -> Option<&Content> {
        match &self.kind {
            Kind::Block { content } => Some(content),
            _ => None,
        }
    }

    pub fn terminal(&self) -> Option<&str> {
        match self.content() {
            Some(Content::Terminal { terminal }) => Some(terminal),
            _ => None,
        }
    }

    /// A pane in a tab: a terminal, or a mod beside them (a viewer, a board).
    pub fn is_pane(&self) -> bool {
        matches!(self.content(), Some(Content::Terminal { .. } | Content::Mod { .. }))
    }

    pub fn closable(&self) -> bool {
        self.closable.unwrap_or(true)
    }

    pub fn resizable(&self) -> bool {
        self.resizable.unwrap_or(true)
    }

    /// Gives every node without an id one, using `fresh`.
    pub fn fill_ids(&mut self, fresh: &mut impl FnMut() -> String) {
        if self.id.is_empty() {
            self.id = fresh();
        }
        if let Some(c) = self.children_mut() {
            for n in c {
                n.fill_ids(fresh);
            }
        }
    }

    /// Every node, depth first (self included).
    pub fn walk(&self) -> Vec<&Node> {
        let mut out = vec![self];
        for c in self.children() {
            out.extend(c.walk());
        }
        out
    }

    pub fn find(&self, id: &str) -> Option<&Node> {
        if self.id == id {
            return Some(self);
        }
        self.children().iter().find_map(|c| c.find(id))
    }

    pub fn find_mut(&mut self, id: &str) -> Option<&mut Node> {
        if self.id == id {
            return Some(self);
        }
        self.children_mut()?.iter_mut().find_map(|c| c.find_mut(id))
    }

    pub fn find_float_mut(&mut self, id: &str) -> Option<&mut Float> {
        if let Some(i) = self.floating.iter().position(|f| f.id == id) {
            return self.floating.get_mut(i);
        }
        self.children_mut()?.iter_mut().find_map(|c| c.find_float_mut(id))
    }

    /// The ids from the root down to `id` (inclusive).
    pub fn path_to(&self, id: &str) -> Option<Vec<String>> {
        if self.id == id {
            return Some(vec![self.id.clone()]);
        }
        self.children().iter().find_map(|c| c.path_to(id)).map(|mut p| {
            p.insert(0, self.id.clone());
            p
        })
    }

    pub fn parent_of(&self, id: &str) -> Option<&Node> {
        let p = self.path_to(id)?;
        (p.len() >= 2).then(|| self.find(&p[p.len() - 2])).flatten()
    }

    /// The split slot occupied by this pane, shared with its sibling tabs.
    pub fn pane_slot_id(&self, pane_id: &str) -> Option<&str> {
        let pane = self.find(pane_id).filter(|n| n.is_pane())?;
        let slot = self
            .parent_of(pane_id)
            .filter(|n| matches!(n.kind, Kind::Stack { .. }))
            .unwrap_or(pane);
        Some(&slot.id)
    }

    pub fn activate_path(&mut self, target: &str) -> bool {
        let Some(path) = self.path_to(target) else {
            return false;
        };
        let mut node = self;
        for next in path.into_iter().skip(1) {
            if let Kind::Stack { active, .. } = &mut node.kind {
                *active = Some(next.clone());
            }
            let children = node.children_mut().unwrap();
            node = children.iter_mut().find(|n| n.id == next).unwrap();
        }
        true
    }

    /// Terminal blocks in tree order.
    pub fn terminals(&self) -> Vec<&Node> {
        self.walk().into_iter().filter(|n| n.terminal().is_some()).collect()
    }

    /// Pane blocks in tree order.
    pub fn panes(&self) -> Vec<&Node> {
        self.walk().into_iter().filter(|n| n.is_pane()).collect()
    }

    /// Visible blocks (hidden nodes and inactive stack children skipped).
    pub fn visible_blocks(&self) -> Vec<&Node> {
        if self.hidden {
            return vec![];
        }
        match &self.kind {
            Kind::Block { .. } => vec![self],
            Kind::Stack { children, active, .. } => match active_child(children, active.as_deref()) {
                Some(c) => c.visible_blocks(),
                None => vec![],
            },
            Kind::Row { children } | Kind::Column { children } => children.iter().flat_map(|c| c.visible_blocks()).collect(),
        }
    }

    pub fn visible_pane_count(&self) -> usize {
        self.visible_blocks()
            .into_iter()
            .filter(|n| n.is_pane())
            .count()
    }

    /// Hidden nodes with `edge_reveal` reachable under visible containers
    /// (inactive stack children and descendants of hidden nodes are skipped).
    pub fn hidden_edge_reveals(&self) -> Vec<HiddenEdgeReveal<'_>> {
        if self.hidden {
            return vec![];
        }
        let mut out = Vec::new();
        match &self.kind {
            Kind::Block { .. } => {}
            Kind::Stack { children, active, .. } => {
                if let Some(c) = active_child(children, active.as_deref()) {
                    out.extend(c.hidden_edge_reveals());
                }
            }
            Kind::Row { children } | Kind::Column { children } => {
                for c in children {
                    if c.hidden {
                        if c.edge_reveal.is_some() {
                            out.push(HiddenEdgeReveal { parent_id: &self.id, node: c });
                        }
                    } else {
                        out.extend(c.hidden_edge_reveals());
                    }
                }
            }
        }
        out
    }

    /// Removes the node `id`. A row/column left with one child is replaced by
    /// that child (which takes its slot's size); stacks are kept even empty.
    pub fn remove(&mut self, id: &str) -> Option<Node> {
        let removed = remove_inner(self, id)?;
        collapse(self);
        Some(removed)
    }

    pub fn remove_pane_node(&mut self, id: &str) -> (Option<Node>, Option<String>) {
        let Some(slot) = self.pane_slot_id(id).map(str::to_owned) else {
            return (None, None);
        };
        if self.id == id {
            let empty = Node::container(slot, Axis::Row, vec![]);
            return (Some(std::mem::replace(self, empty)), None);
        }
        let removed = remove_inner(self, id);
        let sibling = self
            .find(&slot)
            .and_then(Node::active_child)
            .map(|n| n.id.clone());
        self.collapse_pane_stacks();
        (removed, sibling)
    }

    /// Simplifies pane slots while preserving the tab's outer split container.
    pub fn collapse_pane_stacks(&mut self) {
        if let Some(children) = self.children_mut() {
            for child in children.iter_mut() {
                child.collapse_pane_stacks();
                if child.children().len() == 1 {
                    child.unwrap_only_child();
                }
            }
            children.retain(|n| n.content().is_some() || !n.children().is_empty());
        }
        if matches!(self.kind, Kind::Stack { .. }) && self.children().len() == 1 {
            self.unwrap_only_child();
        }
    }

    fn unwrap_only_child(&mut self) {
        let mut only = self.children_mut().unwrap().remove(0);
        only.size = self.size;
        *self = only;
    }

    /// Removes a composition slot without simplifying the authored layout.
    pub fn remove_slot(&mut self, id: &str) -> Option<Node> {
        let removed = remove_inner(self, id)?;
        if let Some(options) = &mut self.options {
            for node in removed.walk() {
                for entry in &mut options.0 {
                    entry.sets.remove_target(&node.id, &mut entry.raw);
                }
            }
        }
        Some(removed)
    }

    /// Puts `new` beside `target` along `axis` (after it). Reuses the parent
    /// if it already runs along that axis, else wraps the target.
    pub fn split(&mut self, target: &str, axis: Axis, mut new: Node, container_id: String) -> bool {
        if let Some(parent) = self.parent_of(target).map(|p| p.id.clone())
            && let Some(p) = self.find_mut(&parent)
            && p.axis() == Some(axis)
        {
            let c = p.children_mut().unwrap();
            let i = c.iter().position(|n| n.id == target).unwrap();
            c.insert(i + 1, new);
            for child in c.iter_mut() {
                if !matches!(child.size, Some(Size::Px { .. })) {
                    child.size = None;
                }
            }
            return true;
        }
        let Some(t) = self.find_mut(target) else { return false };
        let old = std::mem::replace(t, Node::new(container_id, Kind::Row { children: vec![] }));
        let mut old = old;
        let slot_size = old.size.take();
        if !matches!(new.size, Some(Size::Px { .. })) {
            new.size = None;
        }
        let mut wrapper = Node::container(t.id.clone(), axis, vec![old, new]);
        wrapper.size = slot_size;
        *t = wrapper;
        true
    }

    pub fn split_slot(
        &mut self,
        target: &str,
        axis: Axis,
        new: Node,
        container_id: String,
    ) -> bool {
        self.pane_slot_id(target)
            .map(str::to_owned)
            .is_some_and(|slot| self.split(&slot, axis, new, container_id))
    }

    /// Adds a pane to the target's slot and returns the stack's ID.
    pub fn add_pane_tab(
        &mut self,
        target: &str,
        mut new: Node,
        stack_id: String,
        focus: bool,
    ) -> Option<String> {
        if !new.is_pane() {
            return None;
        }
        let slot_id = self.pane_slot_id(target)?.to_owned();
        let slot = self.find_mut(&slot_id)?;
        new.size = None;
        let new_id = new.id.clone();
        if let Kind::Stack {
            children, active, ..
        } = &mut slot.kind
        {
            children.push(new);
            if focus {
                *active = Some(new_id);
            }
            return Some(slot_id);
        }
        let old_id = slot.id.clone();
        let size = slot.size.take();
        let wrapper = Node::new(
            stack_id,
            Kind::Stack {
                children: vec![],
                active: Some(if focus { new_id } else { old_id }),
                header: None,
            },
        );
        let old = std::mem::replace(slot, wrapper);
        slot.size = size;
        slot.children_mut().unwrap().extend([old, new]);
        Some(slot.id.clone())
    }

    /// Resets weighted children across every nested row/column to equal shares,
    /// leaving fixed `px` nodes untouched. Returns whether any node changed.
    pub fn equalize(&mut self) -> bool {
        let mut changed = false;
        let is_split = matches!(self.kind, Kind::Row { .. } | Kind::Column { .. });
        if let Some(children) = self.children_mut() {
            for child in children.iter_mut() {
                if is_split && matches!(child.size, Some(Size::Weight { .. })) {
                    child.size = None;
                    changed = true;
                }
                if child.equalize() {
                    changed = true;
                }
            }
        }
        changed
    }

    /// Makes `child` the visible child of `stack`.
    pub fn select(&mut self, stack: &str, child: &str) -> bool {
        if let Some(s) = self.find_mut(stack)
            && let Kind::Stack { children, active, .. } = &mut s.kind
            && children.iter().any(|c| c.id == child)
        {
            *active = Some(child.to_owned());
            return true;
        }
        false
    }

    /// The visible child of a stack.
    pub fn active_child(&self) -> Option<&Node> {
        match &self.kind {
            Kind::Stack { children, active, .. } => active_child(children, active.as_deref()),
            _ => None,
        }
    }

    /// Swaps two nodes' places in the tree (sizes stay with the places).
    pub fn swap(&mut self, a: &str, b: &str) -> bool {
        let (Some(na), Some(nb)) = (self.find(a).cloned(), self.find(b).cloned()) else { return false };
        if na.walk().iter().any(|n| n.id == b) || nb.walk().iter().any(|n| n.id == a) {
            return false;
        }
        let (sa, sb) = (na.size, nb.size);
        if let Some(x) = self.find_mut(a) {
            *x = Node { size: sa, ..nb.clone() };
            x.id = format!("\u{0}swap-{b}");
        }
        if let Some(y) = self.find_mut(b) {
            *y = Node { size: sb, ..na };
        }
        if let Some(x) = self.find_mut(&format!("\u{0}swap-{b}")) {
            x.id = b.to_owned();
        }
        true
    }
}

fn active_child<'a>(children: &'a [Node], active: Option<&str>) -> Option<&'a Node> {
    let visible = || children.iter().filter(|c| !c.hidden);
    active.and_then(|a| visible().find(|c| c.id == a)).or_else(|| visible().next())
}

fn remove_inner(node: &mut Node, id: &str) -> Option<Node> {
    let c = node.children_mut()?;
    if let Some(i) = c.iter().position(|n| n.id == id) {
        let removed = c.remove(i);
        if let Kind::Stack { children, active, .. } = &mut node.kind
            && active.as_deref() == Some(id)
        {
            // The neighbor that slides into its place (or the last one) becomes active.
            *active = children.get(i).or(children.last()).map(|n| n.id.clone());
        }
        return Some(removed);
    }
    c.iter_mut().find_map(|n| remove_inner(n, id))
}

fn collapse(node: &mut Node) {
    // A stack's children are tabs: they keep their identity even with one
    // pane or none (the owner decides when a tab closes).
    let in_stack = matches!(node.kind, Kind::Stack { .. });
    if let Some(c) = node.children_mut() {
        for n in c.iter_mut() {
            collapse(n);
        }
        if in_stack {
            return;
        }
        // Rows/columns emptied by removals vanish; ones left with one child give way to it.
        c.retain(|n| !(matches!(n.kind, Kind::Row { .. } | Kind::Column { .. }) && n.children().is_empty()));
        for n in c.iter_mut() {
            if matches!(n.kind, Kind::Row { .. } | Kind::Column { .. }) && n.children().len() == 1 {
                let size = n.size;
                let mut only = n.children_mut().unwrap().remove(0);
                only.size = size;
                *n = only;
            }
        }
    }
}

/// Where a floating block dropped with its center at `(x, y)` (relative to its
/// node, `w` × `h`) settles: the nearest edge, and the third along it.
pub fn snap(x: f32, y: f32, w: f32, h: f32) -> (Edge, Align) {
    let (x, y) = (x.clamp(0.0, w), y.clamp(0.0, h));
    // Distances as shares of the node, so wide windows don't favor top and bottom.
    let (fx, fy) = (x / w.max(1.0), y / h.max(1.0));
    let edge = [(Edge::Left, fx), (Edge::Right, 1.0 - fx), (Edge::Top, fy), (Edge::Bottom, 1.0 - fy)]
        .into_iter()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(e, _)| e)
        .unwrap_or_default();
    let along = if edge.vertical() { fy } else { fx };
    let align = if along < 1.0 / 3.0 {
        Align::Start
    } else if along > 2.0 / 3.0 {
        Align::End
    } else {
        Align::Center
    };
    (edge, align)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::pane;

    #[test]
    fn pane_tabs_wrap_then_append_without_losing_the_slot_size() {
        let mut root = Node::container("t", Axis::Row, vec![pane("p", "term-p")]);
        root.children_mut().unwrap()[0].size = Some(Size::Px { px: 240. });
        let mut q = pane("q", "term-q");
        q.size = Some(Size::Weight { weight: 0.5 });
        assert_eq!(root.pane_slot_id("p"), Some("p"));
        assert_eq!(root.pane_slot_id("t"), None);
        assert_eq!(
            root.add_pane_tab("t", q.clone(), "unused".into(), true),
            None
        );
        assert_eq!(
            root.add_pane_tab("p", q, "g1".into(), false).as_deref(),
            Some("g1")
        );
        assert_eq!(
            root.add_pane_tab("q", pane("r", "term-r"), "unused".into(), true)
                .as_deref(),
            Some("g1")
        );
        let group = root.find("g1").unwrap();
        let Kind::Stack {
            children,
            active,
            header: None,
        } = &group.kind
        else {
            panic!("expected a pane stack");
        };
        assert_eq!(group.size, Some(Size::Px { px: 240. }));
        assert!(children.iter().all(|n| n.size.is_none()));
        assert_eq!(
            children.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
            ["p", "q", "r"]
        );
        assert_eq!(active.as_deref(), Some("r"));
        assert_eq!(root.pane_slot_id("q"), Some("g1"));
        assert_eq!(root.visible_pane_count(), 1);

        let (removed, replacement) = root.remove_pane_node("q");
        assert_eq!(removed.unwrap().terminal(), Some("term-q"));
        assert_eq!(replacement.as_deref(), Some("r"));
        let (_, replacement) = root.remove_pane_node("r");
        assert_eq!(replacement.as_deref(), Some("p"));
        assert_eq!(root.children()[0].id, "p");
        assert_eq!(root.children()[0].size, Some(Size::Px { px: 240. }));
    }

    #[test]
    fn pane_tabs_activate_every_stack_on_the_path() {
        let inner = Node::new(
            "inner",
            Kind::Stack {
                children: vec![pane("p", "term-p"), pane("q", "term-q")],
                active: Some("p".into()),
                header: None,
            },
        );
        let mut root = Node::new(
            "outer",
            Kind::Stack {
                children: vec![pane("r", "term-r"), inner],
                active: Some("r".into()),
                header: None,
            },
        );
        let before = root.clone();
        assert!(!root.activate_path("missing"));
        assert_eq!(root, before);
        assert!(root.activate_path("q"));
        assert_eq!(root.active_child().unwrap().id, "inner");
        assert_eq!(root.visible_blocks()[0].id, "q");
    }

    #[test]
    fn pane_tabs_collapse_a_root_stack_and_can_remove_its_last_pane() {
        let mut root = pane("p", "term-p");
        assert!(
            root.add_pane_tab("p", pane("q", "term-q"), "g1".into(), true)
                .is_some()
        );
        assert_eq!(root.remove_pane_node("q").1.as_deref(), Some("p"));
        assert_eq!(root.terminal(), Some("term-p"));
        assert_eq!(root.remove_pane_node("p").0.unwrap().id, "p");
        assert_eq!(root.visible_pane_count(), 0);
    }

    #[test]
    fn pane_tabs_collapse_empty_containers_and_keep_the_outer_split_size() {
        let mut nested = Node::container(
            "col",
            Axis::Column,
            vec![
                Node::new(
                    "empty",
                    Kind::Stack {
                        children: vec![],
                        active: None,
                        header: None,
                    },
                ),
                Node::container("row", Axis::Row, vec![pane("p", "term-p")]),
            ],
        );
        nested.size = Some(Size::Weight { weight: 3. });
        let mut root = Node::container("t", Axis::Row, vec![nested, pane("q", "term-q")]);
        root.collapse_pane_stacks();
        assert_eq!(root.children()[0].id, "p");
        assert_eq!(root.children()[0].size, Some(Size::Weight { weight: 3. }));
        assert_eq!(root.children()[1].id, "q");
        assert_eq!(root.id, "t");
    }

    #[test]
    fn layout_options_resolve_only_matching_values() {
        let source = serde_json::json!({
            "type": "row", "children": [],
            "options": {
                "compact": {"kind":"switch", "label":"Compact labels", "default":false},
                "detail": {"kind":"choice", "label":"Details", "default":"short", "choices":[
                    {"value":"short","label":"Short"}, {"value":"full","label":"Full"}
                ]}
            }
        });
        let node: Node = serde_json::from_value(source.clone()).unwrap();
        assert_eq!(serde_json::to_value(&node).unwrap()["options"], source["options"]);
        assert_eq!(node.resolve_options(&serde_json::json!({"compact": true, "detail": "full", "unused": false})),
            serde_json::json!({"compact": true, "detail": "full"}));
        assert_eq!(node.resolve_options(&serde_json::json!({"compact": "true", "detail": "retired"})),
            serde_json::json!({"compact": false, "detail": "short"}));
        assert_eq!(Node::container("empty", Axis::Row, vec![]).resolve_options(&Value::Null), serde_json::json!({}));
    }

    #[test]
    fn known_options_keep_file_order_and_tolerate_new_fields() {
        let source = r#"{"type":"row","children":[],"options":{
            "zebra":{"kind":"switch","label":"Zebra","default":true,"future_field":42},
            "later":{"kind":"slider","whatever":true},
            "_two2":{"kind":"choice","label":"Two","default":"a","choices":[
                {"value":"a","label":"A","future_field":4},{"value":"b","label":"B"}
            ]}
        }}"#;
        let node: Node = serde_json::from_str(source).unwrap();
        assert_eq!(node.skipped_options().collect::<Vec<_>>(), [r#"option "later" skipped: unknown kind "slider""#]);
        assert_eq!(node.resolve_options(&Value::Null), serde_json::json!({"zebra":true, "_two2":"a"}));
        let raw = serde_json::to_value(&node).unwrap();
        let authored = raw["options"].as_object().unwrap().keys().map(String::as_str).collect::<Vec<_>>();
        assert_eq!(authored, ["zebra", "later", "_two2"]);
        assert_eq!(raw["options"]["zebra"]["future_field"], 42);
    }

    #[test]
    fn invalid_layout_options_reject_the_layout() {
        use serde_json::json;

        let switch = json!({"kind":"switch", "label":"Compact labels", "default":false});
        let choice = json!({"kind":"choice", "label":"Details", "default":"full", "choices":[
            {"value":"short","label":"Short"}, {"value":"full","label":"Full"}
        ]});
        for (field, value) in [
            ("kind", json!(false)),
            ("label", json!(" ")),
            ("default", json!(false)),
            ("default", json!("retired")),
            ("choices", json!([])),
            ("choices", json!([{"value":"full","label":"Full"}, {"value":"full","label":"Duplicate"}])),
        ] {
            let mut invalid = choice.clone();
            invalid[field] = value;
            let root = json!({"type":"row", "children":[], "options":{"valid":switch,"invalid":invalid}});
            let error = serde_json::from_value::<Node>(root).unwrap_err();
            assert!(error.to_string().contains("invalid"), "{error}");
        }
        for key in ["", "2", "2fast", "Mixed", "with-dash", "white space", "é"] {
            let invalid = json!({"type":"row", "children":[], "options":{(key):switch}});
            let error = serde_json::from_value::<Node>(invalid).unwrap_err().to_string();
            assert!(error.contains("must match ^[a-z_][a-z0-9_]*$"), "{error}");
        }
        let reserved = json!({"type":"row", "children":[], "options":{"__proto__":switch}});
        assert!(serde_json::from_value::<Node>(reserved).unwrap_err().to_string().contains("reserved"));
        let row = json!({"type":"row", "children":[{"type":"row", "children":[], "options":{"nested": switch}}]});
        assert!(serde_json::from_value::<Node>(row).unwrap_err().to_string().contains("root"));
    }

    #[test]
    fn floats_snap_to_the_nearest_edge_and_third() {
        assert_eq!(snap(10.0, 400.0, 1200.0, 800.0), (Edge::Left, Align::Center));
        assert_eq!(snap(1190.0, 20.0, 1200.0, 800.0), (Edge::Right, Align::Start));
        assert_eq!(snap(600.0, 5.0, 1200.0, 800.0), (Edge::Top, Align::Center));
        assert_eq!(snap(1000.0, 790.0, 1200.0, 800.0), (Edge::Bottom, Align::End));
        assert_eq!(snap(-50.0, 900.0, 1200.0, 800.0).1, Align::End);
    }

    #[test]
    fn floats_round_trip() {
        let json = r#"{ "id": "root", "type": "block", "content": {"agent": "focused"},
          "floating": [ { "id": "team", "content": {"mod": "team"}, "edge": "left" } ] }"#;
        let n: Node = serde_json::from_str(json).unwrap();
        assert_eq!(n.content(), Some(&Content::Agent { agent: "focused".into() }));
        assert_eq!((n.floating[0].edge, n.floating[0].align), (Edge::Left, Align::Center));
        let back: Node = serde_json::from_str(&serde_json::to_string(&n).unwrap()).unwrap();
        assert_eq!(back, n);
    }

    fn term(id: &str) -> Node {
        Node::block(id, Content::Terminal { terminal: format!("t-{id}") })
    }

    #[test]
    fn nodes_carry_looks_backgrounds_padding_and_shadows() {
        let json = r##"{ "id": "root", "type": "column", "theme": "ink", "font": "Berkeley Mono", "font_size": 13, "font_weight": 300, "font_weight_bold": 600,
          "terminal_opacity": 0.85, "padding": [16, 12], "shadow": "lg",
          "background": { "gradient": ["#123a6e", "#2a6db3"], "angle": 160 },
          "children": [ { "id": "a", "type": "block", "content": { "mod": "x" }, "background": "surface", "padding": 8 },
                        { "id": "b", "type": "block", "content": { "mod": "y" }, "background": { "image": "bg/sky.jpg" } } ] }"##;
        let n: Node = serde_json::from_str(json).unwrap();
        assert_eq!((n.look.theme.as_ref().map(|t| t.pick(true)), n.look.font_size, n.look.terminal_opacity), (Some("ink"), Some(13.0), Some(0.85)));
        assert_eq!((n.look.font_weight, n.look.font_weight_bold), (Some(300), Some(600)));
        assert_eq!(n.padding.map(Padding::axes), Some((16.0, 12.0)));
        assert!(matches!(n.background, Some(Background::Gradient { angle, .. }) if angle == 160.0));
        assert_eq!(n.find("a").unwrap().background, Some(Background::Color("surface".into())));
        assert!(matches!(&n.find("b").unwrap().background, Some(Background::Image { fit: Fit::Cover, .. })));
        let back: Node = serde_json::from_str(&serde_json::to_string(&n).unwrap()).unwrap();
        assert_eq!(back, n);
    }

    #[test]
    fn layout_container_corners_round_trip() {
        let json = serde_json::json!({
            "id": "outer",
            "type": "row",
            "corners": { "radii": [11., 0., 5.25, 8.], "outside": "chrome" },
            "children": []
        });
        let node: Node = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(serde_json::to_value(node).unwrap(), json);

        let mut invalid = json;
        invalid["corners"]["radii"][0] = serde_json::json!(-1);
        assert!(serde_json::from_value::<Node>(invalid).is_err());
        let block = serde_json::json!({
            "type": "block", "content": { "mod": "example" },
            "corners": { "radii": [11, 11, 11, 11], "outside": "chrome" }
        });
        let error = serde_json::from_value::<Node>(block).unwrap_err();
        assert!(error.to_string().contains("corners require a row, column or stack"));
        assert!(serde_json::to_value(Node::new("outer", Kind::Row { children: vec![] })).unwrap().get("corners").is_none());
    }

    #[test]
    fn pane_frame_tint_and_split_hud_are_optional() {
        for source in [
            serde_json::json!({ "background": "surface" }),
            serde_json::json!({
                "background": "surface",
                "unfocused_background": "#182132",
                "split_hud": true
            }),
        ] {
            let frame: PaneFrame = serde_json::from_value(source.clone()).unwrap();
            assert_eq!(serde_json::to_value(frame).unwrap(), source);
        }
    }

    #[test]
    fn pane_frame_divider_round_trips_and_is_optional() {
        let source = serde_json::json!({
            "divider": {
                "width": 1.0,
                "color": "#00000000",
                "hover": "focus_ring",
                "active": "focus_ring"
            }
        });
        let frame: PaneFrame = serde_json::from_value(source.clone()).unwrap();
        assert_eq!(serde_json::to_value(frame).unwrap(), source);
        assert!(serde_json::to_value(PaneFrame::default()).unwrap().get("divider").is_none());
    }

    #[test]
    fn pane_header_reveal_controls_overlay_placement() {
        for (reveal, hover, focus) in [
            (None, false, false),
            (Some("hover"), true, false),
            (Some("focus"), false, true),
            (Some("focused"), false, true),
        ] {
            let header: Header =
                serde_json::from_value(serde_json::json!({ "content": "tabs", "reveal": reveal }))
                    .unwrap();
            assert_eq!(header.hover(), hover);
            assert_eq!(header.focus(), focus);
            assert_eq!(header.overlay(), hover || focus);
        }
    }

    #[test]
    fn tab_blocks_say_how_their_panes_are_framed() {
        let json = r#"{ "id": "main", "type": "block", "content": { "tab": "active",
          "pane": { "header": { "content": { "mod": "pane" }, "height": 28, "reveal": "hover", "position": "bottom" },
                    "radius": 10, "gap": 8, "lone": true, "border": { "width": 1, "color": "border" }, "veil": 0.4 } } }"#;
        let n: Node = serde_json::from_str(json).unwrap();
        let Some(Content::Context { pane: Some(f), .. }) = n.content() else { panic!("no frame") };
        let h = f.header.as_ref().unwrap();
        assert!(h.hover() && h.bottom() && f.lone);
        assert_eq!((f.radius, f.gap, h.height), (Some(10.0), Some(8.0), Some(28.0)));
        assert_eq!(f.veil, Some(0.4));
        let back: Node = serde_json::from_str(&serde_json::to_string(&n).unwrap()).unwrap();
        assert_eq!(back, n);
    }

    #[test]
    fn layout_pane_corners_round_trip() {
        let source = serde_json::json!({
            "type": "block", "background": "chrome",
            "content": {"tab": "active", "pane": {
                "gap": 6.0, "corners": {"radii": [11., 8., 0., 4.25], "outside": "chrome"}
            }}
        });
        let layout: Node = serde_json::from_value(source.clone()).unwrap();
        let serialized = serde_json::to_value(&layout).unwrap();
        assert_eq!(serialized["content"]["pane"], source["content"]["pane"]);
        let mut invalid = source;
        invalid["content"]["pane"]["corners"]["radii"][1] = serde_json::json!(-1);
        assert!(serde_json::from_value::<Node>(invalid).is_err());
        assert!(serde_json::to_value(PaneFrame::default()).unwrap().get("corners").is_none());
    }

    #[test]
    fn documents_parse_with_types_sizes_and_looks() {
        let json = r#"{ "id": "root", "type": "row", "divider": {"width": 1, "color": "border"}, "window_blur": true,
          "children": [
            { "id": "sidebar", "type": "column", "size": {"px": 260},
              "children": [ { "id": "spaces", "type": "block", "content": {"mod": "spaces"} },
                            { "id": "agents", "type": "block", "content": {"mod": "agents"} } ] },
            { "id": "main", "type": "block", "content": {"tab": "active"} } ] }"#;
        let n: Node = serde_json::from_str(json).unwrap();
        assert_eq!(n.find("sidebar").unwrap().size, Some(Size::Px { px: 260.0 }));
        assert!(n.window_blur && !n.find("sidebar").unwrap().window_blur);
        assert_eq!(n.find("main").unwrap().content(), Some(&Content::Context { tab: "active".into(), pane: None }));
        let back: Node = serde_json::from_str(&serde_json::to_string(&n).unwrap()).unwrap();
        assert_eq!(back, n);
    }

    #[test]
    fn dividers_take_hover_and_active_colors_only_when_given() {
        let plain: Divider = serde_json::from_str(r#"{"width": 1, "color": "border"}"#).unwrap();
        assert_eq!((plain.hover.as_deref(), plain.active.as_deref()), (None, None));
        assert_eq!(serde_json::to_value(&plain).unwrap(), serde_json::json!({"width": 1.0, "color": "border"}));
        for (hovered, dragging) in [(false, false), (true, false), (false, true), (true, true)] {
            assert_eq!(plain.color_for(hovered, dragging), "border");
        }
        let lit: Divider = serde_json::from_str(r##"{"color": "#00000000", "hover": "accent", "active": "#3b82f6"}"##).unwrap();
        assert_eq!(lit.width, 1.0);
        assert_eq!(lit.color_for(false, false), "#00000000");
        assert_eq!(lit.color_for(true, false), "accent");
        assert_eq!(lit.color_for(false, true), "#3b82f6");
        assert_eq!(lit.color_for(true, true), "#3b82f6");
        let hover_only = Divider { active: None, ..lit.clone() };
        assert_eq!(hover_only.color_for(false, true), "accent");
        let back: Divider = serde_json::from_str(&serde_json::to_string(&lit).unwrap()).unwrap();
        assert_eq!(back, lit);
    }

    #[test]
    fn splits_reuse_a_same_axis_parent_and_wrap_otherwise() {
        let mut n = Node::new("tab", Kind::Stack { children: vec![term("a")], active: None, header: None });
        assert!(n.split("a", Axis::Row, term("b"), "r1".into()));
        assert_eq!(n.find("r1").map(|r| r.children().len()), Some(2));
        assert!(n.split("b", Axis::Row, term("c"), "unused".into()));
        assert_eq!(n.find("r1").map(|r| r.children().len()), Some(3));
        assert!(n.split("c", Axis::Column, term("d"), "c1".into()));
        assert_eq!(n.find("c1").map(|c| c.children().iter().map(|x| x.id.clone()).collect::<Vec<_>>()), Some(vec!["c".into(), "d".into()]));
        assert_eq!(n.terminals().iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["a", "b", "c", "d"]);
    }

    #[test]
    fn same_axis_splits_equalize_flexible_siblings_and_keep_fixed_px() {
        let mut col = Node::container("tab", Axis::Column, vec![term("a")]);
        for (target, next) in [("a", "b"), ("b", "c"), ("c", "d"), ("d", "e")] {
            assert!(col.split(target, Axis::Column, term(next), "unused".into()));
        }
        assert_eq!(
            col.children().iter().map(|c| (c.id.as_str(), c.size)).collect::<Vec<_>>(),
            vec![("a", None), ("b", None), ("c", None), ("d", None), ("e", None)],
        );

        let mut a = term("a");
        a.size = Some(Size::Weight { weight: 0.7 });
        let mut b = term("b");
        b.size = Some(Size::Weight { weight: 0.3 });
        let mut side = term("side");
        side.size = Some(Size::Px { px: 200.0 });
        let mut row = Node::container("tab", Axis::Row, vec![a, b, side]);
        assert!(row.split("b", Axis::Row, term("c"), "unused".into()));
        assert_eq!(row.find("a").unwrap().size, None);
        assert_eq!(row.find("b").unwrap().size, None);
        assert_eq!(row.find("c").unwrap().size, None);
        assert_eq!(row.find("side").unwrap().size, Some(Size::Px { px: 200.0 }));

        // Cross-axis wrap preserves the slot's size on the wrapper and keeps inner panes equal.
        row.find_mut("c").unwrap().size = Some(Size::Weight { weight: 0.4 });
        assert!(row.split("c", Axis::Column, term("d"), "c1".into()));
        assert_eq!(row.find("c1").unwrap().size, Some(Size::Weight { weight: 0.4 }));
        assert_eq!(row.find("c").unwrap().size, None);
        assert_eq!(row.find("d").unwrap().size, None);
    }

    #[test]
    fn closing_a_split_keeps_remaining_weights_proportional() {
        let w = |n: &Node, id: &str| match n.find(id).and_then(|x| x.size) {
            Some(Size::Weight { weight }) => weight,
            _ => 1.0,
        };
        let mut equal = Node::container("tab", Axis::Column, vec![term("a"), term("b"), term("c")]);
        equal.remove("c");
        assert_eq!(equal.find("a").unwrap().size, None);
        assert_eq!(equal.find("b").unwrap().size, None);

        let mut a = term("a");
        a.size = Some(Size::Weight { weight: 0.7 });
        let mut b = term("b");
        b.size = Some(Size::Weight { weight: 0.3 });
        let mut c = term("c");
        c.size = Some(Size::Weight { weight: 0.5 });
        let mut manual = Node::container("tab", Axis::Row, vec![a, b, c]);
        manual.remove("c");
        assert_eq!((w(&manual, "a"), w(&manual, "b")), (0.7, 0.3));

        let mut d = term("d");
        d.size = Some(Size::Weight { weight: 0.5 });
        let mut first_removed = Node::container("tab", Axis::Row, vec![
            Node { size: Some(Size::Weight { weight: 0.7 }), ..term("a") },
            Node { size: Some(Size::Weight { weight: 0.3 }), ..term("b") },
            d,
        ]);
        first_removed.remove("a");
        assert_eq!((w(&first_removed, "b"), w(&first_removed, "d")), (0.3, 0.5));
    }

    #[test]
    fn equalize_resets_nested_split_weights_and_keeps_fixed_px() {
        let mut left = term("left");
        left.size = Some(Size::Weight { weight: 0.7 });
        let mut top = term("top");
        top.size = Some(Size::Weight { weight: 0.6 });
        let mut bottom = term("bottom");
        bottom.size = Some(Size::Weight { weight: 0.4 });
        let mut fixed = term("fixed");
        fixed.size = Some(Size::Px { px: 180.0 });
        let mut right = Node::container("right", Axis::Column, vec![top, bottom, fixed]);
        right.size = Some(Size::Weight { weight: 0.3 });
        let mut root = Node::container("tab", Axis::Row, vec![left, right]);

        assert!(root.equalize());
        assert_eq!(root.find("left").unwrap().size, None);
        assert_eq!(root.find("right").unwrap().size, None);
        assert_eq!(root.find("top").unwrap().size, None);
        assert_eq!(root.find("bottom").unwrap().size, None);
        assert_eq!(root.find("fixed").unwrap().size, Some(Size::Px { px: 180.0 }));
        assert!(!root.equalize());
    }

    #[test]
    fn removing_collapses_single_children_but_keeps_stacks_and_the_root() {
        let tab = Node::new("t1", Kind::Row { children: vec![term("a"), term("b")] });
        let mut n = Node::new("tabs", Kind::Stack { children: vec![tab, term("solo")], active: Some("solo".into()), header: None });
        n.remove("b");
        // A stack's child keeps its identity even when one pane is left.
        assert_eq!(n.children()[0].id, "t1");
        assert_eq!(n.children()[0].children().len(), 1);
        n.remove("solo");
        assert_eq!(n.active_child().map(|c| c.id.as_str()), Some("t1"));
        // Inside it, a split left with one pane gives way to it.
        n.split("a", Axis::Column, term("c"), "c1".into());
        n.remove("c");
        assert_eq!(n.find("t1").unwrap().children()[0].id, "a");
        n.remove("t1");
        assert!(matches!(n.kind, Kind::Stack { ref children, .. } if children.is_empty()));
        // The root container itself never gives way (a tab's arrangement keeps its id).
        let mut root = Node::container("ctx", Axis::Row, vec![term("x"), term("y")]);
        root.remove("y");
        assert_eq!((root.id.as_str(), root.children().len()), ("ctx", 1));
    }

    #[test]
    fn removing_a_composition_slot_keeps_authored_containers() {
        let mut panel = Node::container("panel", Axis::Column, vec![term("panel-body")]);
        panel.hidden = true;
        panel.size = Some(Size::Px { px: 368.0 });
        let mut root = Node::container("work-body", Axis::Row, vec![term("coordinator"), term("main"), panel.clone()]);
        assert!(root.remove_slot("coordinator").is_some());
        assert!(root.find("coordinator").is_none());
        assert_eq!(root.find("panel"), Some(&panel));
        assert!(root.remove_slot("missing").is_none());
    }

    #[test]
    fn stacks_select_and_hidden_children_fall_back() {
        let mut n = Node::new("s", Kind::Stack { children: vec![term("a"), term("b")], active: None, header: None });
        assert!(n.select("s", "b"));
        assert_eq!(n.visible_blocks().iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["b"]);
        n.find_mut("b").unwrap().hidden = true;
        assert_eq!(n.active_child().map(|c| c.id.as_str()), Some("a"));
    }

    #[test]
    fn swapping_keeps_sizes_with_places() {
        let mut n = Node::container("r", Axis::Row, vec![term("a"), term("b"), term("c")]);
        n.find_mut("a").unwrap().size = Some(Size::Px { px: 100.0 });
        assert!(n.swap("a", "c"));
        let ids: Vec<_> = n.children().iter().map(|c| c.id.clone()).collect();
        assert_eq!(ids, ["c", "b", "a"]);
        assert_eq!(n.children()[0].size, Some(Size::Px { px: 100.0 }));
    }

    #[test]
    fn hidden_edge_reveals_finds_flat_and_nested_hidden_columns() {
        let reveal = |edge: Edge, cmd: &str| {
            Some(EdgeReveal { edge, command: cmd.into(), width: Some(6.0) })
        };
        let mut flat_right = Node::container("col-right", Axis::Column, vec![term("r")]);
        flat_right.hidden = true;
        flat_right.edge_reveal = reveal(Edge::Right, "expand-right");
        let flat_root = Node::container("root", Axis::Row, vec![term("main"), flat_right]);
        assert_eq!(
            flat_root.hidden_edge_reveals().iter().map(|r| (r.parent_id, r.node.id.as_str())).collect::<Vec<_>>(),
            vec![("root", "col-right")],
        );

        let mut left = Node::container("col-left", Axis::Column, vec![term("l")]);
        left.hidden = true;
        left.edge_reveal = reveal(Edge::Left, "expand-left");
        let mut right = Node::container("col-right", Axis::Column, vec![term("r")]);
        right.hidden = true;
        right.edge_reveal = reveal(Edge::Right, "expand-right");
        let body = Node::container("workbench-body", Axis::Row, vec![left, term("col-main"), right]);
        let nested_root = Node::container("root", Axis::Column, vec![body, term("statusbar")]);
        assert_eq!(
            nested_root.hidden_edge_reveals().iter().map(|r| (r.parent_id, r.node.id.as_str())).collect::<Vec<_>>(),
            vec![("workbench-body", "col-left"), ("workbench-body", "col-right")],
        );

        let mut hidden_body = nested_root.find("workbench-body").unwrap().clone();
        hidden_body.hidden = true;
        let hidden_parent_root = Node::container("root", Axis::Column, vec![hidden_body, term("statusbar")]);
        assert!(hidden_parent_root.hidden_edge_reveals().is_empty());

        let mut active_hidden = term("active-col");
        active_hidden.hidden = true;
        active_hidden.edge_reveal = reveal(Edge::Left, "expand-active");
        let mut inactive_hidden = term("inactive-col");
        inactive_hidden.hidden = true;
        inactive_hidden.edge_reveal = reveal(Edge::Right, "expand-inactive");
        let inactive_page = Node::container("inactive-page", Axis::Row, vec![inactive_hidden]);
        let active_page = Node::container("active-page", Axis::Row, vec![term("shown"), active_hidden]);
        let stack_active = Node::new(
            "stack",
            Kind::Stack {
                children: vec![active_page, inactive_page],
                active: Some("active-page".into()),
                header: None,
            },
        );
        assert_eq!(
            stack_active.hidden_edge_reveals().iter().map(|r| (r.parent_id, r.node.id.as_str())).collect::<Vec<_>>(),
            vec![("active-page", "active-col")],
        );
    }

    #[test]
    fn safe_left_and_pinned_float_round_trip() {
        let safe = SafeLeft { px: 45.0, macos: Some(113.0) };
        let json = serde_json::to_string(&safe).unwrap();
        let back: SafeLeft = serde_json::from_str(&json).unwrap();
        assert_eq!(back, safe);
        assert_eq!(back.clearance(false), 45.0);
        assert_eq!(back.clearance(true), 113.0);
        assert_eq!((SafeLeft { px: 45.0, macos: None }).clearance(true), 45.0);
        assert_eq!((SafeLeft { px: -5.0, macos: Some(f32::NAN) }).clearance(true), 0.0);

        let root_with_safe_right: Node = serde_json::from_value(serde_json::json!({
            "id": "root",
            "type": "row",
            "safe_right": { "px": 44.0, "macos": 52.0 },
            "children": []
        }))
        .unwrap();
        let safe_right = root_with_safe_right.safe_right.expect("safe_right parsed");
        assert_eq!(safe_right, SafeRight { px: 44.0, macos: Some(52.0) });
        assert_eq!(safe_right.clearance(false), 44.0);
        assert_eq!(safe_right.clearance(true), 52.0);
        let round_root: Node =
            serde_json::from_value(serde_json::to_value(&root_with_safe_right).unwrap()).unwrap();
        assert_eq!(round_root.safe_right, Some(safe_right));

        let fallback: SafeRight =
            serde_json::from_value(serde_json::json!({ "px": 36.0 })).unwrap();
        assert_eq!(fallback.clearance(false), 36.0);
        assert_eq!(fallback.clearance(true), 36.0);
        assert!(serde_json::to_value(fallback).unwrap().get("macos").is_none());

        for bad in [
            SafeRight { px: 0.0, macos: None },
            SafeRight { px: -12.0, macos: None },
            SafeRight { px: f32::NAN, macos: Some(f32::INFINITY) },
            SafeRight { px: 44.0, macos: Some(-1.0) },
        ] {
            assert_eq!(bad.clearance(true), 0.0, "clamps invalid macos clearance: {bad:?}");
        }
        assert_eq!((SafeRight { px: 0.0, macos: Some(44.0) }).clearance(false), 0.0);
        assert_eq!((SafeRight { px: f32::NEG_INFINITY, macos: Some(44.0) }).clearance(false), 0.0);

        let plain_root = Node::container("root", Axis::Row, vec![]);
        assert_eq!(plain_root.safe_right, None);
        assert!(serde_json::to_value(&plain_root).unwrap().get("safe_right").is_none());

        let float: Float = serde_json::from_value(serde_json::json!({
            "id": "toggle",
            "at": [13.0, 10.0],
            "at_macos": [81.0, 10.0],
            "content": { "mod": "workbench-sidebar", "props": { "windowToggle": true } }
        }))
        .unwrap();
        assert!(float.is_pinned());
        assert_eq!(float.pinned_at(false), Some(PinnedAt::Left([13.0, 10.0])));
        assert_eq!(float.pinned_at(true), Some(PinnedAt::Left([81.0, 10.0])));
        let round: Float = serde_json::from_value(serde_json::to_value(&float).unwrap()).unwrap();
        assert_eq!(round, float);
        let raw = serde_json::to_value(&float).unwrap();
        assert!(raw.get("at_right").is_none());
        assert!(raw.get("at_right_macos").is_none());

        let right_float: Float = serde_json::from_value(serde_json::json!({
            "id": "right-toggle",
            "at_right": [12.0, 6.0],
            "at_right_macos": [18.0, 8.0],
            "content": { "mod": "workbench-right", "props": { "windowToggle": true } }
        }))
        .unwrap();
        assert!(right_float.is_pinned());
        assert_eq!(right_float.pinned_at(false), Some(PinnedAt::Right([12.0, 6.0])));
        assert_eq!(right_float.pinned_at(true), Some(PinnedAt::Right([18.0, 8.0])));
        let right_round: Float = serde_json::from_value(serde_json::to_value(&right_float).unwrap()).unwrap();
        assert_eq!(right_round, right_float);

        let right_fallback: Float = serde_json::from_value(serde_json::json!({
            "id": "right-fallback",
            "at_right": [14.0, 9.0],
            "content": { "mod": "workbench-right" }
        }))
        .unwrap();
        assert!(right_fallback.is_pinned());
        assert_eq!(right_fallback.pinned_at(false), Some(PinnedAt::Right([14.0, 9.0])));
        assert_eq!(right_fallback.pinned_at(true), Some(PinnedAt::Right([14.0, 9.0])));

        let right_macos_only: Float = serde_json::from_value(serde_json::json!({
            "id": "right-macos-only",
            "at_right_macos": [20.0, 10.0],
            "content": { "mod": "workbench-right" }
        }))
        .unwrap();
        assert!(right_macos_only.is_pinned());
        assert!(!right_macos_only.is_pinned_on(false));
        assert!(right_macos_only.is_pinned_on(true));
        assert_eq!(right_macos_only.pinned_at(false), None);
        assert_eq!(right_macos_only.pinned_at(true), Some(PinnedAt::Right([20.0, 10.0])));

        let both_anchors: Float = serde_json::from_value(serde_json::json!({
            "id": "both",
            "at": [13.0, 10.0],
            "at_right": [12.0, 6.0],
            "at_right_macos": [18.0, 8.0],
            "content": { "mod": "toggle" }
        }))
        .unwrap();
        assert!(both_anchors.is_pinned());
        assert_eq!(both_anchors.pinned_at(false), Some(PinnedAt::Left([13.0, 10.0])));
        assert_eq!(both_anchors.pinned_at(true), Some(PinnedAt::Left([13.0, 10.0])));

        let macos_left_nonmacos_right: Float = serde_json::from_value(serde_json::json!({
            "id": "mixed",
            "at_macos": [81.0, 10.0],
            "at_right": [12.0, 6.0],
            "content": { "mod": "toggle" }
        }))
        .unwrap();
        assert!(macos_left_nonmacos_right.is_pinned());
        assert_eq!(macos_left_nonmacos_right.pinned_at(false), Some(PinnedAt::Right([12.0, 6.0])));
        assert_eq!(macos_left_nonmacos_right.pinned_at(true), Some(PinnedAt::Left([81.0, 10.0])));

        let edge_float: Float = serde_json::from_value(serde_json::json!({
            "id": "dock",
            "edge": "right",
            "align": "center",
            "content": { "mod": "menu" }
        }))
        .unwrap();
        assert!(!edge_float.is_pinned());
        assert_eq!(edge_float.pinned_at(false), None);
        assert_eq!(edge_float.pinned_at(true), None);
        let edge_raw = serde_json::to_value(&edge_float).unwrap();
        assert!(edge_raw.get("at").is_none());
        assert!(edge_raw.get("at_macos").is_none());
        assert!(edge_raw.get("at_right").is_none());
        assert!(edge_raw.get("at_right_macos").is_none());
    }
}
