#!/usr/bin/env bash
set -euo pipefail

package="$1"
name=$(basename "$package")
case "$name" in
  Tama-[0-9]*.tar.gz)
    system=macos
    version="${name%.tar.gz}"
    ;;
  Tama-[0-9]*.exe)
    system=windows
    version="${name%.exe}"
    ;;
  *)
    echo "not a package for updates: $name" >&2
    exit 1
    ;;
esac
version="${version#Tama-}"

signature="$(dirname "$package")/$system.minisig"
minisign -S -s "$TAMA_UPDATES_KEY_FILE" -t "tama $system $version" -m "$package" -x "$signature"
minisign -V -P "$TAMA_UPDATES_KEY" -m "$package" -x "$signature"
echo "wrote $signature"
