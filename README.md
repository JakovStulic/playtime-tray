# Playtime Tray

A lightweight Linux system tray app for tracking Steam playtime.

Playtime Tray is in early development. The first release will target KDE Plasma on CachyOS, with a daily progress ring, configurable reminders and per-game history stored locally in SQLite.

## Try the Steam detector

The current build is a Linux command-line experiment for the system package of Steam. It reports launches and exits. The tray and playtime totals are still planned.

From the project directory, start the watcher with Steam open.

```sh
cargo run --locked
```

Launch a game, wait for `Started`, then quit the game while leaving Steam open. Look for `Stopped` with the same app ID. Try both a native game and a Proton game. Press Ctrl+C to stop the watcher. To check for games already running, use `cargo run --locked -- --once`.

The timestamps show seconds since the detector started. It polls every three seconds while idle and every second during a launch. Short launches can be missed. Multiple helpers for the same app count as one launch until the last helper exits. A failed scan leaves the previous result in place.

### Detection and privacy

The detector checks Linux process ownership and names in `/proc`. It reads launch arguments only for the current user's `reaper` processes, looking for `SteamLaunch` and a numeric `AppId=` before `--`. Steam can change this helper. It may also cover launchers, tools or shader preparation. Native and Proton behaviour still need desktop testing.

The detector looks up names in Steam's local library files and the matching app manifest, falling back to `Steam app <id>`. It keeps names in memory, makes no network requests and saves no session data or process arguments.

## Development

Use stable Rust with Cargo, rustfmt, Clippy and a C compiler. On CachyOS the `rust` package includes the Rust tools. If you already use rustup, it reads `rust-toolchain.toml` when you enter the project and run Cargo. Cargo downloads dependencies on the first build, including `keyvalues-parser` for Steam files and `tempfile` for tests.

Run the same checks as CI from the repository root.

```sh
./scripts/check.sh
```

This checks formatting, runs Clippy, builds the detector and tests both Steam detection and the [tray artwork](assets/icons/README.md). The tests use synthetic processes and temporary Steam files. They run without Steam installed.

Made with the help of Codex.
