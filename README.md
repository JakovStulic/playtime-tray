# Playtime Tray

A lightweight Linux system tray app for tracking Steam playtime.

Playtime Tray tracks running games, keeps daily totals in SQLite and shows how much time you have left. The first desktop build targets KDE Plasma on CachyOS with Steam installed from the system packages. Desktop notifications, a history view and automatic startup are still planned.

## Try the Plasma tray

From the project directory in a Plasma session, stop any terminal watcher with **Ctrl+C** and run the following command. The first build may take a few minutes.

```sh
cargo run --locked -- --tray
```

The window opens to **Today** if you have a saved daily limit. Otherwise it opens to **Settings**. Enter a positive whole number of minutes and select **Save limit**, or choose **Today** to track without setting one. You can change the limit during play. Changes apply to today and future days.

- **Today** shows the time spent playing and the time left or over your limit. Select a game to see its local start and stop times. A running game is marked **Playing**. Durations under a minute appear as **Under 1 min**.
- **Close** the window with × or **Esc** to keep tracking in the tray. Click the controller icon to reopen Today. Plasma may put the icon in the hidden items menu. On Wayland, the compositor controls window placement and focus.
- **Hover** over the icon for a summary. The ring fills as you play. For limits longer than 20 minutes, it turns amber with 20 minutes left. It turns red at the limit and stays full as play continues.
- **Right-click** the icon for Today, Settings or **Quit**. Quit saves the final interval and stops tracking. You can also quit from Settings or press **Ctrl+C** in the launching terminal.

### Window appearance

The taskbar uses a fixed controller icon. The tray icon and window header show live progress. To help Plasma identify an uninstalled build, `--tray` creates two files under `$XDG_DATA_HOME` (normally `~/.local/share`) when needed.

- `applications/playtime-tray.desktop` identifies the window and specifies the full paths to the executable and icon. The entry stays hidden from the application menu.
- `icons/hicolor/scalable/apps/playtime-tray.svg` provides the controller artwork.

On the next tray launch, Playtime Tray updates its previous generated entry for the same executable to use the full icon path. This lets Plasma find the controller even if it started before the icon folder existed. Playtime Tray preserves custom entries and existing artwork, and skips registration when it finds a system installation. If you move a development build, you can remove its generated desktop entry and launch the new build to recreate it.

The default renderer supports transparent, rounded corners. The software fallback uses square corners to avoid black patches on Wayland. To force the fallback, run `ICED_BACKEND=tiny-skia cargo run --locked -- --tray`.

## Terminal mode

The terminal watcher runs without a window or tray icon. To switch to the desktop, press **Ctrl+C** to save and quit, then run `cargo run --locked -- --tray`. Both modes share the same data and only one watcher can run at a time.

```sh
cargo run --locked
```

Launch a game, play for a minute, then close it with Steam still open. The watcher reports the session length on exit and updates the daily breakdown each minute of play. Press **Ctrl+C** to save and quit. Start the watcher again to see today's saved total.

| Command | Result |
| --- | --- |
| `cargo run --locked` | Resume tracking in the terminal with the saved settings. |
| `cargo run --locked -- --tray` | Resume tracking in the Plasma tray and open the window. |
| `cargo run --locked -- --today` | Print today's last saved total and per-game times, even while the watcher is running. |
| `cargo run --locked -- --once` | List running Steam games without accessing history. |
| `cargo run --locked -- --limit 120` | Set a two-hour daily target and start tracking. Replace 120 with your preferred number of minutes. |

Times in brackets show seconds since startup. Durations use hours, minutes and seconds. Starting the watcher mid-game starts timing at the first scan. Earlier runs of the detector without storage cannot be recovered.

## What counts

- A running game counts in menus, in the background and while the screen is locked. The tracker measures awake time with Linux `CLOCK_MONOTONIC`, excluding system suspend.
- A session crossing local midnight contributes time to both days. The session length still covers the entire launch. Changes to the wall clock affect the calendar date used for future scans.
- Overlapping games count once toward the daily total. Each game keeps its own duration. For example, two 20-minute games with 10 minutes of overlap add 30 minutes to the day.
- The watcher checks every three seconds while idle and every second during play. Launch and exit times are approximate. Short launches can be missed. If a scan fails, timing pauses until the next successful scan.

## Storage and recovery

The database lives at `$XDG_DATA_HOME/playtime-tray/playtime.sqlite3`, normally `~/.local/share/playtime-tray/playtime.sqlite3`. One watcher can write to this directory at a time. The `watcher.lock` file may remain after exit. The operating system releases the lock automatically.

The tracker saves the daily total and open game sessions together on launches, exits, minute updates, day changes and clean shutdown. If the watcher crashes, the next run closes interrupted sessions at their last saved checkpoint. Up to about a minute of play may be lost. Time while the watcher was closed adds nothing.

On systems with logind, the watcher listens for sleep and resume over the system D-Bus. It requests a short delay to save before suspend. When sleep notifications are unavailable, the monotonic clock still excludes sleep and the watcher checks for games again on wake.

## Detection and privacy

The detector checks process ownership and names in `/proc`. It reads launch arguments only for the current user's `reaper` processes, looking for `SteamLaunch` and a numeric `AppId=` before `--`. Multiple helpers for the same app count as one launch until the last helper exits. Steam can change this helper. It may also cover launchers, tools or shader preparation.

The detector looks up names in Steam's local library files and the matching app manifest, falling back to `Steam app <id>`. The database stores observed app IDs and names, session times, local dates, elapsed playtime and daily targets. The tracker makes no network requests and never saves process arguments or environments.

## Development

Use stable Rust with Cargo, rustfmt, Clippy, a C compiler and system time zone data. On CachyOS the `rust` package includes the Rust tools. If you already use rustup, it reads `rust-toolchain.toml` when you enter the project and run Cargo.

Cargo downloads dependencies on the first build. The tracker uses `keyvalues-parser` for Steam files, `nix` for Linux clocks, polling and signals, `jiff` for local dates and time zones, `dbus` for sleep notifications and `rusqlite` with bundled SQLite for storage.

The desktop mode uses Iced with wgpu and a Tiny Skia fallback on Wayland or X11. It sends icons rendered by `resvg` to Plasma through `ksni`. It needs a graphical session with a D-Bus session bus and a system tray that supports StatusNotifierItem.

Run the same checks as CI from the repository root.

```sh
./scripts/check.sh
```

This checks formatting, runs Clippy, builds the tracker and tests Steam detection, timing, storage, the [tray artwork](assets/icons/README.md) and desktop interactions. The tests use simulated clocks, temporary databases and synthetic Steam files. They run without Steam or a graphical session.

To inspect the Iced layouts with sample data, render the test views to PNG files. Tests use Tiny Skia by default. Set `PLAYTIME_PREVIEW_BACKEND=wgpu` to test transparent corners on a system with a compatible graphics driver.

```sh
mkdir -p target/previews
PLAYTIME_PREVIEWS=target/previews cargo test --locked render_compact_views_and_click_controls
```

Made with the help of Codex.
