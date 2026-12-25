#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
umask 022

target=$(realpath -m "${CARGO_TARGET_DIR:-../target}")
cargo build --release --locked -p tama-agent --bin tama-tray --target-dir "$target"
program="$target/release/tama-tray"
version=$("$program" --version | cut -d' ' -f2)
libc=$(objdump -T "$program" | grep -o 'GLIBC_[0-9.]*' | cut -d_ -f2 | sort -uV | tail -1)
architecture=$(dpkg --print-architecture)

tree=$(mktemp -d)
chmod 0755 "$tree"
trap 'rm -rf "$tree"' EXIT
install -D -m 0755 "$program" "$tree/usr/bin/tama-tray"
install -D -m 0644 tama.desktop "$tree/usr/share/applications/tama.desktop"
install -D -m 0644 tama.svg "$tree/usr/share/icons/hicolor/scalable/apps/tama.svg"
install -D -m 0644 licences.txt "$tree/usr/share/doc/tama/copyright"
mkdir "$tree/DEBIAN"
cat >"$tree/DEBIAN/control" <<END
Package: tama
Version: $version
Architecture: $architecture
Maintainer: Tama <https://usetama.xyz>
Depends: libc6 (>= $libc), libgcc-s1, xdg-utils
Section: net
Description: Run your Tama bots on your own Claude, ChatGPT or Grok account
END

mkdir -p "$target/package"
dpkg-deb --build --root-owner-group "$tree" "$target/package/tama_${version}_$architecture.deb"
