use std::borrow::Cow;
use std::path::Component;

use gpui::{AssetSource, Resource, SharedString};
use herdr_shell::AppAssets;

use crate::{
    mods::{DEFAULT_ICONS, DEFAULT_MODS, FRAME_MODS},
    settings::THEMES,
    window::{LAYOUT_PREVIEWS, LAYOUTS},
};

#[derive(Clone, Debug)]
pub struct SealedAssets {
    disk: AppAssets,
    sealed: bool,
}

impl SealedAssets {
    pub fn new(root: std::path::PathBuf, sealed: bool) -> Self {
        Self {
            disk: AppAssets::new(root).following_links(),
            sealed,
        }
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
        for component in std::path::Path::new(&path).components() {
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
            "layouts" => rest
                .strip_suffix(".json")
                .and_then(|name| {
                    LAYOUTS
                        .iter()
                        .find(|(layout, _)| *layout == name)
                        .map(|(_, text)| text.as_bytes())
                })
                .or_else(|| {
                    LAYOUT_PREVIEWS
                        .iter()
                        .find(|(name, _)| *name == rest)
                        .map(|(_, text)| text.as_bytes())
                }),
            _ => None,
        }
    }

    fn sealed_prefix(prefix: &str) -> bool {
        matches!(
            prefix,
            ".sealed" | "mods" | "frame" | "layouts" | "icons" | "themes"
        )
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

impl AssetSource for SealedAssets {
    fn image_resource(&self, resource: &Resource) -> Resource {
        match resource {
            Resource::Embedded(path) => Resource::Embedded(AppAssets::cache_key(path)),
            _ => resource.clone(),
        }
    }

    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if !self.sealed {
            return self.disk.load(path);
        }
        let path = Self::normalize(path)?;
        let prefix = path.split('/').next().unwrap_or_default();
        if Self::sealed_prefix(prefix) {
            return Ok(Self::embedded(&path).map(Cow::Borrowed));
        }
        self.disk.load(&path)
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        if !self.sealed {
            return self.disk.list(path);
        }
        let path = Self::normalize(path)?;
        if path.is_empty() {
            let mut names = Self::children("");
            let sealed = ["mods", "frame", "layouts", "icons", "themes"];
            let hidden = [".sealed", "mods", "frame", "layouts", "icons", "themes"];
            names.extend(sealed.iter().map(|name| SharedString::from(*name)));
            for entry in std::fs::read_dir(self.disk.root())? {
                let name = entry?.file_name().to_string_lossy().into_owned();
                if !hidden.contains(&name.as_str()) {
                    names.push(SharedString::from(name));
                }
            }
            names.sort();
            names.dedup();
            return Ok(names);
        }
        let prefix = path.split('/').next().unwrap_or_default();
        if Self::sealed_prefix(prefix) {
            return Ok(Self::children(&path));
        }
        self.disk.list(&path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AssetSource;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_ROOT: AtomicUsize = AtomicUsize::new(0);

    fn root() -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "herdr-sealed-assets-{}-{}",
            std::process::id(),
            NEXT_ROOT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn sealed_loads_embedded_and_blocks_external_paths() {
        let root = root();
        std::fs::create_dir_all(root.join("mods")).unwrap();
        let assets = SealedAssets::new(root.clone(), true);
        let embedded = DEFAULT_MODS[0].0;
        assert_eq!(
            assets
                .load(&format!("mods/{embedded}"))
                .unwrap()
                .unwrap()
                .as_ref(),
            DEFAULT_MODS[0].1
        );
        for path in [
            "./mods/evil.svg",
            "/mods/evil.svg",
            r"mods\evil.svg",
            "themes/evil.json",
        ] {
            assert!(assets.load(path).unwrap().is_none());
        }
        assert!(assets.load("../secret").is_err());
        assert!(assets.load("C:/secret").is_err());
        assert!(assets.load(r"\\server\secret").is_err());
        assert!(assets.load(".sealed/mods/foo").unwrap().is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn sealed_list_hides_external_sealed_roots_but_keeps_other_entries() {
        let root = root();
        std::fs::create_dir_all(root.join("mods/evil")).unwrap();
        std::fs::create_dir_all(root.join("documents")).unwrap();
        std::fs::write(root.join("documents/readme.txt"), b"readme").unwrap();
        let assets = SealedAssets::new(root.clone(), true);
        let top = assets.list("").unwrap();
        assert!(top.iter().any(|name| name == "mods"));
        assert!(top.iter().any(|name| name == "documents"));
        assert!(!top.iter().any(|name| name == ".sealed"));
        assert!(
            !assets
                .list("mods")
                .unwrap()
                .iter()
                .any(|name| name == "evil")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn unsealed_loads_disk_assets() {
        let root = root();
        std::fs::create_dir_all(root.join("mods")).unwrap();
        std::fs::write(root.join("mods/evil.js"), b"disk").unwrap();
        let assets = SealedAssets::new(root.clone(), false);
        assert_eq!(
            assets.load("mods/evil.js").unwrap().unwrap().as_ref(),
            b"disk"
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
