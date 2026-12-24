#!/usr/bin/env bash
set -euo pipefail

package="$1"
name=$(basename "$package")
case "$name" in
  Terbot-[0-9]*.tar.gz)
    system=macos
    version="${name%.tar.gz}"
    ;;
  Terbot-[0-9]*.exe)
    system=windows
    version="${name%.exe}"
    ;;
  *)
    echo "not a package for updates: $name" >&2
    exit 1
    ;;
esac
version="${version#Terbot-}"

signature="$(dirname "$package")/$system.minisig"
minisign -S -s "$TERBOT_UPDATES_KEY_FILE" -t "terbot $system $version" -m "$package" -x "$signature"
minisign -V -P "$TERBOT_UPDATES_KEY" -m "$package" -x "$signature"
echo "wrote $signature"
