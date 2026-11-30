#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors
#
# Builds PAO for this Mac and puts PAO.app together: the shipping binary
# (`--profile app`), the PAO icon, and an Info.plist that names it PAO.
#
# By default for the Mac it is built on: the FFmpeg dylibs are not copied
# in, so the app loads Homebrew's. With --portable, every non-system dylib
# it loads (FFmpeg and what FFmpeg loads) is copied into
# Contents/Frameworks and re-pointed there by dylibbundler
# (`brew install dylibbundler`), as the release workflow's bundle does
# (.github/workflows/build-app.yml, "Bundle (macOS)"): that app runs on
# another Apple silicon Mac with no Homebrew. The bundle is signed ad hoc,
# as a fork's build is.
#
#   scripts/bundle-pao-macos.sh            # build, then bundle into dist/PAO.app
#   scripts/bundle-pao-macos.sh --no-build # bundle the binary already built
#   scripts/bundle-pao-macos.sh --portable # carry FFmpeg inside, for another Mac
#   scripts/bundle-pao-macos.sh --install  # also copy it to /Applications
#
# With src/target/llama-server/llama-server built (scripts/build-llama-server.sh),
# it rides along for the Orpheus Mongolian voice.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
build=1
install=0
portable=0
for arg in "$@"; do
    case "$arg" in
        --no-build) build=0 ;;
        --install) install=1 ;;
        --portable) portable=1 ;;
        *) echo "unknown option: $arg" >&2; exit 2 ;;
    esac
done

export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
if [ -z "${FFMPEG_DIR:-}" ] && command -v brew >/dev/null; then
    FFMPEG_DIR="$(brew --prefix ffmpeg)"
    export FFMPEG_DIR
fi
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-12.0}"

if [ "$build" = 1 ]; then
    (cd "$root/src" && cargo build --profile app -p concat)
fi
binary="$root/src/target/app/concat"
test -x "$binary" || { echo "no binary at $binary: build first" >&2; exit 1; }

version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/src/Cargo.toml" | head -1)"
dist="$root/dist"
app="$dist/PAO.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/PAO"

# The icon set Apple wants: each size and its @2x twin.
iconset="$dist/PAO.iconset"
rm -rf "$iconset"
mkdir "$iconset"
icons="$root/assets/icons"
cp "$icons/pao_logo_16.png" "$iconset/icon_16x16.png"
cp "$icons/pao_logo_32.png" "$iconset/icon_16x16@2x.png"
cp "$icons/pao_logo_32.png" "$iconset/icon_32x32.png"
cp "$icons/pao_logo_64.png" "$iconset/icon_32x32@2x.png"
cp "$icons/pao_logo_128.png" "$iconset/icon_128x128.png"
cp "$icons/pao_logo_256.png" "$iconset/icon_128x128@2x.png"
cp "$icons/pao_logo_256.png" "$iconset/icon_256x256.png"
cp "$icons/pao_logo_512.png" "$iconset/icon_256x256@2x.png"
cp "$icons/pao_logo_512.png" "$iconset/icon_512x512.png"
cp "$icons/pao_logo_1024.png" "$iconset/icon_512x512@2x.png"
iconutil -c icns "$iconset" -o "$app/Contents/Resources/PAO.icns"
rm -rf "$iconset"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>PAO</string>
  <key>CFBundleDisplayName</key><string>PAO</string>
  <key>CFBundleIdentifier</key><string>app.pao.editor</string>
  <key>CFBundleVersion</key><string>${version}</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleExecutable</key><string>PAO</string>
  <key>CFBundleIconFile</key><string>PAO</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>${MACOSX_DEPLOYMENT_TARGET}</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.video</string>
  <key>NSHumanReadableCopyright</key><string>AGPL-3.0-or-later. Built on Concat by Jareer Abdullah and contributors.</string>
  <key>NSMicrophoneUsageDescription</key><string>PAO records voiceovers from your microphone.</string>
</dict>
</plist>
PLIST

if [ "$portable" = 1 ]; then
    command -v dylibbundler >/dev/null || {
        echo "--portable needs dylibbundler: brew install dylibbundler" >&2
        exit 1
    }
    mkdir -p "$app/Contents/Frameworks"
    dylibbundler -od -b \
        -x "$app/Contents/MacOS/PAO" \
        -d "$app/Contents/Frameworks" \
        -p @executable_path/../Frameworks
    # Nothing outside the bundle may remain: a load path into Homebrew
    # breaks on a Mac without it.
    if otool -L "$app/Contents/MacOS/PAO" "$app"/Contents/Frameworks/*.dylib \
        | grep -E '/opt/homebrew|/usr/local'; then
        echo "the app still loads libraries from outside the bundle" >&2
        exit 1
    fi
fi
# Orpheus's language model runs in llama-server, built by
# scripts/build-llama-server.sh: carried beside the binary when it is there.
llama_server="$root/src/target/llama-server/llama-server"
if [ -x "$llama_server" ]; then
    cp "$llama_server" "$app/Contents/MacOS/llama-server"
else
    echo "no llama-server (scripts/build-llama-server.sh): the Orpheus voice will need one installed" >&2
fi

codesign --force --deep --sign - "$app"
echo "bundled $app (PAO $version)"

if [ "$install" = 1 ]; then
    rm -rf /Applications/PAO.app
    ditto "$app" /Applications/PAO.app
    echo "installed /Applications/PAO.app"
fi
