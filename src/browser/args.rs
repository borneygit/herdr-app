//! Validation at the command boundary, without restricting URL schemes.

use super::{BrowserInsets, EvalWorld};
use serde_json::Value;
use std::path::PathBuf;

const MAX_ID_LEN: usize = 64;
pub(super) const DEFAULT_EVAL_TIMEOUT_MS: u64 = 10_000;
pub(super) const MAX_EVAL_TIMEOUT_MS: u64 = 25_000;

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

pub(super) fn hidden(args: &Value) -> Result<Option<bool>, String> {
    match args.get("hidden") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err("hidden must be a boolean".into()),
    }
}

pub(super) fn script(args: &Value) -> Result<&str, String> {
    let script = string(args, "script")?;
    if script.trim().is_empty() {
        return Err("script must be a non-empty string".into());
    }
    Ok(script)
}

pub(super) fn timeout_ms(args: &Value) -> Result<u64, String> {
    match args.get("timeout_ms") {
        None | Some(Value::Null) => Ok(DEFAULT_EVAL_TIMEOUT_MS),
        Some(value) => value
            .as_u64()
            .filter(|ms| (1..=MAX_EVAL_TIMEOUT_MS).contains(ms))
            .ok_or_else(|| {
                format!("timeout_ms must be an integer between 1 and {MAX_EVAL_TIMEOUT_MS}")
            }),
    }
}

pub(super) fn eval_world(args: &Value) -> Result<EvalWorld, String> {
    match args.get("world") {
        None | Some(Value::Null) => Ok(EvalWorld::Isolated),
        Some(Value::String(world)) => match world.as_str() {
            "isolated" => Ok(EvalWorld::Isolated),
            "page" => Ok(EvalWorld::Page),
            _ => Err("world must be \"isolated\" or \"page\"".into()),
        },
        Some(_) => Err("world must be \"isolated\" or \"page\"".into()),
    }
}

pub(super) fn screenshot_path(args: &Value) -> Result<PathBuf, String> {
    let raw = string(args, "path")?;
    if raw.trim().is_empty() {
        return Err("path must be a non-empty absolute .png file path".into());
    }
    let path = PathBuf::from(raw);
    if !path.is_absolute() {
        return Err("path must be an absolute .png file path".into());
    }
    if path
        .extension()
        .is_none_or(|ext| !ext.eq_ignore_ascii_case("png"))
    {
        return Err("path must end in .png".into());
    }
    Ok(path)
}
