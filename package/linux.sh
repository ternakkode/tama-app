#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
umask 022

target=$(realpath -m "${CARGO_TARGET_DIR:-../target}")
cargo build --release --locked -p terbot-agent --bin terbot-tray --target-dir "$target"
program="$target/release/terbot-tray"
version=$("$program" --version | cut -d' ' -f2)
libc=$(objdump -T "$program" | grep -o 'GLIBC_[0-9.]*' | cut -d_ -f2 | sort -uV | tail -1)
architecture=$(dpkg --print-architecture)

tree=$(mktemp -d)
chmod 0755 "$tree"
trap 'rm -rf "$tree"' EXIT
install -D -m 0755 "$program" "$tree/usr/bin/terbot-tray"
install -D -m 0644 terbot.desktop "$tree/usr/share/applications/terbot.desktop"
install -D -m 0644 terbot.svg "$tree/usr/share/icons/hicolor/scalable/apps/terbot.svg"
install -D -m 0644 licences.txt "$tree/usr/share/doc/terbot/copyright"
mkdir "$tree/DEBIAN"
cat >"$tree/DEBIAN/control" <<END
Package: terbot
Version: $version
Architecture: $architecture
Maintainer: Terbot <https://aerarie.com>
Depends: libc6 (>= $libc), libgcc-s1, xdg-utils
Section: net
Description: Run your Terbot bots on your own Claude, ChatGPT or Grok account
END

mkdir -p "$target/package"
dpkg-deb --build --root-owner-group "$tree" "$target/package/terbot_${version}_$architecture.deb"
