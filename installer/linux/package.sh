#!/bin/sh
# Builds a release tarball for Linux: dist/packbun-<version>-linux-<arch>.tar.gz
# Run from anywhere: sh installer/linux/package.sh
set -e
cd "$(dirname "$0")/../.."
name=packbun
version=$(sed -n 's/^version *= *"\([^"]*\)".*/\1/p' Cargo.toml | head -n 1)
arch=$(uname -m)
# Keep this machine's paths (and the user name) out of the programs.
RUSTFLAGS="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo --remap-path-prefix=${RUSTUP_HOME:-$HOME/.rustup}=rustup $RUSTFLAGS"
export RUSTFLAGS
cargo build --release --bins
for bin in "$name" "$name-gui"; do
  if grep -q -a -F "$HOME/" "target/release/$bin"; then
    echo "$bin contains a path from this computer" >&2
    exit 1
  fi
done
stage="dist/$name-$version-linux-$arch"
rm -rf "$stage"
mkdir -p "$stage"
cp "target/release/$name" "target/release/$name-gui" "$stage/"
cp README.md "$stage/"
cp installer/linux/install.sh installer/linux/packbun.desktop "$stage/"
cp assets/icon.png "$stage/packbun.png"
tar -C dist -czf "$stage.tar.gz" "$name-$version-linux-$arch"
rm -rf "$stage"
echo "Done: $stage.tar.gz"
