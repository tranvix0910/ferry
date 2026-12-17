#!/usr/bin/env bash
# Builds the Rust core for macOS. M0 adds: lipo, UniFFI Swift bindings, xcframework.
set -euo pipefail
cd "$(dirname "$0")/.."
for target in aarch64-apple-darwin x86_64-apple-darwin; do
  rustup target add "$target" >/dev/null
  cargo build --release --target "$target" -p ferry-ffi -p ferry-cli
done
