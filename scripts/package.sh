#!/usr/bin/env bash
# Build the working tree locally. Installation is always a separate step.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\([0-9.]*\)"$/\1/p' Cargo.toml)
if [[ ! $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "Expected a numeric release version in Cargo.toml" >&2
    exit 1
fi

out="$PWD/target/arch"
name="playtime-tray-$version"
mkdir -p "$out"
# Limit the snapshot to tracked project sources. Do not copy the checkout or local data.
git ls-files -z -- Cargo.toml Cargo.lock LICENSE README.md src tests assets/icons packaging/playtime-tray.desktop |
    tar --null --transform="s,^,$name/," -czf "$out/$name.tar.gz" -T -
checksum=$(sha256sum < "$out/$name.tar.gz")
sed -e "s/@VERSION@/$version/g" -e "s/@SHA256@/${checksum%% *}/g" \
    packaging/arch/PKGBUILD.in > "$out/PKGBUILD"

cd "$out"
export PKGDEST="$out" BUILDDIR="$out" SRCDEST="$out"
makepkg --cleanbuild --force --check
makepkg --packagelist
