//! The DMG has no installer to put the app's CLI on PATH.

use std::io;
use std::path::Path;

fn orbit_bundle(exe: &Path) -> bool {
    exe.is_absolute() && exe.ends_with("Orbit.app/Contents/MacOS/Orbit")
}

fn installed_bundle(exe: &Path) -> bool {
    orbit_bundle(exe)
        && !exe.starts_with("/Volumes")
        && !exe
            .components()
            .any(|c| c.as_os_str() == "AppTranslocation" || c.as_os_str() == "target")
}

pub(super) fn ensure(home: &Path, exe: &Path) -> io::Result<()> {
    if !installed_bundle(exe) {
        return Ok(());
    }
    let bin = home.join(".local/bin");
    let link = bin.join("orbit");
    match std::fs::symlink_metadata(&link) {
        Ok(meta) if meta.file_type().is_symlink() => {
            let target = std::fs::read_link(&link)?;
            if target == exe {
                return Ok(());
            }
            if !orbit_bundle(&bin.join(target)) {
                return Ok(());
            }
            std::fs::remove_file(&link)?;
        }
        Ok(_) => return Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    std::fs::create_dir_all(bin)?;
    std::os::unix::fs::symlink(exe, link)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn repairs_only_our_cli_link() {
        let home = std::env::temp_dir().join(format!("orbit-cli-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let exe = home.join("Applications/Orbit.app/Contents/MacOS/Orbit");
        let link = home.join(".local/bin/orbit");
        ensure(&home, &exe).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), exe);
        // Running it again leaves the same link alone.
        ensure(&home, &exe).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), exe);

        for old in [
            home.join("old/Orbit.app/Contents/MacOS/Orbit"),
            "../../Applications/Orbit.app/Contents/MacOS/Orbit".into(),
            "/Volumes/Orbit/Orbit.app/Contents/MacOS/Orbit".into(),
            "/private/var/folders/AppTranslocation/old/d/Orbit.app/Contents/MacOS/Orbit".into(),
        ] {
            std::fs::remove_file(&link).unwrap();
            symlink(old, &link).unwrap();
            ensure(&home, &exe).unwrap();
            assert_eq!(std::fs::read_link(&link).unwrap(), exe);
        }
        let old = home.join("previous/Orbit.app/Contents/MacOS/Orbit");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, "previous executable").unwrap();
        std::fs::remove_file(&link).unwrap();
        symlink(&old, &link).unwrap();
        ensure(&home, &exe).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), exe);
        assert_eq!(
            std::fs::read_to_string(&old).unwrap(),
            "previous executable"
        );

        std::fs::remove_file(&link).unwrap();
        std::fs::write(&link, "personal CLI").unwrap();
        ensure(&home, &exe).unwrap();
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "personal CLI");
        std::fs::remove_file(&link).unwrap();
        let foreign = home.join("other-app");
        symlink(&foreign, &link).unwrap();
        ensure(&home, &exe).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), foreign);
        std::fs::remove_file(&link).unwrap();

        for skipped in [
            "/Volumes/Orbit/Orbit.app/Contents/MacOS/Orbit",
            "/private/var/folders/AppTranslocation/random/d/Orbit.app/Contents/MacOS/Orbit",
            "/work/target/debug/Orbit.app/Contents/MacOS/Orbit",
            "/work/target/debug/orbit",
            "/Applications/Other.app/Contents/MacOS/Orbit",
            "Orbit.app/Contents/MacOS/Orbit",
        ] {
            ensure(&home, Path::new(skipped)).unwrap();
            assert!(link.symlink_metadata().is_err(), "{skipped}");
        }

        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn ignores_the_legacy_bundle_and_keeps_links_to_it() {
        let home = std::env::temp_dir().join(format!("orbit-cli-legacy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir(&home).unwrap();
        let legacy = home.join("Applications/Herdr.app/Contents/MacOS/Herdr");
        let exe = home.join("Applications/Orbit.app/Contents/MacOS/Orbit");
        let bin = home.join(".local/bin");
        let link = bin.join("orbit");
        let legacy_link = bin.join("herdr-app");

        std::fs::create_dir_all(&bin).unwrap();
        symlink(&legacy, &legacy_link).unwrap();
        symlink(&legacy, &link).unwrap();
        ensure(&home, &exe).unwrap();
        let actual = std::fs::read_link(&link).unwrap();
        let actual_legacy = std::fs::read_link(&legacy_link).unwrap();
        std::fs::remove_file(link).unwrap();
        std::fs::remove_file(legacy_link).unwrap();
        ensure(&home, &legacy).unwrap();
        let installed_legacy_cli = std::fs::read_dir(bin).unwrap().next().is_some();
        std::fs::remove_dir_all(home).unwrap();

        assert!(
            !installed_legacy_cli,
            "a Herdr bundle must not install either CLI"
        );
        assert_eq!(actual, legacy);
        assert_eq!(actual_legacy, legacy);
    }
}
