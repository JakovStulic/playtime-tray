# Playtime Tray

A lightweight Linux system tray app for tracking Steam playtime.

Playtime Tray is in early development. The first release will target KDE Plasma on CachyOS, with a daily progress ring, configurable reminders and per-game history stored locally in SQLite.

## Development

Use stable Rust with Cargo, rustfmt and Clippy. On CachyOS the `rust` package includes all four tools. If you already use rustup, it reads `rust-toolchain.toml` when you enter the project and run Cargo.

Run the same checks as CI from the repository root.

```sh
./scripts/check.sh
```

This checks formatting, runs Clippy, builds the library and tests the [tray artwork](assets/icons/README.md). There is no runnable desktop app yet.

Made with the help of Codex.
