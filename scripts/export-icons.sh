#!/usr/bin/env bash
# Re-exports design/app-icon/export/*.png from the SVG masters. macOS only (uses AppKit via render-icon.swift).
set -euo pipefail
cd "$(dirname "$0")/../design/app-icon"
R=$(mktemp -d)/render
swiftc -O ../../scripts/render-icon.swift -o "$R"
mkdir -p export
for s in 1024 512 256 128 64 48; do "$R" ferry-icon.svg "export/ferry-$s.png" "$s"; done
for s in 40 32 24 20 16; do "$R" ferry-icon-small.svg "export/ferry-$s.png" "$s"; done
for f in glyph/*.svg; do
  n=$(basename "$f" .svg)
  for s in 16 20 24 32; do "$R" "$f" "export/$n-$s.png" "$s"; done
done
for f in glyph/menubar-template*.svg; do "$R" "$f" "export/$(basename "$f" .svg)-36.png" 36; done
echo "exported $(ls export | wc -l | tr -d ' ') files"
