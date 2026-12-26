#!/usr/bin/env bash
set -euo pipefail

if ! command -v cranpose-build >/dev/null 2>&1; then
  echo "cranpose-build 0.6.0 or later is required: https://github.com/samoylenkodmitry/cranpose-build/releases" >&2
  exit 1
fi

rm -rf pkg dist

# cranpose-build records the pipelines the first screen draws with in headless
# Chrome and builds the module again with them embedded, so on WebGL the page
# builds them as it starts. Without Chrome it keeps the module it built first.
# Its copy of the page asks for the module while the browser still reads the page.
OUT="target/cranpose-web-page"
cranpose-build build --platform web --release --output-dir "$OUT"
page="$(ls -dt "$OUT"/web/release/build-*/application | head -1)"
cp -R "$page/pkg" pkg

mkdir -p dist/pkg
# Each build puts its files into a folder of its own, and the service worker
# keeps them under that name, so a page never runs with a player an earlier build
# left in the cache. A page that a browser kept longer than the server kept its
# player reads itself again.
build="$(cat pkg/cranamp_bg.wasm pkg/cranamp.js | { sha256sum 2>/dev/null || shasum -a 256; } | cut -c1-12)"
versioned="s#pkg/#pkg/${build}/#g"
cp -R pkg "dist/pkg/${build}"
sed "$versioned" "$page/index.html" > dist/index.html
cp assets/icon/favicon.png assets/icon/apple-touch-icon.png dist/
cp assets/icon/icon-192.png assets/icon/icon-512.png assets/icon/icon-maskable-512.png dist/
cp manifest.webmanifest dist/manifest.webmanifest
cp -R site/privacy site/support dist/
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)"
sed "$versioned; s/__CRANAMP_CACHE__/cranamp-${version}-${build}/" sw.js > dist/sw.js
mkdir -p dist/demo-music
cp assets/demo-music/generated/*.mp3 dist/demo-music/
cp assets/demo-music/generated/cranamp-demo-playlist.m3u dist/demo-music/

echo "WASM example written to dist/index.html"
