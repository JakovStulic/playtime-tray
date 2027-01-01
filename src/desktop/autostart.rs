//! The user's XDG autostart entry is the source of truth for login startup.
use super::registration::{APP_ID, install, quoted_executable};
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Status {
    Disabled,
    Enabled,
    External,
    Unavailable,
}

pub(super) struct Entry {
    path: PathBuf,
    contents: String,
}

impl Entry {
    pub fn discover(binary: &Path) -> io::Result<Self> {
        let config = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| env::home_dir().map(|home| home.join(".config")))
            .ok_or_else(|| io::Error::other("Cannot locate user configuration"))?;
        Self::new(&config, binary)
    }

    pub fn new(config: &Path, binary: &Path) -> io::Result<Self> {
        let exec = quoted_executable(binary)?;
        Ok(Self {
            path: config.join("autostart").join(format!("{APP_ID}.desktop")),
            contents: format!(
                "[Desktop Entry]\nType=Application\nName=Playtime Tray\nIcon={APP_ID}\n\
                 Exec={exec} --tray --hidden\nOnlyShowIn=KDE;\nTerminal=false\nStartupNotify=false\n"
            ),
        })
    }

    pub fn status(&self) -> io::Result<Status> {
        match self.path.symlink_metadata() {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Status::Disabled),
            Err(error) => Err(error),
            Ok(meta)
                if meta.is_file()
                    && meta.len() == self.contents.len() as u64
                    && fs::read(&self.path)? == self.contents.as_bytes() =>
            {
                Ok(Status::Enabled)
            }
            Ok(_) => Ok(Status::External),
        }
    }

    pub fn migrate_from(&self, previous: &Entry) -> io::Result<Status> {
        if previous.status()? == Status::Enabled {
            install(&self.path, &self.contents, Some(&previous.contents))?;
        }
        self.status()
    }

    pub fn set(&self, enable: bool) -> io::Result<Status> {
        // Recheck on every edit in case Plasma or the user changed the entry.
        match (self.status()?, enable) {
            (Status::Disabled, true) => install(&self.path, &self.contents, None)?,
            (Status::Enabled, false) => fs::remove_file(&self.path)?,
            (status, _) => return Ok(status),
        }
        self.status()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn login_is_opt_in_and_toggles_only_the_current_launch_entry() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let binary = Path::new("/Games/My Tools/playtime-tray");
        let entry = Entry::new(dir.path(), binary)?;
        assert_eq!(entry.status()?, Status::Disabled);
        assert!(!entry.path.exists());
        assert_eq!(entry.set(true)?, Status::Enabled);
        assert_eq!(entry.set(true)?, Status::Enabled);
        let text = fs::read_to_string(&entry.path)?;
        assert!(text.contains("Exec=\"/Games/My Tools/playtime-tray\" --tray --hidden\n"));
        assert!(text.contains("OnlyShowIn=KDE;\n"));
        let other = Entry::new(dir.path(), Path::new("/usr/bin/playtime-tray"))?;
        assert_eq!(other.set(false)?, Status::External);
        assert_eq!(Entry::new(dir.path(), binary)?.status()?, Status::Enabled);
        assert_eq!(entry.set(false)?, Status::Disabled);
        assert_eq!(entry.set(false)?, Status::Disabled);
        assert!(!entry.path.exists());
        Ok(())
    }

    #[test]
    fn migration_keeps_login_opt_in_and_only_retargets_the_selected_build() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let old = Entry::new(
            dir.path(),
            Path::new("/My Games/target/debug/playtime-tray"),
        )?;
        let other = Entry::new(dir.path(), Path::new("/another/playtime-tray"))?;
        let installed = Entry::new(dir.path(), Path::new("/usr/bin/playtime-tray"))?;
        assert_eq!(installed.migrate_from(&old)?, Status::Disabled);
        assert!(!installed.path.exists());

        old.set(true)?;
        assert_eq!(installed.migrate_from(&other)?, Status::External);
        assert_eq!(old.status()?, Status::Enabled);
        for _ in 0..2 {
            assert_eq!(installed.migrate_from(&old)?, Status::Enabled);
            assert!(
                fs::read_to_string(&installed.path)?
                    .contains(r#"Exec="/usr/bin/playtime-tray" --tray --hidden"#)
            );
        }
        assert_eq!(installed.set(false)?, Status::Disabled);
        Ok(())
    }

    #[test]
    fn customized_entries_and_symlinks_are_preserved() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let entry = Entry::new(dir.path(), Path::new("/bin/playtime-tray"))?;
        entry.set(true)?;
        let custom = format!("{}Hidden=true\n", entry.contents);
        fs::write(&entry.path, &custom)?;
        let installed = Entry::new(dir.path(), Path::new("/usr/bin/playtime-tray"))?;
        assert_eq!(installed.migrate_from(&entry)?, Status::External);
        for enable in [false, true] {
            assert_eq!(entry.set(enable)?, Status::External);
        }
        assert_eq!(fs::read_to_string(&entry.path)?, custom);
        let target = dir.path().join("original");
        fs::rename(&entry.path, &target)?;
        fs::write(&target, &entry.contents)?;
        symlink(&target, &entry.path)?;
        assert_eq!(entry.set(false)?, Status::External);
        assert_eq!(installed.migrate_from(&entry)?, Status::External);
        assert!(entry.path.is_symlink());
        Ok(())
    }
}
