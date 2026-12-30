//! Shared macOS `WKDownloadDelegate` registry and download URL/filename policy.

use block2::DynBlock;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, Message, class, define_class, msg_send,
    rc::Retained, runtime::ProtocolObject, sel,
};
use objc2_app_kit::{NSModalResponseOK, NSSavePanel};
use objc2_foundation::{
    NSError, NSObject, NSObjectProtocol, NSString, NSURL, NSURLRequest, NSURLResponse,
};
use objc2_web_kit::{
    WKDownload, WKDownloadDelegate, WKDownloadRedirectPolicy, WKNavigationAction,
    WKNavigationResponse, WKNavigationResponsePolicy,
};
use std::{
    cell::RefCell,
    io::ErrorKind,
    path::{Path, PathBuf},
    ptr,
    rc::Rc,
};

const URL_ERROR_CANCELLED: isize = -999;
const DOWNLOAD_URL_DENIED: &str = "download URL is not allowed";

pub(super) fn should_perform_download(navigation_action: &WKNavigationAction) -> bool {
    // SAFETY: Caller is on the main thread with a live WKNavigationAction; selector is macOS 11.3+.
    unsafe {
        let supported: bool = msg_send![
            navigation_action,
            respondsToSelector: sel!(shouldPerformDownload)
        ];
        supported && navigation_action.shouldPerformDownload()
    }
}

pub(super) fn is_download_url_allowed(raw_url: Option<&str>) -> bool {
    let Some(raw) = raw_url.filter(|value| !value.is_empty()) else {
        return false;
    };
    let Ok(parsed) = url::Url::parse(raw) else {
        return false;
    };
    match parsed.scheme() {
        "http" | "https" | "data" => true,
        "blob" => is_blob_download_origin_allowed(raw),
        _ => false,
    }
}

fn is_blob_download_origin_allowed(raw: &str) -> bool {
    let Some(rest) = raw
        .get(..5)
        .filter(|prefix| prefix.eq_ignore_ascii_case("blob:"))
        .and_then(|_| raw.get(5..))
    else {
        return false;
    };
    if rest
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("null/"))
    {
        return true;
    }
    url::Url::parse(rest)
        .ok()
        .is_some_and(|inner| matches!(inner.scheme(), "http" | "https"))
}

pub(super) fn decide_navigation_response(
    navigation_response: &WKNavigationResponse,
    decision_handler: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
) -> Result<(), String> {
    // SAFETY: WebKit supplies a live WKNavigationResponse on the main thread.
    let (can_show, response_url) = unsafe {
        (
            navigation_response.canShowMIMEType(),
            url_string(navigation_response.response().URL()),
        )
    };
    if can_show {
        decision_handler.call((WKNavigationResponsePolicy::Allow,));
        return Ok(());
    }
    if is_download_url_allowed(response_url.as_deref()) {
        decision_handler.call((WKNavigationResponsePolicy::Download,));
        Ok(())
    } else {
        decision_handler.call((WKNavigationResponsePolicy::Cancel,));
        Err(DOWNLOAD_URL_DENIED.into())
    }
}

pub(super) fn sanitize_download_filename(raw: &str) -> String {
    let last_segment = raw
        .split(['/', '\\'])
        .rfind(|segment| !segment.is_empty())
        .unwrap_or("");
    let cleaned: String = last_segment.chars().filter(|ch| !ch.is_control()).collect();
    let trimmed = cleaned.trim().trim_start_matches('.');
    if trimmed.is_empty() {
        "download".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn default_downloads_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    let dir = PathBuf::from(home).join("Downloads");
    dir.is_dir().then_some(dir)
}

/// Removes a pre-existing file after `NSSavePanel` confirmed replacement because
/// `WKDownload` fails with `NSFileWriteFileExistsError` if the destination exists.
fn prepare_download_destination(path: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("cannot inspect download destination: {error}")),
        Ok(meta) if meta.is_dir() => Err("download destination is a directory".into()),
        Ok(_) => std::fs::remove_file(path)
            .map_err(|error| format!("cannot replace download destination: {error}")),
    }
}

#[derive(Default)]
struct DownloadStore {
    next_id: u64,
    downloads: Vec<DownloadEntry>,
}

struct DownloadEntry {
    download_id: u64,
    parent_id: String,
    download: Retained<WKDownload>,
    delegate: Retained<DownloadDelegate>,
}

impl DownloadEntry {
    fn teardown(self, cancel: bool) -> Retained<DownloadDelegate> {
        // SAFETY: Both retained objects remain live on the main thread; clear weak delegate before dropping.
        unsafe {
            self.download.setDelegate(None);
            if cancel {
                self.download.cancel(None);
            }
        }
        self.delegate
    }
}

#[derive(Clone, Default)]
pub(super) struct DownloadRegistry {
    store: Rc<RefCell<DownloadStore>>,
}

impl DownloadRegistry {
    pub(super) fn register(
        &self,
        parent_id: &str,
        download: &WKDownload,
        marker: MainThreadMarker,
    ) {
        let download_id = {
            let mut store = self.store.borrow_mut();
            store.next_id += 1;
            store.next_id
        };
        let delegate = DownloadDelegate::new(download_id, self.clone(), marker);
        let retained_download = download.retain();
        // SAFETY: DownloadDelegate matches WKDownloadDelegate and is retained by DownloadEntry
        // until finish/cancel clears the weak delegate reference.
        unsafe {
            retained_download.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        }
        self.store.borrow_mut().downloads.push(DownloadEntry {
            download_id,
            parent_id: parent_id.to_owned(),
            download: retained_download,
            delegate,
        });
    }

    fn is_active(&self, download_id: u64) -> bool {
        self.store
            .borrow()
            .downloads
            .iter()
            .any(|entry| entry.download_id == download_id)
    }

    fn finish(&self, download_id: u64) -> Option<Retained<DownloadDelegate>> {
        let entry = {
            let mut store = self.store.borrow_mut();
            let index = store
                .downloads
                .iter()
                .position(|entry| entry.download_id == download_id)?;
            store.downloads.swap_remove(index)
        };
        Some(entry.teardown(false))
    }

    pub(super) fn cancel_for_parent(&self, parent_id: &str) {
        let entries: Vec<DownloadEntry> = {
            let mut store = self.store.borrow_mut();
            let mut drained = Vec::new();
            let mut index = 0;
            while index < store.downloads.len() {
                if store.downloads[index].parent_id == parent_id {
                    drained.push(store.downloads.swap_remove(index));
                } else {
                    index += 1;
                }
            }
            drained
        };
        for entry in entries {
            let _ = entry.teardown(true);
        }
    }

    pub(super) fn cancel_all(&self) {
        let entries = std::mem::take(&mut self.store.borrow_mut().downloads);
        for entry in entries {
            let _ = entry.teardown(true);
        }
    }
}

pub(super) struct DownloadDelegateIvars {
    download_id: u64,
    registry: DownloadRegistry,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DownloadDelegateIvars]
    pub(super) struct DownloadDelegate;

    // SAFETY: DownloadDelegate inherits NSObject and its protocol implementation.
    unsafe impl NSObjectProtocol for DownloadDelegate {}

    // SAFETY: Selectors and parameter types match WKDownloadDelegate on the main thread.
    unsafe impl WKDownloadDelegate for DownloadDelegate {
        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn decide_destination(
            &self,
            _download: &WKDownload,
            response: &NSURLResponse,
            suggested_filename: &NSString,
            completion_handler: &DynBlock<dyn Fn(*mut NSURL)>,
        ) {
            self.handle_decide_destination(response, suggested_filename, completion_handler);
        }

        #[unsafe(method(download:willPerformHTTPRedirection:newRequest:decisionHandler:))]
        fn will_redirect(
            &self,
            _download: &WKDownload,
            _response: &objc2_foundation::NSHTTPURLResponse,
            request: &NSURLRequest,
            decision_handler: &DynBlock<dyn Fn(WKDownloadRedirectPolicy)>,
        ) {
            let policy = if is_download_url_allowed(url_string(request.URL()).as_deref()) {
                WKDownloadRedirectPolicy::Allow
            } else {
                WKDownloadRedirectPolicy::Cancel
            };
            decision_handler.call((policy,));
        }

        #[unsafe(method(downloadDidFinish:))]
        fn did_finish(&self, _download: &WKDownload) {
            let _keep_alive = self.ivars().registry.finish(self.ivars().download_id);
        }

        #[unsafe(method(download:didFailWithError:resumeData:))]
        fn did_fail(
            &self,
            _download: &WKDownload,
            error: &NSError,
            _resume_data: Option<&objc2_foundation::NSData>,
        ) {
            let domain = error.domain().to_string();
            if !(domain == "NSURLErrorDomain" && error.code() == URL_ERROR_CANCELLED) {
                tracing::warn!(
                    domain = %domain,
                    code = error.code(),
                    message = %error.localizedDescription(),
                    "browser download failed"
                );
            }
            let _keep_alive = self.ivars().registry.finish(self.ivars().download_id);
        }
    }
);

impl DownloadDelegate {
    fn new(
        download_id: u64,
        registry: DownloadRegistry,
        marker: MainThreadMarker,
    ) -> Retained<Self> {
        let this = Self::alloc(marker).set_ivars(DownloadDelegateIvars {
            download_id,
            registry,
        });
        // SAFETY: NSObject's init initializes the subclass after Rust ivars are set.
        unsafe { msg_send![super(this), init] }
    }

    fn handle_decide_destination(
        &self,
        response: &NSURLResponse,
        suggested_filename: &NSString,
        completion_handler: &DynBlock<dyn Fn(*mut NSURL)>,
    ) {
        // Keep delegate alive if teardown cancels the download while NSSavePanel runs modally.
        let _keep_alive = self.retain();
        if !is_download_url_allowed(url_string(response.URL()).as_deref()) {
            completion_handler.call((ptr::null_mut(),));
            return;
        }
        let Some(panel) = create_save_panel(suggested_filename) else {
            completion_handler.call((ptr::null_mut(),));
            return;
        };
        if panel.runModal() != NSModalResponseOK
            || !self.ivars().registry.is_active(self.ivars().download_id)
        {
            completion_handler.call((ptr::null_mut(),));
            return;
        }
        let Some(url) = panel.URL() else {
            completion_handler.call((ptr::null_mut(),));
            return;
        };
        if !url.isFileURL() {
            completion_handler.call((ptr::null_mut(),));
            return;
        }
        let Some(path) = url.path().map(|path| PathBuf::from(path.to_string())) else {
            completion_handler.call((ptr::null_mut(),));
            return;
        };
        if let Err(error) = prepare_download_destination(&path) {
            tracing::warn!(%error, path = %path.display(), "cannot prepare download destination");
            completion_handler.call((ptr::null_mut(),));
            return;
        }
        completion_handler.call((Retained::as_ptr(&url).cast_mut(),));
    }
}

fn create_save_panel(suggested_filename: &NSString) -> Option<Retained<NSSavePanel>> {
    // SAFETY: MainThreadOnly delegate guarantees main-thread access; AppKit may return nil.
    let panel: Option<Retained<NSSavePanel>> = unsafe { msg_send![class!(NSSavePanel), savePanel] };
    let panel = panel?;
    panel.setTitle(Some(&NSString::from_str("Save Download")));
    panel.setCanCreateDirectories(true);
    let safe_name = sanitize_download_filename(&suggested_filename.to_string());
    panel.setNameFieldStringValue(&NSString::from_str(&safe_name));
    if let Some(dir) = default_downloads_dir() {
        let dir_url =
            NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&dir.to_string_lossy()), true);
        panel.setDirectoryURL(Some(&dir_url));
    }
    Some(panel)
}

fn url_string(url: Option<Retained<NSURL>>) -> Option<String> {
    url.and_then(|url| url.absoluteString())
        .map(|url| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        sync::atomic::{AtomicU64, Ordering},
    };

    fn temp_dir(name: &str) -> PathBuf {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "herdr-browser-download-{name}-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn download_url_policy_allows_web_data_and_safe_blobs() {
        for url in [
            "http://example.test/file.zip",
            "https://example.test/file.zip",
            "data:text/csv,a,b",
            "blob:https://example.test/1234",
            "blob:http://localhost:3000/id",
            "blob:null/id",
        ] {
            assert!(is_download_url_allowed(Some(url)), "{url}");
        }
        for url in [
            None,
            Some(""),
            Some("file:///etc/passwd"),
            Some("blob:file:///etc/passwd"),
            Some("blob:javascript:alert(1)"),
            Some("javascript:alert(1)"),
            Some("about:blank"),
            Some("custom://foo"),
            Some("not a url"),
        ] {
            assert!(!is_download_url_allowed(url), "{url:?}");
        }
    }

    #[test]
    fn download_filename_sanitizes_traversal_dotfiles_and_control_chars() {
        assert_eq!(sanitize_download_filename("report.csv"), "report.csv");
        assert_eq!(sanitize_download_filename("测试报告.pdf"), "测试报告.pdf");
        assert_eq!(sanitize_download_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_download_filename("dir/sub/file.zip"), "file.zip");
        assert_eq!(sanitize_download_filename(r"a\b\c.txt"), "c.txt");
        assert_eq!(sanitize_download_filename(".env"), "env");
        assert_eq!(sanitize_download_filename("..."), "download");
        assert_eq!(sanitize_download_filename(""), "download");
        assert_eq!(sanitize_download_filename("a\0b\nc.txt"), "abc.txt");
    }

    #[test]
    fn prepare_download_destination_handles_missing_file_and_dir() {
        let dir = temp_dir("dest");
        let missing = dir.join("new.bin");
        assert!(prepare_download_destination(&missing).is_ok());

        let existing = dir.join("old.bin");
        fs::write(&existing, b"old").unwrap();
        assert!(prepare_download_destination(&existing).is_ok());
        assert!(!existing.exists());

        let subdir = dir.join("folder");
        fs::create_dir(&subdir).unwrap();
        assert!(prepare_download_destination(&subdir).is_err());

        let _ = fs::remove_dir_all(dir);
    }
}
