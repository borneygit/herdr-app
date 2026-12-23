use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};

use gpui::{AssetSource, Resource, SharedString};
use herdr_shell::AppAssets;

use crate::{
    mods::{DEFAULT_ICONS, DEFAULT_MODS, FRAME_MODS},
    settings::THEMES,
    window::{LAYOUT_PREVIEWS, LAYOUTS},
};

const LOCKED_ROOTS: &[&str] = &[".sealed", "mods", "frame", "layouts", "themes", "icons"];

#[derive(Clone, Debug)]
pub struct Disk {
    assets: AppAssets,
}

impl Disk {
    pub fn new(root: PathBuf) -> Self {
        Self {
            assets: AppAssets::new(root).following_links(),
        }
    }

    fn root(&self) -> &Path {
        self.assets.root().as_path()
    }

    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        self.assets.load(path)
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        self.assets.list(path)
    }
}

#[derive(Clone, Debug)]
pub struct Sealed {
    disk: Disk,
}

impl Sealed {
    pub fn new(root: PathBuf) -> Self {
        Self {
            disk: Disk::new(root),
        }
    }
}

#[derive(Clone, Debug)]
pub enum WorkspaceSource {
    Sealed(Sealed),
    Disk(Disk),
}

impl WorkspaceSource {
    pub fn sealed(root: PathBuf) -> Self {
        Self::Sealed(Sealed::new(root))
    }

    pub fn disk(root: PathBuf) -> Self {
        Self::Disk(Disk::new(root))
    }

    pub fn current() -> Self {
        let root = crate::mods::app_dir();
        if Self::is_build_sealed() {
            Self::sealed(root)
        } else {
            Self::disk(root)
        }
    }

    pub fn is_build_sealed() -> bool {
        sealed_from(option_env!("ORBIT_SEALED"))
    }

    pub fn root(&self) -> &Path {
        self.disk_adapter().root()
    }

    pub fn active_mods_dir(&self) -> PathBuf {
        if self.is_sealed() {
            self.root().join(".sealed/mods")
        } else {
            self.root().join("mods")
        }
    }

    pub fn is_sealed(&self) -> bool {
        matches!(self, Self::Sealed(_))
    }

    pub fn is_path_locked(&self, path: &Path) -> bool {
        self.is_sealed() && Self::is_locked_root(path)
    }

    pub fn is_current_path_locked(path: &Path) -> bool {
        Self::is_build_sealed() && Self::is_locked_root(path)
    }

    pub fn read_text(&self, path: &str) -> std::io::Result<Option<String>> {
        match self {
            Self::Sealed(sealed) => {
                let normalized = Self::normalize(path).map_err(|error| {
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, error)
                })?;
                if Self::is_locked_root(Path::new(&normalized)) {
                    return Self::embedded(&normalized)
                        .map(|bytes| {
                            std::str::from_utf8(bytes)
                                .map(str::to_owned)
                                .map_err(|error| {
                                    std::io::Error::new(std::io::ErrorKind::InvalidData, error)
                                })
                        })
                        .transpose();
                }
                Self::read_disk_text(&sealed.disk.root().join(&normalized))
            }
            Self::Disk(disk) => Self::read_disk_text(&disk.root().join(path)),
        }
    }

    pub fn list_names(&self, path: &str) -> std::io::Result<Vec<String>> {
        match self {
            Self::Sealed(sealed) => {
                let normalized = Self::normalize(path).map_err(|error| {
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, error)
                })?;
                if normalized.is_empty() {
                    let mut names: Vec<String> = Self::children("")
                        .into_iter()
                        .map(|name| name.to_string())
                        .collect();
                    names.extend(
                        LOCKED_ROOTS
                            .iter()
                            .filter(|name| **name != ".sealed")
                            .map(|name| (*name).to_owned()),
                    );
                    for name in Self::list_disk_names(sealed.disk.root())? {
                        if !LOCKED_ROOTS.contains(&name.as_str()) {
                            names.push(name);
                        }
                    }
                    names.sort();
                    names.dedup();
                    return Ok(names);
                }
                if Self::is_locked_root(Path::new(&normalized)) {
                    return Ok(Self::children(&normalized)
                        .into_iter()
                        .map(|name| name.to_string())
                        .collect());
                }
                Self::list_disk_names(&sealed.disk.root().join(&normalized))
            }
            Self::Disk(disk) => Self::list_disk_names(&disk.root().join(path)),
        }
    }

    fn read_disk_text(path: &Path) -> std::io::Result<Option<String>> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn list_disk_names(path: &Path) -> std::io::Result<Vec<String>> {
        let entries = match std::fs::read_dir(path) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut names = Vec::new();
        for entry in entries {
            if let Ok(name) = entry?.file_name().into_string() {
                names.push(name);
            }
        }
        Ok(names)
    }

    /// Workspace roots whose contents come from the IDEA Suite in Sealed Mode.
    pub(crate) fn is_locked_root(path: &Path) -> bool {
        matches!(
            path.components().next(),
            Some(Component::Normal(name))
                if LOCKED_ROOTS.iter().any(|root| name == *root)
        )
    }

    fn normalize(path: &str) -> anyhow::Result<String> {
        if path.starts_with("\\\\") || path.starts_with("//") {
            anyhow::bail!("asset path has a Windows prefix");
        }
        let path = path.replace('\\', "/");
        if path.len() >= 2 && path.as_bytes()[1] == b':' {
            anyhow::bail!("asset path has a Windows prefix");
        }
        let mut parts = Vec::new();
        for component in Path::new(&path).components() {
            match component {
                Component::Prefix(_) | Component::ParentDir => {
                    anyhow::bail!("asset path contains traversal or prefix")
                }
                Component::RootDir | Component::CurDir => {}
                Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            }
        }
        Ok(parts.join("/"))
    }

    fn embedded(path: &str) -> Option<&'static [u8]> {
        let (prefix, rest) = path.split_once('/')?;
        match prefix {
            "mods" => DEFAULT_MODS
                .iter()
                .find(|(name, _)| *name == rest)
                .map(|(_, bytes)| *bytes),
            "frame" => FRAME_MODS
                .iter()
                .find(|(name, _)| *name == rest)
                .map(|(_, bytes)| *bytes),
            "icons" => DEFAULT_ICONS
                .iter()
                .find(|(name, _)| *name == rest)
                .map(|(_, bytes)| *bytes),
            "themes" => THEMES
                .iter()
                .find(|(name, _)| format!("{name}.json") == rest)
                .map(|(_, text)| text.as_bytes()),
            "layouts" => LAYOUTS
                .iter()
                .find(|(name, _)| format!("{name}.json") == rest)
                .map(|(_, text)| text.as_bytes())
                .or_else(|| {
                    LAYOUT_PREVIEWS
                        .iter()
                        .find(|(name, _)| *name == rest)
                        .map(|(_, text)| text.as_bytes())
                }),
            _ => None,
        }
    }

    fn children(path: &str) -> Vec<SharedString> {
        let prefix = if path.is_empty() {
            String::new()
        } else {
            format!("{path}/")
        };
        let mut names = std::collections::BTreeSet::new();
        for candidate in DEFAULT_MODS
            .iter()
            .map(|(name, _)| format!("mods/{name}"))
            .chain(FRAME_MODS.iter().map(|(name, _)| format!("frame/{name}")))
            .chain(
                DEFAULT_ICONS
                    .iter()
                    .map(|(name, _)| format!("icons/{name}")),
            )
            .chain(THEMES.iter().map(|(name, _)| format!("themes/{name}.json")))
            .chain(
                LAYOUTS
                    .iter()
                    .map(|(name, _)| format!("layouts/{name}.json")),
            )
            .chain(
                LAYOUT_PREVIEWS
                    .iter()
                    .map(|(name, _)| format!("layouts/{name}")),
            )
        {
            let Some(rest) = candidate.strip_prefix(&prefix) else {
                continue;
            };
            if let Some(name) = rest.split('/').next() {
                names.insert(name.to_owned());
            }
        }
        names.into_iter().map(SharedString::from).collect()
    }
}

pub(crate) fn sealed_from(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

impl AssetSource for WorkspaceSource {
    fn image_resource(&self, resource: &Resource) -> Resource {
        match resource {
            Resource::Embedded(path) => Resource::Embedded(AppAssets::cache_key(path)),
            _ => resource.clone(),
        }
    }

    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let Self::Sealed(sealed) = self else {
            return self.disk_adapter().load(path);
        };
        let path = Self::normalize(path)?;
        if Self::is_locked_root(Path::new(&path)) {
            return Ok(Self::embedded(&path).map(Cow::Borrowed));
        }
        sealed.disk.load(&path)
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        let Self::Sealed(sealed) = self else {
            return self.disk_adapter().list(path);
        };
        let path = Self::normalize(path)?;
        if path.is_empty() {
            let mut names = Self::children("");
            names.extend(
                LOCKED_ROOTS
                    .iter()
                    .filter(|name| **name != ".sealed")
                    .map(|name| SharedString::from(*name)),
            );
            for entry in std::fs::read_dir(sealed.disk.assets.root())? {
                let name = entry?.file_name().to_string_lossy().into_owned();
                if !LOCKED_ROOTS.contains(&name.as_str()) {
                    names.push(SharedString::from(name));
                }
            }
            names.sort();
            names.dedup();
            return Ok(names);
        }
        if self.is_path_locked(Path::new(&path)) {
            return Ok(Self::children(&path));
        }
        sealed.disk.list(&path)
    }
}

impl WorkspaceSource {
    fn disk_adapter(&self) -> &Disk {
        match self {
            Self::Sealed(sealed) => &sealed.disk,
            Self::Disk(disk) => disk,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_ROOT: AtomicUsize = AtomicUsize::new(0);

    fn root() -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "herdr-workspace-source-{}-{}",
            std::process::id(),
            NEXT_ROOT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn sealed_reads_embedded_idea_suite_and_filters_locked_roots() {
        let root = root();
        std::fs::create_dir_all(root.join("mods/edited")).unwrap();
        std::fs::create_dir_all(root.join("documents")).unwrap();
        let source = WorkspaceSource::sealed(root.clone());
        for (path, embedded) in [
            (format!("mods/{}", DEFAULT_MODS[0].0), DEFAULT_MODS[0].1),
            (format!("frame/{}", FRAME_MODS[0].0), FRAME_MODS[0].1),
            (format!("icons/{}", DEFAULT_ICONS[0].0), DEFAULT_ICONS[0].1),
            (
                format!("layouts/{}.json", LAYOUTS[0].0),
                LAYOUTS[0].1.as_bytes(),
            ),
            (
                format!("themes/{}.json", THEMES[0].0),
                THEMES[0].1.as_bytes(),
            ),
        ] {
            let shadow = root.join(&path);
            std::fs::create_dir_all(shadow.parent().unwrap()).unwrap();
            std::fs::write(shadow, b"edited").unwrap();
            assert_eq!(
                source.load(&path).unwrap().unwrap().as_ref(),
                embedded,
                "{path}"
            );
        }
        for path in ["settings.json", "keys.json"] {
            crate::persist::write_atomic(&root.join(path), "{}\n").unwrap();
            assert_eq!(source.read_text(path).unwrap().as_deref(), Some("{}\n"));
        }
        assert!(
            !source
                .list("mods")
                .unwrap()
                .iter()
                .any(|name| name == "edited")
        );
        assert!(
            source
                .list("")
                .unwrap()
                .iter()
                .any(|name| name == "documents")
        );
        assert!(
            !source
                .list("")
                .unwrap()
                .iter()
                .any(|name| name == ".sealed")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn sealed_boundary_preserves_external_shadowing_and_path_rejection() {
        let root = root();
        std::fs::create_dir_all(root.join("mods")).unwrap();
        std::fs::create_dir_all(root.join("themes")).unwrap();
        std::fs::create_dir_all(root.join(".sealed/mods")).unwrap();
        std::fs::write(root.join("mods/evil.svg"), b"external").unwrap();
        std::fs::write(root.join("themes/evil.json"), b"external").unwrap();
        std::fs::write(root.join(".sealed/mods/foo"), b"external").unwrap();
        let source = WorkspaceSource::sealed(root.clone());
        for path in [
            "./mods/evil.svg",
            "/mods/evil.svg",
            r"mods\evil.svg",
            "themes/evil.json",
            ".sealed/mods/foo",
        ] {
            assert!(source.load(path).unwrap().is_none(), "{path}");
        }
        for path in ["../secret", "C:/secret", r"\\server\share"] {
            assert!(source.load(path).is_err(), "{path}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn disk_reads_mutable_home_assets() {
        let root = root();
        std::fs::create_dir_all(root.join("mods")).unwrap();
        std::fs::write(root.join("mods/edited.js"), b"disk").unwrap();
        let source = WorkspaceSource::disk(root.clone());
        assert_eq!(
            source.load("mods/edited.js").unwrap().unwrap().as_ref(),
            b"disk"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn locked_root_policy_is_shared() {
        let sealed = WorkspaceSource::sealed(root());
        let disk = WorkspaceSource::disk(root());
        for path in LOCKED_ROOTS.iter().copied().map(Path::new) {
            assert!(WorkspaceSource::is_locked_root(path));
            assert!(sealed.is_path_locked(path));
            assert!(!disk.is_path_locked(path));
        }
        for path in [
            "settings.json",
            "keys.json",
            "programs.json",
            "documents/readme.txt",
        ] {
            assert!(!WorkspaceSource::is_locked_root(Path::new(path)));
            assert!(!sealed.is_path_locked(Path::new(path)));
            assert!(!disk.is_path_locked(Path::new(path)));
        }
    }

    #[test]
    fn current_workspace_follows_the_compiled_orbit_sealed_mode() {
        let sealed = matches!(option_env!("ORBIT_SEALED"), Some(value) if value.trim() == "1");
        let source = WorkspaceSource::current();
        assert_eq!(source.is_sealed(), sealed);
        assert_eq!(source.root(), crate::mods::app_dir());
        for path in ["mods", "layouts", "themes", "icons", "frame"] {
            assert_eq!(source.is_path_locked(Path::new(path)), sealed, "{path}");
        }
        for path in ["settings.json", "keys.json"] {
            assert!(!source.is_path_locked(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn only_one_enables_sealed_mode() {
        assert!(sealed_from(Some("1")));
        assert!(!sealed_from(Some("0")));
        assert!(sealed_from(Some(" 1 ")));
        assert!(!sealed_from(Some("")));
        assert!(!sealed_from(None));
    }

    #[test]
    fn disk_read_text_and_list_names_match_direct_fs_behavior() {
        let missing_root = std::env::temp_dir().join(format!(
            "herdr-workspace-source-missing-{}-{}",
            std::process::id(),
            NEXT_ROOT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&missing_root);
        let missing = WorkspaceSource::disk(missing_root);
        assert_eq!(missing.read_text("layouts/custom.json").unwrap(), None);
        assert_eq!(missing.list_names("layouts").unwrap(), Vec::<String>::new());

        let root = root();
        std::fs::create_dir_all(root.join("layouts")).unwrap();
        std::fs::write(root.join("layouts/bad.json"), [0xff]).unwrap();
        std::fs::write(root.join("layouts/custom.json"), "{}").unwrap();
        let disk = WorkspaceSource::disk(root.clone());
        let error = disk.read_text("layouts/bad.json").unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(
            disk.read_text("layouts/custom.json").unwrap().as_deref(),
            Some("{}")
        );
        let names = disk.list_names("layouts").unwrap();
        assert!(names.contains(&"custom.json".to_owned()));
        assert!(names.contains(&"bad.json".to_owned()));

        let sealed = WorkspaceSource::sealed(root.clone());
        assert_eq!(sealed.read_text("layouts/custom.json").unwrap(), None);
        assert_eq!(
            sealed.read_text("../secret").unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
