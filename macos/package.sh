#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
bash macos/check.sh
export CARGO_PROFILE_RELEASE_STRIP=symbols
export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
cargo build --locked --release
version=$(plutil -extract CFBundleShortVersionString raw macos/Info.plist)
out=$(mktemp -d target/package.XXXXXX)
app="$out/Walkie.app"
icons="$out/Walkie.iconset"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$icons"
cp macos/Info.plist "$app/Contents/"
cp target/release/walkie "$app/Contents/MacOS/"
cp LICENSE "$app/Contents/Resources/"
bridge="$app/Contents/Resources/hex"
mkdir -p "$bridge"
cp macos/hex/{package.json,package-lock.json,transcribe.mjs,LICENSE.hex} "$bridge/"
npm ci --prefix "$bridge" --ignore-scripts --no-audit --no-fund
sips -s format png macos/Walkie.svg --out "$out/Walkie.png" >/dev/null
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$out/Walkie.png" --out "$icons/icon_${size}x${size}.png" >/dev/null
    double=$((size*2))
    sips -z "$double" "$double" "$out/Walkie.png" --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/Walkie.icns"
if [[ -n "${WALKIE_SIGN_IDENTITY:-}" ]]; then
    codesign --force --options runtime --timestamp --sign "$WALKIE_SIGN_IDENTITY" "$app"
else
    codesign --force --sign - "$app"
fi
codesign --verify --strict "$app"
zip="$out/Walkie-$version-$(uname -m).zip"
ditto -c -k --keepParent "$app" "$zip"
shasum -a 256 "$zip"
