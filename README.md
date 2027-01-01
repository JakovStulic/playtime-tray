# Playtime Tray

A lightweight Linux system tray app for tracking Steam playtime.

Playtime Tray tracks running games, shows playtime history and can remind you before and at your daily limit. The first desktop build targets KDE Plasma on CachyOS with Steam installed from the system packages.

## Install on CachyOS or Arch Linux

From a Git checkout on x86-64, run the build as your normal user. It needs Git, `base-devel`, Rust with Cargo, GNU tar and `desktop-file-utils`. The first build downloads the locked Cargo dependencies. Later builds can run offline with `CARGO_NET_OFFLINE=true ./scripts/package.sh`.

```sh
./scripts/package.sh
```

This creates a local [PKGBUILD](packaging/arch/PKGBUILD.in) and source archive under `target/arch`, builds the release binary, validates the launcher and runs the tests. The last line gives the package path. The build uses your system's makepkg compiler flags, which may target your specific CPU.

1. Quit any running copy from the tray, or press **Ctrl+C** for the terminal watcher.
2. Install the package with `sudo pacman -U target/arch/playtime-tray-0.1.2-1-x86_64.pkg.tar.zst`. Use the path printed by the build if it differs.
3. **Switching from Cargo?** From the same checkout, run the following command once as your normal user. Substitute your old executable path if you used a different build.

   ```sh
   /usr/bin/playtime-tray --migrate-from target/debug/playtime-tray
   ```

   This removes the matching hidden development launcher and its generated icon so Plasma can show the installed app. If **Start at login** was on for that build, it switches to the installed executable and stays hidden at login. Custom files, symlinks, launchers for other builds and the database are left alone.
4. Open **Playtime Tray** from Plasma's application menu or run `playtime-tray --tray`. The app uses the same history and settings as the development build. You can now clean the Cargo build.

To update, build again, quit the running app and install the new package. To uninstall, turn off **Start at login**, quit, then run `sudo pacman -R playtime-tray`. Pacman removes the application files and keeps your [local data](#storage-and-recovery) for future use.

## Try the Plasma tray

For development, stop any terminal watcher with **Ctrl+C** and run `cargo run --locked -- --tray` from the project directory in a Plasma session.

Running `--tray` again reopens the existing window or brings it forward, preserving any edits in Settings. A hidden login launch never requests a window.

The window opens to **Today** if you have a saved daily limit. Otherwise it opens to **Settings**. Enter a positive whole number of minutes and select **Save settings**, or choose **Today** to track without setting a limit. You can change the limit during play. Changes apply to today and future days.

- **Today** shows the time spent playing and the time left or over your limit. Select a game to see its local start and stop times. A running game is marked **Playing**. Durations under a minute appear as **Under 1 min**.
- **Close** the window with × or **Esc** to keep tracking in the tray. Click the controller icon to reopen Today. Plasma may put the icon in the hidden items menu. On Wayland, the compositor controls window placement and focus.
- **Hover** over the icon for a summary. The ring fills as you play. It turns amber at the advance warning if enabled, then red at the limit. It stays full as play continues.
- **Right-click** the icon for Today, Settings or **Quit**. Quit saves the final interval and stops tracking. You can also quit from Settings or press **Ctrl+C** in the launching terminal.

### Start at login

Turn on **Settings → Start at login** to start tracking when you sign in to KDE Plasma. It defaults to off and saves immediately, even without a daily limit. The window stays closed until you click the tray icon. **Quit** stops tracking for this session. Turn the switch off to disable future launches.

The switch manages an [XDG autostart entry](https://specifications.freedesktop.org/autostart/latest/) at `$XDG_CONFIG_HOME/autostart/playtime-tray.desktop` (normally `~/.config/autostart/playtime-tray.desktop`). It points to the current executable. If you run through Cargo, keep `target/debug/playtime-tray` in place. Use the [migration command](#install-on-cachyos-or-arch-linux) when switching to the package. For other moves, turn the switch off first, then enable it from the new build. Manage custom entries, symlinks and entries pointing to another build in KDE's Autostart settings.

### History

Open **History** to see the last seven days, including today. Choose **30 days** for a rolling window or **Month** for the calendar month starting on the 1st. The current month runs through today. Earlier months include every day, including February 29 in leap years. The arrows beside the range move by a whole period. Select a day in the chart to see its games and saved limit. The dashed line follows changes to the limit. Only time beyond that day's limit appears in coral.

The daily average includes zero-play days from the first recorded day onward. A dash marks an earlier date. The **Active** count uses the same range. Days with no saved limit have no target line. History uses local records from this computer, including play observed in terminal mode.

Choose **By game** for a ranked breakdown of the entire period. Select **Other +** to expand games beyond the top five. Shares use the sum of game durations, so two simultaneous games each get their own time while the daily total counts the shared interval once.

| Key in History | Action |
| --- | --- |
| **←** or **→** | Select the previous or next day. |
| **Page Up** or **Page Down** | Move to the previous or next period. |
| **7** or **3** | Return to the latest 7 or 30 days. |
| **M** | Show the current calendar month. |
| **G** | Switch between the selected day and By game. |
| **A** | Expand or collapse Other in By game. |

### App exclusions

Open **Settings → App exclusions** to ignore a Steam tool, launcher or game. Search the apps Playtime Tray has seen, or enter a numeric Steam App ID and choose **Exclude Steam App ID** before the first launch. The list shows excluded apps first.

**Exclude** takes effect immediately, even during play. Existing sessions and totals stay in History. Other games keep counting. Choose **Track** to count the app again from the next successful scan. If the change fails to save, tracking continues with the previous selection and you can retry. Changes save independently of the daily limit and apply to both tray and terminal tracking.

Exclusions match the Steam App ID. A launcher and game that share an ID are excluded together. The diagnostic `--once` command still shows all detected launches so you can find their IDs.

### Reminders

In **Settings**, choose how many minutes before the limit you want an **Advance warning**. The suggested warning is 20 minutes. For shorter limits, enter a warning shorter than the limit or switch it off. **Notify at the limit** works independently. Neither alert stops your game.

The controller on each notification has a full **yellow ring** for an advance warning or a full **red ring** at the limit. **Test notification** uses a neutral ring and the current sound switch even before you save. You can test as often as you like.

**Notification sound** is off by default. Your desktop controls whether to show popups and honor [notification sound hints](https://specifications.freedesktop.org/notification/latest-single/#hints).

The tray attempts each alert once per local day, even across restarts. Settings shows daily alert failures separately from test results. Tracking continues. If one scan crosses both thresholds, only the limit alert applies. Editing settings updates the ring immediately without sending an alert or resetting earlier attempts.

To try both alerts on a fresh day, set a **3 min** limit and a **1 min** warning. Save, close the window and play. Expect a warning at two minutes and a limit alert at three. If you have already played today, add today's whole minutes to the test limit. Restore your usual settings afterward.

### Window appearance

The taskbar uses a fixed controller icon. The tray icon and window header show live progress. To help Plasma identify an uninstalled build, `--tray` creates two files under `$XDG_DATA_HOME` (normally `~/.local/share`) when needed.

- `applications/playtime-tray.desktop` identifies the window and specifies the full paths to the executable and icon. The entry stays hidden from the application menu.
- `icons/hicolor/scalable/apps/playtime-tray.svg` provides the controller artwork.

On the next tray launch, Playtime Tray updates its previous generated entry for the same executable to use the full icon path. This lets Plasma find the controller even if it started before the icon folder existed. Playtime Tray preserves custom entries and existing artwork, and skips registration when it finds a system installation. If you move a development build, you can remove its generated desktop entry and launch the new build to recreate it.

The default renderer supports transparent, rounded corners. The software fallback uses square corners to avoid black patches on Wayland. To force the fallback, run `ICED_BACKEND=tiny-skia cargo run --locked -- --tray`.

## Terminal mode

For the installed application, replace `cargo run --locked --` with `playtime-tray` in the commands below. Run `playtime-tray` alone for terminal mode or `playtime-tray --version` to check the installed version.

The terminal watcher runs without a window, tray icon or reminders. To switch to the desktop, press **Ctrl+C** to save and quit, then run `cargo run --locked -- --tray`. Both modes share the same data and only one watcher can run at a time. If you use `--limit` to set a target no longer than your advance warning, the watcher disables that warning. You can re-enable it in Settings.

```sh
cargo run --locked
```

Launch a game, play for a minute, then close it with Steam still open. The watcher reports the session length on exit and updates the daily breakdown each minute of play. Press **Ctrl+C** to save and quit. Start the watcher again to see today's saved total.

| Command | Result |
| --- | --- |
| `cargo run --locked` | Resume tracking in the terminal with the saved settings. |
| `cargo run --locked -- --tray` | Resume tracking in the Plasma tray and open the window. |
| `cargo run --locked -- --tray --hidden` | Start in the tray with the window closed, without changing login settings. |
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

The database lives at `$XDG_DATA_HOME/playtime-tray/playtime.sqlite3`, normally `~/.local/share/playtime-tray/playtime.sqlite3`. One watcher can write to this directory at a time. The `watcher.lock` file and `window.fifo` named pipe may remain after exit. The operating system releases the lock automatically. The pipe lets the launcher ask a running tray to show its window. It stores no playtime data.

On the first watcher launch with a version 1 or 2 database, the app saves a private `playtime-v1-*.sqlite3` or `playtime-v2-*.sqlite3` backup in the same directory before upgrading to version 3. The read-only `--today` command works with all three versions. Upgrading from version 1 leaves the advance warning off for limits of 20 minutes or less. The exclusion list starts empty.

If a scan fails, Today and History still advance at midnight. The gap until the next successful scan adds no playtime.

The tracker saves the daily total and open game sessions together on launches, exits, minute updates, day changes and clean shutdown. If the watcher crashes, the next run closes interrupted sessions at their last saved checkpoint. Up to about a minute of play may be lost. Time while the watcher was closed adds nothing.

On systems with logind, the watcher listens for sleep and resume over the system D-Bus. It requests a short delay to save before suspend. If that final interval reaches a reminder threshold, the tray sends the alert on the first successful scan after waking on the same local day. When sleep notifications are unavailable, the monotonic clock still excludes sleep and the watcher checks for games again on wake.

## Detection and privacy

The detector checks process ownership and names in `/proc`. It reads launch arguments only for the current user's `reaper` processes, looking for `SteamLaunch` and a numeric `AppId=` before `--`. Multiple helpers for the same app count as one launch until the last helper exits. Steam can change this helper. It may also cover launchers, tools or shader preparation.

The detector looks up names in Steam's local library files and the matching app manifest, falling back to `Steam app <id>`. The database stores observed app IDs and names, excluded IDs, session times, local dates, elapsed playtime, daily targets, reminder preferences and daily alert attempts. The tracker makes no network requests and never saves process arguments or environments.

## Check the running app

Run `./scripts/check-running.sh` from the checkout while the tray is running. It prints the active executable path and checks whether it is the same file as `/usr/bin/playtime-tray`. If you just upgraded and see a different build or a deleted executable, quit the old instance from the tray and open **Playtime Tray** from Plasma's menu. The one-time migration is only for switching from Cargo.

The script averages CPU use over ten seconds and reads memory at the end. Resident memory (RSS) includes shared pages. Where Linux allows it, the script also reports the proportional share of resident memory (PSS), private pages and anonymous memory. PSS divides shared pages among the processes using them. Private and anonymous memory can overlap, so don't add the readings together.

For a comparison, leave games stopped and keep the same process running throughout. Take one reading before opening the window, one with the window open and one about 15 seconds after closing it with **Esc**. Repeat the open and close cycle a few times to see whether the closed readings level off. A CPU reading of 0.00% can mean the process used less CPU time than the system clock can resolve.

The script needs Bash and `pgrep` from `procps-ng`. It reads process statistics without changing app settings or accessing play history.

## Development

Use stable Rust with Cargo, rustfmt, Clippy, a C compiler and system time zone data. On CachyOS the `rust` package includes the Rust tools. If you already use rustup, it reads `rust-toolchain.toml` when you enter the project and run Cargo.

Cargo downloads dependencies on the first build. The tracker uses `keyvalues-parser` for Steam files, `nix` for Linux clocks, polling and signals, `jiff` for local dates and time zones, `dbus` for sleep signals and desktop notifications, and `rusqlite` with bundled SQLite for storage.

The desktop mode uses Iced Canvas for the history charts, with wgpu and a Tiny Skia fallback on Wayland or X11. It sends icons rendered by `resvg` to Plasma through `ksni`. It needs a graphical session with a D-Bus session bus and a system tray that supports StatusNotifierItem.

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
