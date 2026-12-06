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

use gpui::{App, KeyBinding, KeyBindingContextPredicate, NoAction};
use std::rc::Rc;
use herdr_shell::action::ShellAction;
use std::collections::BTreeMap;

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

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Binding {
    String(String),
    Object(serde_json::Map<String, serde_json::Value>),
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
    let mac = cfg!(target_os = "macos");
    let os = if mac {
        gpui::OperatingSystem::Mac
    } else if cfg!(target_os = "windows") {
        gpui::OperatingSystem::Windows
    } else {
        gpui::OperatingSystem::Linux
    };
    let separator = if mac { "" } else { " " };
    let [ctrl, alt, shift, platform, function] = if mac {
        ["⌃", "⌥", "⇧", "⌘", "Fn"]
    } else {
        ["Ctrl", "Alt", "⇧", "Super", "Fn"]
    };
    binding.split_whitespace().map(|stroke| {
        let Ok(gpui::Keystroke { modifiers, key, .. }) = gpui::Keystroke::parse_with_os(stroke, os) else {
            return stroke.to_owned();
        };
        let label: String = match key.as_str() {
            "control" => ctrl.into(),
            "alt" => alt.into(),
            "shift" => shift.into(),
            "platform" => platform.into(),
            "function" => function.into(),
            "escape" => "Esc".into(),
            "pageup" => "Page Up".into(),
            "pagedown" => "Page Down".into(),
            _ => {
                let mut chars = key.chars();
                chars.next().into_iter().flat_map(char::to_uppercase).chain(chars).collect()
            }
        };
        [
            modifiers.control.then_some(ctrl),
            modifiers.alt.then_some(alt),
            modifiers.shift.then_some(shift),
            modifiers.platform.then_some(platform),
            modifiers.function.then_some(function),
            Some(label.as_str()),
        ].into_iter().flatten().collect::<Vec<_>>().join(separator)
    }).collect::<Vec<_>>().join(", ")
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
    if action == "mod.open:start" {
        return "tab.new".into();
    }
    let command = |a: &str| crate::commands::find(a.split_once(':').map_or(a, |(n, _)| n)).is_some();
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

pub fn parse(text: &str, cx: &App) -> Result<Vec<KeyBinding>, String> {
    let sections: Sections = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for (section, keys) in &sections {
        let predicate = match tab(section) {
            Ok(c) => Some(Rc::new(c)),
            Err(e) => {
                problems.push(e);
                continue;
            }
        };
        for (keys, action) in keys {
            let string = match action {
                Binding::String(action) => Some(current(action)),
                Binding::Object(_) => None,
            };
            if let Some(action) = &string {
                if gone_mod(action) {
                    continue;
                }
                if !valid_action(action) {
                    problems.push(format!("{section}.{keys}: unknown action {action:?}"));
                    continue;
                }
                let base = action.split_once(':').map_or(action.as_str(), |(n, _)| n);
                if crate::commands::find(base).is_some_and(|c| c.control_only) {
                    problems.push(format!("{section}.{keys}: {base}: control-only command cannot be bound to a key"));
                    continue;
                }
            } else if let Binding::Object(value) = action
                && let Some(name) = value.get("command").and_then(serde_json::Value::as_str)
            {
                let resolved = current(name);
                if crate::commands::find(&resolved).is_some_and(|c| c.control_only) {
                    problems.push(format!("{section}.{keys}: {resolved}: control-only command cannot be bound to a key"));
                    continue;
                }
            }
            if keys == ESCAPE_HATCH {
                problems.push(format!("{ESCAPE_HATCH} is reserved for resetting Herdr"));
                continue;
            }
            let action: Box<dyn gpui::Action> = if let Binding::Object(value) = action {
                Box::new(CommandBinding { value: value.clone() })
            } else if string.as_deref() == Some("terminal") {
                // Off where this section applies; globally, simply not bound.
                if section == "global" {
                    continue;
                }
                Box::new(NoAction)
            } else {
                let action = string.as_ref().expect("string binding");
                #[cfg(target_os = "macos")]
                let native = crate::macos::action(action);
                #[cfg(not(target_os = "macos"))]
                let native: Option<Box<dyn gpui::Action>> = None;
                native.unwrap_or_else(|| Box::new(ShellAction::new(action.clone())))
            };
            let binding = KeyBinding::load_with_dummy_mapper(keys, action, predicate.clone(), false, None, cx.platform_info().os);
            match binding {
                Ok(b) => out.push(b),
                Err(e) => problems.push(format!("{section}.{keys}: {e}")),
            }
        }
    }
    if problems.is_empty() { Ok(out) } else { Err(problems.join("; ")) }
}

/// Validates keys text for the settings editor without installing bindings.
/// The result deliberately stays JSON-shaped because it is a private mod
/// bridge, not part of the public mod API.
pub fn validate_keys_text(text: &str, cx: &App) -> serde_json::Value {
    use serde_json::json;

    let sections: Sections = match serde_json::from_str(text) {
        Ok(sections) => sections,
        Err(error) => return json!({"ok": false, "loadable": false, "error": error.to_string(), "entries": []}),
    };
    let os = cx.platform_info().os;
    let mut entry_errors = Vec::new();
    let mut reserved_error = false;
    let mut entries = Vec::new();
    for (section, keys) in &sections {
        let predicate = match tab(section) {
            Ok(predicate) => Some(Rc::new(predicate)),
            Err(error) => {
                for raw_key in keys.keys() {
                    entries.push(json!({"section": section, "keys": raw_key, "normalized": null, "error": error}));
                }
                continue;
            }
        };
        for (raw_key, action) in keys {
            let mut error = None;
            let normalized = match KeyBinding::load_with_dummy_mapper(
                raw_key,
                Box::new(NoAction),
                predicate.clone(),
                false,
                None,
                os,
            ) {
                Ok(binding) => {
                    if binding.keystrokes().is_empty() {
                        error = Some("key shortcut cannot be empty".to_owned());
                    }
                    Some(
                        binding
                            .keystrokes()
                            .iter()
                            .map(|stroke| {
                                let inner = stroke.inner();
                                let mut parts = Vec::new();
                                if inner.modifiers.control {
                                    parts.push("ctrl");
                                }
                                if inner.modifiers.alt {
                                    parts.push("alt");
                                }
                                if inner.modifiers.shift {
                                    parts.push("shift");
                                }
                                if inner.modifiers.platform {
                                    parts.push("platform");
                                }
                                if inner.modifiers.function {
                                    parts.push("fn");
                                }
                                parts.push(inner.key.as_str());
                                parts.join("-")
                            })
                            .collect::<Vec<_>>()
                            .join(" "),
                    )
                }
                Err(parse_error) => {
                    error = Some(parse_error.to_string());
                    None
                }
            };
            if normalized.as_deref() == Some(ESCAPE_HATCH) {
                error = Some(format!("{ESCAPE_HATCH} is reserved for resetting Herdr"));
                reserved_error = true;
            }
            match action {
                Binding::String(action) => {
                    let action = current(action);
                    if gone_mod(&action) {
                        // A removed mod is intentionally ignored by the loader.
                    } else if !valid_action(&action) {
                        error = Some(format!("unknown action {action:?}"));
                    } else {
                        let base = action
                            .split_once(':')
                            .map_or(action.as_str(), |(name, _)| name);
                        if crate::commands::find(base).is_some_and(|command| command.control_only) {
                            error = Some(format!(
                                "{base}: control-only command cannot be bound to a key"
                            ));
                        }
                    }
                }
                Binding::Object(value) => {
                    let binding = CommandBinding {
                        value: value.clone(),
                    };
                    if let Err(message) = binding.command() {
                        error = Some(message);
                    }
                }
            }
            if let Some(message) = &error {
                entry_errors.push(format!("{section}.{raw_key}: {message}"));
            }
            entries.push(json!({
                "section": section,
                "keys": raw_key,
                "normalized": normalized,
                "error": error,
            }));
        }
    }
    let mut loadable_errors = parse(text, cx).err().into_iter().collect::<Vec<_>>();
    if reserved_error && !loadable_errors.iter().any(|error| error.contains("reserved")) {
        loadable_errors.push(format!("{ESCAPE_HATCH} is reserved for resetting Herdr"));
    }
    let loadable = loadable_errors.is_empty();
    let mut errors = Vec::new();
    for error in loadable_errors.into_iter().chain(entry_errors) {
        for fragment in error.split("; ").filter(|fragment| !fragment.is_empty()) {
            if !errors.iter().any(|existing| existing == fragment) {
                errors.push(fragment.to_owned());
            }
        }
    }
    json!({
        "ok": loadable && errors.is_empty(),
        "loadable": loadable,
        "error": (!errors.is_empty()).then(|| errors.join("; ")),
        "entries": entries,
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
        assert_eq!(super::current("mod.open:start"), "tab.new");
        assert_eq!(super::current("pane.zoom"), "pane.zoom");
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
            assert!(bindings.iter().any(|binding| binding.match_keystrokes(&[event.clone()]) == Some(false)));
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
        assert!(bindings.iter().any(|binding| binding.match_keystrokes(&[event.clone()]) == Some(false)));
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
            let error = cx
                .read(|cx| super::parse(&json!({"global": {"f6": command}}).to_string(), cx))
                .unwrap_err();
            assert!(error.contains("control-only"), "{command}: {error}");
            let object_error = cx
                .read(|cx| super::parse(&json!({"global": {"f6": {"command": command}}}).to_string(), cx))
                .unwrap_err();
            assert!(object_error.contains("control-only"), "{command} object: {object_error}");
        }
    }

    #[gpui::test]
    fn validate_keys_text_reports_native_key_contract_errors(cx: &mut gpui::TestAppContext) {
        use serde_json::json;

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
            (r#"{"global":{"":"app.help"}}"#, "key shortcut cannot be empty"),
            (r#"{"global":{"   ":"app.help"}}"#, "key shortcut cannot be empty"),
            (r#"{"global":{"\t\n":"app.help"}}"#, "key shortcut cannot be empty"),
            (r#"{"global":{"hyper-a":"app.help"}}"#, "Invalid keystroke"),
            (r#"{"unknown":{"ctrl-a":"app.help"}}"#, "unknown section"),
            (r#"{"global":{"ctrl-a":"not-a-command"}}"#, "unknown action"),
            (r#"{"global":{"ctrl-a":"browser.list"}}"#, "control-only"),
            (
                r#"{"global":{"ctrl-a":{"command":"app.help","args":null}}}"#,
                "args",
            ),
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
        assert_eq!(empty["entries"][0]["error"], json!("key shortcut cannot be empty"));

        let duplicate = cx.read(|cx| {
            super::validate_keys_text(r#"{"global":{"ctrl-a":"bad-one","ctrl-b":"bad-two"}}"#, cx)
        });
        let duplicate_error = duplicate["error"].as_str().unwrap();
        assert_eq!(duplicate_error.matches("unknown action").count(), 2, "{duplicate}");
        assert_eq!(duplicate_error.matches("bad-one").count(), 1, "{duplicate}");
        assert_eq!(duplicate_error.matches("bad-two").count(), 1, "{duplicate}");

        let chord = cx.read(|cx| super::validate_keys_text(r#"{"global":{"ctrl-k ctrl-s":"app.help"}}"#, cx));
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

        let malformed = cx.read(|cx| super::validate_keys_text("{", cx));
        assert_eq!(malformed["loadable"], json!(false));
        assert_eq!(malformed["ok"], json!(false));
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
