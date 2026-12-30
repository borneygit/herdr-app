//! Shared macOS `WKWebViewConfiguration` and `WKWebView` setup.

use objc2::{MainThreadMarker, ffi::NSInteger, msg_send, sel};
use objc2_foundation::{NSBundle, NSString};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration, WKWebsiteDataStore};
use std::sync::OnceLock;

// Verified against Apple WebKit / objc2-web-kit 0.3.2:
// WKInactiveSchedulingPolicySuspend = 0, Throttle = 1, None = 2.
const WK_INACTIVE_SCHEDULING_POLICY_SUSPEND: NSInteger = 0;
const FALLBACK_SAFARI_VERSION: &str = "18.3";
const SAFARI_BUNDLE_PATHS: [&str; 2] = [
    "/Applications/Safari.app",
    "/System/Volumes/Preboot/Cryptexes/App/System/Applications/Safari.app",
];

pub(super) fn configure_web_view_configuration(
    configuration: &WKWebViewConfiguration,
    marker: MainThreadMarker,
) {
    // SAFETY: Caller holds MainThreadMarker, confining WebKit configuration to the main thread.
    unsafe {
        let store = WKWebsiteDataStore::defaultDataStore(marker);
        configuration.setWebsiteDataStore(&store);
        configuration
            .setApplicationNameForUserAgent(Some(&NSString::from_str(safari_application_name())));

        let preferences = configuration.preferences();
        let can_suspend: bool = msg_send![
            &*preferences,
            respondsToSelector: sel!(setInactiveSchedulingPolicy:)
        ];
        if can_suspend {
            let (): () = msg_send![
                &*preferences,
                setInactiveSchedulingPolicy: WK_INACTIVE_SCHEDULING_POLICY_SUSPEND
            ];
        }
        let can_fullscreen: bool = msg_send![
            &*preferences,
            respondsToSelector: sel!(setElementFullscreenEnabled:)
        ];
        if can_fullscreen {
            preferences.setElementFullscreenEnabled(true);
        }
        // `setDeveloperExtrasEnabled:` is absent on macOS 26; the private setter is checked first.
        let can_dev_extras: bool = msg_send![
            &*preferences,
            respondsToSelector: sel!(_setDeveloperExtrasEnabled:)
        ];
        if can_dev_extras {
            let (): () = msg_send![&*preferences, _setDeveloperExtrasEnabled: true];
        }
    }
}

pub(super) fn configure_web_view(view: &WKWebView) {
    // SAFETY: `view` is a live main-thread WKWebView; selector availability is checked for macOS 13.3+.
    unsafe {
        let can_inspect: bool = msg_send![view, respondsToSelector: sel!(setInspectable:)];
        if can_inspect {
            view.setInspectable(true);
        }
    }
}

fn safari_application_name() -> &'static str {
    static APP_NAME: OnceLock<String> = OnceLock::new();
    APP_NAME
        .get_or_init(|| {
            let detected = read_installed_safari_version();
            format_safari_application_name(detected.as_deref())
        })
        .as_str()
}

fn read_installed_safari_version() -> Option<String> {
    let key = NSString::from_str("CFBundleShortVersionString");
    for path in SAFARI_BUNDLE_PATHS {
        let Some(bundle) = NSBundle::bundleWithPath(&NSString::from_str(path)) else {
            continue;
        };
        let Some(value) = bundle.objectForInfoDictionaryKey(&key) else {
            continue;
        };
        if let Some(version) = value.downcast_ref::<NSString>() {
            return Some(version.to_string());
        }
    }
    None
}

fn format_safari_application_name(raw_version: Option<&str>) -> String {
    let version = raw_version
        .map(str::trim)
        .filter(|ver| is_valid_safari_version(ver))
        .unwrap_or(FALLBACK_SAFARI_VERSION);
    format!("Version/{version} Safari/605.1.15")
}

fn is_valid_safari_version(version: &str) -> bool {
    !version.is_empty()
        && version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::format_safari_application_name;

    #[test]
    fn safari_application_name_accepts_clean_dotted_versions() {
        assert_eq!(
            format_safari_application_name(Some("26.6.2")),
            "Version/26.6.2 Safari/605.1.15"
        );
        assert_eq!(
            format_safari_application_name(Some("18.3")),
            "Version/18.3 Safari/605.1.15"
        );
        assert_eq!(
            format_safari_application_name(Some(" 17.6.1 ")),
            "Version/17.6.1 Safari/605.1.15"
        );
    }

    #[test]
    fn safari_application_name_falls_back_on_missing_or_invalid_values() {
        for raw in [
            None,
            Some(""),
            Some("   "),
            Some("18..3"),
            Some(".18"),
            Some("18."),
            Some("abc"),
            Some("18.3 Safari/123"),
            Some("18.3\nEvil"),
        ] {
            assert_eq!(
                format_safari_application_name(raw),
                "Version/18.3 Safari/605.1.15",
                "{raw:?}"
            );
        }
    }
}
