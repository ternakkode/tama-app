#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
umask 022

target="${CARGO_TARGET_DIR:-$(cd .. && pwd)/target}"
export MACOSX_DEPLOYMENT_TARGET=13.0
programs=()
for system in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release --locked -p tama-agent --bin tama-tray --target "$system" --target-dir "$target"
  programs+=("$target/$system/release/tama-tray")
done

window="$target/package/window"
app="$window/Tama.app"
rm -rf "$window"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create "${programs[@]}" -output "$app/Contents/MacOS/tama-tray"
version=$("$app/Contents/MacOS/tama-tray" --version | cut -d' ' -f2)
install -m 644 tama.icns licences.txt "$app/Contents/Resources/"
sed "s/@VERSION@/$version/" Info.plist >"$app/Contents/Info.plist"

identity="${TAMA_APPLE_IDENTITY:-}"
if [ -n "$identity" ]; then
  codesign --force --options runtime --timestamp --sign "$identity" "$app"
else
  codesign --force --sign - "$app"
fi

dmg="$target/package/Tama-$version.dmg"
ln -s /Applications "$window/Applications"
install -m 644 window.DS_Store "$window/.DS_Store"
hdiutil create -volname Tama -srcfolder "$window" -format UDZO -ov "$dmg"

if [ -n "$identity" ]; then
  codesign --timestamp --sign "$identity" "$dmg"
fi
if [ -n "$identity" ] && [ -n "${TAMA_APPLE_PROFILE:-}" ]; then
  xcrun notarytool submit "$dmg" --keychain-profile "$TAMA_APPLE_PROFILE" --wait
  xcrun stapler staple "$dmg"
  xcrun stapler staple "$app"
fi

package="$target/package/Tama-$version.tar.gz"
COPYFILE_DISABLE=1 tar -czf "$package" -C "$window" Tama.app
rm -rf "$window"

echo "wrote $dmg and $package"
[ -n "$identity" ] || echo "NOT SIGNED: TAMA_APPLE_IDENTITY is not set"
[ -n "${TAMA_APPLE_PROFILE:-}" ] || echo "NOT CHECKED BY APPLE: TAMA_APPLE_PROFILE is not set"
[ -n "${TAMA_UPDATES_KEY:-}" ] || echo "NO UPDATES: TAMA_UPDATES_KEY is not set"
