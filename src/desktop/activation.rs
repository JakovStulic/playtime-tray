//! A second menu launch asks the existing tray to show its window.
//! Only the recorder lock owner listens in the private data directory.
use nix::errno::Errno;
use nix::libc::{O_NOFOLLOW, O_NONBLOCK};
use nix::sys::stat::Mode;
use nix::unistd::mkfifo;
use std::fs::File;
use std::io::{self, Write};
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
use std::path::Path;

const PIPE: &str = "window.fifo";

fn open(path: &Path, listen: bool) -> io::Result<File> {
    // On Linux an O_RDWR listener keeps the pipe open between requests.
    // A nonblocking write-only open fails immediately when nobody is listening.
    let pipe = File::options()
        .read(listen)
        .write(true)
        .custom_flags(O_NONBLOCK | O_NOFOLLOW)
        .open(path)?;
    if !pipe.metadata()?.file_type().is_fifo() {
        return Err(io::Error::other(
            "Expected a named pipe for menu activation",
        ));
    }
    Ok(pipe)
}

pub(super) fn request(dir: &Path) -> bool {
    open(&dir.join(PIPE), false)
        .and_then(|mut pipe| pipe.write_all(b"1"))
        .is_ok()
}

pub(super) fn listen(dir: &Path) -> io::Result<File> {
    let path = dir.join(PIPE);
    match mkfifo(&path, Mode::S_IRUSR | Mode::S_IWUSR) {
        Ok(()) | Err(Errno::EEXIST) => open(&path, true),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Read;

    #[test]
    fn only_a_running_tray_receives_menu_requests() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        assert!(!request(dir.path()));
        let mut listener = listen(dir.path())?;
        assert!(request(dir.path()));
        let mut buf = [0];
        listener.read_exact(&mut buf)?;
        assert_eq!(&buf, b"1");
        drop(listener);
        assert!(!request(dir.path()));
        let _restarted = listen(dir.path())?;
        assert!(request(dir.path()));
        Ok(())
    }

    #[test]
    fn activation_never_writes_to_other_files_or_symlinks() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(PIPE);
        fs::write(&path, "custom file")?;
        assert!(listen(dir.path()).is_err());
        assert!(!request(dir.path()));
        assert_eq!(fs::read_to_string(&path)?, "custom file");

        let other = tempfile::tempdir()?;
        let _listener = listen(other.path())?;
        fs::remove_file(&path)?;
        std::os::unix::fs::symlink(other.path().join(PIPE), &path)?;
        assert!(listen(dir.path()).is_err());
        assert!(!request(dir.path()));
        Ok(())
    }
}
