//! Give Plasma an icon for a Wayland window launched directly from Cargo.
//! A packaged or user-provided desktop entry always takes precedence.

use playtime_tray::{icons, storage};
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub(super) const APP_ID: &str = env!("CARGO_PKG_NAME");

pub(super) fn ensure_window_icon() -> super::Result<()> {
    let dirs = env::var_os("XDG_DATA_DIRS")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    register(
        &storage::data_home()?,
        env::split_paths(&dirs),
        &env::current_exe()?,
    )?;
    Ok(())
}

fn register(home: &Path, dirs: impl Iterator<Item = PathBuf>, binary: &Path) -> io::Result<()> {
    let entry = format!("applications/{APP_ID}.desktop");
    if dirs
        .filter(|dir| dir.is_absolute())
        .any(|dir| dir.join(&entry).is_file())
    {
        return Ok(());
    }

    let exec = quoted_executable(binary)?;
    let desktop = format!(
        "[Desktop Entry]\nType=Application\nName=Playtime Tray\nIcon={APP_ID}\n\
         Exec={exec} --tray\nStartupWMClass={APP_ID}\nTerminal=false\nNoDisplay=true\n"
    );
    // Publish the icon first so it is available when Plasma indexes the entry.
    let icon = home.join(format!("icons/hicolor/scalable/apps/{APP_ID}.svg"));
    create_missing(&icon, icons::IDLE)?;
    create_missing(&home.join(entry), &desktop)
}

// Desktop entries unescape strings before parsing the quoted Exec arguments.
fn quoted_executable(path: &Path) -> io::Result<String> {
    let path = path
        .to_str()
        .filter(|s| !s.contains('=') && !s.chars().any(char::is_control))
        .ok_or_else(|| io::Error::other("Unsupported executable path for a desktop entry"))?;
    let mut quoted = String::from("\"");
    for c in path.chars() {
        match c {
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '$' | '`' => {
                quoted.push_str(r"\\");
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    Ok(quoted)
}

fn create_missing(path: &Path, content: &str) -> io::Result<()> {
    if path.try_exists()? {
        return Ok(());
    }
    let dir = path
        .parent()
        .expect("desktop assets have parent directories");
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(content.as_bytes())?;
    match file.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e.error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entry_matches_the_window_and_preserves_existing_files() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let binary = Path::new("/Games/My Tools/playtime-tray");
        register(home.path(), std::iter::empty(), binary)?;
        let entry = home.path().join(format!("applications/{APP_ID}.desktop"));
        let icon = home
            .path()
            .join(format!("icons/hicolor/scalable/apps/{APP_ID}.svg"));
        let contents = fs::read_to_string(&entry)?;
        assert!(
            contents
                .lines()
                .any(|line| line == format!("Icon={APP_ID}"))
        );
        assert!(
            contents
                .lines()
                .any(|line| line == format!("StartupWMClass={APP_ID}"))
        );
        assert!(contents.contains("NoDisplay=true\n"));
        assert!(contents.contains("Exec=\"/Games/My Tools/playtime-tray\" --tray\n"));
        assert_eq!(fs::read_to_string(&icon)?, icons::IDLE);

        fs::write(&entry, "user entry")?;
        fs::write(&icon, "custom icon")?;
        register(home.path(), std::iter::empty(), binary)?;
        assert_eq!(fs::read_to_string(entry)?, "user entry");
        assert_eq!(fs::read_to_string(icon)?, "custom icon");
        Ok(())
    }

    #[test]
    fn system_install_takes_precedence_over_cargo_registration() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let system = tmp.path().join("system");
        let home = tmp.path().join("user");
        create_missing(
            &system.join(format!("applications/{APP_ID}.desktop")),
            "installed",
        )?;
        register(
            &home,
            std::iter::once(system),
            Path::new("/bin/playtime-tray"),
        )?;
        assert!(!home.exists());
        Ok(())
    }

    #[test]
    fn exec_path_cannot_add_options_or_desktop_keys() {
        assert_eq!(
            quoted_executable(Path::new("/Games/100%/$test/\"name\"")).unwrap(),
            r#""/Games/100%%/\\$test/\\"name\\"""#
        );
        assert!(quoted_executable(Path::new("/tmp/a\nExec=unexpected")).is_err());
    }
}
