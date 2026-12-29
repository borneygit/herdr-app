//! Task-title resolution and OSC title sanitization for Notch Island.

use std::borrow::Cow;
use std::collections::HashSet;
use std::net::{Ipv4Addr, Ipv6Addr};

pub(crate) struct ParentTitleInput<'a> {
    pub addr: &'a str,
    pub app: Option<&'a str>,
    pub task_name: Option<&'a str>,
    pub pane_title: Option<&'a str>,
    pub tab_explicit_name: Option<&'a str>,
    pub tab_fallback_index: &'a str,
    pub many_in_tab: bool,
    pub herdr_title: Option<&'a str>,
    pub herdr_title_source: Option<&'a str>,
    pub herdr_title_agent: Option<&'a str>,
    pub herdr_session: Option<&'a str>,
    pub report_title: Option<&'a str>,
    pub report_msg: Option<&'a str>,
    pub status_state: Option<&'a str>,
    pub raw_osc_title: Option<&'a str>,
    pub live_name: Option<&'a str>,
    pub live_template: Option<&'a str>,
    pub space_name: &'a str,
}

pub(crate) struct ChildTitleInput<'a> {
    pub addr: &'a str,
    pub app: Option<&'a str>,
    pub task_name: Option<&'a str>,
    pub live_name: Option<&'a str>,
    pub herdr_title: Option<&'a str>,
    pub herdr_title_source: Option<&'a str>,
    pub herdr_title_agent: Option<&'a str>,
    pub herdr_session: Option<&'a str>,
    pub report_title: Option<&'a str>,
    pub report_msg: Option<&'a str>,
    pub status_state: Option<&'a str>,
    pub raw_osc_title: Option<&'a str>,
    pub live_template: Option<&'a str>,
}

const IDENTITY_ALIAS_GROUPS: &[&[&str]] = &[
    &["antigravity", "agy", "antigravity-cli"],
    &["claude", "claude code", "claude-code", "claude_code"],
    &["codex", "codex-cli"],
    &["freehand", "freehand-cli", "freehand-ai"],
    &["gemini", "gemini cli"],
    &["opencode", "oc"],
    &["cursor", "cursor-agent", "agent"],
    &["copilot", "github-copilot"],
    &["grok", "grok-build"],
    &["kimi", "kimi-code", "kimicodecli"],
    &["kiro", "kiro-cli"],
    &["mastracode", "mastra code"],
    &["qoder", "qodercli"],
    &["command-code", "command code"],
    &["prime-agent", "prime"],
    &["omp", "oh-my-pi"],
];

fn is_braille(ch: char) -> bool {
    matches!(ch, '\u{2800}'..='\u{28FF}')
}

fn is_spinner(ch: char) -> bool {
    is_braille(ch)
        || matches!(
            ch,
            '\u{00B7}' | '\u{2722}' | '\u{2733}' | '\u{2736}' | '\u{273B}' | '\u{273D}' | '\u{25D0}'
                ..='\u{25D3}'
        )
}

fn is_status_glyph(ch: char) -> bool {
    is_spinner(ch) || matches!(ch, '\u{2726}' | '\u{25C7}' | '\u{25CF}')
}

fn is_opening_bracket_or_quote(ch: char) -> bool {
    matches!(
        ch,
        '(' | '[' | '{' | '«' | '‘' | '“' | '（' | '【' | '「' | '『' | '《' | '〈'
    )
}

fn is_emoji_presentation_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{1F000}'..='\u{1FAFF}'
            | '\u{231A}'..='\u{231B}'
            | '\u{23E9}'..='\u{23EC}'
            | '\u{23F0}'
            | '\u{23F3}'
            | '\u{25FD}'..='\u{25FE}'
            | '\u{2614}'..='\u{2615}'
            | '\u{2648}'..='\u{2653}'
            | '\u{267F}'
            | '\u{2693}'
            | '\u{26A1}'
            | '\u{26AA}'..='\u{26AB}'
            | '\u{26BD}'..='\u{26BE}'
            | '\u{26C4}'..='\u{26C5}'
            | '\u{26CE}'
            | '\u{26D4}'
            | '\u{26EA}'
            | '\u{26F2}'..='\u{26F3}'
            | '\u{26F5}'
            | '\u{26FA}'
            | '\u{26FD}'
            | '\u{2705}'
            | '\u{270A}'..='\u{270B}'
            | '\u{2728}'
            | '\u{274C}'
            | '\u{274E}'
            | '\u{2753}'..='\u{2755}'
            | '\u{2757}'
            | '\u{2795}'..='\u{2797}'
            | '\u{27B0}'
            | '\u{27BF}'
            | '\u{2B1B}'..='\u{2B1C}'
            | '\u{2B50}'
            | '\u{2B55}'
    )
}

fn strip_keycap(s: &str) -> Option<&str> {
    let mut chars = s.chars();
    let first = chars.next()?;
    if !matches!(first, '#' | '*' | '0'..='9') {
        return None;
    }
    let rest = chars.as_str();
    rest.strip_prefix('\u{FE0F}')
        .unwrap_or(rest)
        .strip_prefix('\u{20E3}')
}

fn starts_with_keycap(s: &str) -> bool {
    strip_keycap(s).is_some()
}

fn starts_with_emoji_or_vs16(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if is_status_glyph(first) {
        return false;
    }
    if is_emoji_presentation_char(first) {
        return true;
    }
    matches!(
        chars.next(),
        Some('\u{FE0F}') | Some('\u{1F3FB}'..='\u{1F3FF}')
    )
}

fn is_host_character(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.')
}

fn is_scoped_name(rest: &str) -> bool {
    rest.split_once('/').is_some_and(|(scope, name)| {
        !scope.is_empty()
            && scope.chars().all(is_host_character)
            && name.starts_with(char::is_alphanumeric)
    })
}

fn strip_codex_blink_marker(s: &str) -> Option<&str> {
    for marker in ["[ ! ]", "[ . ]"] {
        if let Some(rest) = s.strip_prefix(marker)
            && (rest.is_empty() || rest.starts_with(char::is_whitespace))
        {
            return Some(rest);
        }
    }
    None
}

fn strip_leading_hand_or_hourglass(s: &str) -> Option<&str> {
    let mut chars = s.chars();
    let first = chars.next()?;
    if !matches!(first, '\u{270B}' | '\u{23F3}') {
        return None;
    }
    let mut rest = chars.as_str();
    if let Some(after_vs) = rest.strip_prefix('\u{FE0F}') {
        rest = after_vs;
    }
    if rest.is_empty() || rest.chars().next().is_some_and(char::is_whitespace) {
        Some(rest)
    } else {
        None
    }
}

fn shown_title(raw: &str) -> Cow<'_, str> {
    let title = raw.trim();
    if title.is_empty() {
        return Cow::Borrowed("");
    }
    let mut rest = title;
    let mut separated = false;
    while let Some(after_frame) = rest.strip_prefix(is_spinner) {
        let after_frame = after_frame.strip_prefix('\u{FE0F}').unwrap_or(after_frame);
        rest = after_frame.trim_start();
        separated = rest != after_frame;
    }
    if separated {
        return Cow::Borrowed(rest);
    }

    if let Some((prefix, rest)) = title.split_once(char::is_whitespace) {
        let rest = rest.trim_start();
        let (frame, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        if prefix.chars().count() <= 3
            && !prefix.chars().all(is_braille)
            && !frame.is_empty()
            && frame.chars().all(is_braille)
        {
            let tail = tail.trim_start();
            return if tail.is_empty() {
                Cow::Borrowed(prefix)
            } else {
                Cow::Owned(format!("{prefix} {tail}"))
            };
        }
    }
    Cow::Borrowed(title)
}

fn strip_leading_status(raw: &str) -> String {
    let mut cur = raw;
    loop {
        let trimmed = cur.trim_start();
        if trimmed.len() != cur.len() {
            cur = trimmed;
            continue;
        }
        if let Some(rest) = strip_codex_blink_marker(cur) {
            cur = rest;
            continue;
        }
        if let Some(rest) = strip_leading_hand_or_hourglass(cur) {
            cur = rest;
            continue;
        }
        if starts_with_keycap(cur) {
            break;
        }
        let Some(first) = cur.chars().next() else {
            break;
        };
        let rest = &cur[first.len_utf8()..];
        if first.is_alphabetic()
            || first.is_numeric()
            || is_opening_bracket_or_quote(first)
            || starts_with_emoji_or_vs16(cur)
            || (first == '@' && is_scoped_name(rest))
        {
            break;
        }
        cur = rest;
    }
    cur.trim().to_owned()
}

/// Checks case-insensitively whether `s` starts with `prefix`, returning the byte length in `s`.
fn match_prefix_ci(s: &str, prefix: &str) -> Option<usize> {
    let mut s_chars = s.char_indices();
    let mut p_chars = prefix.chars();
    let mut end_byte = 0usize;
    loop {
        let Some(pc) = p_chars.next() else {
            return Some(end_byte);
        };
        let (idx, sc) = s_chars.next()?;
        if sc.to_lowercase().ne(pc.to_lowercase()) {
            return None;
        }
        end_byte = idx + sc.len_utf8();
    }
}

fn strip_brand_separator(after_brand: &str) -> Option<&str> {
    let ws_before = after_brand.chars().next().is_some_and(char::is_whitespace);
    let trimmed = after_brand.trim_start();
    let sep = trimmed.chars().next()?;
    let after_sep = match sep {
        ':' | '|' | '\u{00B7}' | '\u{2014}' | '\u{2013}' => &trimmed[sep.len_utf8()..],
        '-' => {
            let after = &trimmed[sep.len_utf8()..];
            let ws_after = after.chars().next().is_some_and(char::is_whitespace);
            if !ws_before && !ws_after {
                return None;
            }
            after
        }
        _ => return None,
    };
    Some(after_sep)
}

fn collect_identity_terms(app: Option<&str>) -> Vec<String> {
    let mut terms: Vec<String> = app.map(crate::programs::identity_terms).unwrap_or_default();
    let mut seen: HashSet<String> = terms.iter().map(|t| t.to_lowercase()).collect();
    if let Some(raw) = app.map(str::trim).filter(|s| !s.is_empty()) {
        let lower = raw.to_lowercase();
        if seen.insert(lower.clone()) {
            terms.push(raw.to_owned());
        }
        let snapshot: Vec<String> = terms.iter().map(|t| t.to_lowercase()).collect();
        for group in IDENTITY_ALIAS_GROUPS {
            if group
                .iter()
                .any(|alias| *alias == lower || snapshot.iter().any(|t| t == alias))
            {
                for alias in *group {
                    if seen.insert((*alias).to_owned()) {
                        terms.push((*alias).to_owned());
                    }
                }
            }
        }
    }
    terms
}

fn strip_agent_brand_prefix(input: &str, app: Option<&str>) -> String {
    let mut brands = collect_identity_terms(app);
    for short in ["\u{03C0}", "OC"] {
        brands.push(short.to_owned());
    }
    let mut seen = HashSet::new();
    brands.retain(|b| !b.is_empty() && seen.insert(b.to_lowercase()));
    brands.sort_by_key(|b| std::cmp::Reverse(b.chars().count()));

    for brand in &brands {
        let Some(matched_bytes) = match_prefix_ci(input, brand) else {
            continue;
        };
        let after_brand = &input[matched_bytes..];
        let Some(after_sep) = strip_brand_separator(after_brand) else {
            continue;
        };
        if is_path_title(after_sep) {
            return after_sep.trim().to_owned();
        }
        let rest = strip_leading_status(after_sep);
        if !rest.is_empty() {
            return rest;
        }
    }
    input.to_owned()
}

pub(crate) fn is_agent_identity(candidate: &str, app: Option<&str>) -> bool {
    let trimmed = candidate.trim();
    if trimmed.is_empty() {
        return false;
    }
    let terms = collect_identity_terms(app);
    if terms.is_empty() {
        return false;
    }
    let stripped = strip_leading_status(trimmed);
    terms.into_iter().any(|term| {
        term.eq_ignore_ascii_case(trimmed)
            || term.to_lowercase() == trimmed.to_lowercase()
            || (!stripped.is_empty()
                && (term.eq_ignore_ascii_case(&stripped)
                    || term.to_lowercase() == stripped.to_lowercase()))
    })
}

pub(crate) fn clean_osc_title(raw: &str, app: Option<&str>) -> String {
    let base = shown_title(raw);
    let cleaned = strip_leading_status(base.as_ref());
    if cleaned.is_empty() {
        return cleaned;
    }
    strip_agent_brand_prefix(&cleaned, app)
}

fn path_candidate(mut raw: &str) -> &str {
    loop {
        if let Some(rest) = strip_codex_blink_marker(raw) {
            raw = rest;
            continue;
        }
        if let Some(rest) = strip_leading_hand_or_hourglass(raw) {
            raw = rest;
            continue;
        }
        if let Some(rest) = strip_keycap(raw) {
            raw = rest;
            continue;
        }
        let Some(ch) = raw.chars().next() else {
            break;
        };
        if ch.is_alphabetic() || ch.is_numeric() || matches!(ch, '~' | '/' | '\\' | '.') {
            break;
        }
        raw = &raw[ch.len_utf8()..];
    }
    raw
}

pub(crate) fn is_path_title(raw: &str) -> bool {
    let candidate = path_candidate(raw);
    if matches!(candidate, "~" | "." | "..") {
        return true;
    }
    if ["~/", "/", "./", "../", r"~\", r".\", r"..\", r"\"]
        .iter()
        .any(|prefix| candidate.starts_with(prefix))
    {
        return true;
    }
    matches!(
        candidate.as_bytes(),
        [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic()
    )
}

pub(crate) fn is_user_host_title(cleaned: &str) -> bool {
    let Some((user, address)) = cleaned.split_once('@') else {
        return false;
    };
    if user.is_empty() || !user.chars().all(is_host_character) || address.contains('@') {
        return false;
    }
    let address = if let Some((host, path)) = address.split_once(char::is_whitespace) {
        if !is_path_title(path.trim_start()) {
            return false;
        }
        host.strip_suffix(':').unwrap_or(host)
    } else {
        address
    };
    if let Some((host, suffix)) = address
        .strip_prefix('[')
        .and_then(|rest| rest.split_once(']'))
    {
        return host.parse::<Ipv6Addr>().is_ok()
            && (suffix.is_empty() || suffix.starts_with([':', '/']));
    }
    let host = address.split([':', '/']).next().unwrap_or_default();
    host.starts_with(char::is_alphanumeric)
        && host.ends_with(char::is_alphanumeric)
        && host.chars().all(is_host_character)
        && (host.bytes().any(|b| b.is_ascii_alphabetic()) || host.parse::<Ipv4Addr>().is_ok())
}

pub(crate) fn is_telling_osc_title(
    raw: &str,
    cleaned: &str,
    addr: &str,
    app: Option<&str>,
) -> bool {
    !cleaned.is_empty()
        && cleaned != addr
        && !is_agent_identity(cleaned, app)
        && !is_path_title(raw)
        && !is_path_title(cleaned)
        && !is_user_host_title(cleaned)
}

fn is_antigravity_app(app: Option<&str>) -> bool {
    collect_identity_terms(app).into_iter().any(|term| {
        let lower = term.to_lowercase();
        lower == "antigravity" || lower == "agy" || lower == "antigravity-cli"
    })
}

fn non_agent_explicit(candidate: Option<&str>, app: Option<&str>) -> Option<String> {
    candidate
        .map(str::trim)
        .filter(|s| {
            !s.is_empty() && !s.bytes().all(|b| b.is_ascii_digit()) && !is_agent_identity(s, app)
        })
        .map(str::to_owned)
}

fn non_agent_name(candidate: Option<&str>, addr: &str, app: Option<&str>) -> Option<String> {
    candidate
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != addr && !is_agent_identity(s, app))
        .map(str::to_owned)
}

fn telling_osc(raw: Option<&str>, addr: &str, app: Option<&str>) -> Option<String> {
    let raw = raw?;
    if raw.trim().is_empty() {
        return None;
    }
    let cleaned = clean_osc_title(raw, app);
    is_telling_osc_title(raw, &cleaned, addr, app).then_some(cleaned)
}

fn infer_session_agent_from_path(session_path: &str) -> Option<&'static str> {
    let raw = session_path.trim().replace('\\', "/").to_ascii_lowercase();
    if raw.is_empty() {
        return None;
    }
    if raw.contains("/.gemini/antigravity-cli/brain/")
        || (raw.contains("/brain/") && raw.contains("/.system_generated/logs/"))
    {
        return Some("antigravity");
    }
    if raw.contains("/.codex/sessions/") || raw.contains("/.codex/archived_sessions/") {
        return Some("codex");
    }
    if raw.contains("/.claude/projects/") {
        return Some("claude");
    }
    if raw.contains("/.pi/agent/sessions/") {
        return Some("pi");
    }
    if let Some((_, rest)) = raw.split_once("/.freehand/sessions/")
        && let Some(sid) = rest.strip_suffix("/log/journal.jsonl")
        && !sid.is_empty()
        && !sid.contains('/')
    {
        return Some("freehand");
    }
    None
}

fn is_herdr_title_compatible(
    herdr_title_agent: Option<&str>,
    herdr_session: Option<&str>,
    app: Option<&str>,
) -> bool {
    if collect_identity_terms(app).is_empty() {
        return true;
    }
    let owner = herdr_title_agent
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| herdr_session.and_then(infer_session_agent_from_path));
    owner.is_none_or(|agent| is_agent_identity(agent, app))
}

pub(crate) fn resolve_parent_title(input: ParentTitleInput<'_>) -> String {
    // P1: Explicit task.name label.
    if let Some(task_name) = input.task_name.map(str::trim).filter(|s| !s.is_empty()) {
        return task_name.to_owned();
    }
    // P2: User-named paneTitle or single-agent explicit tabName.
    if let Some(pane) = non_agent_explicit(input.pane_title, input.app) {
        return pane;
    }
    if !input.many_in_tab
        && let Some(tab) = non_agent_explicit(input.tab_explicit_name, input.app)
    {
        return tab;
    }
    let herdr_compatible =
        is_herdr_title_compatible(input.herdr_title_agent, input.herdr_session, input.app);
    let herdr_title = herdr_compatible
        .then_some(input.herdr_title)
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let is_explicit_session = input
        .herdr_title_source
        .is_some_and(|src| src.trim() == "explicit");
    // P3: Explicit session title.
    if is_explicit_session && let Some(title) = herdr_title {
        return title.to_owned();
    }
    // P4: report.title / status.title.
    if let Some(report_title) = telling_osc(input.report_title, input.addr, input.app) {
        return report_title;
    }
    // P5: Derived session title.
    if !is_explicit_session && let Some(title) = herdr_title {
        return title.to_owned();
    }
    // P6: Cleaned OSC title, then controlled Antigravity report.msg when not blocked/error.
    if let Some(osc) = telling_osc(input.raw_osc_title, input.addr, input.app) {
        return osc;
    }
    let blocked_or_error = input
        .status_state
        .is_some_and(|s| matches!(s.trim(), "blocked" | "error"));
    if is_antigravity_app(input.app)
        && !blocked_or_error
        && let Some(msg) = telling_osc(input.report_msg, input.addr, input.app)
    {
        return msg;
    }
    // P7: liveName -> liveTemplate.
    if let Some(live_name) = non_agent_name(input.live_name, input.addr, input.app) {
        return live_name;
    }
    if let Some(template) = non_agent_name(input.live_template, "", input.app) {
        return template;
    }
    // P8: Multi-agent tab explicit name fallback, then UI place fallbacks.
    if input.many_in_tab
        && let Some(tab) = non_agent_explicit(input.tab_explicit_name, input.app)
    {
        return tab;
    }
    let space = input.space_name.trim();
    if !space.is_empty() {
        return space.to_owned();
    }
    let idx = input.tab_fallback_index.trim();
    if !idx.is_empty() {
        return format!("Tab {idx}");
    }
    "Untitled".to_owned()
}

pub(crate) fn resolve_child_title(input: ChildTitleInput<'_>) -> String {
    // P1: Explicit task.name label.
    if let Some(task_name) = input.task_name.map(str::trim).filter(|s| !s.is_empty()) {
        return task_name.to_owned();
    }
    // P2: liveName.
    if let Some(name) = non_agent_name(input.live_name, input.addr, input.app) {
        return name;
    }
    let herdr_compatible =
        is_herdr_title_compatible(input.herdr_title_agent, input.herdr_session, input.app);
    let herdr_title = herdr_compatible
        .then_some(input.herdr_title)
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let is_explicit_session = input
        .herdr_title_source
        .is_some_and(|src| src.trim() == "explicit");
    // P3: Explicit session title.
    if is_explicit_session && let Some(title) = herdr_title {
        return title.to_owned();
    }
    // P4: report.title / status.title.
    if let Some(report_title) = telling_osc(input.report_title, input.addr, input.app) {
        return report_title;
    }
    // P5: Derived session title.
    if !is_explicit_session && let Some(title) = herdr_title {
        return title.to_owned();
    }
    // P6: Cleaned OSC title, then controlled Antigravity report.msg when not blocked/error.
    if let Some(osc) = telling_osc(input.raw_osc_title, input.addr, input.app) {
        return osc;
    }
    let blocked_or_error = input
        .status_state
        .is_some_and(|s| matches!(s.trim(), "blocked" | "error"));
    if is_antigravity_app(input.app)
        && !blocked_or_error
        && let Some(msg) = telling_osc(input.report_msg, input.addr, input.app)
    {
        return msg;
    }
    // P7: liveTemplate.
    if let Some(template) = non_agent_name(input.live_template, "", input.app) {
        return template;
    }
    "Sub-agent".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct GoldenVector {
        name: String,
        input: GoldenInput,
        expected: Option<String>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct GoldenInput {
        addr: String,
        is_child: bool,
        app: Option<String>,
        program_key: Option<String>,
        program_name: Option<String>,
        task_name: Option<String>,
        pane_title: Option<String>,
        tab_name: Option<String>,
        tab_named: Option<bool>,
        many_in_tab: Option<bool>,
        herdr_title: Option<String>,
        herdr_title_source: Option<String>,
        herdr_title_agent: Option<String>,
        herdr_session: Option<String>,
        report_title: Option<String>,
        report_msg: Option<String>,
        status_state: Option<String>,
        raw_osc_title: Option<String>,
        live_name: Option<String>,
        live_template: Option<String>,
    }

    #[test]
    fn golden_task_title_vectors_match_contract() {
        const SENTINEL: &str = "__NO_TITLE__";
        let raw = include_str!("../../tests/fixtures/task-title-vectors.json");
        let vectors: Vec<GoldenVector> = serde_json::from_str(raw).expect("valid golden json");
        for vector in vectors {
            let input = &vector.input;
            let app = input
                .app
                .as_deref()
                .or(input.program_key.as_deref())
                .or(input.program_name.as_deref());
            let actual = if input.is_child {
                let resolved = resolve_child_title(ChildTitleInput {
                    addr: &input.addr,
                    app,
                    task_name: input.task_name.as_deref(),
                    live_name: input.live_name.as_deref(),
                    herdr_title: input.herdr_title.as_deref(),
                    herdr_title_source: input.herdr_title_source.as_deref(),
                    herdr_title_agent: input.herdr_title_agent.as_deref(),
                    herdr_session: input.herdr_session.as_deref(),
                    report_title: input.report_title.as_deref(),
                    report_msg: input.report_msg.as_deref(),
                    status_state: input.status_state.as_deref(),
                    raw_osc_title: input.raw_osc_title.as_deref(),
                    live_template: input.live_template.as_deref(),
                });
                if resolved == "Sub-agent" {
                    None
                } else {
                    Some(resolved)
                }
            } else {
                let tab_explicit = input
                    .tab_named
                    .unwrap_or(false)
                    .then(|| input.tab_name.as_deref())
                    .flatten();
                let resolved = resolve_parent_title(ParentTitleInput {
                    addr: &input.addr,
                    app,
                    task_name: input.task_name.as_deref(),
                    pane_title: input.pane_title.as_deref(),
                    tab_explicit_name: tab_explicit,
                    tab_fallback_index: "",
                    many_in_tab: input.many_in_tab.unwrap_or(false),
                    herdr_title: input.herdr_title.as_deref(),
                    herdr_title_source: input.herdr_title_source.as_deref(),
                    herdr_title_agent: input.herdr_title_agent.as_deref(),
                    herdr_session: input.herdr_session.as_deref(),
                    report_title: input.report_title.as_deref(),
                    report_msg: input.report_msg.as_deref(),
                    status_state: input.status_state.as_deref(),
                    raw_osc_title: input.raw_osc_title.as_deref(),
                    live_name: input.live_name.as_deref(),
                    live_template: input.live_template.as_deref(),
                    space_name: SENTINEL,
                });
                if resolved == SENTINEL {
                    None
                } else {
                    Some(resolved)
                }
            };
            assert_eq!(actual, vector.expected, "vector: {}", vector.name);
        }
    }

    #[test]
    fn clean_osc_title_strips_spinners_status_marks_and_preserves_brackets_and_emojis() {
        let cases = [
            ("[herdr] config", None, "[herdr] config"),
            (
                "\u{280B} [herdr] config | herdr-app",
                Some("codex"),
                "[herdr] config | herdr-app",
            ),
            (
                "[ ! ] Action Required | [herdr] config | herdr-app",
                Some("codex"),
                "Action Required | [herdr] config | herdr-app",
            ),
            (
                "[ . ] Action Required | [herdr] config | herdr-app",
                Some("codex"),
                "Action Required | [herdr] config | herdr-app",
            ),
            (
                "\u{25CF} [ ! ] Action Required | herdr-app",
                Some("codex"),
                "Action Required | herdr-app",
            ),
            (
                "\u{2726}  [herdr] config (herdr-app)",
                Some("gemini"),
                "[herdr] config (herdr-app)",
            ),
            (
                "\u{25C7}  Ready (herdr-app)",
                Some("gemini"),
                "Ready (herdr-app)",
            ),
            (
                "\u{2733} \u{1F7E2} login",
                Some("claude-code"),
                "\u{1F7E2} login",
            ),
            (
                "\u{270B}  Action Required (proj)",
                None,
                "Action Required (proj)",
            ),
            (
                "\u{23F3}  \u{2764}\u{FE0F} deploy",
                None,
                "\u{2764}\u{FE0F} deploy",
            ),
            ("\u{270B}\u{1F3FD} login", None, "\u{270B}\u{1F3FD} login"),
            ("\u{2705} build", None, "\u{2705} build"),
            ("\u{1F534} login", None, "\u{1F534} login"),
            ("#\u{FE0F}\u{20E3} triage", None, "#\u{FE0F}\u{20E3} triage"),
            ("\u{280B} - Thinking", None, "Thinking"),
            ("π\t⠹ 调整布局", Some("pi"), "π 调整布局"),
            ("✳\u{FE0F} Fix build", Some("claude"), "Fix build"),
        ];
        for (raw, app, expected) in cases {
            assert_eq!(clean_osc_title(raw, app), expected, "raw={raw:?}");
        }
    }

    #[test]
    fn clean_osc_title_strips_brand_prefixes_without_breaking_hyphenated_tasks() {
        assert_eq!(
            clean_osc_title("Antigravity - Fix notch island", Some("agy")),
            "Fix notch island"
        );
        assert_eq!(
            clean_osc_title("Antigravity: Fix notch island", Some("antigravity")),
            "Fix notch island"
        );
        assert_eq!(
            clean_osc_title("Claude Code | Refactor title resolver", Some("claude-code")),
            "Refactor title resolver"
        );
        assert_eq!(
            clean_osc_title("OC | [herdr] config", Some("opencode")),
            "[herdr] config"
        );
        assert_eq!(
            clean_osc_title("\u{03C0} - [herdr] config - herdr-app", Some("pi")),
            "[herdr] config - herdr-app"
        );
        assert_eq!(
            clean_osc_title("Antigravity - ", Some("agy")),
            "Antigravity -"
        );
        assert_eq!(clean_osc_title("pi-server", Some("pi")), "pi-server");
        assert_eq!(
            clean_osc_title("claude-code-fix", Some("claude-code")),
            "claude-code-fix"
        );
        assert_eq!(
            clean_osc_title("Antigravity - ~/work/herdr-ext", Some("agy")),
            "~/work/herdr-ext"
        );
    }

    #[test]
    fn telling_filter_rejects_empty_addr_agent_identity_paths_and_hosts_while_keeping_mentions() {
        for (raw, app) in [
            ("", Some("agy")),
            ("   ", Some("agy")),
            ("term-1", Some("agy")),
            ("Antigravity", Some("agy")),
            ("antigravity", Some("agy")),
            ("agy", Some("antigravity")),
            ("Claude Code", Some("claude-code")),
            ("claude", Some("claude-code")),
            ("~/src/api", Some("agy")),
            ("/tmp/work", Some("agy")),
            ("\u{2733} ~/src/api", Some("claude-code")),
            (r"C:\src\api", Some("codex")),
            ("\u{1F534} ~/proj", Some("claude-code")),
            ("2️⃣ ./src", Some("claude-code")),
            ("Antigravity - ~/work/herdr-ext", Some("agy")),
            ("dev@prod-box:~/app", Some("agy")),
            ("user@[::1]:2222", Some("agy")),
        ] {
            let cleaned = clean_osc_title(raw, app);
            assert!(
                !is_telling_osc_title(raw, &cleaned, "term-1", app),
                "expected non-telling for raw={raw:?}, cleaned={cleaned:?}"
            );
        }

        for (raw, expected) in [
            ("\u{2733} Fix login bug", "Fix login bug"),
            ("Review @alice", "Review @alice"),
            ("@scope/pkg", "@scope/pkg"),
            ("CI@1.2", "CI@1.2"),
            ("修复 user@host 登录", "修复 user@host 登录"),
        ] {
            let cleaned = clean_osc_title(raw, Some("claude-code"));
            assert_eq!(cleaned, expected);
            assert!(is_telling_osc_title(
                raw,
                &cleaned,
                "term-1",
                Some("claude-code")
            ));
        }
    }

    #[test]
    fn resolve_parent_title_respects_priority_and_never_falls_back_to_agent_name() {
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                task_name: Some("Task Label"),
                pane_title: Some("Auth Pane"),
                tab_explicit_name: Some("Auth Tab"),
                tab_fallback_index: "1",
                many_in_tab: false,
                herdr_title: Some("Explicit Session"),
                herdr_title_source: Some("explicit"),
                herdr_title_agent: None,
                herdr_session: None,
                report_title: Some("Report Title"),
                report_msg: Some("Msg title"),
                status_state: Some("working"),
                raw_osc_title: Some("Fix login"),
                live_name: Some("Worker"),
                live_template: Some("tpl"),
                space_name: "aimcp",
            }),
            "Task Label"
        );

        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                task_name: None,
                pane_title: Some("Auth Pane"),
                tab_explicit_name: Some("Auth Tab"),
                tab_fallback_index: "1",
                many_in_tab: false,
                herdr_title: Some("Explicit Session"),
                herdr_title_source: Some("explicit"),
                herdr_title_agent: None,
                herdr_session: None,
                report_title: Some("Report Title"),
                report_msg: Some("Msg title"),
                status_state: Some("working"),
                raw_osc_title: Some("Fix login"),
                live_name: Some("Worker"),
                live_template: None,
                space_name: "aimcp",
            }),
            "Auth Pane"
        );

        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                task_name: None,
                pane_title: None,
                tab_explicit_name: Some("Auth Tab"),
                tab_fallback_index: "1",
                many_in_tab: false,
                herdr_title: Some("Explicit Session"),
                herdr_title_source: Some("explicit"),
                herdr_title_agent: None,
                herdr_session: None,
                report_title: Some("Report Title"),
                report_msg: Some("Msg title"),
                status_state: Some("working"),
                raw_osc_title: Some("Fix login"),
                live_name: None,
                live_template: None,
                space_name: "aimcp",
            }),
            "Auth Tab"
        );

        // Antigravity sets OSC title to "agy" and puts task title in 7501 status.msg.
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t3rq",
                app: Some("antigravity"),
                task_name: None,
                pane_title: None,
                tab_explicit_name: None,
                tab_fallback_index: "1",
                many_in_tab: false,
                herdr_title: None,
                herdr_title_source: None,
                herdr_title_agent: None,
                herdr_session: None,
                report_title: None,
                report_msg: Some("灵动岛任务标题显示设置"),
                status_state: Some("working"),
                raw_osc_title: Some("agy"),
                live_name: None,
                live_template: None,
                space_name: "herdr-app",
            }),
            "灵动岛任务标题显示设置"
        );

        // OSC title beats Antigravity report_msg; blocked/error blocks report_msg.
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                task_name: None,
                pane_title: None,
                tab_explicit_name: None,
                tab_fallback_index: "1",
                many_in_tab: false,
                herdr_title: None,
                herdr_title_source: None,
                herdr_title_agent: None,
                herdr_session: None,
                report_title: None,
                report_msg: Some("Msg title"),
                status_state: Some("working"),
                raw_osc_title: Some("Antigravity - Fix notch island"),
                live_name: None,
                live_template: None,
                space_name: "aimcp",
            }),
            "Fix notch island"
        );
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                task_name: None,
                pane_title: None,
                tab_explicit_name: None,
                tab_fallback_index: "1",
                many_in_tab: false,
                herdr_title: None,
                herdr_title_source: None,
                herdr_title_agent: None,
                herdr_session: None,
                report_title: None,
                report_msg: Some("Approve tool"),
                status_state: Some("blocked"),
                raw_osc_title: Some("agy"),
                live_name: None,
                live_template: None,
                space_name: "aimcp",
            }),
            "aimcp"
        );

        // A tab explicitly named after the agent itself is skipped in favor of OSC title.
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                task_name: None,
                pane_title: None,
                tab_explicit_name: Some("Antigravity"),
                tab_fallback_index: "1",
                many_in_tab: false,
                herdr_title: None,
                herdr_title_source: None,
                herdr_title_agent: None,
                herdr_session: None,
                report_title: None,
                report_msg: None,
                status_state: Some("working"),
                raw_osc_title: Some("Antigravity - Fix notch island"),
                live_name: None,
                live_template: None,
                space_name: "aimcp",
            }),
            "Fix notch island"
        );

        // Multiple agents in one tab skip shared tab name and pick per-agent OSC title.
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                task_name: None,
                pane_title: None,
                tab_explicit_name: Some("Shared Tab"),
                tab_fallback_index: "1",
                many_in_tab: true,
                herdr_title: None,
                herdr_title_source: None,
                herdr_title_agent: None,
                herdr_session: None,
                report_title: None,
                report_msg: None,
                status_state: Some("working"),
                raw_osc_title: Some("Agent One Task"),
                live_name: None,
                live_template: None,
                space_name: "aimcp",
            }),
            "Agent One Task"
        );

        // Multi-agent tab without telling OSC title falls back to live.name before shared tab name.
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                task_name: None,
                pane_title: None,
                tab_explicit_name: Some("Shared Tab"),
                tab_fallback_index: "1",
                many_in_tab: true,
                herdr_title: None,
                herdr_title_source: None,
                herdr_title_agent: None,
                herdr_session: None,
                report_title: None,
                report_msg: None,
                status_state: Some("working"),
                raw_osc_title: Some("~/repo"),
                live_name: Some("Named Worker"),
                live_template: None,
                space_name: "aimcp",
            }),
            "Named Worker"
        );

        // Multi-agent tab with neither telling OSC nor live.name falls back to explicit tab name.
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                task_name: None,
                pane_title: None,
                tab_explicit_name: Some("Shared Tab"),
                tab_fallback_index: "1",
                many_in_tab: true,
                herdr_title: None,
                herdr_title_source: None,
                herdr_title_agent: None,
                herdr_session: None,
                report_title: None,
                report_msg: Some("~/repo"),
                status_state: Some("working"),
                raw_osc_title: Some("Antigravity"),
                live_name: Some("Antigravity"),
                live_template: None,
                space_name: "aimcp",
            }),
            "Shared Tab"
        );

        // Completely untitled agent falls back to space_name, then Tab N, then Untitled; never Agent name.
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                task_name: None,
                pane_title: None,
                tab_explicit_name: None,
                tab_fallback_index: "1",
                many_in_tab: false,
                herdr_title: None,
                herdr_title_source: None,
                herdr_title_agent: None,
                herdr_session: None,
                report_title: None,
                report_msg: None,
                status_state: Some("working"),
                raw_osc_title: Some("Antigravity"),
                live_name: Some("agy"),
                live_template: None,
                space_name: "aimcp",
            }),
            "aimcp"
        );
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                task_name: None,
                pane_title: None,
                tab_explicit_name: None,
                tab_fallback_index: "2",
                many_in_tab: false,
                herdr_title: None,
                herdr_title_source: None,
                herdr_title_agent: None,
                herdr_session: None,
                report_title: None,
                report_msg: None,
                status_state: None,
                raw_osc_title: None,
                live_name: None,
                live_template: None,
                space_name: "",
            }),
            "Tab 2"
        );
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                task_name: None,
                pane_title: None,
                tab_explicit_name: None,
                tab_fallback_index: "",
                many_in_tab: false,
                herdr_title: None,
                herdr_title_source: None,
                herdr_title_agent: None,
                herdr_session: None,
                report_title: None,
                report_msg: None,
                status_state: None,
                raw_osc_title: None,
                live_name: None,
                live_template: None,
                space_name: "",
            }),
            "Untitled"
        );
    }

    #[test]
    fn resolve_child_title_respects_priority_and_never_falls_back_to_agent_name() {
        assert_eq!(
            resolve_child_title(ChildTitleInput {
                addr: "c1",
                app: Some("codex"),
                task_name: None,
                live_name: Some("Worker 1"),
                herdr_title: None,
                herdr_title_source: None,
                herdr_title_agent: None,
                herdr_session: None,
                report_title: None,
                report_msg: Some("Report task"),
                status_state: Some("working"),
                raw_osc_title: Some("Run tests"),
                live_template: Some("worker"),
            }),
            "Worker 1"
        );
        assert_eq!(
            resolve_child_title(ChildTitleInput {
                addr: "c1",
                app: Some("codex"),
                task_name: None,
                live_name: Some("Codex"),
                herdr_title: None,
                herdr_title_source: None,
                herdr_title_agent: None,
                herdr_session: None,
                report_title: None,
                report_msg: Some("Report task"),
                status_state: Some("working"),
                raw_osc_title: Some("Codex - Run tests"),
                live_template: Some("worker"),
            }),
            "Run tests"
        );
        assert_eq!(
            resolve_child_title(ChildTitleInput {
                addr: "c1",
                app: Some("agy"),
                task_name: None,
                live_name: Some("agy"),
                herdr_title: None,
                herdr_title_source: None,
                herdr_title_agent: None,
                herdr_session: None,
                report_title: None,
                report_msg: Some("Report task"),
                status_state: Some("working"),
                raw_osc_title: Some("agy"),
                live_template: Some("worker"),
            }),
            "Report task"
        );
        assert_eq!(
            resolve_child_title(ChildTitleInput {
                addr: "c1",
                app: Some("codex"),
                task_name: None,
                live_name: None,
                herdr_title: None,
                herdr_title_source: None,
                herdr_title_agent: None,
                herdr_session: None,
                report_title: None,
                report_msg: None,
                status_state: Some("working"),
                raw_osc_title: Some("~/repo"),
                live_template: Some("reviewer"),
            }),
            "reviewer"
        );
        assert_eq!(
            resolve_child_title(ChildTitleInput {
                addr: "c1",
                app: Some("codex"),
                task_name: None,
                live_name: Some("Codex"),
                herdr_title: None,
                herdr_title_source: None,
                herdr_title_agent: None,
                herdr_session: None,
                report_title: Some("codex"),
                report_msg: Some("codex"),
                status_state: Some("working"),
                raw_osc_title: Some("codex"),
                live_template: Some("Codex"),
            }),
            "Sub-agent"
        );
    }

    #[test]
    fn freehand_identity_aliases_and_session_path_inference() {
        for alias in ["Freehand", "freehand", "freehand-cli", "freehand-ai"] {
            assert!(
                is_agent_identity(alias, Some("freehand")),
                "expected {alias:?} to match freehand identity"
            );
        }
        for rejected in ["freehands", "freehands-cli"] {
            assert!(
                !is_agent_identity(rejected, Some("freehand")),
                "expected {rejected:?} NOT to match freehand identity"
            );
        }

        assert_eq!(
            clean_osc_title("Freehand - Fix hook payload", Some("freehand")),
            "Fix hook payload"
        );
        assert_eq!(
            clean_osc_title("freehand-cli | Fix hook payload", Some("freehand")),
            "Fix hook payload"
        );
        assert_eq!(
            clean_osc_title("freehand-ai: Fix hook payload", Some("freehand")),
            "Fix hook payload"
        );
        assert_eq!(
            clean_osc_title("freehand-fix", Some("freehand")),
            "freehand-fix"
        );

        let resolve_codex_with_session = |session: &str| {
            resolve_parent_title(ParentTitleInput {
                addr: "tf-path",
                app: Some("codex"),
                task_name: None,
                pane_title: None,
                tab_explicit_name: None,
                tab_fallback_index: "",
                many_in_tab: false,
                herdr_title: Some("Old Freehand Title"),
                herdr_title_source: Some("explicit"),
                herdr_title_agent: None,
                herdr_session: Some(session),
                report_title: None,
                report_msg: None,
                status_state: None,
                raw_osc_title: Some("Current Codex Title"),
                live_name: None,
                live_template: None,
                space_name: "workspace",
            })
        };

        for valid_freehand_path in [
            "~/.freehand/sessions/sid-1/log/journal.jsonl",
            "/Users/me/.freehand/sessions/sid-1/log/journal.jsonl",
            r"C:\Users\me\.freehand\sessions\sid-1\log\journal.jsonl",
        ] {
            assert_eq!(
                resolve_codex_with_session(valid_freehand_path),
                "Current Codex Title",
                "expected stale Freehand session path {valid_freehand_path:?} to be rejected for Codex"
            );
        }

        for non_freehand_path in [
            "/Users/me/.freehands/sessions/sid-1/log/journal.jsonl",
            "/Users/me/.freehand/sessions//log/journal.jsonl",
            "/Users/me/.freehand/sessions/a/b/log/journal.jsonl",
            "/Users/me/.freehand/sessions/sid-1/session.json",
        ] {
            assert_eq!(
                resolve_codex_with_session(non_freehand_path),
                "Old Freehand Title",
                "expected {non_freehand_path:?} NOT to be inferred as a Freehand session path"
            );
        }
    }
}
