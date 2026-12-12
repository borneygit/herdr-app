//! The DMG has no installer to put the app's CLI on PATH.

use std::io;
use std::path::Path;

fn bundle_cli_name(exe: &Path) -> Option<&'static str> {
    if !exe.is_absolute() {
        return None;
    }
    if exe.ends_with("Orbit.app/Contents/MacOS/Orbit") {
        Some("orbit")
    } else if exe.ends_with("Herdr.app/Contents/MacOS/Herdr") {
        Some("herdr-app")
    } else {
        None
    }
}

fn herdr_bundle(exe: &Path) -> bool {
    bundle_cli_name(exe).is_some()
}

fn installed_bundle(exe: &Path) -> bool {
    herdr_bundle(exe)
        && !exe.starts_with("/Volumes")
        && !exe.components().any(|c| c.as_os_str() == "AppTranslocation" || c.as_os_str() == "target")
}

pub(super) fn ensure(home: &Path, exe: &Path) -> io::Result<()> {
    let Some(cli_name) = bundle_cli_name(exe).filter(|_| installed_bundle(exe)) else {
        return Ok(());
    };
    let link = home.join(".local/bin").join(cli_name);
    match std::fs::symlink_metadata(&link) {
        Ok(meta) if meta.file_type().is_symlink() => {
            let target = std::fs::read_link(&link)?;
            if target == exe {
                return Ok(());
            }
            let resolved = if target.is_absolute() { target } else { link.parent().unwrap().join(target) };
            if bundle_cli_name(&resolved) != Some(cli_name) {
                return Ok(());
            }
            std::fs::remove_file(&link)?;
        }
        Ok(_) => return Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    std::fs::create_dir_all(link.parent().unwrap())?;
    std::os::unix::fs::symlink(exe, link)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn repairs_only_our_cli_link() {
        let home = std::env::temp_dir().join(format!("herdr-cli-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let exe = home.join("Applications/Herdr.app/Contents/MacOS/Herdr");
        let link = home.join(".local/bin/herdr-app");
        ensure(&home, &exe).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), exe);
        // Running it again leaves the same link alone.
        ensure(&home, &exe).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), exe);

        for old in [
            home.join("old/Herdr.app/Contents/MacOS/Herdr"),
            "../../Applications/Herdr.app/Contents/MacOS/Herdr".into(),
            "/Volumes/Herdr/Herdr.app/Contents/MacOS/Herdr".into(),
            "/private/var/folders/AppTranslocation/old/d/Herdr.app/Contents/MacOS/Herdr".into(),
        ] {
            std::fs::remove_file(&link).unwrap();
            symlink(old, &link).unwrap();
            ensure(&home, &exe).unwrap();
            assert_eq!(std::fs::read_link(&link).unwrap(), exe);
        }
        let old = home.join("previous/Herdr.app/Contents/MacOS/Herdr");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, "previous executable").unwrap();
        std::fs::remove_file(&link).unwrap();
        symlink(&old, &link).unwrap();
        ensure(&home, &exe).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), exe);
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "previous executable");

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
            "/Volumes/Herdr/Herdr.app/Contents/MacOS/Herdr",
            "/private/var/folders/AppTranslocation/random/d/Herdr.app/Contents/MacOS/Herdr",
            "/work/target/debug/Herdr.app/Contents/MacOS/Herdr",
            "/work/target/debug/herdr-app",
            "/Applications/Other.app/Contents/MacOS/Herdr",
        ] {
            ensure(&home, Path::new(skipped)).unwrap();
            assert!(link.symlink_metadata().is_err(), "{skipped}");
        }

        let orbit_exe = home.join("Applications/Orbit.app/Contents/MacOS/Orbit");
        let orbit_link = home.join(".local/bin/orbit");
        ensure(&home, &orbit_exe).unwrap();
        assert_eq!(std::fs::read_link(&orbit_link).unwrap(), orbit_exe);
        // Updating Orbit link leaves any existing herdr-app link untouched.
        symlink(home.join("Applications/Herdr.app/Contents/MacOS/Herdr"), &link).unwrap();
        let old_orbit = home.join("old/Orbit.app/Contents/MacOS/Orbit");
        std::fs::remove_file(&orbit_link).unwrap();
        symlink(&old_orbit, &orbit_link).unwrap();
        ensure(&home, &orbit_exe).unwrap();
        assert_eq!(std::fs::read_link(&orbit_link).unwrap(), orbit_exe);
        assert_eq!(std::fs::read_link(&link).unwrap(), home.join("Applications/Herdr.app/Contents/MacOS/Herdr"));
        std::fs::remove_file(&orbit_link).unwrap();
        for skipped in [
            "/Volumes/Orbit/Orbit.app/Contents/MacOS/Orbit",
            "/work/target/debug/Orbit.app/Contents/MacOS/Orbit",
        ] {
            ensure(&home, Path::new(skipped)).unwrap();
            assert!(orbit_link.symlink_metadata().is_err(), "{skipped}");
        }
        std::fs::remove_dir_all(home).unwrap();
    }
}
