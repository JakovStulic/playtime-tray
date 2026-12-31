#!/bin/sh
set -eu

cd "$(dirname "$0")/.."

# Some restricted environments have no system temp directory for rustdoc.
if [ ! -w "${TMPDIR:-/tmp}" ]; then
    TMPDIR="$PWD/target/tmp"
    mkdir -p "$TMPDIR"
    export TMPDIR
fi

cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked
cargo test --locked
