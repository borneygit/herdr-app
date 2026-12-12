//! Embeds default mods (`defaults/mods/**`), program icons (`defaults/icons/*`),
//! frame mods (`defaults/frame/**`), layouts (`defaults/layouts/*.json` and
//! `defaults/layouts/*.svg`), and themes (`defaults/themes/*.json`) so Herdr
//! can install them. `HERDR_DEFAULT_LAYOUT` selects the generated default,
//! written to `default_layouts.rs` alongside `default_themes.rs` in `OUT_DIR`.
//!
//! Worktrees may share one target dir, and with it this script and its output.
//! So nothing here names this checkout: paths are relative to the package and
//! the generated code includes files through the compiling crate's
//! `CARGO_MANIFEST_DIR`.

#[path = "src/build_assets.rs"]
mod build_assets;

use std::path::Path;

fn walk(dir: &Path, base: &Path, root: &Path, out: &mut Vec<String>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            walk(&path, base, root, out);
        } else {
            let relative = path
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            println!("cargo:rerun-if-changed={relative}");
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            out.push(format!("    ({name:?}, include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/{relative}\"))),"));
        }
    }
}

fn embed(base: &Path, folder: &str, name: &str, file: &str) {
    println!("cargo:rerun-if-changed={folder}");
    let mut lines = Vec::new();
    let root = base.join(folder);
    walk(&root, base, &root, &mut lines);
    let code = format!(
        "pub const {name}: &[(&str, &[u8])] = &[\n{}\n];\n",
        lines.join("\n")
    );
    std::fs::write(
        Path::new(&std::env::var("OUT_DIR").unwrap()).join(file),
        code,
    )
    .unwrap();
}

fn embed_assets(base: &Path) {
    println!("cargo:rerun-if-env-changed=HERDR_DEFAULT_LAYOUT");
    let layout_json = build_assets::discover(base, "defaults/layouts", "json")
        .unwrap_or_else(|error| panic!("{error}"));
    let layout_svg = build_assets::discover(base, "defaults/layouts", "svg")
        .unwrap_or_else(|error| panic!("{error}"));
    let themes = build_assets::discover(base, "defaults/themes", "json")
        .unwrap_or_else(|error| panic!("{error}"));
    for path in build_assets::rerun_paths(base, "defaults/layouts", &layout_json) {
        println!("cargo:rerun-if-changed={path}");
    }
    for path in build_assets::rerun_paths(base, "defaults/layouts", &layout_svg)
        .into_iter()
        .skip(1)
    {
        println!("cargo:rerun-if-changed={path}");
    }
    for path in build_assets::rerun_paths(base, "defaults/themes", &themes) {
        println!("cargo:rerun-if-changed={path}");
    }
    let layout_names: Vec<_> = layout_json
        .iter()
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    let default_layout = build_assets::configured_default_layout(
        std::env::var("HERDR_DEFAULT_LAYOUT").ok().as_deref(),
        &layout_names,
    )
    .unwrap_or_else(|error| panic!("{error}"));
    let layouts_code =
        build_assets::generate_layouts_code(&layout_json, &layout_svg, &default_layout, base);
    let themes_code = build_assets::generate_themes_code(&themes, base);
    let out_dir = std::env::var("OUT_DIR").unwrap();
    let out = Path::new(&out_dir);
    std::fs::write(out.join("default_layouts.rs"), layouts_code).unwrap();
    std::fs::write(out.join("default_themes.rs"), themes_code).unwrap();
}

fn main() {
    let base = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    println!("cargo:rerun-if-env-changed=HERDR_DISABLE_UPSTREAM_UPDATE");
    println!("cargo:rerun-if-env-changed=HERDR_SEALED");
    embed(&base, "defaults/mods", "DEFAULT_MODS", "default_mods.rs");
    embed(&base, "defaults/icons", "DEFAULT_ICONS", "default_icons.rs");
    embed(&base, "defaults/frame", "FRAME_MODS", "frame_mods.rs");
    embed_assets(&base);

    // Windows takes the window, taskbar and Start menu icon from the program file.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/icons/orbit-app.ico");
        winresource::WindowsResource::new()
            .set_icon("assets/icons/orbit-app.ico")
            .compile()
            .expect("cannot embed the icon");
    }
}
