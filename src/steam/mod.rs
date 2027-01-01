//! Local Steam launches on Linux. A snapshot contains one entry per app,
//! regardless of how many launch helpers are still running.

mod names;
pub use names::GameNames;

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

pub type AppId = std::num::NonZeroU32;

/// Return an error for an incomplete scan. Callers should keep the last
/// successful snapshot until they can confirm which games stopped.
pub fn running_apps() -> io::Result<BTreeSet<AppId>> {
    scan(Path::new("/proc"), fs::metadata("/proc/self")?.uid())
}

fn scan(root: &Path, uid: u32) -> io::Result<BTreeSet<AppId>> {
    let mut apps = BTreeSet::new();
    let mut name = Vec::with_capacity(32);
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if !entry
            .file_name()
            .as_encoded_bytes()
            .iter()
            .all(u8::is_ascii_digit)
        {
            continue;
        }
        match inspect(&entry, uid, &mut name) {
            Ok(Some(id)) => {
                apps.insert(id);
            }
            Ok(None) => {}
            // A process can exit between listing the PID and reading its files.
            Err(e) if e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(3) => {} // ESRCH
            Err(e) => return Err(e),
        }
    }
    Ok(apps)
}

fn inspect(entry: &fs::DirEntry, uid: u32, name: &mut Vec<u8>) -> io::Result<Option<AppId>> {
    let metadata = entry.metadata()?;
    if !metadata.is_dir() || metadata.uid() != uid {
        return Ok(None);
    }
    // Read one byte past the match to reject longer names containing a newline.
    // Reuse the buffer and path across the hot part of the scan.
    const HELPER: &[u8] = b"reaper\n";
    let mut path = entry.path();
    path.push("comm");
    name.clear();
    File::open(&path)?
        .take(HELPER.len() as u64 + 1)
        .read_to_end(name)?;
    if name != HELPER {
        return Ok(None);
    }
    path.set_file_name("cmdline");
    launch_id(File::open(path)?)
}

fn launch_id(input: impl Read) -> io::Result<Option<AppId>> {
    // Limit how much we read even if a process named reaper is unrelated.
    let mut args = BufReader::with_capacity(256, input.take(4096));
    let mut arg = Vec::new();
    let mut steam_launch = false;
    let mut id = None;
    loop {
        arg.clear();
        if args.read_until(0, &mut arg)? == 0 || arg == b"--\0" {
            break;
        }
        if arg.pop() != Some(0) {
            return Ok(None); // truncated argument
        }
        if arg == b"SteamLaunch" {
            steam_launch = true;
        } else if let Some(value) = arg.strip_prefix(b"AppId=") {
            if id.is_some() || !value.iter().all(u8::is_ascii_digit) {
                return Ok(None);
            }
            id = str::from_utf8(value).ok().and_then(|s| s.parse().ok());
            if id.is_none() {
                return Ok(None);
            }
        }
    }
    Ok(if steam_launch { id } else { None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_helper_arguments_count() {
        let id = |args: &[u8]| launch_id(args).unwrap().map(AppId::get);
        assert_eq!(id(b"SteamLaunch\0AppId=440\0--\0AppId=9\0"), Some(440));
        assert_eq!(id(b"SteamLaunch\0AppId=4400\0"), Some(4400));
        assert_eq!(id(b"SteamLaunch\0--\0AppId=440\0"), None);
        assert_eq!(id(b"AppId=440\0--\0SteamLaunch\0"), None);
        assert_eq!(id(b"NotSteamLaunch\0AppId=440\0"), None);
        assert_eq!(id(b"SteamLaunch\0OtherAppId=440\0"), None);
        assert_eq!(id(b"SteamLaunch\0AppId=440\0AppId=5\0"), None);
        assert_eq!(id(b"SteamLaunch\0AppId=44"), None);
        for bad in ["", "0", "+1", "-1", "4 40", "440x", "4294967296"] {
            assert_eq!(id(format!("SteamLaunch\0AppId={bad}\0").as_bytes()), None);
        }
    }

    #[test]
    fn only_owned_helpers_are_inspected_and_the_last_exit_clears_the_id() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let uid = fs::metadata(root).unwrap().uid();
        let snapshot = || scan(root, uid).unwrap();
        let process = |pid: &str, name: &str| {
            let path = root.join(pid);
            fs::create_dir(&path).unwrap();
            fs::write(path.join("comm"), format!("{name}\n")).unwrap();
            path
        };
        let longer = process("6", "reaper\nother");
        fs::create_dir(longer.join("cmdline")).unwrap();
        let steam = process("1", "steam");
        // Reading cmdline here would fail, even though the scan should succeed.
        fs::create_dir(steam.join("cmdline")).unwrap();
        assert!(snapshot().is_empty());
        let first = process("2", "reaper");
        let second = process("3", "reaper");
        let other = process("4", "reaper");
        process("5", "reaper"); // disappeared before cmdline could be read
        for path in [&first, &second] {
            fs::write(path.join("cmdline"), b"SteamLaunch\0AppId=440\0").unwrap();
        }
        assert!(scan(root, uid.wrapping_add(1)).unwrap().is_empty());
        let one = BTreeSet::from([AppId::new(440).unwrap()]);
        assert_eq!(snapshot(), one);
        fs::remove_dir_all(first).unwrap();
        assert_eq!(snapshot(), one);
        fs::write(other.join("cmdline"), b"SteamLaunch\0AppId=4400\0").unwrap();
        assert_eq!(snapshot().len(), 2);
        fs::remove_dir_all(second).unwrap();
        assert_eq!(snapshot(), BTreeSet::from([AppId::new(4400).unwrap()]));
        fs::remove_dir_all(other).unwrap();
        assert!(snapshot().is_empty());
    }

    #[test]
    fn inspection_failure_is_distinct_from_idle() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let uid = fs::metadata(root).unwrap().uid();
        assert!(scan(&root.join("missing"), uid).is_err());
        fs::create_dir(root.join("1")).unwrap();
        fs::write(root.join("1/comm"), "reaper\n").unwrap();
        fs::create_dir(root.join("1/cmdline")).unwrap();
        assert!(scan(root, uid).is_err());
    }
}
