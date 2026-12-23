//! macOS WKWebView automation primitives (`browser.eval`, `browser.screenshot`).
//! Isolated from the main browser host module to keep fork rebases minimal.

use super::super::{BrowserReply, EvalRequest, EvalWorld};
use block2::RcBlock;
use objc2::{MainThreadMarker, runtime::AnyObject};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
use objc2_foundation::{NSData, NSDictionary, NSError, NSString};
use objc2_web_kit::{WKContentWorld, WKSnapshotConfiguration, WKWebView};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

const MAX_EVAL_RESULT_BYTES: usize = 1_048_576;
static SHOT_SEQ: AtomicU64 = AtomicU64::new(1);

pub(super) fn eval_script(
    view: &WKWebView,
    marker: MainThreadMarker,
    request: EvalRequest,
    reply: BrowserReply,
) {
    let body = NSString::from_str(&wrap_eval_script(&request.script, request.timeout_ms));
    // SAFETY: MainThreadMarker guarantees we are on the main thread required by WKContentWorld.
    let world = unsafe {
        match request.world {
            EvalWorld::Isolated => WKContentWorld::defaultClientWorld(marker),
            EvalWorld::Page => WKContentWorld::pageWorld(marker),
        }
    };
    let reply_slot = Mutex::new(Some(reply));
    let completion = RcBlock::new(move |result: *mut AnyObject, error: *mut NSError| {
        let Some(reply) = reply_slot.lock().ok().and_then(|mut guard| guard.take()) else {
            return;
        };
        let _ = reply.send(decode_eval_callback(result, error));
    });
    // SAFETY: view is retained on the main thread; body, world, and completion block are valid for the call.
    unsafe {
        view.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
            &body,
            None,
            None,
            &world,
            Some(&completion),
        );
    }
}

pub(super) fn take_screenshot(
    view: &WKWebView,
    marker: MainThreadMarker,
    path: PathBuf,
    reply: BrowserReply,
) {
    let bounds = view.bounds();
    if bounds.size.width <= 0.0 || bounds.size.height <= 0.0 {
        let _ = reply.send(json!({
            "error": "browser view has zero size; show or resize it before taking a screenshot"
        }));
        return;
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && !parent.exists()
    {
        let _ = reply.send(json!({
            "error": format!("screenshot directory does not exist: {}", parent.display())
        }));
        return;
    }
    // SAFETY: MainThreadMarker guarantees main-thread allocation of WKSnapshotConfiguration.
    let config = unsafe { WKSnapshotConfiguration::new(marker) };
    let reply_slot = Mutex::new(Some(reply));
    let completion = RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
        let Some(reply) = reply_slot.lock().ok().and_then(|mut guard| guard.take()) else {
            return;
        };
        if !error.is_null() {
            // SAFETY: WebKit guarantees error points to a valid NSError during the callback.
            let msg = unsafe { &*error }.localizedDescription().to_string();
            let _ = reply.send(json!({ "error": format!("browser screenshot failed: {msg}") }));
            return;
        }
        if image.is_null() {
            let _ = reply.send(json!({ "error": "WebKit returned an empty snapshot" }));
            return;
        }
        // SAFETY: WebKit guarantees image points to a valid NSImage during the callback.
        let Some(tiff) = (unsafe { &*image }).TIFFRepresentation() else {
            let _ = reply.send(json!({ "error": "failed to extract snapshot image data" }));
            return;
        };
        let tiff_bytes = tiff.to_vec();
        let target_path = path.clone();
        std::thread::spawn(move || {
            let outcome = encode_and_write_png(&tiff_bytes, &target_path);
            let response = match outcome {
                Ok(()) => json!({ "ok": true, "path": target_path.display().to_string() }),
                Err(error) => json!({ "error": error }),
            };
            let _ = reply.send(response);
        });
    });
    // SAFETY: view is retained on the main thread; config and completion block are valid for the call.
    unsafe {
        view.takeSnapshotWithConfiguration_completionHandler(Some(&config), &completion);
    }
}

fn wrap_eval_script(script: &str, timeout_ms: u64) -> String {
    format!(
        concat!(
            "const __herdrTimeoutMs = {timeout_ms};\n",
            "const __herdrRun = async () => {{\n",
            "{script}\n",
            "}};\n",
            "let __herdrTimerId;\n",
            "const __herdrTimer = new Promise((_, reject) => {{\n",
            "  __herdrTimerId = setTimeout(() => reject(new Error(`browser.eval timed out after ${{__herdrTimeoutMs}}ms`)), __herdrTimeoutMs);\n",
            "}});\n",
            "try {{\n",
            "  const __herdrValue = await Promise.race([__herdrRun(), __herdrTimer]);\n",
            "  const __herdrJson = JSON.stringify(__herdrValue === undefined ? null : __herdrValue);\n",
            "  if (typeof __herdrJson !== \"string\") {{\n",
            "    return JSON.stringify({{ __herdr_err: \"browser.eval result is not JSON-serializable\" }});\n",
            "  }}\n",
            "  if (__herdrJson.length > {max_bytes}) {{\n",
            "    return JSON.stringify({{ __herdr_err: `browser.eval result exceeds {max_bytes} byte limit (${{__herdrJson.length}} chars)` }});\n",
            "  }}\n",
            "  return JSON.stringify({{ __herdr_ok: __herdrJson }});\n",
            "}} catch (__herdrError) {{\n",
            "  const __herdrMsg = __herdrError && typeof __herdrError === \"object\" && \"message\" in __herdrError\n",
            "    ? String(__herdrError.message)\n",
            "    : String(__herdrError);\n",
            "  return JSON.stringify({{ __herdr_err: __herdrMsg }});\n",
            "}} finally {{\n",
            "  clearTimeout(__herdrTimerId);\n",
            "}}\n",
        ),
        timeout_ms = timeout_ms,
        script = script,
        max_bytes = MAX_EVAL_RESULT_BYTES,
    )
}

fn decode_eval_callback(result: *mut AnyObject, error: *mut NSError) -> Value {
    if !error.is_null() {
        // SAFETY: WebKit guarantees error points to a valid NSError during the callback.
        let err = unsafe { &*error };
        return json!({ "error": format_webkit_error(err) });
    }
    if result.is_null() {
        return json!({ "ok": true, "value": Value::Null });
    }
    // SAFETY: WebKit guarantees result points to a valid Objective-C object during the callback.
    let object = unsafe { &*result };
    let Some(raw) = object.downcast_ref::<NSString>() else {
        return json!({ "error": "browser.eval returned an unexpected non-string payload" });
    };
    let text = raw.to_string();
    decode_eval_envelope(&text)
}

fn format_webkit_error(error: &NSError) -> String {
    let user_info = error.userInfo();
    let key = NSString::from_str("WKJavaScriptExceptionMessage");
    if let Some(detail) = user_info.objectForKey(&key)
        && let Some(message) = detail.downcast_ref::<NSString>()
    {
        let text = message.to_string();
        if !text.trim().is_empty() {
            return format!("JavaScript error: {text}");
        }
    }
    error.localizedDescription().to_string()
}

fn decode_eval_envelope(text: &str) -> Value {
    let envelope: Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(error) => return json!({ "error": format!("failed to decode eval response: {error}") }),
    };
    if let Some(err) = envelope.get("__herdr_err").and_then(Value::as_str) {
        return json!({ "error": err });
    }
    let Some(payload) = envelope.get("__herdr_ok").and_then(Value::as_str) else {
        return json!({ "error": "malformed eval response envelope" });
    };
    if payload.len() > MAX_EVAL_RESULT_BYTES {
        return json!({
            "error": format!(
                "browser.eval result exceeds {MAX_EVAL_RESULT_BYTES} byte limit ({} bytes)",
                payload.len()
            )
        });
    }
    match serde_json::from_str::<Value>(payload) {
        Ok(value) => json!({ "ok": true, "value": value }),
        Err(error) => json!({ "error": format!("failed to parse eval JSON result: {error}") }),
    }
}

fn encode_and_write_png(tiff_bytes: &[u8], path: &Path) -> Result<(), String> {
    let png_bytes = objc2::rc::autoreleasepool(|_| -> Result<Vec<u8>, String> {
        let data = NSData::with_bytes(tiff_bytes);
        let rep = NSBitmapImageRep::imageRepWithData(&data)
            .ok_or_else(|| "failed to decode snapshot TIFF representation".to_owned())?;
        let properties = NSDictionary::new();
        // SAFETY: rep is a valid NSBitmapImageRep and properties is an empty NSDictionary matching AppKit's contract.
        let png_data = unsafe {
            rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &properties)
        }
        .ok_or_else(|| "failed to encode snapshot as PNG".to_owned())?;
        Ok(png_data.to_vec())
    })?;
    write_atomic_bytes(path, &png_bytes)
}

fn screenshot_scratch_path(path: &Path, seq: u64) -> PathBuf {
    path.with_file_name(format!(
        ".orbit-browser-shot-{}-{seq}.png",
        std::process::id()
    ))
}

fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let seq = SHOT_SEQ.fetch_add(1, Ordering::Relaxed);
    let temporary = screenshot_scratch_path(path, seq);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|error| format!("cannot create temporary screenshot file: {error}"))?;
    let write_result = (|| -> std::io::Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, path)?;
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("cannot save browser screenshot: {error}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_eval_envelope_handles_ok_err_and_size_limit() {
        assert_eq!(
            decode_eval_envelope(r#"{"__herdr_ok":"{\"a\":1}"}"#),
            json!({ "ok": true, "value": { "a": 1 } })
        );
        assert_eq!(
            decode_eval_envelope(r#"{"__herdr_ok":"null"}"#),
            json!({ "ok": true, "value": null })
        );
        assert_eq!(
            decode_eval_envelope(r#"{"__herdr_err":"boom"}"#),
            json!({ "error": "boom" })
        );
        let huge = "a".repeat(MAX_EVAL_RESULT_BYTES + 1);
        let envelope = json!({ "__herdr_ok": format!("\"{huge}\"") }).to_string();
        assert!(
            decode_eval_envelope(&envelope)
                .get("error")
                .and_then(Value::as_str)
                .is_some_and(|e| e.contains("byte limit"))
        );
    }

    #[test]
    fn screenshot_scratch_file_uses_an_orbit_prefix_beside_the_target() {
        let target = Path::new("screenshots/shot.png");
        let scratch = screenshot_scratch_path(target, 42);
        assert_eq!(
            scratch,
            target.with_file_name(format!(".orbit-browser-shot-{}-42.png", std::process::id()))
        );
    }

    #[test]
    fn write_atomic_bytes_overwrites_existing_and_fails_on_missing_parent() {
        let dir = std::env::temp_dir().join(format!("orbit-shot-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("shot.png");
        write_atomic_bytes(&target, b"first").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"first");
        write_atomic_bytes(&target, b"second").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"second");

        let missing = dir.join("no-such-dir/shot.png");
        assert!(write_atomic_bytes(&missing, b"x").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
