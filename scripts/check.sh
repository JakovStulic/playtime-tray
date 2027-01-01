#!/bin/sh
set -eu

cd "$(dirname "$0")/.."

# Some restricted environments have no system temp directory for rustdoc.
if [ ! -w "${TMPDIR:-/tmp}" ]; then
    TMPDIR="$PWD/target/tmp"
    mkdir -p "$TMPDIR"
    export TMPDIR
fi

bash -n scripts/check-running.sh
bash -n scripts/package.sh
bash -n packaging/arch/PKGBUILD.in
if command -v desktop-file-validate >/dev/null 2>&1; then
    desktop-file-validate packaging/playtime-tray.desktop
fi

cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked
cargo test --locked
