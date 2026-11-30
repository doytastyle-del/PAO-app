#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors
#
# Builds llama.cpp's llama-server for the Orpheus Mongolian voice
# (concat-speech's orpheus.rs): one static program, Metal's kernels
# embedded, linking nothing but macOS's own frameworks, so PAO.app can
# carry it beside its binary. llama.cpp is MIT; the commit is pinned and
# its source archive checked before it is built.
#
#   scripts/build-llama-server.sh   # -> src/target/llama-server/llama-server
#
# scripts/bundle-pao-macos.sh copies it into PAO.app when it is there.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
commit=171527522610996f5f0acf12334e185156ca8f44
sha256=00fe7d900aac2906edb7fee0a11c7255709f72c022ac1ba54a58984562eaf60c
out="$root/src/target/llama-server"
# Built outside this repository, so llama.cpp's build does not read PAO's git
# history as its own.
work="$(mktemp -d)/llama.cpp-$commit"
trap 'rm -rf "$(dirname "$work")"' EXIT

mkdir -p "$out"
archive="$out/llama.cpp-$commit.tar.gz"
if [ ! -f "$archive" ]; then
    curl -fL --retry 3 -o "$archive.part" "https://codeload.github.com/ggml-org/llama.cpp/tar.gz/$commit"
    mv "$archive.part" "$archive"
fi
got=$(shasum -a 256 "$archive" | cut -d' ' -f1)
if [ "$got" != "$sha256" ]; then
    echo "llama.cpp's archive is not the one pinned (sha256 $got)" >&2
    rm -f "$archive"
    exit 1
fi
mkdir -p "$work"
tar -xzf "$archive" -C "$work" --strip-components 1
cmake -S "$work" -B "$work/build" -DCMAKE_BUILD_TYPE=Release \
    -DBUILD_SHARED_LIBS=OFF -DGGML_METAL=ON -DGGML_METAL_EMBED_LIBRARY=ON \
    -DGGML_BACKEND_DL=OFF -DGGML_NATIVE=OFF -DLLAMA_BUILD_TESTS=OFF \
    -DLLAMA_BUILD_EXAMPLES=OFF -DLLAMA_BUILD_SERVER=ON -DLLAMA_CURL=OFF \
    -DLLAMA_OPENSSL=OFF -DCMAKE_OSX_DEPLOYMENT_TARGET=13.3 >/dev/null
cmake --build "$work/build" --target llama-server -j "$(sysctl -n hw.logicalcpu)" >/dev/null
cp "$work/build/bin/llama-server" "$out/llama-server"
if otool -L "$out/llama-server" | tail -n +2 | grep -vE '^\s*(/System/Library/|/usr/lib/)'; then
    echo "llama-server links something outside macOS" >&2
    exit 1
fi
"$out/llama-server" --version 2>&1 | head -1
echo "built $out/llama-server"
