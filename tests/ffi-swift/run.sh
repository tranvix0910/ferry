#!/bin/sh
# Builds the static lib, links it with the generated Swift bindings and runs main.swift.
set -eu
root="$(cd "$(dirname "$0")/../.." && pwd)"
gen="$root/apps/macos/Ferry/Core/Generated"
out="$root/target/ffi-swift"
cargo build -p ferry-ffi --lib --manifest-path "$root/Cargo.toml"
mkdir -p "$out"
swiftc -o "$out/ffi-swift" \
  -Xcc -fmodule-map-file="$gen/ferry_ffiFFI.modulemap" -I "$gen" \
  "$gen/ferry_ffi.swift" "$root/tests/ffi-swift/main.swift" \
  "$root/target/debug/libferry_ffi.a"
"$out/ffi-swift"
