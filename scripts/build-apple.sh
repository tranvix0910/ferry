#!/usr/bin/env bash
# Builds the Rust core for macOS: both arches -> lipo -> UniFFI Swift bindings -> FerryCore.xcframework,
# plus a universal `ferry` CLI at target/universal/release/ferry (copied into Contents/Helpers by Xcode).
set -euo pipefail
# CI builds the core in its own step, then sets this so the Xcode phase does not rebuild it.
if [[ "${FERRY_SKIP_RUST:-}" == 1 ]]; then exit 0; fi
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
# Xcode exports these for the app target; they must not leak into cargo's builds.
unset SDKROOT ARCHS PLATFORM_NAME
# C deps (bundled sqlite, aws-lc) need the macOS SDK headers; Xcode's toolchain clang has no default SDK.
SDKROOT="$(xcrun --sdk macosx --show-sdk-path)"
export SDKROOT
export MACOSX_DEPLOYMENT_TARGET=26.0

targets=(aarch64-apple-darwin x86_64-apple-darwin)
# CI sets FERRY_HOST_ONLY=1: one arch halves a ~30 min cold build. Release builds stay universal.
if [[ "${FERRY_HOST_ONLY:-}" == 1 ]]; then targets=("$(uname -m | sed 's/arm64/aarch64/')-apple-darwin"); fi
for target in "${targets[@]}"; do
  rustup target add "$target" >/dev/null
  cargo build --release --target "$target" -p ferry-ffi -p ferry-cli
done

uni=target/universal/release
mkdir -p "$uni"
libs=() bins=()
for target in "${targets[@]}"; do
  libs+=("target/$target/release/libferry_ffi.a") bins+=("target/$target/release/ferry")
done
lipo -create -output "$uni/libferry_ffi.a" "${libs[@]}"
lipo -create -output "$uni/ferry" "${bins[@]}"

host_lib="target/$(uname -m | sed 's/arm64/aarch64/')-apple-darwin/release/libferry_ffi.dylib"
gen=$(mktemp -d)
trap 'rm -rf "$gen"' EXIT
cargo run --quiet -p ferry-ffi --features bindgen --bin uniffi-bindgen -- \
  generate --library "$host_lib" --language swift --out-dir "$gen"

# Committed bindings: copy only on change so Xcode does not recompile every build.
out=apps/macos/Ferry/Core/Generated
mkdir -p "$out"
for f in ferry_ffi.swift ferry_ffiFFI.h ferry_ffiFFI.modulemap; do
  cmp -s "$gen/$f" "$out/$f" || cp "$gen/$f" "$out/$f"
done

headers="$gen/headers"
mkdir -p "$headers"
cp "$gen/ferry_ffiFFI.h" "$headers/"
cp "$gen/ferry_ffiFFI.modulemap" "$headers/module.modulemap"
xcf=apps/macos/Frameworks/FerryCore.xcframework
rm -rf "$xcf"
xcodebuild -create-xcframework -library "$uni/libferry_ffi.a" -headers "$headers" -output "$xcf" >/dev/null
echo "built $xcf and $uni/ferry"
