use std::path::{Path, PathBuf};

pub fn discover(base: &Path, folder: &str, extension: &str) -> Result<Vec<PathBuf>, String> {
    let root = base.join(folder);
    let mut files: Vec<_> = std::fs::read_dir(&root)
        .map_err(|error| format!("cannot read {folder}: {error}"))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file() && path.extension().and_then(|s| s.to_str()) == Some(extension)
        })
        .collect();
    files.sort();
    Ok(files)
}

pub fn rerun_paths(base: &Path, folder: &str, files: &[PathBuf]) -> Vec<String> {
    let mut paths = vec![folder.to_owned()];
    paths.extend(files.iter().map(|path| relative_path(path, base)));
    paths
}

pub fn embedded_path(path: &Path, base: &Path) -> String {
    let relative = relative_path(path, base);
    format!("include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/{relative}\"))")
}

pub fn configured_default_layout(value: Option<&str>, names: &[String]) -> Result<String, String> {
    match value {
        None if names.iter().any(|name| name == "main") => Ok("main".into()),
        None => Err(format!(
            "default layout \"main\" is not present in defaults/layouts. Available layouts: {}",
            available_layouts(names)
        )),
        Some(name)
            if !name.trim().is_empty() && names.iter().any(|available| available == name) =>
        {
            Ok(name.into())
        }
        Some(name) => Err(format!(
            "HERDR_DEFAULT_LAYOUT={name:?} does not match an embedded layout. Available layouts: {}",
            available_layouts(names)
        )),
    }
}

pub fn generate_layouts_code(
    layouts: &[PathBuf],
    previews: &[PathBuf],
    default_layout: &str,
    base: &Path,
) -> String {
    let layouts = layouts.iter().map(|path| {
        let name = path.file_stem().unwrap().to_string_lossy();
        format!("    ({name:?}, {}),", embedded_path(path, base))
    });
    let previews = previews.iter().map(|path| {
        let name = path.file_name().unwrap().to_string_lossy();
        format!("    ({name:?}, {}),", embedded_path(path, base))
    });
    format!(
        "/// Embedded shipped layout JSON files, keyed by layout name.\n\
         pub const LAYOUTS: &[(&str, &str)] = &[\n{}\n];\n\
         /// Embedded shipped layout preview SVG files, keyed by filename.\n\
         pub const LAYOUT_PREVIEWS: &[(&str, &str)] = &[\n{}\n];\n\
         /// The layout selected when no saved layout is configured.\n\
         pub const DEFAULT_LAYOUT: &str = {default_layout:?};\n",
        layouts.collect::<Vec<_>>().join("\n"),
        previews.collect::<Vec<_>>().join("\n"),
    )
}

pub fn generate_themes_code(themes: &[PathBuf], base: &Path) -> String {
    let theme_files = themes.iter().map(|path| {
        let name = path.file_stem().unwrap().to_string_lossy();
        format!("    ({name:?}, {}),", embedded_path(path, base))
    });
    let shipped_themes = themes.iter().map(|path| {
        let name = path.file_stem().unwrap().to_string_lossy();
        format!("    {name:?},")
    });
    format!(
        "/// Embedded shipped theme JSON files, keyed by theme name.\n\
         pub const THEMES: &[(&str, &str)] = &[\n{}\n];\n\
         /// Names of themes shipped with the app.\n\
         pub const SHIPPED_THEMES: &[&str] = &[\n{}\n];\n",
        theme_files.collect::<Vec<_>>().join("\n"),
        shipped_themes.collect::<Vec<_>>().join("\n"),
    )
}

fn relative_path(path: &Path, base: &Path) -> String {
    path.strip_prefix(base)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/")
}

fn available_layouts(names: &[String]) -> String {
    if names.is_empty() {
        "(none)".into()
    } else {
        names.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::{
        configured_default_layout, discover, generate_layouts_code, generate_themes_code,
        rerun_paths,
    };
    use std::fs;
    use std::path::Path;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "herdr-build-assets-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn discovers_sorted_supported_files_only() {
        let root = temp_root();
        let layouts = root.join("layouts");
        fs::create_dir_all(&layouts).unwrap();
        for name in ["z.json", "a.json", "preview.svg", "ignore.txt", "nested"] {
            if name == "nested" {
                fs::create_dir_all(layouts.join(name)).unwrap();
            } else {
                fs::write(layouts.join(name), "").unwrap();
            }
        }
        let json = discover(&root, "layouts", "json").unwrap();
        let svg = discover(&root, "layouts", "svg").unwrap();
        assert_eq!(
            json.iter()
                .map(|path| path.file_name().unwrap().to_str().unwrap())
                .collect::<Vec<_>>(),
            ["a.json", "z.json"]
        );
        assert_eq!(
            svg.iter()
                .map(|path| path.file_name().unwrap().to_str().unwrap())
                .collect::<Vec<_>>(),
            ["preview.svg"]
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rerun_paths_and_generated_code_use_manifest_relative_paths() {
        let base = Path::new("/private/worktree");
        let layouts = vec![base.join("defaults/layouts/main.json")];
        let themes = vec![base.join("defaults/themes/ink.json")];
        assert_eq!(
            rerun_paths(base, "defaults/layouts", &layouts),
            ["defaults/layouts", "defaults/layouts/main.json"]
        );
        let layout_code = generate_layouts_code(&layouts, &[], "main", base);
        let theme_code = generate_themes_code(&themes, base);
        for code in [layout_code, theme_code] {
            assert!(code.contains("env!(\"CARGO_MANIFEST_DIR\")"));
            assert!(!code.contains("/private/worktree"));
        }
    }

    #[test]
    fn selects_main_when_default_is_unset() {
        let names = ["main".into(), "win98".into()];
        assert_eq!(configured_default_layout(None, &names).unwrap(), "main");
    }

    #[test]
    fn reports_missing_main_without_blaming_environment() {
        let error = configured_default_layout(None, &["win98".into()]).unwrap_err();
        assert!(error.contains("default layout \"main\" is not present"));
        assert!(!error.contains("HERDR_DEFAULT_LAYOUT"));
        assert!(error.contains("Available layouts: win98"));
    }

    #[test]
    fn selects_a_valid_configured_layout() {
        let names = ["main".into(), "win98".into()];
        assert_eq!(
            configured_default_layout(Some("win98"), &names).unwrap(),
            "win98"
        );
    }

    #[test]
    fn reports_unknown_empty_and_whitespace_configured_layouts() {
        let names = ["main".into(), "win98".into()];
        for value in ["missing", "", "  "] {
            let error = configured_default_layout(Some(value), &names).unwrap_err();
            assert!(error.contains("HERDR_DEFAULT_LAYOUT="));
            assert!(error.contains("Available layouts: main, win98"));
        }
    }
}
