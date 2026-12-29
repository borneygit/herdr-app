//! What runs in a terminal, as people see it: a name, an icon and a tile.
//! One table for every mod: `defaults/programs.json` (built in), with the
//! person's `programs.json` in the home folder on top (entry by entry). The
//! shipped icons are written to `icons/` in the home folder (the app's;
//! rewritten when they change). Mods read the result as `program` on
//! panes, agents and terminals.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeMap;

const BUILT_IN: &str = include_str!("../defaults/programs.json");
include!(concat!(env!("OUT_DIR"), "/default_icons.rs"));

#[derive(Deserialize, Default)]
struct Table {
    #[serde(default)]
    shells: Vec<String>,
    #[serde(default)]
    interpreters: Vec<String>,
    #[serde(default)]
    programs: BTreeMap<String, Entry>,
}

#[derive(Deserialize, Serialize, Default, Clone)]
struct Entry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    /// A path in the home folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    /// A one-color glyph, drawn in `color` (or the text color); else a picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tint: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    /// Other process names (or agents' 7501 app names) for this entry.
    #[serde(default, rename = "match", skip_serializing_if = "Vec::is_empty")]
    also: Vec<String>,
    /// How to start it, for an agent people can start from a menu (`knownAgents()`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    run: Vec<String>,
}

impl Entry {
    fn over(&mut self, mine: Entry) {
        self.name = mine.name.or(self.name.take());
        self.icon = mine.icon.or(self.icon.take());
        self.tint = mine.tint.or(self.tint);
        self.tile = mine.tile.or(self.tile.take());
        self.color = mine.color.or(self.color.take());
        if !mine.also.is_empty() {
            self.also = mine.also;
        }
        if !mine.run.is_empty() {
            self.run = mine.run;
        }
    }
}

/// The agents people pick most, first in menus; the rest follow by name.
const AGENTS_FIRST: &[&str] = &["claude", "codex", "pi", "opencode", "cursor", "copilot", "amp", "gemini", "grok"];

/// Every agent the table can start (entries with `run`), most picked first:
/// `{ key, name, icon, tint, tile, color, run }`.
pub fn startable() -> Vec<Value> {
    TABLE.with(|t| {
        let t = t.borrow();
        let mut keys: Vec<&String> = t.programs.iter().filter(|(_, e)| !e.run.is_empty()).map(|(k, _)| k).collect();
        keys.sort_by_key(|k| (AGENTS_FIRST.iter().position(|f| f == k).unwrap_or(AGENTS_FIRST.len()), k.to_string()));
        keys.into_iter()
            .map(|k| {
                let e = &t.programs[k];
                let mut v = shown(k, e, None, false, true);
                v["run"] = json!(e.run);
                v
            })
            .collect()
    })
}

/// Which of `commands` this machine can start, asked of the shell agents start
/// in (so an app opened from the Dock finds what the person's terminal finds).
/// On another machine (`on`): its login/interactive shell, as remote agents start.
pub fn installed(commands: &[String], on: Option<&str>) -> Result<Vec<String>, String> {
    if commands.is_empty() {
        return Ok(Vec::new());
    }
    // Each found one as a marked line: an interactive shell may print its own
    // things (a prompt's escapes, a greeting) around the answer.
    let result = match on {
        Some(m) => {
            let argv = crate::remote_shell::check(commands);
            let result = match crate::mods::run_remote(m, &argv[0], &argv[1..], None) {
                Err(e) if e.contains("cannot start sh: program not found") => {
                    crate::mods::run_remote(m, "powershell.exe", &installed_powershell(commands), None)
                }
                r => r,
            };
            result.map(|(code, out, err)| (code, String::from_utf8_lossy(&out).into_owned(), String::from_utf8_lossy(&err).into_owned()))
        }
        None if cfg!(windows) && crate::wsl::active().is_none() => {
            // The core refreshes user/system PATH; the app may have inherited only the system PATH.
            let mut args = vec!["exec".into(), "--".into(), crate::window::shell()];
            args.extend(installed_powershell(commands));
            crate::mods::run_blocking(&crate::core_bin::path().to_string_lossy(), &args, None, std::time::Duration::from_secs(30))
        }
        None => return installed_here(&crate::window::shell(), commands),
    };
    installed_result(commands, result)
}

fn installed_here(shell: &str, commands: &[String]) -> Result<Vec<String>, String> {
    let limit = std::time::Duration::from_secs(30);
    let mode = if cfg!(target_os = "macos") || crate::wsl::active().is_some() { "-lic" } else { "-ic" };
    let line = installed_line(commands, base(shell) == "fish");
    installed_result(commands, crate::mods::run_blocking(shell, &[mode.into(), line], None, limit)).or_else(|err| {
        // A shell that can't run the check (nushell): sh searches the runtime PATH,
        // which is where agents for such shells start (`window::unix_agent_argv`).
        let sh = crate::mods::run_blocking("/bin/sh", &["-c".into(), installed_line(commands, false)], None, limit);
        installed_result(commands, sh).map_err(|_| err)
    })
}

fn installed_result(commands: &[String], result: Result<(i32, String, String), String>) -> Result<Vec<String>, String> {
    let (code, out, err) = result?;
    if code != 0 || !out.lines().any(|line| line == "herdr-check-complete") {
        return Err(format!("could not check installed agents (exit {code}): {}", err.trim()));
    }
    let found: std::collections::HashSet<&str> = out.split("herdr-has:").skip(1).filter_map(|s| s.split_whitespace().next()).collect();
    Ok(commands.iter().filter(|c| found.contains(c.as_str())).cloned().collect())
}

fn installed_powershell(commands: &[String]) -> Vec<String> {
    let list = commands.iter().map(|c| powershell_quote(c)).collect::<Vec<_>>().join(",");
    let script = format!(
        "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); foreach($c in @({list})){{ if(Get-Command $c -ErrorAction SilentlyContinue){{ \"herdr-has:$c\" }} }}; \"herdr-check-complete\""
    );
    vec!["-NoLogo".into(), "-Command".into(), script]
}

/// Check in the shell itself for functions, but not aliases (`"$@"` cannot run them).
fn installed_line(commands: &[String], fish: bool) -> String {
    let checks = commands
        .iter()
        .map(|c| {
            let word = format!("'{}'", c.replace('\'', "'\\''"));
            let unalias = if fish { String::new() } else { format!("unalias -- {word} 2>/dev/null; ") };
            format!("{unalias}command -v {word} >/dev/null 2>&1 && printf 'herdr-has:%s\\n' {word};")
        })
        .collect::<Vec<_>>()
        .join(" ");
    format!("{checks} printf '\\nherdr-check-complete\\n'")
}

thread_local! {
    static TABLE: RefCell<Table> = RefCell::new(serde_json::from_str(BUILT_IN).expect("defaults/programs.json"));
}

pub fn path() -> std::path::PathBuf {
    crate::mods::app_dir().join("programs.json")
}

/// Writes the shipped icons into the home folder.
pub fn install_icons() {
    let dir = crate::mods::app_dir().join("icons");
    let _ = std::fs::create_dir_all(&dir);
    for (name, bytes) in DEFAULT_ICONS {
        let file = dir.join(name);
        if std::fs::read(&file).ok().as_deref() != Some(*bytes) {
            let _ = crate::persist::write_atomic(&file, bytes);
        }
    }
}

/// Reads the person's table on top of the built-in one. Err: what's wrong with their file.
pub fn load() -> Result<(), String> {
    let mut table: Table = serde_json::from_str(BUILT_IN).expect("defaults/programs.json");
    let result = match std::fs::read_to_string(path()) {
        Err(_) => Ok(()),
        Ok(text) => match serde_json::from_str::<Table>(&text) {
            Err(e) => Err(format!("programs.json: {e}")),
            Ok(mine) => {
                table.shells.extend(mine.shells);
                table.interpreters.extend(mine.interpreters);
                for (key, entry) in mine.programs {
                    table.programs.entry(key).or_default().over(entry);
                }
                Ok(())
            }
        },
    };
    TABLE.with(|t| *t.borrow_mut() = table);
    result
}

/// How a terminal shows: from the agent's own report (`app`), else the
/// program it runs (`argv`). `{ key, name, icon, tint, tile, color, shell, agent }`.
pub fn of(app: Option<&str>, argv: &[String]) -> Value {
    TABLE.with(|t| resolve(&t.borrow(), app, argv))
}

/// The agent a close would interrupt, from a live terminal's core record.
pub(crate) fn live_agent(record: &Value) -> Option<String> {
    if record["state"] == "finished" {
        return None;
    }
    let reported = record
        .pointer("/report/app")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|app| !app.is_empty());
    let foreground = &record["foreground"];
    if foreground.is_null()
        && let Some(app) = reported
    {
        return Some(name(app));
    }
    let program = TABLE.with(|t| {
        let table = t.borrow();
        if foreground.is_null() {
            command_kind(&table, &terminal_argv(&record["argv"]))
        } else {
            foreground_kind(&table, foreground)
        }
    });
    match program {
        CommandKind::Agent(name) => Some(name),
        CommandKind::Unknown => reported.map(name),
        CommandKind::Shell | CommandKind::Tool => None,
    }
}

enum CommandKind {
    Agent(String),
    Shell,
    Tool,
    Unknown,
}

fn terminal_argv(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn foreground_kind(t: &Table, foreground: &Value) -> CommandKind {
    let mut argv = terminal_argv(&foreground["argv"]);
    let name = foreground["name"].as_str().filter(|name| !name.is_empty());
    // An interactive foreground shell supersedes both a stale report and the
    // original agent launch. Core may only have the shell's process name.
    let shell = name.filter(|name| shell_name(t, name));
    if let Some(shell) = shell {
        match argv.first_mut() {
            Some(first) if !shell_name(t, first) => *first = shell.to_owned(),
            None => argv.push(shell.to_owned()),
            _ => {}
        }
    }
    match command_kind(t, &argv) {
        CommandKind::Unknown if shell.is_none() => name
            .map(|name| command_kind(t, &[name.to_owned()]))
            .unwrap_or(CommandKind::Unknown),
        kind => kind,
    }
}

fn shell_name(t: &Table, name: &str) -> bool {
    let bin = base(name);
    t.shells.iter().any(|shell| shell.eq_ignore_ascii_case(bin)) || matches!(bin, "ash" | "mksh")
}

fn command_kind(t: &Table, argv: &[String]) -> CommandKind {
    let Some(first) = argv.first().map(|word| base(word)) else {
        return CommandKind::Unknown;
    };
    if shell_name(t, first) {
        return shell_program(t, first, argv);
    }
    let interpreted = interpreted_program(t, first, &argv[1..]);
    let entry = interpreted.or_else(|| find(t, first));
    match entry {
        Some((key, entry))
            if !entry.run.is_empty()
                || matches!(key, "agent" | "command-code" | "prime-agent" | "ollama") =>
        {
            CommandKind::Agent(entry.name.clone().unwrap_or_else(|| key.to_owned()))
        }
        Some(("shell", _)) => CommandKind::Shell,
        Some(("program", _)) => CommandKind::Unknown,
        Some(_) if interpreted.is_none() && is_interpreter(t, first) => {
            CommandKind::Unknown
        }
        Some(_) => CommandKind::Tool,
        None => CommandKind::Unknown,
    }
}

fn shell_program(t: &Table, shell: &str, argv: &[String]) -> CommandKind {
    if let Some(command) = herdr_shell_command(t, argv) {
        return command_kind(t, command);
    }
    let shell = shell.to_ascii_lowercase();
    let powershell = matches!(shell.as_str(), "pwsh" | "powershell");
    let mut args = argv[1..].iter().enumerate();
    while let Some((i, arg)) = args.next() {
        let flag = arg.to_ascii_lowercase();
        let command_flag = match shell.as_str() {
            "cmd" => matches!(flag.as_str(), "/c" | "/k"),
            "pwsh" | "powershell" => {
                matches!(flag.as_str(), "-c" | "-command" | "-commandwithargs")
            }
            _ => {
                matches!(flag.as_str(), "--command" | "--commands")
                    || (arg.starts_with('-') && !arg.starts_with("--") && arg.contains('c'))
            }
        };
        if command_flag {
            let Some((_, line)) = args.next() else {
                return CommandKind::Shell;
            };
            return command_kind(t, &command_words(line));
        }
        if (powershell
            && matches!(
                flag.as_str(),
                "-executionpolicy"
                    | "-inputformat"
                    | "-outputformat"
                    | "-workingdirectory"
                    | "-configurationname"
            ))
            || matches!(
                arg.as_str(),
                "-o" | "+o" | "-O" | "+O" | "--rcfile" | "--init-file" | "--init-command" | "-C"
            )
        {
            args.next();
        } else if !arg.starts_with(['-', '+']) && (shell != "cmd" || !arg.starts_with('/')) {
            return command_kind(t, &argv[i + 1..]);
        }
    }
    CommandKind::Shell
}

fn command_words(line: &str) -> Vec<String> {
    if let Some(words) = powershell_words(line) {
        return words;
    }
    // Read the first simple command only. Shell operators or expansions may
    // change what runs, so we use the foreground/report in that case.
    static WORD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"^[ \t]*(?:"([^"$]+)"|'([^']+)'|([^\s;&|<>"'$\x60]+))"#)
            .expect("simple shell word")
    });
    let mut rest = line.trim_start();
    let mut words = Vec::new();
    while let Some(word) = WORD.captures(rest) {
        rest = &rest[word.get_match().end()..];
        if !rest.is_empty() && !rest.starts_with([' ', '\t', '\n', ';', '&', '|', '<', '>']) {
            break;
        }
        if let Some(value) = word.get(1).or_else(|| word.get(2)).or_else(|| word.get(3)) {
            words.push(value.as_str().to_owned());
        }
        if !rest.starts_with([' ', '\t']) {
            break;
        }
    }
    if words.first().is_some_and(|word| word == "exec") {
        words.remove(0);
    }
    words
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) struct ProgramIconSpec {
    pub key: String,
    pub icon: String,
    pub tint: bool,
    pub tile: Option<String>,
    pub color: Option<String>,
}

/// Resolves an agent's `app` string into icon metadata, falling back to `"agent"` (never `"shell"`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn agent_icon_spec(app: Option<&str>) -> ProgramIconSpec {
    TABLE.with(|t| {
        let t = t.borrow();
        let fallback = t.programs.get("agent");
        let resolved = app
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .and_then(|a| find(&t, a));
        let (key, entry) = match resolved {
            Some((key, entry)) => (key, Some(entry)),
            None => ("agent", fallback),
        };
        ProgramIconSpec {
            key: key.to_owned(),
            icon: entry
                .and_then(|e| e.icon.clone())
                .or_else(|| fallback.and_then(|e| e.icon.clone()))
                .unwrap_or_else(|| "icons/agent.svg".to_owned()),
            tint: entry.and_then(|e| e.tint).unwrap_or(true),
            tile: entry
                .and_then(|e| e.tile.clone())
                .or_else(|| fallback.and_then(|e| e.tile.clone())),
            color: entry
                .and_then(|e| e.color.clone())
                .or_else(|| fallback.and_then(|e| e.color.clone())),
        }
    })
}

/// Loads icon bytes safely from `app_dir` (when unsealed) or built-in `DEFAULT_ICONS`, rejecting traversal.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn icon_bytes(rel_path: &str) -> Option<Vec<u8>> {
    if rel_path.is_empty() || rel_path.contains('\\') {
        return None;
    }
    let path = std::path::Path::new(rel_path);
    if path.is_absolute()
        || path
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    if !crate::workspace_source::WorkspaceSource::is_build_sealed()
        && let Ok(bytes) = std::fs::read(crate::mods::app_dir().join(path))
        && !bytes.is_empty()
    {
        return Some(bytes);
    }
    let file = rel_path.strip_prefix("icons/")?;
    DEFAULT_ICONS
        .iter()
        .find(|(name, _)| *name == file)
        .map(|(_, bytes)| (*bytes).to_vec())
}

/// How the app calls an agent ("Kiro finished"), from its 7501 `app`: the
/// name `of` shows for it (the person's `programs.json` included), else the `app`.
pub fn name(app: &str) -> String {
    TABLE.with(|t| find(&t.borrow(), app).map(|(key, e)| e.name.clone().unwrap_or_else(|| key.to_owned()))).unwrap_or_else(|| app.to_owned())
}

/// Known identity strings (raw app id, display name, canonical key, aliases, run binary)
/// for filtering out an agent's own name from task titles.
pub(crate) fn identity_terms(app: &str) -> Vec<String> {
    let trimmed = app.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut terms = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push = |value: &str| {
        let value = value.trim();
        if !value.is_empty() && seen.insert(value.to_lowercase()) {
            terms.push(value.to_owned());
        }
    };
    push(trimmed);
    TABLE.with(|t| {
        let t = t.borrow();
        if let Some((key, entry)) = find(&t, trimmed) {
            if let Some(display) = entry.name.as_deref() {
                push(display);
            }
            push(key);
            for alias in &entry.also {
                push(alias);
            }
            if let Some(bin) = entry.run.first() {
                push(bin);
            }
        }
    });
    terms
}

/// An agent's 7501 `app` as a name Herdr ships (`claude` for `claude-code`),
/// else `other` (`unknown` when it gave none): never the person's own words.
pub fn agent_name(app: Option<&str>) -> String {
    static NAMES: std::sync::OnceLock<BTreeMap<String, String>> = std::sync::OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let table: Table = serde_json::from_str(BUILT_IN).expect("defaults/programs.json");
        let mut names = BTreeMap::new();
        for (key, e) in &table.programs {
            for alias in &e.also {
                names.insert(alias.to_lowercase(), key.clone());
            }
            names.insert(key.to_lowercase(), key.clone());
        }
        // Cursor's CLI is `agent`; keep that alias over the generic `agent` key.
        if let Some(cursor) = table.programs.get("cursor") {
            for alias in &cursor.also {
                names.insert(alias.to_lowercase(), "cursor".into());
            }
        }
        names
    });
    match app.map(str::trim).filter(|a| !a.is_empty()) {
        None => "unknown".into(),
        Some(a) => names.get(&a.to_lowercase()).cloned().unwrap_or_else(|| "other".into()),
    }
}

fn base(s: &str) -> &str {
    let s = s.rsplit(['/', '\\']).next().unwrap_or(s);
    let s = s.trim_start_matches('-');
    // Windows: `pwsh.exe` is `pwsh`.
    match s.len().checked_sub(4) {
        Some(i) if s.is_char_boundary(i) && s[i..].eq_ignore_ascii_case(".exe") => &s[..i],
        _ => s,
    }
}

/// PowerShell's single quotes, which include the curly ones.
const PS_QUOTES: [char; 5] = ['\'', '\u{2018}', '\u{2019}', '\u{201A}', '\u{201B}'];

/// `& 'prog' 'arg 1'`: a command for PowerShell's `-Command`, each word quoted.
pub fn powershell_line(cmd: &[String]) -> String {
    format!("& {}", cmd.iter().map(|w| powershell_quote(w)).collect::<Vec<_>>().join(" "))
}

pub(crate) fn powershell_quote(word: &str) -> String {
    let mut s = String::from("'");
    for ch in word.chars() {
        if PS_QUOTES.contains(&ch) {
            s.push(ch);
        }
        s.push(ch);
    }
    s + "'"
}

/// The words back from `powershell_line`.
fn powershell_words(line: &str) -> Option<Vec<String>> {
    let mut chars = line.strip_prefix("& ")?.chars().peekable();
    let mut words = Vec::new();
    while let Some(c) = chars.next() {
        if c == ' ' {
            continue;
        }
        if !PS_QUOTES.contains(&c) {
            return None;
        }
        let mut w = String::new();
        while let Some(ch) = chars.next() {
            if PS_QUOTES.contains(&ch) {
                if chars.peek().is_some_and(|n| PS_QUOTES.contains(n)) {
                    w.push(chars.next().unwrap_or(ch));
                    continue;
                }
                break;
            }
            w.push(ch);
        }
        words.push(w);
    }
    Some(words)
}

fn find<'a>(t: &'a Table, name: &str) -> Option<(&'a str, &'a Entry)> {
    let lower = name.to_lowercase();
    let by_key = t.programs.iter().find(|(k, _)| k.as_str() == name || k.to_lowercase() == lower);
    let by_match = t.programs.iter().find(|(_, e)| e.also.iter().any(|a| a == name || a.to_lowercase() == lower));
    // An explicit key wins — including a person's own `programs.json` entry —
    // except the generic `agent` fallback, which yields to a `match` (Cursor's
    // CLI process is named `agent`).
    match (by_key, by_match) {
        (Some((k, _)), Some((mk, me))) if k.as_str() == "agent" => Some((mk.as_str(), me)),
        (Some((k, e)), _) => Some((k.as_str(), e)),
        (None, Some((k, e))) => Some((k.as_str(), e)),
        (None, None) => None,
    }
}

fn herdr_shell_command<'a>(t: &Table, argv: &'a [String]) -> Option<&'a [String]> {
    // The app starts commands in the person's shell: `zsh -ic '"$@"; exec "$0" -i' zsh <cmd>...`,
    // or fish's `command $argv[2..]; exec $argv[1] -i`; on macOS both as login shells (`-lic`, `-li`).
    (argv.len() > 4
        && t.shells.iter().any(|s| s == base(&argv[0]))
        && argv[1].starts_with('-')
        && argv[1].ends_with('c')
        && (argv[2].contains("\"$@\"")
            || matches!(
                argv[2].as_str(),
                "command $argv[2..]; exec $argv[1] -i" | "command $argv[2..]; exec $argv[1] -li"
            )))
    .then(|| &argv[4..])
}

fn is_versioned_python(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower
        .strip_prefix("python3.")
        .is_some_and(|minor| !minor.is_empty() && minor.bytes().all(|b| b.is_ascii_digit()))
}

fn is_interpreter(t: &Table, name: &str) -> bool {
    if t.interpreters.iter().any(|i| i.eq_ignore_ascii_case(name)) {
        return true;
    }
    is_versioned_python(name)
        && t.interpreters
            .iter()
            .any(|i| i.eq_ignore_ascii_case("python3") || i.eq_ignore_ascii_case("python"))
}

fn interpreted_program<'a>(
    t: &'a Table,
    first: &str,
    args: &[String],
) -> Option<(&'a str, &'a Entry)> {
    // `node .../vite.js dev`, `npx vite`, `uv run pytest`: the program they run, when it's known.
    if !is_interpreter(t, first) {
        return None;
    }
    args.iter().filter(|a| !a.starts_with('-')).find_map(|arg| {
        // A script's name without its extension (`vite.js`), never a module path (`http.server`).
        let name = base(arg);
        let stem = [".js", ".mjs", ".cjs", ".ts", ".py", ".rb"]
            .iter()
            .find_map(|x| name.strip_suffix(x))
            .unwrap_or(name);
        find(t, stem).filter(|(k, _)| !is_interpreter(t, k))
    })
}

fn resolve(t: &Table, app: Option<&str>, argv: &[String]) -> Value {
    if let Some(app) = app.filter(|a| !a.is_empty()) {
        return match find(t, app) {
            Some((key, e)) => shown(key, e, None, false, true),
            None => shown("agent", t.programs.get("agent").unwrap_or(&Entry::default()), Some(app), false, true),
        };
    }
    if let Some(command) = herdr_shell_command(t, argv) {
        return resolve(t, None, command);
    }
    // On Windows: `pwsh -NoExit -Command "& 'codex' ..."`.
    if argv.len() == 4
        && t.shells.iter().any(|s| s == base(&argv[0]))
        && argv[1] == "-NoExit"
        && argv[2] == "-Command"
        && let Some(words) = powershell_words(&argv[3])
    {
        return resolve(t, None, &words);
    }
    let Some(first) = argv.first().map(|a| base(a)) else {
        return shown("shell", t.programs.get("shell").unwrap_or(&Entry::default()), None, true, false);
    };
    if let Some((key, e)) = interpreted_program(t, first, &argv[1..]) {
        return shown(key, e, None, false, false);
    }
    if let Some((key, e)) = find(t, first) {
        return shown(key, e, None, false, false);
    }
    if t.shells.iter().any(|s| s == first) {
        return shown("shell", t.programs.get("shell").unwrap_or(&Entry::default()), Some(first), true, false);
    }
    let mut e = t.programs.get("program").cloned().unwrap_or_default();
    e.tile = Some(hash_color(first).into());
    e.color = Some("#ffffff".into());
    shown("program", &e, Some(first), false, false)
}

fn shown(key: &str, e: &Entry, name: Option<&str>, shell: bool, agent: bool) -> Value {
    json!({
        "key": key,
        "name": name.map(str::to_owned).or_else(|| e.name.clone()).unwrap_or_else(|| key.to_owned()),
        "icon": e.icon,
        "tint": e.tint.unwrap_or(true),
        "tile": e.tile,
        "color": e.color,
        "shell": shell,
        "agent": agent,
    })
}

/// A color for a program nobody listed, the same every time.
fn hash_color(s: &str) -> &'static str {
    const PALETTE: [&str; 8] = ["#6d5bd0", "#2f80ed", "#0f9d8a", "#d9822b", "#c2417d", "#3a7d44", "#8a5a44", "#4e5d94"];
    let h = s.bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
    PALETTE[(h % PALETTE.len() as u32) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t() -> Table {
        serde_json::from_str(BUILT_IN).unwrap()
    }
    fn key(app: Option<&str>, argv: &[&str]) -> String {
        let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
        resolve(&t(), app, &argv)["key"].as_str().unwrap().to_owned()
    }

    #[test]
    fn live_agent_uses_current_program_or_a_report_for_opaque_foreground() {
        for (record, expected) in [
            (
                json!({"foreground": {"argv": ["/bin/claude"]}}),
                "Claude Code",
            ),
            (json!({"foreground": {"name": "agent"}}), "Cursor"),
            (
                json!({"foreground": {"name": "command-code"}}),
                "Command Code",
            ),
            (json!({"foreground": {"name": "prime-agent"}}), "Prime"),
            (json!({"foreground": {"name": "ollama"}}), "Ollama"),
            (
                json!({"foreground": {"argv": ["zsh", "-lic", "\"$@\"; exec \"$0\" -li", "zsh", "codex"]}}),
                "Codex",
            ),
            (
                json!({"foreground": {"argv": ["bash", "-c", "exec node '/with spaces/claude.js'"]}}),
                "Claude Code",
            ),
            (
                json!({"foreground": {"argv": ["pwsh.exe", "-NoLogo", "-NoExit", "-Command", "& 'pi'"]}}),
                "Pi",
            ),
            (
                json!({"foreground": {"argv": ["cmd.exe", "/d", "/c", "codex"]}}),
                "Codex",
            ),
            (
                json!({"foreground": {"argv": ["node", "/tools/codex.js"]}}),
                "Codex",
            ),
            (
                json!({"foreground": {"argv": ["node", "custom.js"]}, "report": {"app": "claude-code"}}),
                "Claude Code",
            ),
            (
                json!({"foreground": {"argv": ["npx", "unlisted"]}, "report": {"app": "claude-code"}}),
                "Claude Code",
            ),
            (
                json!({"foreground": {"name": "internal-tool"}, "report": {"app": "Team Agent"}}),
                "Team Agent",
            ),
            (json!({"foreground": null, "argv": ["pi"]}), "Pi"),
            (
                json!({"argv": ["zsh", "-lic", "\"$@\"; exec \"$0\" -li", "zsh", "codex"]}),
                "Codex",
            ),
        ] {
            assert_eq!(live_agent(&record).as_deref(), Some(expected), "{record}");
        }
    }

    #[test]
    fn live_agent_uses_the_configured_program_display_name() {
        let mut table = t();
        table.programs.insert(
            "work-agent".into(),
            Entry {
                name: Some("Work Agent".into()),
                run: vec!["work-agent".into()],
                ..Entry::default()
            },
        );
        let old = TABLE.with(|t| t.replace(table));
        let agent = live_agent(&json!({"foreground": {"argv": ["work-agent"]}}));
        TABLE.with(|t| t.replace(old));
        assert_eq!(agent.as_deref(), Some("Work Agent"));
    }

    #[test]
    fn live_agent_ignores_stale_reports_after_exit_or_when_a_known_tool_takes_over() {
        for foreground in [
            json!({"argv": ["-zsh", "-li"]}),
            json!({"name": "/bin/bash", "argv": []}),
            json!({"name": "zsh", "argv": ["unknown"]}),
            json!({"argv": ["fish", "-l"]}),
            json!({"argv": ["bash", "--rcfile", "/tmp/my-bashrc", "-i"]}),
            json!({"name": "dash"}),
            json!({"name": "nu"}),
            json!({"argv": ["C:\\Windows\\pwsh.exe", "-ExecutionPolicy", "Bypass", "-NoLogo"]}),
            json!({"name": "powershell.exe"}),
            json!({"argv": ["cmd.exe", "/q"]}),
            json!({"argv": ["vim", "file.txt"]}),
            json!({"name": "htop"}),
            json!({"argv": ["bash", "-c", "vim file.txt"]}),
            json!({"argv": ["node", "/tools/vite.js"]}),
        ] {
            let record = json!({
                "foreground": foreground,
                "argv": ["zsh", "-ic", "\"$@\"; exec \"$0\" -i", "zsh", "codex"],
                "report": {"app": "codex"},
            });
            assert_eq!(live_agent(&record), None, "{record}");
        }
        for record in [
            json!({"argv": ["/bin/zsh"]}),
            json!({"foreground": {"argv": ["vim"]}}),
            json!({"foreground": {"argv": ["unlisted-tool"]}, "report": {"app": " "}}),
            json!({"state": "finished", "foreground": {"argv": ["claude"]}, "report": {"app": "claude"}}),
        ] {
            assert_eq!(live_agent(&record), None, "{record}");
        }
    }

    #[test]
    fn powershell_words_survive_quotes() {
        let words: Vec<String> = ["pi", "it's \u{2019}fine\u{2019}", "", "a  b"].map(String::from).to_vec();
        let line = powershell_line(&words);
        assert_eq!(line, "& 'pi' 'it''s \u{2019}\u{2019}fine\u{2019}\u{2019}' '' 'a  b'");
        assert_eq!(powershell_words(&line), Some(words));
    }

    #[test]
    fn powershell_checks_keep_command_names_literal() {
        let argv = installed_powershell(&["claude".into(), "missing'command; $x".into(), "O’Brien".into()]);
        assert_eq!(argv[..2], ["-NoLogo", "-Command"]);
        assert!(argv[2].contains("@('claude','missing''command; $x','O’’Brien')"));
        assert!(argv[2].contains("[Console]::OutputEncoding"));
    }

    #[cfg(windows)]
    #[test]
    fn powershell_finds_installed_commands() {
        let commands = ["cmd.exe".into(), "herdr_missing_agent_440".into()];
        let result = crate::mods::run_blocking("powershell.exe", &installed_powershell(&commands), None, std::time::Duration::from_secs(30));
        assert_eq!(installed_result(&commands, result).unwrap(), ["cmd.exe"]);
    }

    #[test]
    fn agents_shells_tools_and_what_interpreters_run() {
        assert_eq!(key(Some("claude-code"), &["/bin/zsh"]), "claude");
        assert_eq!(key(Some("grok-build"), &["/bin/zsh"]), "grok");
        assert_eq!(key(Some("goose"), &["/bin/zsh"]), "goose");
        assert_eq!(key(None, &["goose"]), "goose");
        assert_eq!(key(None, &["agent"]), "cursor");
        assert_eq!(key(Some("agent"), &[]), "cursor");
        assert_eq!(key(Some("cursor-agent"), &[]), "cursor");
        assert_eq!(key(Some("newagent"), &[]), "agent");
        assert!(startable().iter().any(|a| a["key"] == "cursor" && a["run"] == json!(["agent"])));
        // A person's own key still beats a built-in `match` (python matches python3).
        let mut personal = t();
        personal.programs.insert(
            "python3".into(),
            Entry { name: Some("Project Python".into()), ..Entry::default() },
        );
        assert_eq!(resolve(&personal, None, &["python3".into()])["key"], "python3");
        assert_eq!(resolve(&personal, None, &["python3".into()])["name"], "Project Python");
        assert_eq!(key(None, &["/bin/zsh"]), "shell");
        assert_eq!(key(None, &["-zsh"]), "shell");
        assert_eq!(key(None, &["nvim", "x.rs"]), "nvim");
        assert_eq!(key(None, &["vi"]), "vim");
        assert_eq!(key(None, &["node", "/x/node_modules/.bin/vite", "dev"]), "vite");
        assert_eq!(key(None, &["npx", "vitest"]), "vitest");
        assert_eq!(key(None, &["node", "server.js"]), "node");
        assert_eq!(key(None, &["python3", "-m", "http.server", "8799"]), "python");
        assert_eq!(key(None, &["uv", "run", "pytest"]), "pytest");
        assert_eq!(key(None, &["mytool"]), "program");
        assert_eq!(key(None, &["/bin/zsh", "-ic", "\"$@\"; exec \"$0\" -i", "/bin/zsh", "vi", "x"]), "vim");
        assert_eq!(key(None, &["/usr/bin/fish", "-ic", "command $argv[2..]; exec $argv[1] -i", "/usr/bin/fish", "vi", "x"]), "vim");
        // macOS starts agents from a login shell (`-lic`, then `exec fish -li`).
        assert_eq!(key(None, &["/bin/zsh", "-lic", "\"$@\"; exec \"$0\" -li", "/bin/zsh", "cursor-agent"]), "cursor");
        assert_eq!(key(None, &["/opt/homebrew/bin/fish", "-lic", "command $argv[2..]; exec $argv[1] -li", "/opt/homebrew/bin/fish", "cursor-agent"]), "cursor");
        let line = powershell_line(&["codex".into(), "fix it".into()]);
        assert_eq!(key(None, &["pwsh.exe", "-NoExit", "-Command", &line]), "codex");
        assert_eq!(key(None, &[r"C:\Program Files\PowerShell\7\pwsh.exe", "-NoExit", "-Command", &line]), "codex");
        assert_eq!(key(None, &[r"C:\Program Files\PowerShell\7\pwsh.exe"]), "shell");
        assert_eq!(key(None, &[r"C:\Windows\powershell.exe"]), "shell");
    }

    #[cfg(unix)]
    #[test]
    fn installed_checks_functions_and_quoted_names_but_not_aliases() {
        let commands = ["issue57_function", "issue57_alias", "printf", "missing'command; false"].map(String::from);
        let line = installed_line(&commands, false);
        let out = std::process::Command::new("sh")
            .args(["-c", &format!("issue57_function() {{ :; }}; alias issue57_alias='printf alias'; {line}")])
            .output()
            .unwrap();
        assert!(out.status.success());
        assert_eq!(installed_result(&commands, Ok((0, String::from_utf8(out.stdout).unwrap(), String::new()))).unwrap(), ["issue57_function", "printf"]);
    }

    #[cfg(unix)]
    #[test]
    fn the_check_runs_in_the_persons_shell_and_falls_back_to_sh_only_when_it_cannot() {
        use std::os::unix::fs::PermissionsExt;
        let temp = if cfg!(target_os = "linux") { std::path::PathBuf::from("/var/tmp") } else { std::env::temp_dir() };
        let dir = temp.join(format!("herdr-other-shell-check-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("rc")).unwrap();
        let script = |name: &str, body: &str| {
            let path = dir.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path.to_string_lossy().into_owned()
        };
        // Only the person's shell can find it: its rc adds `rc` to PATH.
        script("rc/issue240-rc-agent", "");
        // A sh-compatible shell under a name nothing knows; and nushell, which rejects sh syntax.
        let posix = script("mksh-custom", &format!("PATH={}:$PATH exec /bin/sh \"$@\"", dir.join("rc").display()));
        let nu = script("nu", "echo \"Error: nu::parser::shell_outerr\" >&2\nexit 1");
        let commands = ["sh", "issue240-rc-agent", "issue240-missing-agent"].map(String::from);
        let (posix, nu) = (installed_here(&posix, &commands), installed_here(&nu, &commands));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(posix.unwrap(), ["sh", "issue240-rc-agent"]);
        assert_eq!(nu.unwrap(), ["sh"]);
    }

    #[test]
    fn installed_check_failures_are_not_missing_agents() {
        let commands = ["claude".into()];
        assert_eq!(installed_result(&commands, Ok((0, "\nherdr-check-complete\n".into(), String::new()))).unwrap(), Vec::<String>::new());
        assert!(installed_result(&commands, Err("machine offline".into())).unwrap_err().contains("machine offline"));
        for (code, output) in [(1, "herdr-check-complete\n"), (0, ""), (0, "herdr-has:claude\n")] {
            assert!(installed_result(&commands, Ok((code, output.into(), "shell failed".into()))).is_err());
        }
    }

    #[test]
    fn every_entry_has_its_icon() {
        for (k, e) in t().programs {
            let icon = e.icon.unwrap_or_else(|| panic!("{k} has no icon"));
            let file = icon.strip_prefix("icons/").unwrap();
            assert!(DEFAULT_ICONS.iter().any(|(n, _)| *n == file), "{k}: {icon} not shipped");
        }
    }

    #[test]
    fn agent_icon_spec_resolves_known_agents_and_falls_back_to_agent() {
        for app in ["claude-code", "claude"] {
            let spec = agent_icon_spec(Some(app));
            assert_eq!(spec.key, "claude");
            assert_eq!(spec.icon, "icons/claude.svg");
            assert!(!spec.tint);
            assert_eq!(spec.tile.as_deref(), Some("#1c1d21"));
        }

        let codex = agent_icon_spec(Some("codex"));
        assert_eq!(codex.key, "codex");
        assert_eq!(codex.icon, "icons/codex.svg");
        assert!(!codex.tint);

        let pi = agent_icon_spec(Some("pi"));
        assert_eq!(pi.key, "pi");
        assert_eq!(pi.icon, "icons/pi.svg");
        assert!(pi.tint);
        assert_eq!(pi.color.as_deref(), Some("#ffffff"));

        for app in [Some("unknown-agent"), Some(""), Some("   "), None] {
            let fallback = agent_icon_spec(app);
            assert_eq!(fallback.key, "agent");
            assert_eq!(fallback.icon, "icons/agent.svg");
            assert!(fallback.tint);
            assert_eq!(fallback.tile.as_deref(), Some("#1c1d21"));
            assert_eq!(fallback.color.as_deref(), Some("#d6d8db"));
        }
    }

    #[test]
    fn icon_bytes_loads_shipped_icons_and_rejects_traversal() {
        for path in [
            "icons/claude.svg",
            "icons/codex.svg",
            "icons/pi.svg",
            "icons/agent.svg",
        ] {
            let bytes = icon_bytes(path).unwrap_or_else(|| panic!("missing icon bytes for {path}"));
            let text = std::str::from_utf8(&bytes).unwrap();
            assert!(text.contains("<svg"), "{path} did not contain <svg");
        }

        for bad in [
            "icons/does-not-exist.svg",
            "",
            "../Cargo.toml",
            "/etc/passwd",
            "icons/../Cargo.toml",
            r"icons\..\secret",
        ] {
            assert_eq!(icon_bytes(bad), None, "expected None for {bad:?}");
        }
    }

    #[test]
    fn identity_terms_collects_canonical_name_aliases_and_run_binary() {
        let agy = identity_terms("agy");
        assert!(agy.iter().any(|t| t.eq_ignore_ascii_case("Antigravity")));
        assert!(agy.iter().any(|t| t == "agy"));

        let antigravity = identity_terms("antigravity");
        assert!(antigravity.iter().any(|t| t.eq_ignore_ascii_case("Antigravity")));
        assert!(antigravity.iter().any(|t| t == "agy"));

        let claude = identity_terms("claude-code");
        assert!(claude.iter().any(|t| t == "Claude Code"));
        assert!(claude.iter().any(|t| t == "claude"));
        assert!(claude.iter().any(|t| t == "claude-code"));

        assert!(identity_terms("   ").is_empty());
    }

    #[test]
    fn freehand_program_entry_and_icon_without_legacy_aliases() {
        let agents = startable();
        let first_keys: Vec<&str> = agents
            .iter()
            .take(9)
            .filter_map(|a| a["key"].as_str())
            .collect();
        assert_eq!(
            first_keys,
            [
                "claude", "codex", "pi", "opencode", "cursor", "copilot", "amp", "gemini", "grok"
            ]
        );

        let entry = agents
            .iter()
            .find(|a| a["key"] == "freehand")
            .expect("freehand should be in startable()");
        assert_eq!(entry["name"], "Freehand");
        assert_eq!(entry["icon"], "icons/freehand.svg");
        assert_eq!(entry["tint"], false);
        assert_eq!(entry["tile"], "#1c1d21");
        assert_eq!(entry["color"], "#ffffff");
        assert_eq!(entry["run"], json!(["freehand"]));

        assert_eq!(
            of(Some("freehand"), &["/bin/zsh".into()])["key"],
            "freehand"
        );
        assert_eq!(of(None, &["freehand".into()])["key"], "freehand");
        assert_eq!(agent_name(Some("freehand")), "freehand");
        assert_eq!(agent_name(Some("freehands")), "other");
        assert_eq!(of(Some("freehands"), &[])["key"], "agent");

        let spec = agent_icon_spec(Some("freehand"));
        assert_eq!(spec.key, "freehand");
        assert_eq!(spec.icon, "icons/freehand.svg");
        assert!(!spec.tint);
        assert_eq!(spec.tile.as_deref(), Some("#1c1d21"));
        assert_eq!(spec.color.as_deref(), Some("#ffffff"));

        let bytes = icon_bytes("icons/freehand.svg").expect("freehand icon bytes");
        let svg = std::str::from_utf8(&bytes).expect("valid utf-8 svg");
        assert!(svg.contains("<svg"));
        assert!(svg.contains("radialGradient"));

        let terms = identity_terms("freehand");
        assert!(terms.iter().any(|t| t == "freehand"));
        assert!(terms.iter().any(|t| t.eq_ignore_ascii_case("Freehand")));
        assert!(!terms.iter().any(|t| t.eq_ignore_ascii_case("freehands")));
    }

    #[test]
    fn versioned_python_interpreters_unwrap_wrapped_programs() {
        for argv in [
            vec!["python", "/Users/me/.local/bin/freehand"],
            vec!["python3", "/Users/me/.local/bin/freehand"],
            vec![
                "python3.12",
                "/Users/me/.local/bin/freehand",
                "--model",
                "x",
            ],
            vec![
                "/Users/me/.local/share/uv/python/cpython-3.12.12-macos-aarch64-none/bin/python3.12",
                "-u",
                "/Users/me/.local/bin/freehand",
            ],
            vec!["python3.9", "/path/to/freehand.py"],
            vec!["Python3.13", "/path/to/freehand"],
            vec![r"C:\Python312\python3.12.exe", r"C:\tools\freehand"],
            vec![
                "/bin/zsh",
                "-lic",
                "\"$@\"; exec \"$0\" -li",
                "/bin/zsh",
                "python3.12",
                "/Users/me/.local/bin/freehand",
            ],
            vec!["env", "python3.12", "/Users/me/.local/bin/freehand"],
        ] {
            assert_eq!(key(None, &argv), "freehand", "{argv:?}");
        }

        assert_eq!(key(None, &["python3.12", "-m", "pytest"]), "pytest");

        for argv in [
            vec!["python3.12-config", "/Users/me/.local/bin/freehand"],
            vec!["python3.", "/Users/me/.local/bin/freehand"],
            vec!["python3.x", "/Users/me/.local/bin/freehand"],
            vec!["python3.12.1", "/Users/me/.local/bin/freehand"],
            vec!["python2.7", "/Users/me/.local/bin/freehand"],
            vec!["python3.12", "-m", "http.server", "8799"],
        ] {
            assert_eq!(key(None, &argv), "program", "{argv:?}");
        }

        let mut personal = t();
        personal.programs.insert(
            "python3.12".into(),
            Entry {
                name: Some("Pinned Python".into()),
                ..Entry::default()
            },
        );
        assert_eq!(
            resolve(&personal, None, &["python3.12".into()])["key"],
            "python3.12"
        );
        assert_eq!(
            resolve(&personal, None, &["python3.12".into()])["name"],
            "Pinned Python"
        );
    }

    #[test]
    fn live_agent_unwraps_versioned_python_executables() {
        assert_eq!(
            live_agent(&json!({
                "foreground": { "argv": ["/opt/uv/bin/python3.12", "/Users/me/.local/bin/freehand"] }
            }))
            .as_deref(),
            Some("Freehand")
        );
        assert_eq!(
            live_agent(&json!({
                "foreground": { "argv": ["python3.12", "unlisted_agent.py"] },
                "report": { "app": "freehand" }
            }))
            .as_deref(),
            Some("Freehand")
        );
        assert_eq!(
            live_agent(&json!({
                "foreground": { "argv": ["python3.12", "/tools/pytest"] },
                "report": { "app": "freehand" }
            })),
            None
        );
        assert_eq!(
            live_agent(&json!({
                "foreground": { "argv": ["python3.12", "script.py"] }
            })),
            None
        );
    }
}
