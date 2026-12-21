#!/usr/bin/env bash
# Release build for macOS: universal Ferry.app -> sign -> .dmg -> notarize -> Sparkle appcast.
# Output: build/release/out/Ferry-<version>.dmg (+ appcast.xml when a Sparkle key is given).
#
# Env (all optional, see docs/RELEASING.md):
#   FERRY_VERSION             e.g. 0.3.0 (default: tag from GITHUB_REF_NAME without "v", else 0.0.0)
#   FERRY_SIGN_IDENTITY       "Developer ID Application: Name (TEAMID)"; unset = ad-hoc
#   FERRY_NOTARY_PROFILE      notarytool keychain profile; unset = no notarization
#   FERRY_SPARKLE_PUBLIC_KEY  EdDSA public key baked into Info.plist (SUPublicEDKey)
#   FERRY_SPARKLE_PRIVATE_KEY EdDSA private key (from generate_keys -x); unset = no appcast
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$PWD

ref=${GITHUB_REF_NAME:-}
version=${FERRY_VERSION:-${ref#v}}
version=${version:-0.0.0}
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z.]+)?$ ]] || { echo "bad version: $version" >&2; exit 1; }
identity=${FERRY_SIGN_IDENTITY:--}
if [[ -n "${FERRY_NOTARY_PROFILE:-}" && "$identity" == - ]]; then
  echo "notarization needs FERRY_SIGN_IDENTITY" >&2; exit 1
fi
# Without the matching public key in Info.plist, generate_appcast writes no signature and the app rejects updates.
if [[ -n "${FERRY_SPARKLE_PRIVATE_KEY:-}" && -z "${FERRY_SPARKLE_PUBLIC_KEY:-}" ]]; then
  echo "FERRY_SPARKLE_PRIVATE_KEY needs FERRY_SPARKLE_PUBLIC_KEY" >&2; exit 1
fi

work=build/release
out=$work/out
rm -rf "$out" "$work/dmg"
mkdir -p "$out"

# Universal Rust core + CLI, then the app (Xcode signs ad-hoc; the real signature is applied below).
scripts/build-apple.sh
(cd apps/macos && xcodegen generate --quiet)
FERRY_SKIP_RUST=1 xcodebuild -project apps/macos/Ferry.xcodeproj -scheme Ferry -configuration Release -skipPackagePluginValidation \
  -derivedDataPath "$work/dd" -destination 'generic/platform=macOS' \
  MARKETING_VERSION="$version" CURRENT_PROJECT_VERSION="$version" \
  SPARKLE_PUBLIC_ED_KEY="${FERRY_SPARKLE_PUBLIC_KEY:-}" build -quiet
app=$work/dd/Build/Products/Release/Ferry.app
for bin in "$app/Contents/MacOS/Ferry" "$app/Contents/Helpers/ferry"; do
  [[ "$(lipo -archs "$bin")" == *arm64* && "$(lipo -archs "$bin")" == *x86_64* ]] || { echo "not universal: $bin" >&2; exit 1; }
done

# Sign inside-out (Sparkle's documented order). Developer ID builds get Hardened Runtime and a secure
# timestamp for notarization. Ad-hoc builds get neither: under Hardened Runtime, library validation
# refuses to load the ad-hoc Sparkle.framework and the app aborts at launch ("Library missing").
opts=(--timestamp=none)
[[ "$identity" != - ]] && opts=(--options runtime --timestamp)
sign() { codesign --force "${opts[@]}" --sign "$identity" "$@"; }
sparkle=$app/Contents/Frameworks/Sparkle.framework
sign "$sparkle/Versions/B/XPCServices/Installer.xpc"
sign --preserve-metadata=entitlements "$sparkle/Versions/B/XPCServices/Downloader.xpc"
sign "$sparkle/Versions/B/Autoupdate"
sign "$sparkle/Versions/B/Updater.app"
sign "$sparkle"
sign "$app/Contents/Helpers/ferry"
sign --preserve-metadata=entitlements "$app"
codesign --verify --deep --strict "$app"
# Launch smoke test: dyld resolves every linked framework under the final signature, then the app is killed.
FERRY_DATA_DIR="$root/$work/smoke-data" "$app/Contents/MacOS/Ferry" & pid=$!
sleep 5
kill -0 "$pid" 2>/dev/null || { echo "Ferry.app exited at launch; check its signature" >&2; exit 1; }
kill "$pid"; wait "$pid" 2>/dev/null || true

dmg=$out/Ferry-$version.dmg
mkdir -p "$work/dmg"
cp -R "$app" "$work/dmg/"
ln -s /Applications "$work/dmg/Applications"
hdiutil create -quiet -volname Ferry -srcfolder "$work/dmg" -fs HFS+ -format UDZO -ov "$dmg"
[[ "$identity" != - ]] && codesign --force --timestamp --sign "$identity" "$dmg"

if [[ -n "${FERRY_NOTARY_PROFILE:-}" ]]; then
  xcrun notarytool submit "$dmg" --keychain-profile "$FERRY_NOTARY_PROFILE" --wait
  xcrun stapler staple "$dmg"
fi

if [[ -n "${FERRY_SPARKLE_PRIVATE_KEY:-}" ]]; then
  gen=$(find "$work/dd/SourcePackages/artifacts" -type f -name generate_appcast -perm -u+x | head -1)
  [[ -n "$gen" ]] || { echo "generate_appcast not found in Sparkle artifacts" >&2; exit 1; }
  repo=${GITHUB_REPOSITORY:-tranvix0910/ferry}
  # The key goes through stdin so it never shows up in argv or on disk.
  printf '%s' "$FERRY_SPARKLE_PRIVATE_KEY" | "$gen" --ed-key-file - \
    --download-url-prefix "https://github.com/$repo/releases/download/v$version/" \
    --link "https://github.com/$repo" "$root/$out"
fi
ls -l "$out"
