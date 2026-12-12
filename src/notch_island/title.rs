//! Task-title resolution and OSC title sanitization for Notch Island.

use std::collections::HashSet;

pub(crate) struct ParentTitleInput<'a> {
    pub addr: &'a str,
    pub app: Option<&'a str>,
    pub pane_title: Option<&'a str>,
    pub tab_explicit_name: Option<&'a str>,
    pub tab_fallback_index: &'a str,
    pub many_in_tab: bool,
    pub report_msg: Option<&'a str>,
    pub raw_osc_title: Option<&'a str>,
    pub live_name: Option<&'a str>,
    pub space_name: &'a str,
}

fn is_status_glyph(ch: char) -> bool {
    matches!(
        ch,
        '\u{2800}'..='\u{28FF}'
            | '\u{25D0}'..='\u{25D3}'
            | '\u{00B7}'
            | '\u{2722}'
            | '\u{2733}'
            | '\u{2736}'
            | '\u{273B}'
            | '\u{273D}'
            | '\u{2726}'
            | '\u{25C7}'
            | '\u{25CF}'
    )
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

fn starts_with_keycap(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !matches!(first, '#' | '*' | '0'..='9') {
        return false;
    }
    match chars.next() {
        Some('\u{20E3}') => true,
        Some('\u{FE0F}') => chars.next() == Some('\u{20E3}'),
        _ => false,
    }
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
    if rest.chars().next().is_some_and(char::is_whitespace) {
        Some(rest)
    } else {
        None
    }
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
        if first.is_alphabetic()
            || first.is_numeric()
            || is_opening_bracket_or_quote(first)
            || starts_with_emoji_or_vs16(cur)
        {
            break;
        }
        cur = &cur[first.len_utf8()..];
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

fn strip_agent_brand_prefix(input: &str, app: Option<&str>) -> String {
    let mut brands: Vec<String> = app.map(crate::programs::identity_terms).unwrap_or_default();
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
    let Some(app) = app else {
        return false;
    };
    crate::programs::identity_terms(app)
        .into_iter()
        .any(|term| {
            term.eq_ignore_ascii_case(trimmed) || term.to_lowercase() == trimmed.to_lowercase()
        })
}

pub(crate) fn clean_osc_title(raw: &str, app: Option<&str>) -> String {
    let base = crate::terminal::shown_title(raw);
    let cleaned = strip_leading_status(base.as_ref());
    if cleaned.is_empty() {
        return cleaned;
    }
    strip_agent_brand_prefix(&cleaned, app)
}

pub(crate) fn is_path_title(raw: &str) -> bool {
    let trimmed = raw.trim_start_matches(|c: char| {
        !c.is_alphabetic() && !c.is_numeric() && c != '~' && c != '/'
    });
    if trimmed.starts_with('~') || trimmed.starts_with('/') {
        return true;
    }
    let bytes = trimmed.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\'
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
        && !cleaned.contains('@')
}

pub(crate) fn resolve_parent_title(input: ParentTitleInput<'_>) -> String {
    let non_agent = |candidate: Option<&str>| -> Option<String> {
        candidate
            .map(str::trim)
            .filter(|s| !s.is_empty() && !is_agent_identity(s, input.app))
            .map(str::to_owned)
    };

    if let Some(pane) = non_agent(input.pane_title) {
        return pane;
    }
    if !input.many_in_tab
        && let Some(tab) = non_agent(input.tab_explicit_name)
    {
        return tab;
    }
    for candidate in [input.report_msg, input.raw_osc_title]
        .into_iter()
        .flatten()
    {
        let cleaned = clean_osc_title(candidate, input.app);
        if is_telling_osc_title(candidate, &cleaned, input.addr, input.app) {
            return cleaned;
        }
    }
    if let Some(live_name) = non_agent(input.live_name).filter(|s| s != input.addr) {
        return live_name;
    }
    if let Some(tab) = non_agent(input.tab_explicit_name) {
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

pub(crate) fn resolve_child_title(
    addr: &str,
    app: Option<&str>,
    live_name: Option<&str>,
    report_msg: Option<&str>,
    raw_osc_title: Option<&str>,
    live_template: Option<&str>,
) -> String {
    if let Some(name) = live_name
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != addr && !is_agent_identity(s, app))
    {
        return name.to_owned();
    }
    for candidate in [report_msg, raw_osc_title].into_iter().flatten() {
        let cleaned = clean_osc_title(candidate, app);
        if is_telling_osc_title(candidate, &cleaned, addr, app) {
            return cleaned;
        }
    }
    if let Some(template) = live_template
        .map(str::trim)
        .filter(|s| !s.is_empty() && !is_agent_identity(s, app))
    {
        return template.to_owned();
    }
    "Sub-agent".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }

    #[test]
    fn telling_filter_rejects_empty_addr_agent_identity_paths_and_hosts() {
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
            ("dev@prod-box:~/app", Some("agy")),
        ] {
            let cleaned = clean_osc_title(raw, app);
            assert!(
                !is_telling_osc_title(raw, &cleaned, "term-1", app),
                "expected non-telling for raw={raw:?}, cleaned={cleaned:?}"
            );
        }

        let valid = clean_osc_title("\u{2733} Fix login bug", Some("claude-code"));
        assert!(is_telling_osc_title(
            "\u{2733} Fix login bug",
            &valid,
            "term-1",
            Some("claude-code")
        ));
    }

    #[test]
    fn resolve_parent_title_respects_priority_and_never_falls_back_to_agent_name() {
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                pane_title: Some("Auth Pane"),
                tab_explicit_name: Some("Auth Tab"),
                tab_fallback_index: "1",
                many_in_tab: false,
                report_msg: Some("Msg title"),
                raw_osc_title: Some("Fix login"),
                live_name: Some("Worker"),
                space_name: "aimcp",
            }),
            "Auth Pane"
        );

        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                pane_title: None,
                tab_explicit_name: Some("Auth Tab"),
                tab_fallback_index: "1",
                many_in_tab: false,
                report_msg: Some("Msg title"),
                raw_osc_title: Some("Fix login"),
                live_name: None,
                space_name: "aimcp",
            }),
            "Auth Tab"
        );

        // Antigravity sets OSC title to "agy" and puts task title in 7501 status.msg.
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t3rq",
                app: Some("antigravity"),
                pane_title: None,
                tab_explicit_name: None,
                tab_fallback_index: "1",
                many_in_tab: false,
                report_msg: Some("灵动岛任务标题显示设置"),
                raw_osc_title: Some("agy"),
                live_name: None,
                space_name: "herdr-app",
            }),
            "灵动岛任务标题显示设置"
        );

        // report_msg beats generic/stale OSC title; non-telling report_msg falls through to OSC title.
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                pane_title: None,
                tab_explicit_name: None,
                tab_fallback_index: "1",
                many_in_tab: false,
                report_msg: Some("Antigravity"),
                raw_osc_title: Some("Antigravity - Fix notch island"),
                live_name: None,
                space_name: "aimcp",
            }),
            "Fix notch island"
        );

        // A tab explicitly named after the agent itself is skipped in favor of OSC title.
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                pane_title: None,
                tab_explicit_name: Some("Antigravity"),
                tab_fallback_index: "1",
                many_in_tab: false,
                report_msg: None,
                raw_osc_title: Some("Antigravity - Fix notch island"),
                live_name: None,
                space_name: "aimcp",
            }),
            "Fix notch island"
        );

        // Multiple agents in one tab skip shared tab name and pick per-agent OSC title.
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                pane_title: None,
                tab_explicit_name: Some("Shared Tab"),
                tab_fallback_index: "1",
                many_in_tab: true,
                report_msg: None,
                raw_osc_title: Some("Agent One Task"),
                live_name: None,
                space_name: "aimcp",
            }),
            "Agent One Task"
        );

        // Multi-agent tab without telling OSC title falls back to live.name before shared tab name.
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                pane_title: None,
                tab_explicit_name: Some("Shared Tab"),
                tab_fallback_index: "1",
                many_in_tab: true,
                report_msg: None,
                raw_osc_title: Some("~/repo"),
                live_name: Some("Named Worker"),
                space_name: "aimcp",
            }),
            "Named Worker"
        );

        // Multi-agent tab with neither telling OSC nor live.name falls back to explicit tab name.
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                pane_title: None,
                tab_explicit_name: Some("Shared Tab"),
                tab_fallback_index: "1",
                many_in_tab: true,
                report_msg: Some("~/repo"),
                raw_osc_title: Some("Antigravity"),
                live_name: Some("Antigravity"),
                space_name: "aimcp",
            }),
            "Shared Tab"
        );

        // Completely untitled agent falls back to space_name, then Tab N, then Untitled; never Agent name.
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                pane_title: None,
                tab_explicit_name: None,
                tab_fallback_index: "1",
                many_in_tab: false,
                report_msg: None,
                raw_osc_title: Some("Antigravity"),
                live_name: Some("agy"),
                space_name: "aimcp",
            }),
            "aimcp"
        );
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                pane_title: None,
                tab_explicit_name: None,
                tab_fallback_index: "2",
                many_in_tab: false,
                report_msg: None,
                raw_osc_title: None,
                live_name: None,
                space_name: "",
            }),
            "Tab 2"
        );
        assert_eq!(
            resolve_parent_title(ParentTitleInput {
                addr: "t1",
                app: Some("agy"),
                pane_title: None,
                tab_explicit_name: None,
                tab_fallback_index: "",
                many_in_tab: false,
                report_msg: None,
                raw_osc_title: None,
                live_name: None,
                space_name: "",
            }),
            "Untitled"
        );
    }

    #[test]
    fn resolve_child_title_respects_priority_and_never_falls_back_to_agent_name() {
        assert_eq!(
            resolve_child_title(
                "c1",
                Some("codex"),
                Some("Worker 1"),
                Some("Report task"),
                Some("Run tests"),
                Some("worker")
            ),
            "Worker 1"
        );
        assert_eq!(
            resolve_child_title(
                "c1",
                Some("codex"),
                Some("Codex"),
                Some("Report task"),
                Some("Codex - Run tests"),
                Some("worker")
            ),
            "Report task"
        );
        assert_eq!(
            resolve_child_title(
                "c1",
                Some("codex"),
                Some("Codex"),
                None,
                Some("Codex - Run tests"),
                Some("worker")
            ),
            "Run tests"
        );
        assert_eq!(
            resolve_child_title(
                "c1",
                Some("codex"),
                None,
                None,
                Some("~/repo"),
                Some("reviewer")
            ),
            "reviewer"
        );
        assert_eq!(
            resolve_child_title(
                "c1",
                Some("codex"),
                Some("Codex"),
                Some("codex"),
                Some("codex"),
                Some("Codex")
            ),
            "Sub-agent"
        );
    }
}
