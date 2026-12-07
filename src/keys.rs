//! ~/.config/herdr-app/keys.json: string or object actions, reloaded live.
//!
//! ```json
//! {
//!   "global":   { "ctrl-shift-t": "tab.new", "ctrl-1": "tab.select:1" },
//!   "terminal": { "ctrl-left": "send:\u001bb", "ctrl-shift-t": "terminal" },
//!   "layout:terminals": { "ctrl-]": "space.next" },
//!   "mod:editor": { "ctrl-s": "editor.save" }
//! }
//! ```
//!
//! An action is a command (`pane.split:right`: the value fills its first
//! argument), an object (`{"command":"layout.resize","args":{"id":"sidebar","px":240}}`),
//! `send:<text>` (types into the focused terminal),
//! `<mod>.<command>` (delivered to that mod's `nextCommand()`), or `terminal`
//! (the program gets the key: the binding is switched off where this section
//! applies).

use gpui::{App, KeyBinding, KeyBindingContextPredicate, NoAction, OperatingSystem};
use herdr_shell::action::ShellAction;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::rc::Rc;

/// The reserved shortcut that restores the default layout and keys.
pub const ESCAPE_HATCH: &str = "ctrl-alt-shift-escape";

/// Outcome of inspecting a live keystroke while Settings shortcut recording is active.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapturedKeystroke {
    /// Standalone modifier or unparseable key: ignore and stay in capture mode.
    Ignore,
    /// Bare Escape: cancel capture mode without closing Settings.
    Cancel,
    /// Reserved `ctrl-alt-shift-escape`: exit capture and let `app.reset` run.
    EscapeHatch,
    /// Valid shortcut normalized for `keys.json` and compatible with `Keystroke::parse_with_os`.
    Captured(String),
}

pub fn is_escape_hatch(keystroke: &gpui::Keystroke) -> bool {
    keystroke.modifiers.control
        && keystroke.modifiers.alt
        && keystroke.modifiers.shift
        && !keystroke.modifiers.platform
        && !keystroke.modifiers.function
        && keystroke.key.eq_ignore_ascii_case("escape")
}

pub fn classify_captured_keystroke(
    keystroke: &gpui::Keystroke,
    os: gpui::OperatingSystem,
) -> CapturedKeystroke {
    if keystroke.key.is_empty()
        || keystroke.key.chars().any(char::is_whitespace)
        || keystroke.is_modifier_key()
    {
        return CapturedKeystroke::Ignore;
    }
    if is_escape_hatch(keystroke) {
        return CapturedKeystroke::EscapeHatch;
    }
    if keystroke.key.eq_ignore_ascii_case("escape")
        && keystroke.modifiers == gpui::Modifiers::none()
    {
        return CapturedKeystroke::Cancel;
    }
    let raw = keystroke.unparse(os);
    if raw.chars().any(char::is_whitespace) {
        return CapturedKeystroke::Ignore;
    }
    match gpui::Keystroke::parse_with_os(&raw, os) {
        Ok(parsed) if !parsed.is_modifier_key() => {
            if is_escape_hatch(&parsed) {
                CapturedKeystroke::EscapeHatch
            } else {
                CapturedKeystroke::Captured(parsed.unparse(os))
            }
        }
        _ => CapturedKeystroke::Ignore,
    }
}

/// The shipped keys: prefix-free; plain ctrl+letter always stays with the
/// program. Herdr uses ctrl+shift (defaults/keys.json), or cmd on macOS
/// (defaults/keys.macos.json, with Mac terminal editing keys).
#[cfg(not(target_os = "macos"))]
pub const DEFAULTS: &str = include_str!("../defaults/keys.json");
#[cfg(target_os = "macos")]
pub const DEFAULTS: &str = include_str!("../defaults/keys.macos.json");

// Exact originals from release tags, deduplicated across v0.1.4–v0.1.20.
// Keep these when defaults change: only untouched shipped files may migrate.
#[cfg(any(not(target_os = "macos"), test))]
const SHIPPED_KEYS: &[&str] = &[
    include_str!("keys/shipped/v0.1.4-keys.json"),
    include_str!("keys/shipped/v0.1.5-keys.json"),
    include_str!("keys/shipped/v0.1.12-keys.json"),
    include_str!("keys/shipped/v0.1.20-keys.json"),
];
#[cfg(any(target_os = "macos", test))]
const SHIPPED_MACOS_KEYS: &[&str] = &[
    include_str!("keys/shipped/v0.1.4-keys.macos.json"),
    include_str!("keys/shipped/v0.1.5-keys.macos.json"),
    include_str!("keys/shipped/v0.1.15-keys.macos.json"),
    include_str!("keys/shipped/v0.1.20-keys.macos.json"),
    include_str!("keys/shipped/v0.1.20-cmd-k-keys.macos.json"),
];

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(untagged)]
enum Binding {
    String(String),
    Object(serde_json::Map<String, serde_json::Value>),
}

impl Binding {
    fn resolve(&mut self) {
        match self {
            Self::String(action) => *action = current(action),
            Self::Object(value) => {
                if let Some(Value::String(command)) = value.get_mut("command") {
                    *command = current(command);
                }
            }
        }
    }
}

type Sections = BTreeMap<String, BTreeMap<String, Binding>>;

/// Kept separate from string actions so colon payloads always stay literal.
#[derive(Clone, PartialEq, gpui::Action, serde::Deserialize)]
#[action(no_json)]
pub struct CommandBinding {
    pub value: serde_json::Map<String, serde_json::Value>,
}

impl CommandBinding {
    pub fn command(&self) -> Result<(String, serde_json::Value), String> {
        use serde_json::{Value, json};
        if let Some(key) = self.value.keys().find(|k| !matches!(k.as_str(), "command" | "args")) {
            return Err(format!("unknown key binding field {key:?}; use command and args"));
        }
        let name = self.value.get("command").and_then(Value::as_str)
            .ok_or("key binding command must be a string")?;
        let name = current(name);
        let command = crate::commands::find(&name).ok_or_else(|| format!("unknown key binding command {name:?}"))?;
        if command.control_only {
            return Err(format!("{name}: control-only command cannot be bound to a key"));
        }
        let args = self.value.get("args").cloned().unwrap_or_else(|| json!({}));
        if !args.is_object() {
            return Err(format!("{name}: key binding args must be an object"));
        }
        crate::commands::validate_args(command, &args)?;
        Ok((name, args))
    }
}

fn defaults() -> Sections {
    serde_json::from_str(DEFAULTS).expect("defaults/keys.json is valid")
}

/// Every binding as `(section, keys, action)`, for the keybind help.
pub fn listing() -> Vec<(String, String, String)> {
    let text = std::fs::read_to_string(path()).unwrap_or_default();
    let sections: Sections = serde_json::from_str(&text).unwrap_or_else(|_| defaults());
    let mut out = Vec::new();
    for (s, keys) in sections {
        for (k, a) in keys {
            match a {
                Binding::String(a) => {
                    let a = current(&a);
                    if !gone_mod(&a) {
                        out.push((s.clone(), k, a));
                    }
                }
                Binding::Object(a) => out.push((s.clone(), k, serde_json::Value::Object(a).to_string())),
            }
        }
    }
    out.push(("global".into(), ESCAPE_HATCH.into(), "app.reset".into()));
    out
}

/// Display a binding using the native platform's modifier labels.
pub fn shortcut_label(binding: &str) -> String {
    let os = if cfg!(target_os = "macos") {
        OperatingSystem::Mac
    } else if cfg!(target_os = "windows") {
        OperatingSystem::Windows
    } else {
        OperatingSystem::Linux
    };
    parse_chord(binding, Box::new(NoAction), None, os)
        .map_or_else(|_| binding.to_owned(), |chord| chord.label)
}

struct ParsedChord {
    binding: KeyBinding,
    normalized: String,
    label: String,
}

const EMPTY_CHORD: &str = "key shortcut cannot be empty";

fn parse_chord(
    keys: &str,
    action: Box<dyn gpui::Action>,
    predicate: Option<Rc<KeyBindingContextPredicate>>,
    os: OperatingSystem,
) -> Result<ParsedChord, String> {
    let binding = KeyBinding::load_with_dummy_mapper(keys, action, predicate, false, None, os)
        .map_err(|error| error.to_string())?;
    let parsed = binding.keystrokes();
    let normalized = parsed
        .iter()
        .map(|stroke| {
            let stroke = stroke.inner();
            let modifiers = stroke.modifiers;
            [
                modifiers.control.then_some("ctrl"),
                modifiers.alt.then_some("alt"),
                modifiers.shift.then_some("shift"),
                modifiers.platform.then_some("platform"),
                modifiers.function.then_some("fn"),
                Some(stroke.key.as_str()),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("-")
        })
        .collect::<Vec<_>>()
        .join(" ");
    let mac = os == OperatingSystem::Mac;
    let [ctrl, alt, shift, platform, function] = if mac {
        ["⌃", "⌥", "⇧", "⌘", "Fn"]
    } else {
        ["Ctrl", "Alt", "⇧", "Super", "Fn"]
    };
    let separator = if mac { "" } else { " " };
    let label = parsed
        .iter()
        .map(|stroke| {
            let stroke = stroke.inner();
            let modifiers = stroke.modifiers;
            let key: String = match stroke.key.as_str() {
                "control" => ctrl.into(),
                "alt" => alt.into(),
                "shift" => shift.into(),
                "platform" => platform.into(),
                "function" => function.into(),
                "escape" => "Esc".into(),
                "pageup" => "Page Up".into(),
                "pagedown" => "Page Down".into(),
                key => {
                    let mut chars = key.chars();
                    chars
                        .next()
                        .into_iter()
                        .flat_map(char::to_uppercase)
                        .chain(chars)
                        .collect()
                }
            };
            [
                modifiers.control.then_some(ctrl),
                modifiers.alt.then_some(alt),
                modifiers.shift.then_some(shift),
                modifiers.platform.then_some(platform),
                modifiers.function.then_some(function),
                Some(key.as_str()),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(separator)
        })
        .collect::<Vec<_>>()
        .join(", ");
    Ok(ParsedChord {
        binding,
        normalized,
        label,
    })
}

pub fn normalize_key_chord(keys: &str, os: OperatingSystem) -> Value {
    let error = match parse_chord(keys, Box::new(NoAction), None, os) {
        Ok(chord) if !chord.binding.keystrokes().is_empty() => {
            return json!({"ok": true, "normalized": chord.normalized, "label": chord.label, "error": null});
        }
        Ok(_) => EMPTY_CHORD.to_owned(),
        Err(error) => error,
    };
    json!({"ok": false, "normalized": null, "label": null, "error": error})
}

pub fn path() -> std::path::PathBuf {
    crate::mods::app_dir().join("keys.json")
}

/// The GPUI key tab a section applies in. `global` is the window itself,
/// not "no tab": GPUI ranks a binding without one above every other, so
/// it would beat `layout:` (same depth, added earlier) and only lose to
/// `terminal` and `mod:` by order.
fn tab(section: &str) -> Result<KeyBindingContextPredicate, String> {
    use KeyBindingContextPredicate::{Equal, Identifier};
    match section {
        "global" => Ok(Identifier("Herdr".into())),
        "terminal" => Ok(Identifier("Terminal".into())),
        s => match (s.strip_prefix("mod:"), s.strip_prefix("layout:")) {
            (Some(p), _) if !p.is_empty() => Ok(Equal("mod".into(), p.to_owned().into())),
            // While layouts/<name>.json is shown (the window's tab says which).
            (_, Some(l)) if !l.is_empty() => Ok(Equal("layout".into(), l.to_owned().into())),
            _ => Err(format!("unknown section {s:?}: use \"global\", \"terminal\", \"layout:<name>\" or \"mod:<name>\"")),
        },
    }
}

/// 0.1.0's words in a keys.json from then (installed once, so still theirs):
/// projects became spaces, contexts tabs, the start popup the new tab.
pub(crate) fn current(action: &str) -> String {
    current_with_lookup(action, |name| crate::commands::find(name).is_some())
}

fn current_with_lookup(action: &str, exists: impl Fn(&str) -> bool) -> String {
    if action == "mod.open:start" {
        return "tab.new".into();
    }
    let command = |name: &str| exists(name.split_once(':').map_or(name, |(prefix, _)| prefix));
    for (old, new) in [("project.", "space."), ("context.", "tab.")] {
        if let Some(rest) = action.strip_prefix(old) {
            let renamed = format!("{new}{rest}");
            // Only a command that was renamed: a mod named `project` keeps its own.
            if command(&renamed) && !command(action) {
                return renamed;
            }
        }
    }
    action.to_owned()
}

/// A mod's command whose mod is gone (0.1.x's `ribbon.next`): bound to nothing.
fn gone_mod(action: &str) -> bool {
    let name = action.split_once(':').map_or(action, |(n, _)| n);
    let mods_root = crate::mods::active_mods_dir();
    crate::commands::find(name).is_none()
        && name.split_once('.').is_some_and(|(m, _)| !m.starts_with("frame-") && !mods_root.join(m).is_dir())
}

fn valid_action(action: &str) -> bool {
    let name = action.split_once(':').map_or(action, |(n, _)| n);
    crate::commands::find(name).is_some()
        || action == "terminal"
        || action.starts_with("send:")
        || name.split_once('.').is_some_and(|(m, c)| !m.is_empty() && !c.is_empty())
}

/// Reads keys.json, installing or updating untouched defaults, or says what's wrong.
pub fn load(cx: &App) -> Result<Vec<KeyBinding>, String> {
    #[cfg(not(target_os = "macos"))]
    let originals = SHIPPED_KEYS;
    #[cfg(target_os = "macos")]
    let originals = SHIPPED_MACOS_KEYS;
    parse(&load_text(&path(), DEFAULTS, originals)?, cx)
}

fn load_text(path: &std::path::Path, defaults: &str, originals: &[&str]) -> Result<String, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::write(path, defaults).map_err(|e| e.to_string())?;
            return Ok(defaults.to_owned());
        }
        Err(e) => return Err(e.to_string()),
    };
    if text != defaults && originals.contains(&text.as_str()) {
        std::fs::write(path, defaults).map_err(|e| e.to_string())?;
        return Ok(defaults.to_owned());
    }
    Ok(text)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct CompiledEntry {
    section: String,
    keys: String,
    normalized: Option<String>,
    label: Option<String>,
    resolved_action: Binding,
    error: Option<String>,
}

#[derive(Default)]
struct CompileResult {
    bindings: Vec<KeyBinding>,
    loadable_errors: Vec<String>,
    entry_errors: Vec<String>,
    entries: Vec<CompiledEntry>,
}

fn compile(sections: Sections, os: OperatingSystem) -> CompileResult {
    let mut result = CompileResult::default();
    for (section, keys) in sections {
        let predicate = match tab(&section) {
            Ok(predicate) => Rc::new(predicate),
            Err(error) => {
                result.loadable_errors.push(error.clone());
                result
                    .entries
                    .extend(keys.into_iter().map(|(keys, mut action)| {
                        action.resolve();
                        CompiledEntry {
                            section: section.clone(),
                            keys,
                            normalized: None,
                            label: None,
                            resolved_action: action,
                            error: Some(error.clone()),
                        }
                    }));
                continue;
            }
        };
        for (keys, mut resolved_action) in keys {
            resolved_action.resolve();
            let diagnostic = |message: &str| format!("{section}.{keys}: {message}");
            let (action, mut error) = match compile_action(&section, &resolved_action) {
                Ok(CompiledAction { action, error }) => {
                    if let Some(error) = &error {
                        result.entry_errors.push(diagnostic(error));
                    }
                    (action, error)
                }
                Err(message) => {
                    result.loadable_errors.push(diagnostic(&message));
                    (None, Some(message))
                }
            };
            let install = action.is_some();
            let (normalized, label) = match parse_chord(
                &keys,
                action.unwrap_or_else(|| Box::new(NoAction)),
                Some(predicate.clone()),
                os,
            ) {
                Ok(chord) => {
                    if chord.normalized == ESCAPE_HATCH {
                        let message = format!("{ESCAPE_HATCH} is reserved for resetting Herdr");
                        result.loadable_errors.push(diagnostic(&message));
                        error = Some(message);
                    } else {
                        if chord.binding.keystrokes().is_empty() {
                            result.entry_errors.push(diagnostic(EMPTY_CHORD));
                            error = Some(EMPTY_CHORD.to_owned());
                        }
                        if install {
                            result.bindings.push(chord.binding);
                        }
                    }
                    (Some(chord.normalized), Some(chord.label))
                }
                Err(message) => {
                    result.loadable_errors.push(diagnostic(&message));
                    error = Some(message);
                    (None, None)
                }
            };
            result.entries.push(CompiledEntry {
                section: section.clone(),
                keys,
                normalized,
                label,
                resolved_action,
                error,
            });
        }
    }
    result
}

#[derive(Default)]
struct CompiledAction {
    action: Option<Box<dyn gpui::Action>>,
    error: Option<String>,
}

fn compile_action(section: &str, action: &Binding) -> Result<CompiledAction, String> {
    match action {
        Binding::String(action) => {
            if gone_mod(action) || (section == "global" && action == "terminal") {
                return Ok(CompiledAction::default());
            }
            if !valid_action(action) {
                return Err(format!("unknown action {action:?}"));
            }
            let name = action
                .split_once(':')
                .map_or(action.as_str(), |(name, _)| name);
            check_bindable_command(name)?;
            #[cfg(target_os = "macos")]
            let native = crate::macos::action(action);
            #[cfg(not(target_os = "macos"))]
            let native: Option<Box<dyn gpui::Action>> = None;
            let action = native.unwrap_or_else(|| {
                if action == "terminal" {
                    Box::new(NoAction)
                } else {
                    Box::new(ShellAction::new(action.clone()))
                }
            });
            Ok(CompiledAction {
                action: Some(action),
                error: None,
            })
        }
        Binding::Object(value) => {
            if let Some(name) = value.get("command").and_then(Value::as_str) {
                check_bindable_command(name)?;
            }
            let binding = CommandBinding {
                value: value.clone(),
            };
            let error = binding.command().err();
            Ok(CompiledAction {
                action: Some(Box::new(binding)),
                error,
            })
        }
    }
}

fn check_bindable_command(name: &str) -> Result<(), String> {
    if crate::commands::find(name).is_some_and(|command| command.control_only) {
        return Err(format!(
            "{name}: control-only command cannot be bound to a key"
        ));
    }
    Ok(())
}

pub fn parse(text: &str, cx: &App) -> Result<Vec<KeyBinding>, String> {
    let sections: Sections = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let result = compile(sections, cx.platform_info().os);
    if result.loadable_errors.is_empty() {
        Ok(result.bindings)
    } else {
        Err(result.loadable_errors.join("; "))
    }
}

pub fn validate_keys_text(text: &str, cx: &App) -> Value {
    let sections: Sections = match serde_json::from_str(text) {
        Ok(sections) => sections,
        Err(error) => {
            return json!({"ok": false, "loadable": false, "error": error.to_string(), "entries": []});
        }
    };
    let result = compile(sections, cx.platform_info().os);
    let loadable = result.loadable_errors.is_empty();
    let mut errors = result.loadable_errors;
    errors.extend(result.entry_errors);
    json!({
        "ok": errors.is_empty(),
        "loadable": loadable,
        "error": (!errors.is_empty()).then(|| errors.join("; ")),
        "entries": result.entries,
    })
}

/// The UI kit's own keys (text editing in inputs, lists): bound at its init,
/// kept across every reload of keys.json.
struct KitKeys(Vec<KeyBinding>);
impl gpui::Global for KitKeys {}

/// Restores kit bindings, installs user bindings, then adds reserved bindings.
pub fn install(bindings: Vec<KeyBinding>, cx: &mut App) {
    if !cx.has_global::<KitKeys>() {
        let kit = cx.key_bindings().borrow().bindings().cloned().collect();
        cx.set_global(KitKeys(kit));
    }
    let kit = cx.global::<KitKeys>().0.clone();
    cx.clear_key_bindings();
    cx.bind_keys(kit);
    cx.bind_keys(bindings);
    cx.bind_keys([
        KeyBinding::new(ESCAPE_HATCH, ShellAction::new("app.reset"), None),
        KeyBinding::new("escape", ShellAction::new("overlay.close"), Some("Overlay")),
    ]);
    // The menu bar shows the keys it finds when it's built.
    #[cfg(target_os = "macos")]
    crate::macos::refresh_menus(cx);
}

#[cfg(test)]
mod tests {
    #[test]
    fn shortcut_labels_follow_the_key_grammar() {
        use super::shortcut_label;
        for (keys, linux, mac) in [
            ("ctrl-shift-t", "Ctrl ⇧ T", "⌃⇧T"),
            ("sHiFt-cTrL->", "Ctrl ⇧ >", "⌃⇧>"),
            ("ctrl->", "Ctrl >", "⌃>"),
            ("ctrl-a->ä", "Ctrl A", "⌃A"),
            ("ctrl--", "Ctrl -", "⌃-"),
            ("-", "-", "-"),
            ("f2", "F2", "F2"),
            ("ctrl-shift", "Ctrl ⇧", "⌃⇧"),
            ("shift-ctrl", "Ctrl ⇧", "⌃⇧"),
            ("cmd-alt-shift-ctrl-fn", "Ctrl Alt Super Fn ⇧", "⌃⌥⌘Fn⇧"),
            ("secondary-T f2 ctrl--", "Ctrl ⇧ T, F2, Ctrl -", "⇧⌘T, F2, ⌃-"),
            ("ctrl-a", "Ctrl A", "⌃A"),
            ("ctrl a", "Ctrl, A", "⌃, A"),
            ("shift-a", "⇧ A", "⇧A"),
            ("shift a", "⇧, A", "⇧, A"),
            ("shift-pageup win-]", "⇧ Page Up, Super ]", "⇧Page Up, ⌘]"),
            ("   ", "", ""),
        ] {
            assert_eq!(shortcut_label(keys), if cfg!(target_os = "macos") { mac } else { linux }, "{keys}");
        }
    }

    #[test]
    fn normalize_key_chord_uses_the_native_grammar_and_labels() {
        use super::normalize_key_chord;
        use gpui::OperatingSystem::{Linux, Mac, Windows};
        use serde_json::json;

        for (os, raw, normalized, label) in [
            (
                Linux,
                "secondary-T f2 ctrl--",
                "ctrl-shift-t f2 ctrl--",
                "Ctrl ⇧ T, F2, Ctrl -",
            ),
            (Mac, "cmd-shift-P", "shift-platform-p", "⇧⌘P"),
            (
                Windows,
                "win-pageup super-pagedown",
                "platform-pageup platform-pagedown",
                "Super Page Up, Super Page Down",
            ),
            (
                Mac,
                "fn-escape secondary-pageup pagedown",
                "fn-escape platform-pageup pagedown",
                "FnEsc, ⌘Page Up, Page Down",
            ),
            (
                Linux,
                "shift-alt-ctrl-escape",
                super::ESCAPE_HATCH,
                "Ctrl Alt ⇧ Esc",
            ),
            (
                Mac,
                "SHIFT-secondary-K CTRL-S",
                "shift-platform-k ctrl-shift-s",
                "⇧⌘K, ⌃⇧S",
            ),
            (
                Mac,
                "CMD-shift-k ctrl-shift-s",
                "shift-platform-k ctrl-shift-s",
                "⇧⌘K, ⌃⇧S",
            ),
            (Linux, "shift-secondary-k", "ctrl-shift-k", "Ctrl ⇧ K"),
            (Linux, "CTRL--", "ctrl--", "Ctrl -"),
            (
                Mac,
                "secondary-k ctrl-shift-s",
                "platform-k ctrl-shift-s",
                "⌘K, ⌃⇧S",
            ),
            (
                Linux,
                "secondary-k ctrl-shift-s",
                "ctrl-k ctrl-shift-s",
                "Ctrl K, Ctrl ⇧ S",
            ),
            (
                Mac,
                "fn-cmd-SHIFT-alt-ctrl-a",
                "ctrl-alt-shift-platform-fn-a",
                "⌃⌥⇧⌘FnA",
            ),
            (
                Linux,
                "ctrl-alt-shift-super-fn-a",
                "ctrl-alt-shift-platform-fn-a",
                "Ctrl Alt ⇧ Super Fn A",
            ),
            (Mac, "alt-e->é", "alt-e", "⌥E"),
            (
                Mac,
                "ctrl alt shift cmd fn",
                "control alt shift platform function",
                "⌃, ⌥, ⇧, ⌘, Fn",
            ),
            (
                Linux,
                "ctrl alt shift super fn",
                "control alt shift platform function",
                "Ctrl, Alt, ⇧, Super, Fn",
            ),
            (
                Mac,
                "escape pageup pagedown",
                "escape pageup pagedown",
                "Esc, Page Up, Page Down",
            ),
            (
                Linux,
                "escape pageup pagedown",
                "escape pageup pagedown",
                "Esc, Page Up, Page Down",
            ),
        ] {
            assert_eq!(
                normalize_key_chord(raw, os),
                json!({"ok": true, "normalized": normalized, "label": label, "error": null}),
                "{os:?} {raw}",
            );
        }
        assert_eq!(
            normalize_key_chord(super::ESCAPE_HATCH, Linux)["normalized"],
            "ctrl-alt-shift-escape",
        );
        assert_eq!(
            normalize_key_chord("  \t", Linux),
            json!({"ok": false, "normalized": null, "label": null, "error": "key shortcut cannot be empty"}),
        );
        for raw in [
            "hyper-a",
            "ctrl-alt-shift-platform-fn-a",
            "ctrl-platform-a",
            "control-function-a",
            "ctrl-a hyper-b",
        ] {
            let chord = normalize_key_chord(raw, Linux);
            assert_eq!(chord["ok"], false, "{raw}: {chord}");
            assert!(chord["normalized"].is_null(), "{raw}: {chord}");
            assert!(chord["label"].is_null(), "{raw}: {chord}");
            assert!(
                chord["error"]
                    .as_str()
                    .unwrap()
                    .contains("Invalid keystroke"),
                "{raw}: {chord}",
            );
        }
    }

    #[test]
    fn only_byte_identical_shipped_keys_are_upgraded() {
        let dir = std::env::temp_dir().join(format!("herdr-keys-migration-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("keys.json");
        for (defaults, originals) in [
            (include_str!("../defaults/keys.json"), super::SHIPPED_KEYS),
            (include_str!("../defaults/keys.macos.json"), super::SHIPPED_MACOS_KEYS),
        ] {
            for original in originals {
                std::fs::write(&path, original).unwrap();
                assert_eq!(super::load_text(&path, defaults, originals).unwrap(), defaults);
                assert_eq!(std::fs::read_to_string(&path).unwrap(), defaults);

                // Even a whitespace-only edit is personal, not an untouched original.
                for edited in [format!("{original}\n"), original.replace("tab.new", "pane.zoom")] {
                    std::fs::write(&path, &edited).unwrap();
                    assert_eq!(super::load_text(&path, defaults, originals).unwrap(), edited);
                    assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
                }
            }
            std::fs::write(&path, defaults).unwrap();
            assert_eq!(super::load_text(&path, defaults, originals).unwrap(), defaults);
            std::fs::remove_file(&path).unwrap();
            assert_eq!(super::load_text(&path, defaults, originals).unwrap(), defaults);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), defaults);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn keys_from_0_1_0_mean_the_same_now() {
        assert_eq!(super::current("project.select:2"), "space.select:2");
        assert_eq!(super::current("context.new"), "tab.new");
        assert_eq!(super::current("context.new:start"), "tab.new:start");
        assert_eq!(super::current("project.new"), "space.new");
        assert_eq!(super::current("project.new:start"), "space.new:start");
        assert_eq!(super::current("mod.open:start"), "tab.new");
        assert_eq!(super::current("pane.zoom"), "pane.zoom");
        assert_eq!(super::current("project.editor.save"), "project.editor.save");
        assert_eq!(
            super::current_with_lookup("project.focus", |name| {
                matches!(name, "project.focus" | "space.focus")
            }),
            "project.focus"
        );
    }

    #[cfg(target_os = "macos")]
    #[gpui::test]
    fn mac_shifted_punctuation_matches_existing_keys_files(cx: &mut gpui::TestAppContext) {
        use gpui::{KeybindingKeystroke, Keystroke, OperatingSystem};
        let bindings = cx.read(|cx| super::parse(include_str!("../defaults/keys.macos.json"), cx)).unwrap();
        for (base, shifted) in [("]", "}"), ("[", "{")] {
            let event = Keystroke {
                unshifted_key: Some(base.into()),
                ..Keystroke::parse_with_os(&format!("cmd-{shifted}"), OperatingSystem::Mac).unwrap()
            };
            assert!(bindings.iter().any(|binding| {
                binding.match_keystrokes(std::slice::from_ref(&event)) == Some(false)
            }));
        }
        // Layout-derived aliases, not a US punctuation lookup table.
        for (base, shifted) in [("=", "+"), ("-", "_"), ("ö", "Ö"), ("č", "Č"), ("7", "/")] {
            let event = Keystroke {
                unshifted_key: Some(base.into()),
                ..Keystroke::parse_with_os(&format!("cmd-{shifted}"), OperatingSystem::Mac).unwrap()
            };
            for keys in [format!("cmd-shift-{base}"), format!("cmd-{shifted}")] {
                let target = KeybindingKeystroke::from_keystroke(Keystroke::parse_with_os(&keys, OperatingSystem::Mac).unwrap());
                assert!(event.should_match(&target), "{keys}");
            }
        }
        assert!(Keystroke::parse("cmd-shift-]").unwrap().unshifted_key.is_none());
        assert!(Keystroke::default().unshifted_key.is_none());

        let cmd_k = Keystroke::parse_with_os("cmd-k", OperatingSystem::Mac).unwrap();
        let clear = bindings
            .iter()
            .find(|binding| binding.match_keystrokes(std::slice::from_ref(&cmd_k)) == Some(false))
            .expect("macOS defaults must bind cmd-k");
        let action = clear
            .action()
            .as_any()
            .downcast_ref::<herdr_shell::action::ShellAction>()
            .expect("cmd-k should dispatch ShellAction");
        assert_eq!(action.id(), "terminal.clear");
        assert_eq!(
            clear.predicate().as_deref(),
            Some(&gpui::KeyBindingContextPredicate::Identifier("Terminal".into()))
        );

        let cmd_ctrl_eq = Keystroke::parse_with_os("cmd-ctrl-=", OperatingSystem::Mac).unwrap();
        let equalize = bindings
            .iter()
            .find(|binding| binding.match_keystrokes(std::slice::from_ref(&cmd_ctrl_eq)) == Some(false))
            .expect("macOS defaults must bind cmd-ctrl-=");
        let eq_action = equalize
            .action()
            .as_any()
            .downcast_ref::<herdr_shell::action::ShellAction>()
            .expect("cmd-ctrl-= should dispatch ShellAction");
        assert_eq!(eq_action.id(), "pane.equalize");
        assert_eq!(
            equalize.predicate().as_deref(),
            Some(&gpui::KeyBindingContextPredicate::Identifier("Herdr".into()))
        );
    }

    #[cfg(target_os = "linux")]
    #[gpui::test]
    fn linux_help_binding_matches_shifted_slash(cx: &mut gpui::TestAppContext) {
        // Linux reports Ctrl+Shift+/ as Ctrl+? without the Shift modifier.
        let event = gpui::Keystroke::parse("ctrl-?").unwrap();
        let defaults: serde_json::Value = serde_json::from_str(super::DEFAULTS).unwrap();
        let help = defaults["global"].as_object().unwrap().iter()
            .filter(|(_, action)| action.as_str() == Some("app.help"))
            .map(|(keys, action)| (keys.clone(), action.clone()))
            .collect::<serde_json::Map<_, _>>();
        let bindings = cx.read(|cx| super::parse(&serde_json::json!({ "global": help }).to_string(), cx)).unwrap();
        assert!(bindings.iter().any(|binding| {
            binding.match_keystrokes(std::slice::from_ref(&event)) == Some(false)
        }));
    }

    #[gpui::test]
    fn object_bindings_pass_named_typed_arguments(cx: &mut gpui::TestAppContext) {
        use serde_json::json;
        for (name, args) in [
            ("layout.resize", json!({"id":"sidebar", "px":240})),
            ("tab.new", json!({"mod":"editor", "props":{"enabled":true, "items":[1,null,"a:b"]}})),
            ("app.help", json!({})),
        ] {
            let bindings = cx.read(|cx| super::parse(&json!({"global":{"f6":{"command":name,"args":args}}}).to_string(), cx)).unwrap();
            assert_eq!(bindings.len(), 1);
            let action = bindings[0].action().as_any().downcast_ref::<super::CommandBinding>().unwrap();
            assert_eq!(action.command().unwrap(), (name.into(), args));
        }
        let bindings = cx.read(|cx| super::parse(r#"{"global":{"f6":{"command":"app.help"}}}"#, cx)).unwrap();
        let action = bindings[0].action().as_any().downcast_ref::<super::CommandBinding>().unwrap();
        assert_eq!(action.command().unwrap(), ("app.help".into(), json!({})));
    }

    #[cfg(target_os = "macos")]
    #[gpui::test]
    fn object_bindings_resolve_native_app_actions_after_validation(cx: &mut gpui::TestAppContext) {
        use serde_json::json;
        for name in ["app.quit", "app.hide", "app.hide_others", "app.show_all", "app.settings"] {
            let bindings = cx.read(|cx| super::parse(&json!({"global":{"f6":{"command":name}}}).to_string(), cx)).unwrap();
            let action = bindings[0].action().as_any().downcast_ref::<super::CommandBinding>().unwrap();
            let (command, args) = action.command().unwrap();
            assert_eq!(args, json!({}));
            let native = crate::macos::action(&command).unwrap();
            let expected = crate::macos::action(name).unwrap();
            assert!(native.partial_eq(expected.as_ref()));
            let bad = super::CommandBinding { value: json!({"command":name,"args":{"typo":true}}).as_object().unwrap().clone() };
            assert!(bad.command().is_err());
        }
    }

    #[gpui::test]
    fn bad_object_bindings_stay_bound_for_error_toasts(cx: &mut gpui::TestAppContext) {
        use serde_json::json;
        for value in [
            json!({}), json!({"command":3}), json!({"command":"unknown"}),
            json!({"command":"space.new:{work}"}),
            json!({"command":"app.help","extra":true}),
            json!({"command":"app.help","args":null}),
            json!({"command":"app.help","args":[]}),
            json!({"command":"app.help","args":"{}"}),
            json!({"command":"layout.resize","args":{"typo":240}}),
            json!({"command":"layout.resize","args":{"id":123,"px":240}}),
        ] {
            let bindings = cx.read(|cx| super::parse(&json!({"terminal":{"f6":value}}).to_string(), cx)).unwrap();
            assert_eq!(bindings.len(), 1, "{value}");
            assert_eq!(bindings[0].match_keystrokes(&[gpui::Keystroke::parse("f6").unwrap()]), Some(false));
            let action = bindings[0].action().as_any().downcast_ref::<super::CommandBinding>().unwrap();
            assert!(action.command().is_err(), "{value}");
        }
    }

    #[gpui::test]
    fn colon_payloads_stay_literal_including_valid_and_invalid_json(cx: &mut gpui::TestAppContext) {
        use serde_json::json;
        for value in ["{work}", "{}", "{", "  {bad}", r#"{"name":"work"}"#,
            r#"{"name":"work",}"#, r#"{"name":"work"} trailing"#,
            "hello:world", "", "3", "-1", "true", "null", "[]", "[broken", r#""name""#] {
            let action = format!("space.new:{value}");
            let bindings = cx.read(|cx| super::parse(&json!({"global":{"f6":action}}).to_string(), cx)).unwrap();
            let bound = bindings[0].action().as_any().downcast_ref::<herdr_shell::action::ShellAction>().unwrap();
            assert_eq!(bound.id(), action);
            let (name, payload) = bound.id().split_once(':').unwrap();
            assert_eq!(crate::commands::shorthand(crate::commands::find(name).unwrap(), payload), json!({"name":value}));
        }
        assert_eq!(crate::commands::shorthand(crate::commands::find("tab.select").unwrap(), "3"), json!({"index":3}));
    }

    #[gpui::test]
    fn shipped_keys_load(cx: &mut gpui::TestAppContext) {
        for keys in [include_str!("../defaults/keys.json"), include_str!("../defaults/keys.macos.json")] {
            assert_eq!(cx.read(|cx| super::parse(keys, cx)).err(), None);
        }
        let mac: serde_json::Value =
            serde_json::from_str(include_str!("../defaults/keys.macos.json")).unwrap();
        assert_eq!(mac["terminal"]["cmd-k"], "terminal.clear");
        assert_eq!(mac["global"]["cmd-ctrl-="], "pane.equalize");
        let other: serde_json::Value =
            serde_json::from_str(include_str!("../defaults/keys.json")).unwrap();
        assert_eq!(other["global"]["ctrl-alt-="], "pane.equalize");
    }

    #[gpui::test]
    fn control_only_commands_cannot_be_bound_to_keys(cx: &mut gpui::TestAppContext) {
        use serde_json::json;
        for command in ["browser.list", "browser.eval", "browser.screenshot"] {
            for action in [json!(command), json!({"command": command})] {
                let text = json!({"global": {"f6": action}}).to_string();
                let error = cx.read(|cx| super::parse(&text, cx)).unwrap_err();
                assert!(error.contains("control-only"), "{action}: {error}");
                let result = cx.read(|cx| super::validate_keys_text(&text, cx));
                assert_eq!(result["loadable"], false, "{result}");
                assert!(
                    result["entries"][0]["error"]
                        .as_str()
                        .unwrap()
                        .contains("control-only")
                );
            }
        }
    }

    #[gpui::test]
    fn escape_hatch_cannot_be_rebound_with_reordered_modifiers(cx: &mut gpui::TestAppContext) {
        use serde_json::json;
        for (keys, action) in [
            (super::ESCAPE_HATCH, "app.help"),
            ("shift-alt-ctrl-escape", "app.help"),
            ("ALT-Shift-CTRL-ESCAPE", "app.help"),
            ("shift-ctrl-alt-escape", "app.reset"),
        ] {
            let text = json!({"global": {keys: action}}).to_string();
            let error = cx.read(|cx| super::parse(&text, cx)).unwrap_err();
            assert!(error.contains("reserved"), "{error}");
            let result = cx.read(|cx| super::validate_keys_text(&text, cx));
            assert_eq!(result["loadable"], false, "{result}");
            assert_eq!(result["entries"][0]["keys"], keys);
            assert_eq!(result["entries"][0]["normalized"], super::ESCAPE_HATCH);
            assert!(
                result["entries"][0]["error"]
                    .as_str()
                    .unwrap()
                    .contains("reserved")
            );
        }
    }

    #[gpui::test]
    fn validate_keys_text_reports_native_key_contract_errors(cx: &mut gpui::TestAppContext) {
        use serde_json::{Value, json};

        let valid = cx.read(|cx| {
            super::validate_keys_text(
                r#"{
                    "global": {"secondary-b":"app.help", "ctrl-c":"send:literal"},
                    "terminal": {"ctrl-t":"terminal"},
                    "layout:main": {"ctrl-l":{"command":"layout.show","args":{"id":"sidebar"}}},
                    "mod:editor": {"ctrl-e":"<gone-mod>.save"}
                }"#,
                cx,
            )
        });
        assert_eq!(valid["ok"], json!(true));
        assert_eq!(valid["loadable"], json!(true));
        let secondary = valid["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["keys"] == "secondary-b")
            .unwrap();
        assert!(secondary["normalized"].as_str().unwrap().ends_with("-b"));
        assert_eq!(secondary["error"], json!(null));

        for (text, needle) in [
            (
                r#"{"global":{"":"app.help"}}"#,
                "key shortcut cannot be empty",
            ),
            (
                r#"{"global":{"   ":"app.help"}}"#,
                "key shortcut cannot be empty",
            ),
            (
                r#"{"global":{"\t\n":"app.help"}}"#,
                "key shortcut cannot be empty",
            ),
            (r#"{"global":{"hyper-a":"app.help"}}"#, "Invalid keystroke"),
            (r#"{"unknown":{"ctrl-a":"app.help"}}"#, "unknown section"),
            (r#"{"global":{"ctrl-a":"not-a-command"}}"#, "unknown action"),
            (r#"{"global":{"ctrl-a":"browser.list"}}"#, "control-only"),
            (
                r#"{"global":{"shift-alt-ctrl-escape":"app.help"}}"#,
                "reserved",
            ),
        ] {
            let result = cx.read(|cx| super::validate_keys_text(text, cx));
            assert_eq!(result["ok"], json!(false), "{text}: {result}");
            assert!(
                result["error"].as_str().unwrap().contains(needle),
                "{text}: {result}"
            );
        }

        let empty = cx.read(|cx| super::validate_keys_text(r#"{"global":{"":"app.help"}}"#, cx));
        assert_eq!(empty["loadable"], json!(true));
        assert_eq!(
            empty["entries"][0]["error"],
            json!("key shortcut cannot be empty")
        );

        let duplicate = cx.read(|cx| {
            super::validate_keys_text(r#"{"global":{"ctrl-a":"bad-one","ctrl-b":"bad-two"}}"#, cx)
        });
        let duplicate_error = duplicate["error"].as_str().unwrap();
        assert_eq!(
            duplicate_error.matches("unknown action").count(),
            2,
            "{duplicate}"
        );
        assert_eq!(duplicate_error.matches("bad-one").count(), 1, "{duplicate}");
        assert_eq!(duplicate_error.matches("bad-two").count(), 1, "{duplicate}");

        let chord = cx
            .read(|cx| super::validate_keys_text(r#"{"global":{"ctrl-k ctrl-s":"app.help"}}"#, cx));
        assert_eq!(chord["ok"], json!(true));

        let object_error = cx.read(|cx| {
            super::validate_keys_text(
                r#"{"global":{"ctrl-a":"app.help","ctrl-b":{"command":"app.help","args":null}}}"#,
                cx,
            )
        });
        assert_eq!(object_error["loadable"], json!(true));
        assert_eq!(object_error["ok"], json!(false));
        assert!(object_error["error"].as_str().unwrap().contains("args"));

        for text in ["{", r#"{"global":{"ctrl-a":42}}"#] {
            let malformed = cx.read(|cx| super::validate_keys_text(text, cx));
            assert_eq!(malformed["loadable"], json!(false), "{text}: {malformed}");
            assert_eq!(malformed["ok"], json!(false), "{text}: {malformed}");
            assert_eq!(malformed["entries"], json!([]), "{text}: {malformed}");
        }

        let malformed = cx.read(|cx| {
            super::validate_keys_text(
                r#"{"global":{"hyper-a":"app.help"},"unknown":{"ctrl-a":"mod.open:start"}}"#,
                cx,
            )
        });
        assert_eq!(malformed["loadable"], false);
        assert_eq!(malformed["entries"][0]["normalized"], Value::Null);
        assert_eq!(malformed["entries"][0]["label"], Value::Null);
        assert_eq!(malformed["entries"][1]["section"], "unknown");
        assert_eq!(malformed["entries"][1]["keys"], "ctrl-a");
        assert_eq!(malformed["entries"][1]["normalized"], Value::Null);
        assert_eq!(malformed["entries"][1]["label"], Value::Null);
        assert_eq!(malformed["entries"][1]["resolvedAction"], "tab.new");
        assert!(
            malformed["entries"][1]["error"]
                .as_str()
                .unwrap()
                .contains("unknown section")
        );

        for (action, diagnostic) in [
            (json!({"args":{}}), "command must be a string"),
            (
                json!({"command":"editor.save","args":{}}),
                "unknown key binding command",
            ),
            (
                json!({"command":"app.unknown"}),
                "unknown key binding command",
            ),
            (
                json!({"command":"app.help","extra":true}),
                "unknown key binding field",
            ),
            (
                json!({"command":"app.help","args":[]}),
                "args must be an object",
            ),
            (
                json!({"command":"app.help","args":1}),
                "args must be an object",
            ),
            (
                json!({"command":"app.help","args":"sidebar"}),
                "args must be an object",
            ),
            (
                json!({"command":"app.help","args":null}),
                "args must be an object",
            ),
            (
                json!({"command":"layout.select","args":{"stack":"s","child":"c","keep":true}}),
                "unknown argument",
            ),
        ] {
            let text = json!({"global":{"ctrl-a":action}}).to_string();
            let result = cx.read(|cx| super::validate_keys_text(&text, cx));
            assert_eq!(result["loadable"], true, "{text}: {result}");
            assert_eq!(result["ok"], false, "{text}: {result}");
            assert!(
                result["error"].as_str().unwrap().contains(diagnostic),
                "{text}: {result}",
            );
            assert!(
                result["entries"][0]["error"]
                    .as_str()
                    .unwrap()
                    .contains(diagnostic),
                "{text}: {result}",
            );
        }
    }

    #[gpui::test]
    fn validate_keys_text_reports_resolved_actions_per_entry(cx: &mut gpui::TestAppContext) {
        use serde_json::json;

        let result = cx.read(|cx| {
            super::validate_keys_text(
                r#"{"global":{"ctrl-a":"mod.open:start","ctrl-b":"project.select:2","ctrl-c":"context.new","ctrl-d":"frame-custom.command","ctrl-e":{"command":"context.new","args":{"name":"Editor"}},"ctrl-f":{"command":"mod.open:start"},"ctrl-g":{"command":"project.select","args":{"index":2}},"ctrl-h":{"command":"frame-custom.command"}}}"#,
                cx,
            )
        });
        assert_eq!(result["ok"], false);
        assert_eq!(result["loadable"], true);
        let entries = result["entries"].as_array().unwrap();
        assert_eq!(entries[0]["resolvedAction"], json!("tab.new"));
        assert_eq!(entries[1]["resolvedAction"], json!("space.select:2"));
        assert_eq!(entries[2]["resolvedAction"], "tab.new");
        assert_eq!(entries[3]["resolvedAction"], "frame-custom.command");
        assert_eq!(
            entries[4]["resolvedAction"],
            json!({"command":"tab.new","args":{"name":"Editor"}})
        );
        assert_eq!(entries[5]["resolvedAction"], json!({"command":"tab.new"}));
        assert_eq!(
            entries[6]["resolvedAction"],
            json!({"command":"space.select","args":{"index":2}})
        );
        assert_eq!(
            entries[7]["resolvedAction"],
            json!({"command":"frame-custom.command"})
        );
        assert!(
            entries[7]["error"]
                .as_str()
                .unwrap()
                .contains("unknown key binding command")
        );
    }

    #[gpui::test]
    fn keys_parse_uses_dummy_mapper_even_when_platform_mapper_rewrites_shifted_keys(
        cx: &mut gpui::TestAppContext,
    ) {
        // Simulates WindowsKeyboardMapper rewriting `ctrl-shift-/` -> `ctrl-?`.
        let bindings = cx.update(|cx| {
            cx.set_key_equivalent_mapper(|mut keystroke, _use_key_equivalents| {
                if keystroke.modifiers.shift && keystroke.key == "/" {
                    keystroke.modifiers.shift = false;
                    keystroke.key = "?".into();
                }
                gpui::KeybindingKeystroke::from_keystroke(keystroke)
            });
            // Sanity check: KeyBinding::load WOULD rewrite ctrl-shift-/ under this mapper.
            let mapped = gpui::KeyBinding::load(
                "ctrl-shift-/",
                Box::new(gpui::NoAction),
                None,
                false,
                None,
                cx,
            )
            .unwrap();
            assert_eq!(mapped.keystrokes()[0].inner().key, "?");
            assert!(!mapped.keystrokes()[0].inner().modifiers.shift);

            // Real caller under test: keys::parse must bypass the rewriting mapper.
            super::parse(r#"{"global":{"ctrl-shift-/":"app.help"}}"#, cx).unwrap()
        });
        assert_eq!(bindings.len(), 1);
        let stroke = bindings[0].keystrokes()[0].inner();
        assert_eq!(stroke.key, "/");
        assert!(stroke.modifiers.control);
        assert!(stroke.modifiers.shift);
    }

    #[test]
    fn classify_captured_keystroke_normalizes_and_enforces_guardrails() {
        use super::{CapturedKeystroke, classify_captured_keystroke};
        use gpui::{Keystroke, Modifiers, OperatingSystem};

        for (raw, os, expected) in [
            ("cmd-b", OperatingSystem::Mac, "cmd-b"),
            ("cmd-w", OperatingSystem::Mac, "cmd-w"),
            ("cmd-,", OperatingSystem::Mac, "cmd-,"),
            ("cmd--", OperatingSystem::Mac, "cmd--"),
            ("cmd-shift-p", OperatingSystem::Mac, "cmd-shift-p"),
            ("cmd-escape", OperatingSystem::Mac, "cmd-escape"),
            ("ctrl-shift-f8", OperatingSystem::Linux, "ctrl-shift-f8"),
            ("super-b", OperatingSystem::Linux, "super-b"),
            ("win-b", OperatingSystem::Windows, "win-b"),
            ("alt-1", OperatingSystem::Mac, "alt-1"),
            ("f5", OperatingSystem::Mac, "f5"),
        ] {
            let stroke = Keystroke::parse_with_os(raw, os).unwrap();
            let got = classify_captured_keystroke(&stroke, os);
            assert_eq!(got, CapturedKeystroke::Captured(expected.to_owned()), "raw={raw}");
            assert!(Keystroke::parse_with_os(expected, os).is_ok());
        }

        let escape = Keystroke::parse_with_os("escape", OperatingSystem::Mac).unwrap();
        assert_eq!(
            classify_captured_keystroke(&escape, OperatingSystem::Mac),
            CapturedKeystroke::Cancel
        );

        let hatch = Keystroke::parse_with_os(super::ESCAPE_HATCH, OperatingSystem::Mac).unwrap();
        assert_eq!(
            classify_captured_keystroke(&hatch, OperatingSystem::Mac),
            CapturedKeystroke::EscapeHatch
        );

        for modifier in ["shift", "control", "alt", "platform", "function", "", " "] {
            let stroke = Keystroke {
                key: modifier.to_owned(),
                modifiers: Modifiers::none(),
                ..Default::default()
            };
            assert_eq!(
                classify_captured_keystroke(&stroke, OperatingSystem::Mac),
                CapturedKeystroke::Ignore,
                "modifier={modifier:?}"
            );
        }
    }
}
