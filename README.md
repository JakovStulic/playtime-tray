# Playtime Tray

A lightweight Linux system tray app for tracking Steam playtime.

Playtime Tray is in early development. The current build tracks playtime in a terminal on Linux with the system package of Steam. The planned desktop release targets KDE Plasma on CachyOS, with a daily progress ring, configurable reminders and local SQLite history.

## Try the tracker

From the project directory, start the watcher with Steam open.

```sh
cargo run --locked
```

Launch a game, play for a minute, then close it with Steam still open. The watcher reports the session length on exit and updates the daily breakdown each minute of play. Press **Ctrl+C** for a final summary. For a single list of running games, use `cargo run --locked -- --once`.

**Totals cover the current run only.** Starting the watcher mid-game starts timing at the first scan. Restarting it clears previous totals. Times in brackets show seconds since startup. Durations use hours, minutes and seconds.

### What counts

- A running game counts in menus, in the background and while the screen is locked. The tracker measures awake time with Linux `CLOCK_MONOTONIC`, excluding system suspend.
- A session crossing local midnight contributes time to both days. The session length still covers the entire launch. Changes to the wall clock affect the calendar date used for future scans.
- Overlapping games count once toward the daily total. Each game keeps its own duration. For example, two 20-minute games with 10 minutes of overlap add 30 minutes to the day.
- The watcher checks every three seconds while idle and every second during play. Launch and exit times are approximate. Short launches can be missed. If a scan fails, timing pauses until the next successful scan.

### Detection and privacy

The detector checks process ownership and names in `/proc`. It reads launch arguments only for the current user's `reaper` processes, looking for `SteamLaunch` and a numeric `AppId=` before `--`. Multiple helpers for the same app count as one launch until the last helper exits. Steam can change this helper. It may also cover launchers, tools or shader preparation.

The detector looks up names in Steam's local library files and the matching app manifest, falling back to `Steam app <id>`. The tracker keeps names and totals in memory, makes no network requests and saves no session data or process arguments.

## Development

Use stable Rust with Cargo, rustfmt, Clippy, a C compiler and system time zone data. On CachyOS the `rust` package includes the Rust tools. If you already use rustup, it reads `rust-toolchain.toml` when you enter the project and run Cargo.

Cargo downloads dependencies on the first build. The tracker uses `keyvalues-parser` for Steam files, `nix` for Linux clocks, polling and signals, and `jiff` for local dates and time zones. Tests use `tempfile` for fixtures.

Run the same checks as CI from the repository root.

```sh
./scripts/check.sh
```

This checks formatting, runs Clippy, builds the tracker and tests Steam detection, timing and the [tray artwork](assets/icons/README.md). The tests use simulated clocks and temporary Steam files and run without Steam installed.

Made with the help of Codex.
