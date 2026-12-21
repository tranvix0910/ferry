#!/bin/sh
# Builds the static lib, links it with the generated Swift bindings and runs main.swift.
set -eu
root="$(cd "$(dirname "$0")/../.." && pwd)"
gen="$root/apps/macos/Ferry/Core/Generated"
out="$root/target/ffi-swift"
# Reuse the universal release lib from scripts/build-apple.sh when present (CI); a second
# cold debug build of the AWS SDK otherwise doubles the job time.
lib="$root/target/universal/release/libferry_ffi.a"
if [ ! -f "$lib" ]; then
  cargo build -p ferry-ffi --lib --manifest-path "$root/Cargo.toml"
  lib="$root/target/debug/libferry_ffi.a"
fi
mkdir -p "$out"
swiftc -o "$out/ffi-swift" \
  -Xcc -fmodule-map-file="$gen/ferry_ffiFFI.modulemap" -I "$gen" \
  "$gen/ferry_ffi.swift" "$root/tests/ffi-swift/main.swift" \
  "$lib"
# Never touch the real ~/Library/Application Support/Ferry/ferry.db.
tmp="$(mktemp -d)"
FERRY_DATA_DIR="$tmp" AWS_CONFIG_FILE="$tmp/aws-config" AWS_SHARED_CREDENTIALS_FILE="$tmp/aws-credentials" "$out/ffi-swift"
