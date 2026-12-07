//! URL policy shared by browser commands and native navigation delegates.

// The native navigation delegate currently runs only on macOS.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::path::{Path, PathBuf};
use url::Url;

const MAIN_SCHEMES: [&str; 4] = ["http", "https", "about", "file"];
const FRAME_SCHEMES: [&str; 5] = ["http", "https", "about", "data", "blob"];

#[derive(Clone, Copy)]
pub(crate) enum NavigationKind {
    Ordinary,
    BackForward,
    Reload,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NavigationDecision {
    Allow,
    Cancel,
    LoadFile(FileLoad),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FileLoad {
    pub request_url: String,
    pub path: PathBuf,
    pub read_access: PathBuf,
}

/// Grants one matching main-frame request after the host validates a file load.
/// Other main-frame requests discard the grant so a later page cannot reuse stale authorization.
#[derive(Debug, Default)]
pub(crate) struct FileNavigationGate {
    authorized_url: Option<String>,
}

impl FileNavigationGate {
    pub(crate) fn authorize(&mut self, request_url: &str) {
        self.authorized_url = Some(request_url.to_owned());
    }

    pub(crate) fn consume(&mut self, target_url: &str) -> bool {
        if self.authorized_url.as_deref() == Some(target_url) {
            self.clear();
            true
        } else {
            false
        }
    }

    pub(crate) fn clear(&mut self) {
        self.authorized_url = None;
    }

    pub(crate) fn decide(
        &mut self,
        current_url: Option<&str>,
        target_url: &str,
        main_frame: bool,
        navigation_kind: NavigationKind,
    ) -> Result<NavigationDecision, String> {
        if main_frame {
            let authorized = self.consume(target_url);
            self.clear();
            if matches!(
                navigation_kind,
                NavigationKind::BackForward | NavigationKind::Reload
            ) {
                let target = parse_url(target_url)?;
                validate_main_scheme(&target)?;
                if target.scheme() == "file" {
                    prepare_file_load(&target)?;
                }
                // Preserve WebKit's history entry instead of cancelling and pushing a new load.
                return Ok(NavigationDecision::Allow);
            }
            if authorized {
                return Ok(NavigationDecision::Allow);
            }
        }
        decide_navigation(current_url, target_url, main_frame)
    }
}

const COMMAND_URL_SYNTAX_ERROR: &str = "url must be non-empty, have a valid scheme followed by ':', and contain no whitespace or control characters";

enum CommandUrlError {
    Syntax,
    Invalid(String),
    DisallowedScheme(String),
}

impl From<CommandUrlError> for String {
    fn from(error: CommandUrlError) -> Self {
        match error {
            CommandUrlError::Syntax => COMMAND_URL_SYNTAX_ERROR.into(),
            CommandUrlError::Invalid(message) | CommandUrlError::DisallowedScheme(message) => {
                message
            }
        }
    }
}

#[must_use]
pub(crate) struct CommandUrlPolicyCheck(Result<(), String>);

impl CommandUrlPolicyCheck {
    pub(crate) fn finish(self) -> Result<(), String> {
        self.0
    }
}

/// Validates a command URL in a single pass: fails immediately on syntax errors,
/// and defers parse/scheme policy errors until `.finish()` so caller argument checks
/// preserve their existing precedence.
pub(crate) fn prepare_command_url(value: &str) -> Result<CommandUrlPolicyCheck, String> {
    match validate_command_url_inner(value) {
        Err(CommandUrlError::Syntax) => Err(COMMAND_URL_SYNTAX_ERROR.into()),
        Ok(()) => Ok(CommandUrlPolicyCheck(Ok(()))),
        Err(other) => Ok(CommandUrlPolicyCheck(Err(other.into()))),
    }
}

pub(crate) fn validate_command_url(value: &str) -> Result<(), String> {
    validate_command_url_inner(value).map_err(String::from)
}

fn validate_command_url_inner(value: &str) -> Result<(), CommandUrlError> {
    if value.is_empty()
        || value
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err(CommandUrlError::Syntax);
    }
    let url = Url::parse(value).map_err(|error| match error {
        url::ParseError::RelativeUrlWithoutBase => CommandUrlError::Syntax,
        _ => CommandUrlError::Invalid(format!("invalid browser URL: {error}")),
    })?;
    validate_main_scheme(&url).map_err(CommandUrlError::DisallowedScheme)
}

fn validate_main_scheme(url: &Url) -> Result<(), String> {
    if !MAIN_SCHEMES.contains(&url.scheme()) {
        return Err(format!(
            "browser URL scheme {:?} is not allowed",
            url.scheme()
        ));
    }
    Ok(())
}

pub(crate) fn decide_navigation(
    current_url: Option<&str>,
    target_url: &str,
    main_frame: bool,
) -> Result<NavigationDecision, String> {
    let target = parse_url(target_url)?;
    if !main_frame {
        if target.scheme() == "file" {
            return if current_url
                .and_then(|current| Url::parse(current).ok())
                .is_some_and(|current| current.scheme() == "file")
            {
                prepare_file_load(&target)?;
                Ok(NavigationDecision::Allow)
            } else {
                Ok(NavigationDecision::Cancel)
            };
        }
        return FRAME_SCHEMES
            .contains(&target.scheme())
            .then_some(NavigationDecision::Allow)
            .ok_or_else(|| {
                format!(
                    "browser frame URL scheme {:?} is not allowed",
                    target.scheme()
                )
            });
    }
    validate_main_scheme(&target)?;
    if target.scheme() != "file" {
        return Ok(NavigationDecision::Allow);
    }
    match current_url.and_then(|current| Url::parse(current).ok()) {
        Some(current) if current.scheme() == "file" => {
            Ok(NavigationDecision::LoadFile(prepare_file_load(&target)?))
        }
        _ => Ok(NavigationDecision::Cancel),
    }
}

fn parse_url(value: &str) -> Result<Url, String> {
    Url::parse(value).map_err(|error| format!("invalid browser URL: {error}"))
}

pub(crate) fn prepare_file_load(url: &Url) -> Result<FileLoad, String> {
    let path = url
        .to_file_path()
        .map_err(|()| "file URL must use a local path".to_owned())?;
    let path = path
        .canonicalize()
        .map_err(|error| format!("cannot resolve file URL path: {error}"))?;
    let metadata = std::fs::metadata(&path)
        .map_err(|error| format!("cannot inspect file URL path: {error}"))?;
    if metadata.is_dir() && is_wide_root(&path) {
        return Err("file URL points at a protected broad directory".into());
    }
    let parent = path
        .parent()
        .ok_or_else(|| "file URL has no parent directory".to_owned())?;
    let read_access = if is_wide_root(parent) {
        path.clone()
    } else {
        parent.to_path_buf()
    };
    let mut request_url = if metadata.is_dir() && url.path().ends_with('/') {
        Url::from_directory_path(&path)
    } else {
        Url::from_file_path(&path)
    }
    .map_err(|()| "resolved path could not be represented as a file URL".to_owned())?;
    request_url.set_query(url.query());
    request_url.set_fragment(url.fragment());
    Ok(FileLoad {
        request_url: request_url.into(),
        path,
        read_access,
    })
}

fn is_wide_root(path: &Path) -> bool {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    is_wide_root_with_home(path, home.as_deref())
}

fn is_wide_root_with_home(path: &Path, home: Option<&Path>) -> bool {
    let home_match = home.is_some_and(|home| {
        [home.to_path_buf(), home.join("Library"), home.join(".ssh")]
            .into_iter()
            .any(|root| path == root || path == root.canonicalize().unwrap_or(root))
    });
    let path = path.to_string_lossy();
    let fixed = ["/", "/Users", "/Volumes", "/tmp", "/private/tmp"];
    fixed.contains(&path.as_ref())
        || home_match
        || path
            .strip_prefix("/Volumes/")
            .is_some_and(|rest| !rest.is_empty() && !rest.contains('/'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        sync::atomic::{AtomicU64, Ordering},
    };

    struct TemporaryFile {
        path: PathBuf,
    }

    impl Drop for TemporaryFile {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.path);
        }
    }

    fn fixture() -> (PathBuf, PathBuf, PathBuf) {
        static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "herdr-browser-policy-{}-{}",
            std::process::id(),
            NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("assets")).unwrap();
        let page = root.join("page.html");
        fs::write(&page, "<html></html>").unwrap();
        (root.clone(), page, root.join("assets"))
    }

    #[test]
    fn main_frame_allows_only_supported_schemes() {
        for value in ["http://example.test", "https://example.test", "about:blank"] {
            assert_eq!(
                decide_navigation(Some("about:blank"), value, true).unwrap(),
                NavigationDecision::Allow
            );
        }
        for value in ["javascript:alert(1)", "custom:page"] {
            assert!(decide_navigation(Some("about:blank"), value, true).is_err());
        }
    }

    #[test]
    fn subframes_keep_normal_embedded_schemes() {
        for value in [
            "data:text/html,ok",
            "blob:https://example.test/id",
            "about:srcdoc",
        ] {
            assert_eq!(
                decide_navigation(Some("https://example.test"), value, false).unwrap(),
                NavigationDecision::Allow
            );
        }
        assert!(
            decide_navigation(Some("https://example.test"), "javascript:alert(1)", false).is_err()
        );
        assert_eq!(
            decide_navigation(
                Some("https://example.test"),
                "file:///tmp/frame.html",
                false
            )
            .unwrap(),
            NavigationDecision::Cancel
        );
        assert!(decide_navigation(Some("https://example.test"), "custom:frame", false).is_err());
    }

    #[test]
    fn file_url_preserves_query_and_fragment_and_authorizes_siblings() {
        let (root, page, assets) = fixture();
        let page = page.canonicalize().unwrap();
        let url = Url::from_file_path(&page).unwrap().to_string() + "?mode=read#intro";
        let decision = decide_navigation(Some("file:///old.html"), &url, true).unwrap();
        let NavigationDecision::LoadFile(load) = &decision else {
            panic!("expected file load")
        };
        let stylesheet = assets.join("style.css");
        fs::write(&stylesheet, "body {}").unwrap();
        assert!(
            stylesheet
                .canonicalize()
                .unwrap()
                .starts_with(&load.read_access)
        );
        assert_eq!(
            decision,
            NavigationDecision::LoadFile(FileLoad {
                request_url: url,
                path: page.canonicalize().unwrap(),
                read_access: root.canonicalize().unwrap(),
            })
        );
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_file_urls_authorize_only_the_canonical_request_once() {
        let (root, _, assets) = fixture();
        let page = assets.join("用户 guide.html");
        fs::write(&page, "<html></html>").unwrap();
        let file_link = root.join("link.html");
        let dir_link = root.join("linked-assets");
        std::os::unix::fs::symlink(&page, &file_link).unwrap();
        std::os::unix::fs::symlink(&assets, &dir_link).unwrap();

        let canonical = page.canonicalize().unwrap();
        let suffix = "?mode=read%20only#intro%2Fsection";
        let expected = Url::from_file_path(&canonical).unwrap().to_string() + suffix;
        let loads = [file_link, dir_link.join(page.file_name().unwrap())].map(|link| {
            let original = Url::from_file_path(link).unwrap().to_string() + suffix;
            let load = prepare_file_load(&Url::parse(&original).unwrap()).unwrap();
            (original, load)
        });
        fs::remove_dir_all(root).unwrap();

        for (original, load) in loads {
            assert_eq!(load.request_url, expected);
            assert_eq!(load.path, canonical);
            assert_eq!(load.read_access, canonical.parent().unwrap());
            let mut gate = FileNavigationGate::default();
            gate.authorize(&load.request_url);
            assert!(!gate.consume(&original));
            assert_eq!(
                gate.decide(
                    Some("about:blank"),
                    &expected,
                    true,
                    NavigationKind::Ordinary,
                ),
                Ok(NavigationDecision::Allow),
            );
            assert!(!gate.consume(&expected));
        }
    }

    #[test]
    fn file_navigation_from_a_web_page_is_cancelled() {
        let (root, page, _) = fixture();
        let url = Url::from_file_path(&page).unwrap().to_string();
        assert_eq!(
            decide_navigation(Some("https://example.test"), &url, true).unwrap(),
            NavigationDecision::Cancel
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn broad_directory_access_falls_back_to_one_file() {
        static NEXT_BROAD_PAGE: AtomicU64 = AtomicU64::new(0);
        let broad_page = TemporaryFile {
            path: PathBuf::from("/tmp").join(format!(
                "herdr-browser-policy-{}-{}.html",
                std::process::id(),
                NEXT_BROAD_PAGE.fetch_add(1, Ordering::Relaxed)
            )),
        };
        fs::write(&broad_page.path, "<html></html>").unwrap();
        let load = match prepare_file_load(&Url::from_file_path(&broad_page.path).unwrap()) {
            Ok(load) => load,
            Err(error) => panic!("{error}"),
        };
        assert_eq!(load.read_access, broad_page.path.canonicalize().unwrap());
        assert_eq!(
            load.request_url,
            Url::from_file_path(&load.read_access).unwrap().as_str()
        );
        assert!(prepare_file_load(&Url::from_file_path(Path::new("/")).unwrap()).is_err());
    }

    #[test]
    fn command_validation_does_not_require_file_io() {
        for url in [
            "http://example.test",
            "https://example.test",
            "file:///path/that/does/not/exist.html",
            "about:blank",
        ] {
            assert!(validate_command_url(url).is_ok(), "{url}");
        }
    }

    #[test]
    fn command_validation_distinguishes_raw_syntax_parse_and_scheme_errors() {
        for invalid in [
            "",
            "no-scheme",
            "1http://example.test",
            "bad_scheme:page",
            "http://bad path",
            "http://bad\u{0}path",
            "https://example.test/a\u{2003}b",
            "\nabout:blank",
        ] {
            assert_eq!(
                validate_command_url(invalid),
                Err("url must be non-empty, have a valid scheme followed by ':', and contain no whitespace or control characters".into()),
                "{invalid:?}"
            );
        }
        assert_eq!(
            validate_command_url("http://"),
            Err("invalid browser URL: empty host".into())
        );
        assert_eq!(
            validate_command_url("custom+scheme:page").unwrap_err(),
            "browser URL scheme \"custom+scheme\" is not allowed"
        );
        assert_eq!(
            prepare_command_url("http://bad path").err().as_deref(),
            Some(COMMAND_URL_SYNTAX_ERROR)
        );
        assert_eq!(
            prepare_command_url("http://").unwrap().finish(),
            Err("invalid browser URL: empty host".into())
        );
        assert_eq!(
            prepare_command_url("custom+scheme:page").unwrap().finish(),
            Err("browser URL scheme \"custom+scheme\" is not allowed".into())
        );
        assert!(
            prepare_command_url("https://example.test")
                .unwrap()
                .finish()
                .is_ok()
        );
    }

    #[test]
    fn authorized_programmatic_file_navigation_is_consumed_once() {
        let mut gate = FileNavigationGate::default();
        let url = "file:///tmp/programmatic.html?x=1#top";
        for current in ["about:blank", "https://example.test"] {
            assert_eq!(
                gate.decide(Some(current), url, true, NavigationKind::Ordinary)
                    .unwrap(),
                NavigationDecision::Cancel
            );
            gate.authorize(url);
            assert!(!gate.consume("file:///tmp/other.html"));
            assert_eq!(
                gate.decide(Some(current), url, true, NavigationKind::Ordinary)
                    .unwrap(),
                NavigationDecision::Allow
            );
            assert_eq!(
                gate.decide(Some(current), url, true, NavigationKind::Ordinary)
                    .unwrap(),
                NavigationDecision::Cancel
            );
            gate.authorize(url);
            gate.clear();
            assert_eq!(
                gate.decide(Some(current), url, true, NavigationKind::Ordinary)
                    .unwrap(),
                NavigationDecision::Cancel
            );
        }
    }

    #[test]
    fn file_page_new_file_navigation_authorizes_then_consumes() {
        let (root, first, _) = fixture();
        let second = root.join("second.html");
        fs::write(&second, "<html></html>").unwrap();
        let first_url = Url::from_file_path(&first).unwrap().to_string();
        let second_url = Url::from_file_path(&second).unwrap().to_string();
        let mut gate = FileNavigationGate::default();
        let NavigationDecision::LoadFile(load) = gate
            .decide(
                Some(&first_url),
                &second_url,
                true,
                NavigationKind::Ordinary,
            )
            .unwrap()
        else {
            panic!("expected file load")
        };
        gate.authorize(&load.request_url);
        assert_eq!(
            gate.decide(
                Some(&first_url),
                &load.request_url,
                true,
                NavigationKind::Ordinary
            )
            .unwrap(),
            NavigationDecision::Allow
        );
        assert!(!gate.consume(&load.request_url));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn wide_roots_include_home_variants_without_environment_mutation() {
        let home = Path::new("/Users/example");
        for path in [
            "/",
            "/Users",
            "/Volumes",
            "/Volumes/Data",
            "/tmp",
            "/private/tmp",
            "/Users/example",
            "/Users/example/Library",
            "/Users/example/.ssh",
        ] {
            assert!(
                is_wide_root_with_home(Path::new(path), Some(home)),
                "{path}"
            );
        }
        assert!(!is_wide_root_with_home(
            Path::new("/Users/example/Documents"),
            Some(home)
        ));
        assert!(!is_wide_root_with_home(home, None));
        assert!(is_wide_root_with_home(Path::new("/Volumes/Data"), None));
    }

    #[test]
    fn history_navigation_from_web_to_file_allows_and_clears_stale_authorization() {
        let (root, page, _) = fixture();
        let target = Url::from_file_path(page).unwrap();
        let mut gate = FileNavigationGate::default();
        let stale = "file:///old-grant.html";
        gate.authorize(stale);
        let decision = gate.decide(
            Some("https://example.test"),
            target.as_str(),
            true,
            NavigationKind::BackForward,
        );
        fs::remove_dir_all(root).unwrap();
        assert_eq!(decision.unwrap(), NavigationDecision::Allow);
        assert!(!gate.consume(stale));
    }

    #[test]
    fn history_between_files_preserves_native_navigation() {
        let (root, page, _) = fixture();
        let second = root.join("second.html");
        fs::write(&second, "<html></html>").unwrap();
        let current = Url::from_file_path(second).unwrap();
        let target = Url::from_file_path(page).unwrap();
        let mut gate = FileNavigationGate::default();
        let decision = gate.decide(
            Some(current.as_str()),
            target.as_str(),
            true,
            NavigationKind::BackForward,
        );
        fs::remove_dir_all(root).unwrap();
        assert_eq!(decision.unwrap(), NavigationDecision::Allow);
    }

    #[test]
    fn reload_file_preserves_native_navigation_and_consumes_authorization() {
        let (root, page, _) = fixture();
        let target = Url::from_file_path(page).unwrap();
        let mut gate = FileNavigationGate::default();
        for authorized in [false, true] {
            if authorized {
                gate.authorize(target.as_str());
            }
            assert_eq!(
                gate.decide(
                    Some(target.as_str()),
                    target.as_str(),
                    true,
                    NavigationKind::Reload,
                )
                .unwrap(),
                NavigationDecision::Allow
            );
            assert!(!gate.consume(target.as_str()));
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ordinary_web_navigation_to_existing_file_is_cancelled() {
        let (root, page, _) = fixture();
        let target = Url::from_file_path(page).unwrap();
        let mut gate = FileNavigationGate::default();
        let decision = gate.decide(
            Some("https://example.test"),
            target.as_str(),
            true,
            NavigationKind::Ordinary,
        );
        fs::remove_dir_all(root).unwrap();
        assert_eq!(decision.unwrap(), NavigationDecision::Cancel);
    }

    #[test]
    fn subframe_history_and_reload_cannot_bypass_web_to_file_policy() {
        let (root, page, _) = fixture();
        let target = Url::from_file_path(page).unwrap();
        let mut gate = FileNavigationGate::default();
        for kind in [NavigationKind::BackForward, NavigationKind::Reload] {
            gate.authorize(target.as_str());
            assert_eq!(
                gate.decide(Some("https://example.test"), target.as_str(), false, kind,)
                    .unwrap(),
                NavigationDecision::Cancel
            );
            assert!(
                gate.consume(target.as_str()),
                "subframes must not consume main-frame grants"
            );
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn history_and_reload_reject_invalid_targets_even_when_authorized() {
        let (root, page, _) = fixture();
        let missing = Url::from_file_path(&page).unwrap();
        fs::remove_file(page).unwrap();
        let mut gate = FileNavigationGate::default();
        for kind in [NavigationKind::BackForward, NavigationKind::Reload] {
            for target in [
                "javascript:alert(1)",
                "file://remote.test/page.html",
                "file:///",
                missing.as_str(),
            ] {
                for authorized in [false, true] {
                    if authorized {
                        gate.authorize(target);
                    }
                    assert!(
                        gate.decide(Some("https://example.test"), target, true, kind)
                            .is_err(),
                        "{target}"
                    );
                    assert!(!gate.consume(target));
                }
            }
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn new_windows_follow_main_frame_policy() {
        assert_eq!(
            decide_navigation(Some("https://example.test"), "file:///missing.html", true).unwrap(),
            NavigationDecision::Cancel
        );
        assert!(
            decide_navigation(Some("https://example.test"), "javascript:alert(1)", true).is_err()
        );
        assert_eq!(
            decide_navigation(Some("https://example.test"), "https://other.test", true).unwrap(),
            NavigationDecision::Allow
        );
        let (root, page, _) = fixture();
        let target = Url::from_file_path(page).unwrap();
        assert!(matches!(
            decide_navigation(Some("file:///old.html"), target.as_str(), true).unwrap(),
            NavigationDecision::LoadFile(_)
        ));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn local_subframes_are_validated_without_replacing_the_main_frame() {
        let (root, page, _) = fixture();
        let target = Url::from_file_path(page).unwrap();
        assert_eq!(
            decide_navigation(Some("file:///old.html"), target.as_str(), false).unwrap(),
            NavigationDecision::Allow
        );
        assert!(decide_navigation(Some("file:///old.html"), "file:///", false).is_err());
        assert!(
            decide_navigation(Some("file:///old.html"), "file:///missing/file.html", false)
                .is_err()
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn home_roots_include_canonicalized_symlink_targets() {
        let (root, _, _) = fixture();
        let home = root.join("home");
        let real_home = root.join("real");
        fs::create_dir_all(real_home.join("Library")).unwrap();
        fs::create_dir_all(root.join("ssh")).unwrap();
        std::os::unix::fs::symlink(&real_home, &home).unwrap();
        std::os::unix::fs::symlink(root.join("ssh"), real_home.join(".ssh")).unwrap();
        for path in [&home, &home.join("Library"), &home.join(".ssh")] {
            assert!(is_wide_root_with_home(path, Some(&home)));
            assert!(is_wide_root_with_home(
                &path.canonicalize().unwrap(),
                Some(&home)
            ));
        }
        fs::remove_dir_all(root).unwrap();
    }
}
