//! Embeds the default mods (defaults/mods/**), the program icons
//! (defaults/icons/*) and the frame's mods (defaults/frame/**) so Herdr can
//! install them.
//!
//! Worktrees may share one target dir, and with it this script and its output.
//! So nothing here names this checkout: paths are relative to the package and
//! the generated code includes files through the compiling crate's
//! `CARGO_MANIFEST_DIR`.

use std::path::{Path, PathBuf};

fn walk(dir: &Path, base: &Path, root: &Path, out: &mut Vec<String>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(&p, base, root, out);
        } else {
            let path = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
            println!("cargo:rerun-if-changed={path}");
            let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            out.push(format!("    ({rel:?}, include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/{path}\"))),"));
        }
    }
}

fn embed(base: &Path, folder: &str, name: &str, file: &str) {
    println!("cargo:rerun-if-changed={folder}");
    let mut lines = Vec::new();
    let root = base.join(folder);
    walk(&root, base, &root, &mut lines);
    let code = format!("pub const {name}: &[(&str, &[u8])] = &[\n{}\n];\n", lines.join("\n"));
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join(file), code).unwrap();
}

fn discover(base: &Path, folder: &str, extension: &str) -> Vec<PathBuf> {
    let root = base.join(folder);
    println!("cargo:rerun-if-changed={folder}");
    let mut files: Vec<_> = std::fs::read_dir(&root)
        .unwrap_or_else(|error| panic!("cannot read {folder}: {error}"))
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && path.extension().and_then(|s| s.to_str()) == Some(extension))
        .collect();
    files.sort();
    for path in &files {
        let relative = path.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
        println!("cargo:rerun-if-changed={relative}");
    }
    files
}

fn embedded_path(path: &Path, base: &Path) -> String {
    let relative = path.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
    format!("include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/{relative}\"))")
}

fn configured_default_layout(value: Option<&str>, names: &[String]) -> Result<String, String> {
    let name = value.unwrap_or("main");
    if name.trim().is_empty() || !names.iter().any(|available| available == name) {
        return Err(format!(
            "HERDR_DEFAULT_LAYOUT={name:?} does not match an embedded layout. Available layouts: {}",
            names.join(", ")
        ));
    }
    Ok(name.into())
}

fn embed_assets(base: &Path) {
    println!("cargo:rerun-if-env-changed=HERDR_DEFAULT_LAYOUT");
    let layout_json = discover(base, "defaults/layouts", "json");
    let layout_svg = discover(base, "defaults/layouts", "svg");
    let themes = discover(base, "defaults/themes", "json");
    let layout_names: Vec<_> = layout_json
        .iter()
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    let default_layout = configured_default_layout(std::env::var("HERDR_DEFAULT_LAYOUT").ok().as_deref(), &layout_names)
        .unwrap_or_else(|error| panic!("{error}"));
    let layouts = layout_json.iter().map(|path| {
        let name = path.file_stem().unwrap().to_string_lossy();
        format!("    ({name:?}, {}),", embedded_path(path, base))
    });
    let previews = layout_svg.iter().map(|path| {
        let name = path.file_name().unwrap().to_string_lossy();
        format!("    ({name:?}, {}),", embedded_path(path, base))
    });
    let shipped_themes = themes.iter().map(|path| {
        let name = path.file_stem().unwrap().to_string_lossy();
        format!("    {name:?},")
    });
    let theme_files = themes.iter().map(|path| {
        let name = path.file_stem().unwrap().to_string_lossy();
        format!("    ({name:?}, {}),", embedded_path(path, base))
    });
    let layouts_code = format!(
        "pub const LAYOUTS: &[(&str, &str)] = &[\n{}\n];\n\
         pub const LAYOUT_PREVIEWS: &[(&str, &str)] = &[\n{}\n];\n\
         pub const DEFAULT_LAYOUT: &str = {default_layout:?};\n",
        layouts.collect::<Vec<_>>().join("\n"),
        previews.collect::<Vec<_>>().join("\n"),
    );
    let themes_code = format!(
        "pub const THEMES: &[(&str, &str)] = &[\n{}\n];\n\
         pub const SHIPPED_THEMES: &[&str] = &[\n{}\n];\n",
        theme_files.collect::<Vec<_>>().join("\n"),
        shipped_themes.collect::<Vec<_>>().join("\n"),
    );
    let out_dir = std::env::var("OUT_DIR").unwrap();
    let out = Path::new(&out_dir);
    std::fs::write(out.join("default_layouts.rs"), layouts_code).unwrap();
    std::fs::write(out.join("default_themes.rs"), themes_code).unwrap();
}

fn main() {
    let base = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    embed(&base, "defaults/mods", "DEFAULT_MODS", "default_mods.rs");
    embed(&base, "defaults/icons", "DEFAULT_ICONS", "default_icons.rs");
    embed(&base, "defaults/frame", "FRAME_MODS", "frame_mods.rs");
    embed_assets(&base);

    // Windows takes the window, taskbar and Start menu icon from the program file.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/icons/herdr-app.ico");
        winresource::WindowsResource::new().set_icon("assets/icons/herdr-app.ico").compile().expect("cannot embed the icon");
    }
}

#[cfg(test)]
mod tests {
    use super::{configured_default_layout, discover};
    use std::fs;

    #[test]
    fn discovers_sorted_supported_files_only() {
        let root = std::env::temp_dir().join(format!("herdr-build-{}", std::process::id()));
        let layouts = root.join("layouts");
        fs::create_dir_all(&layouts).unwrap();
        for name in ["z.json", "a.json", "preview.svg", "ignore.txt", "nested"] {
            if name == "nested" {
                fs::create_dir_all(layouts.join(name)).unwrap();
            } else {
                fs::write(layouts.join(name), "").unwrap();
            }
        }
        assert_eq!(
            discover(&root, "layouts", "json")
                .iter()
                .map(|path| path.file_name().unwrap().to_str().unwrap())
                .collect::<Vec<_>>(),
            ["a.json", "z.json"]
        );
        assert_eq!(
            discover(&root, "layouts", "svg")
                .iter()
                .map(|path| path.file_name().unwrap().to_str().unwrap())
                .collect::<Vec<_>>(),
            ["preview.svg"]
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn validates_configured_default_layout() {
        let names = ["main".into(), "win98".into()];
        assert_eq!(configured_default_layout(None, &names).unwrap(), "main");
        assert_eq!(configured_default_layout(Some("win98"), &names).unwrap(), "win98");
        let error = configured_default_layout(Some("missing"), &names).unwrap_err();
        assert!(error.contains("HERDR_DEFAULT_LAYOUT=\"missing\""));
        assert!(error.contains("Available layouts: main, win98"));
        let error = configured_default_layout(Some(""), &names).unwrap_err();
        assert!(error.contains("HERDR_DEFAULT_LAYOUT=\"\""));
        let error = configured_default_layout(Some("  "), &names).unwrap_err();
        assert!(error.contains("HERDR_DEFAULT_LAYOUT=\"  \""));
        let error = configured_default_layout(None, &["win98".into()]).unwrap_err();
        assert!(error.contains("Available layouts: win98"));
    }
}
