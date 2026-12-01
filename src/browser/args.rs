//! Validation at the command boundary, without restricting URL schemes.

use super::BrowserInsets;
use serde_json::Value;

const MAX_ID_LEN: usize = 64;

pub(super) fn id(args: &Value) -> Result<&str, String> {
    let id = string(args, "id")?;
    if id.is_empty()
        || id.len() > MAX_ID_LEN
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        return Err("id must match [A-Za-z0-9_-]{1,64}".into());
    }
    Ok(id)
}

pub(super) fn string<'args>(args: &'args Value, key: &str) -> Result<&'args str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{key} must be a string"))
}

pub(super) fn slot(args: &Value) -> Result<&str, String> {
    let slot = string(args, "slot")?;
    if slot.trim().is_empty() || slot.starts_with("overlay:") || slot.contains("#frame") {
        return Err("slot must be non-empty and cannot be an overlay or #frame header".into());
    }
    Ok(slot)
}

pub(super) fn url(args: &Value) -> Result<&str, String> {
    let url = string(args, "url")?;
    let scheme = url.split_once(':').map(|(scheme, _)| scheme).unwrap_or("");
    if url.chars().any(|ch| ch.is_whitespace() || ch.is_control())
        || !scheme
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
        || !scheme
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
    {
        return Err("url must be non-empty, have a valid scheme followed by ':', and contain no whitespace or control characters".into());
    }
    Ok(url)
}

pub(super) fn insets(args: &Value) -> Result<BrowserInsets, String> {
    let Some(value) = args.get("insets") else {
        return Ok(BrowserInsets::default());
    };
    let object = value.as_object().ok_or("insets must be an object")?;
    if object
        .keys()
        .any(|key| !matches!(key.as_str(), "top" | "right" | "bottom" | "left"))
    {
        return Err("insets accepts only top, right, bottom, left".into());
    }
    let edge = |key: &str| -> Result<f64, String> {
        match object.get(key) {
            None => Ok(0.0),
            Some(value) => value
                .as_f64()
                .filter(|number| number.is_finite() && *number >= 0.0)
                .ok_or_else(|| format!("insets.{key} must be a finite non-negative number")),
        }
    };
    Ok(BrowserInsets {
        top: edge("top")?,
        right: edge("right")?,
        bottom: edge("bottom")?,
        left: edge("left")?,
    })
}
