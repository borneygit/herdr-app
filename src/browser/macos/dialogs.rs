//! Native macOS JavaScript dialogs and file upload panels for `WKUIDelegate`.

use block2::DynBlock;
use objc2::{MainThreadMarker, MainThreadOnly, class, msg_send, rc::Retained, runtime::Bool};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSModalResponseOK, NSOpenPanel, NSTextField,
};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString, NSURL};
use objc2_web_kit::{WKFrameInfo, WKOpenPanelParameters};
use std::ptr;

const PROMPT_FIELD_WIDTH: f64 = 300.0;
const PROMPT_FIELD_HEIGHT: f64 = 24.0;

pub(super) fn run_js_alert(
    marker: MainThreadMarker,
    message: &NSString,
    frame: &WKFrameInfo,
    completion_handler: &DynBlock<dyn Fn()>,
) {
    let alert = make_dialog_alert(marker, message, frame);
    alert.addButtonWithTitle(&NSString::from_str("OK"));
    let _ = alert.runModal();
    completion_handler.call(());
}

pub(super) fn run_js_confirm(
    marker: MainThreadMarker,
    message: &NSString,
    frame: &WKFrameInfo,
    completion_handler: &DynBlock<dyn Fn(Bool)>,
) {
    let alert = make_dialog_alert(marker, message, frame);
    alert.addButtonWithTitle(&NSString::from_str("OK"));
    alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    let confirmed = alert.runModal() == NSAlertFirstButtonReturn;
    completion_handler.call((Bool::new(confirmed),));
}

pub(super) fn run_js_prompt(
    marker: MainThreadMarker,
    prompt: &NSString,
    default_text: Option<&NSString>,
    frame: &WKFrameInfo,
    completion_handler: &DynBlock<dyn Fn(*mut NSString)>,
) {
    let alert = make_dialog_alert(marker, prompt, frame);
    alert.addButtonWithTitle(&NSString::from_str("OK"));
    alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    let input = NSTextField::initWithFrame(
        NSTextField::alloc(marker),
        NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(PROMPT_FIELD_WIDTH, PROMPT_FIELD_HEIGHT),
        ),
    );
    input.setEditable(true);
    input.setSelectable(true);
    input.setBezeled(true);
    input.setDrawsBackground(true);
    if let Some(default_text) = default_text {
        input.setStringValue(default_text);
    }
    alert.setAccessoryView(Some(&input));
    alert.layout();
    alert.window().setInitialFirstResponder(Some(&input));

    if alert.runModal() == NSAlertFirstButtonReturn {
        let value = input.stringValue();
        completion_handler.call((Retained::as_ptr(&value).cast_mut(),));
    } else {
        completion_handler.call((ptr::null_mut(),));
    }
}

pub(super) fn run_open_panel(
    _marker: MainThreadMarker,
    parameters: &WKOpenPanelParameters,
    completion_handler: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
) {
    // SAFETY: Caller is on the main thread; WebKit supplies a live WKOpenPanelParameters instance.
    let (allows_multiple, allows_directories) = unsafe {
        (
            parameters.allowsMultipleSelection(),
            parameters.allowsDirectories(),
        )
    };
    // SAFETY: AppKit can return nil despite objc2-app-kit 0.3.2 declaring openPanel non-null.
    let panel: Option<Retained<NSOpenPanel>> = unsafe { msg_send![class!(NSOpenPanel), openPanel] };
    let Some(panel) = panel else {
        completion_handler.call((ptr::null_mut(),));
        return;
    };
    panel.setAllowsMultipleSelection(allows_multiple);
    panel.setCanChooseDirectories(allows_directories);
    panel.setCanChooseFiles(!allows_directories);

    if panel.runModal() == NSModalResponseOK {
        let urls = panel.URLs();
        completion_handler.call((Retained::as_ptr(&urls).cast_mut(),));
    } else {
        completion_handler.call((ptr::null_mut(),));
    }
}

fn make_dialog_alert(
    marker: MainThreadMarker,
    body: &NSString,
    frame: &WKFrameInfo,
) -> Retained<NSAlert> {
    let alert = NSAlert::new(marker);
    let heading = format_dialog_heading(frame_origin_host(frame).as_deref());
    alert.setMessageText(&NSString::from_str(&heading));
    alert.setInformativeText(body);
    alert
}

fn frame_origin_host(frame: &WKFrameInfo) -> Option<String> {
    // SAFETY: WebKit provides a live WKFrameInfo for the duration of the WKUIDelegate callback.
    let url = unsafe { frame.request().URL() }?;
    let raw = url.absoluteString()?.to_string();
    url::Url::parse(&raw)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_owned))
}

fn format_dialog_heading(host: Option<&str>) -> String {
    let clean = host
        .map(str::trim)
        .filter(|value| !value.is_empty() && !value.chars().any(char::is_control));
    match clean {
        Some(host) => format!("{host} says"),
        None => "This page says".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::format_dialog_heading;

    #[test]
    fn dialog_heading_includes_clean_host_or_falls_back() {
        assert_eq!(
            format_dialog_heading(Some("example.com")),
            "example.com says"
        );
        assert_eq!(
            format_dialog_heading(Some("  app.example.com  ")),
            "app.example.com says"
        );
        assert_eq!(format_dialog_heading(None), "This page says");
        assert_eq!(format_dialog_heading(Some("")), "This page says");
        assert_eq!(format_dialog_heading(Some("   ")), "This page says");
        assert_eq!(
            format_dialog_heading(Some("example.com\nspoof")),
            "This page says"
        );
    }
}
