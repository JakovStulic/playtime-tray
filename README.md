# Playtime Tray

A lightweight Linux system tray app for tracking Steam playtime.

Playtime Tray is in early development. The current build tracks playtime in a terminal on Linux with the system package of Steam and saves history in SQLite. The planned desktop release targets KDE Plasma on CachyOS, with a daily progress ring, reminders and a history view.

## Try the tracker

From the project directory, start the watcher with Steam open.

```sh
cargo run --locked
```

Launch a game, play for a minute, then close it with Steam still open. The watcher reports the session length on exit and updates the daily breakdown each minute of play. Press **Ctrl+C** to save and quit. Start the watcher again to see today's saved total.

| Command | Result |
| --- | --- |
| `cargo run --locked` | Resume tracking with the saved settings. |
| `cargo run --locked -- --today` | Print today's last saved total and per-game times, even while the watcher is running. |
| `cargo run --locked -- --once` | List running Steam games without accessing history. |
| `cargo run --locked -- --limit 120` | Set a two-hour daily target and start tracking. Replace 120 with your preferred number of minutes. |

The target is optional. Changing it updates today and future days while preserving earlier days. For now it appears in the daily summary. Notifications are still planned.

Times in brackets show seconds since startup. Durations use hours, minutes and seconds. Starting the watcher mid-game starts timing at the first scan. Earlier runs of the detector without storage cannot be recovered.

### What counts

- A running game counts in menus, in the background and while the screen is locked. The tracker measures awake time with Linux `CLOCK_MONOTONIC`, excluding system suspend.
- A session crossing local midnight contributes time to both days. The session length still covers the entire launch. Changes to the wall clock affect the calendar date used for future scans.
- Overlapping games count once toward the daily total. Each game keeps its own duration. For example, two 20-minute games with 10 minutes of overlap add 30 minutes to the day.
- The watcher checks every three seconds while idle and every second during play. Launch and exit times are approximate. Short launches can be missed. If a scan fails, timing pauses until the next successful scan.

### Storage and recovery

The database lives at `$XDG_DATA_HOME/playtime-tray/playtime.sqlite3`, normally `~/.local/share/playtime-tray/playtime.sqlite3`. One watcher can write to this directory at a time. The `watcher.lock` file may remain after exit. The operating system releases the lock automatically.

The tracker saves the daily total and open game sessions together on launches, exits, minute updates, day changes and clean shutdown. If the watcher crashes, the next run closes interrupted sessions at their last saved checkpoint. Up to about a minute of play may be lost. Time while the watcher was closed adds nothing.

On systems with logind, the watcher listens for sleep and resume over the system D-Bus. It requests a short delay to save before suspend. When sleep notifications are unavailable, the monotonic clock still excludes sleep and the watcher checks for games again on wake.

### Detection and privacy

The detector checks process ownership and names in `/proc`. It reads launch arguments only for the current user's `reaper` processes, looking for `SteamLaunch` and a numeric `AppId=` before `--`. Multiple helpers for the same app count as one launch until the last helper exits. Steam can change this helper. It may also cover launchers, tools or shader preparation.

The detector looks up names in Steam's local library files and the matching app manifest, falling back to `Steam app <id>`. The database stores observed app IDs and names, session times, local dates, elapsed playtime and daily targets. The tracker makes no network requests and never saves process arguments or environments.

## Development

Use stable Rust with Cargo, rustfmt, Clippy, a C compiler and system time zone data. On CachyOS the `rust` package includes the Rust tools. If you already use rustup, it reads `rust-toolchain.toml` when you enter the project and run Cargo.

Cargo downloads dependencies on the first build. The tracker uses `keyvalues-parser` for Steam files, `nix` for Linux clocks, polling and signals, `jiff` for local dates and time zones, `dbus` for sleep notifications and `rusqlite` with bundled SQLite for storage. Tests use `tempfile` for fixtures.

Run the same checks as CI from the repository root.

```sh
./scripts/check.sh
```

This checks formatting, runs Clippy, builds the tracker and tests Steam detection, timing, storage and the [tray artwork](assets/icons/README.md). The tests use simulated clocks, temporary databases and synthetic Steam files and run without Steam installed.

Made with the help of Codex.
