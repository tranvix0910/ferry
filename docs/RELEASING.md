# Releasing Ferry

Pushing a `v*` tag runs `.github/workflows/release.yml`:

| Job | Runner | Script | Uploads |
|---|---|---|---|
| macos | macos-26 | `scripts/release/build-macos.sh` | `Ferry-<version>.dmg`, `appcast.xml` |
| windows | windows-latest | `scripts/release/build-windows.ps1` | `Ferry-win-x64-Setup.exe`, `Ferry-win-arm64-Setup.exe`, `*.nupkg`, `releases.win-*.json`, `assets.win-*.json`, `RELEASES-win-*` |
| release | ubuntu-latest | `gh release create --draft` | all of the above, to a **draft** GitHub Release |

Every signing step runs only when its secrets exist. With no secrets you get an ad-hoc signed `.dmg` (Gatekeeper blocks it on other Macs) and unsigned Windows installers (SmartScreen warns). That is fine for testing the pipeline, not for users.

## Cutting a release

1. Pick the version `X.Y.Z` and update `CHANGELOG.md`.
2. Tag and push: `git tag vX.Y.Z && git push origin vX.Y.Z`.
3. Wait for the Release workflow, open the draft release, check the notes and assets.
4. Publish the draft. Sparkle and Velopack only see published (non-draft) releases:
   - Sparkle reads `https://github.com/tranvix0910/ferry/releases/latest/download/appcast.xml`.
   - Velopack's `GithubSource` reads `releases.win-x64.json` / `releases.win-arm64.json` from the latest release.
5. Update winget (below).
6. Update the Homebrew cask in [tranvix0910/homebrew-tap](https://github.com/tranvix0910/homebrew-tap): set `version` and `sha256` (`shasum -a 256 Ferry-X.Y.Z.dmg`) in `Casks/ferry.rb`, then check with `brew install --cask tranvix0910/tap/ferry`.

The version comes from the tag (`v0.3.0` -> `0.3.0`) and is stamped into `CFBundleShortVersionString`, `CFBundleVersion` (Sparkle compares this one) and the Windows assembly / Velopack version.

## Secrets and variables to create

Repository > Settings > Secrets and variables > Actions.

### macOS signing (Apple Developer Program, 99 USD/year)

| Name | Kind | Value |
|---|---|---|
| `MACOS_CERT_P12_BASE64` | secret | Developer ID Application certificate + private key, exported as `.p12`, base64 |
| `MACOS_CERT_PASSWORD` | secret | password of that `.p12` |
| `MACOS_SIGN_IDENTITY` | secret | e.g. `Developer ID Application: Your Name (TEAMID1234)` |

Steps:

1. developer.apple.com > Certificates > `+` > **Developer ID Application**. Create the CSR in Keychain Access (Certificate Assistant > Request a Certificate From a Certificate Authority), upload it, download and double-click the `.cer`.
2. Keychain Access > My Certificates > right-click the Developer ID Application cert > Export > `.p12` with a strong password.
3. `base64 -i DeveloperID.p12 | pbcopy`, paste into `MACOS_CERT_P12_BASE64`. Delete the `.p12` file afterwards.
4. `security find-identity -v -p codesigning` prints the exact identity string for `MACOS_SIGN_IDENTITY`.

### macOS notarization

| Name | Kind | Value |
|---|---|---|
| `APPLE_ID` | secret | Apple ID email of the developer account |
| `APPLE_TEAM_ID` | secret | 10-character Team ID (developer.apple.com > Membership) |
| `APPLE_APP_PASSWORD` | secret | app-specific password from account.apple.com > Sign-In and Security > App-Specific Passwords |

CI stores these as a `notarytool` keychain profile (`ferry-notary`) and the script runs `notarytool submit --wait` then `stapler staple` on the `.dmg`. Notarization needs the Developer ID secrets too.

Locally: `xcrun notarytool store-credentials ferry-notary --apple-id ... --team-id ... --password ...` once, then `FERRY_NOTARY_PROFILE=ferry-notary`.

### Sparkle update key (EdDSA)

| Name | Kind | Value |
|---|---|---|
| `SPARKLE_PRIVATE_KEY` | secret | private key from `generate_keys -x` |
| `SPARKLE_PUBLIC_KEY` | **variable** | public key printed by `generate_keys` |

Steps (once, on your Mac):

1. Build the app once so SwiftPM fetches Sparkle, then find the tool: `find build/release/dd/SourcePackages/artifacts -name generate_keys` (or download the Sparkle 2.11.0 release from GitHub and use `bin/generate_keys`).
2. `./generate_keys` creates the key pair in your login keychain and prints the public key. Put that in the `SPARKLE_PUBLIC_KEY` variable.
3. `./generate_keys -x sparkle_private.key`, paste the file content into `SPARKLE_PRIVATE_KEY`, then delete the file. Keep the keychain copy as your backup: losing the key means existing installs can never update again.

The public key is baked into Info.plist as `SUPublicEDKey` at build time (build setting `SPARKLE_PUBLIC_ED_KEY`, see `apps/macos/Info.plist`). Builds without it (Debug, CI) leave the updater off and grey out **Check for Updates…**. Without `SPARKLE_PRIVATE_KEY` the job skips `appcast.xml`, so released apps would not see the update.

### Windows signing (pick one)

Azure Trusted Signing (recommended; about 10 USD/month, needs identity validation):

| Name | Kind | Value |
|---|---|---|
| `AZURE_TENANT_ID` | secret | Entra tenant ID |
| `AZURE_CLIENT_ID` | secret | app registration (service principal) client ID |
| `AZURE_CLIENT_SECRET` | secret | its client secret |
| `TRUSTED_SIGNING_ENDPOINT` | variable | e.g. `https://weu.codesigning.azure.net/` |
| `TRUSTED_SIGNING_ACCOUNT` | variable | Trusted Signing account name |
| `TRUSTED_SIGNING_PROFILE` | variable | certificate profile name (Public Trust) |

Steps: create a Trusted Signing account and a Public Trust certificate profile in the Azure portal; create an app registration with a client secret; give it the **Trusted Signing Certificate Profile Signer** role on the account. `vpk pack --azureTrustedSignFile` then signs Ferry.exe, ferry.exe, ferry_ffi.dll, Setup.exe and Update.exe.

PFX certificate (OV or EV code signing certificate you already have):

| Name | Kind | Value |
|---|---|---|
| `WINDOWS_PFX_BASE64` | secret | `.pfx` base64 (`[Convert]::ToBase64String([IO.File]::ReadAllBytes('cert.pfx'))`) |
| `WINDOWS_PFX_PASSWORD` | secret | its password |

When both are set, Trusted Signing wins. Hardware-token EV certificates cannot be used from CI.

## Local builds

macOS (needs Xcode 26, xcodegen, rustup):

```sh
FERRY_VERSION=0.3.0 scripts/release/build-macos.sh   # ad-hoc, no notarization, no appcast
# signed + notarized + appcast:
FERRY_SIGN_IDENTITY="Developer ID Application: ..." FERRY_NOTARY_PROFILE=ferry-notary \
FERRY_SPARKLE_PUBLIC_KEY=... FERRY_SPARKLE_PRIVATE_KEY="$(cat sparkle_private.key)" \
FERRY_VERSION=0.3.0 scripts/release/build-macos.sh
```

Output in `build/release/out/`. Check: `hdiutil attach build/release/out/Ferry-0.3.0.dmg`, `codesign --verify --deep --strict /Volumes/Ferry/Ferry.app`, and for notarized builds `spctl -a -vv /Volumes/Ferry/Ferry.app`.

Windows (needs the tools in apps/windows/README.md, .NET 8 and .NET 10 SDKs):

```powershell
$env:FERRY_VERSION = '0.3.0'
pwsh scripts/release/build-windows.ps1      # add $env:FERRY_ARCHES = 'x64' for one arch
```

## Updates

- macOS: Sparkle 2 checks the appcast daily (after asking the user on second launch) and from **Ferry > Check for Updates…** in the main window menu.
- Windows: `Program.Main` runs `VelopackApp.Build().Run()` before WinUI starts (install/update hooks, applies a downloaded update), then checks the latest GitHub release in the background and downloads it; it applies on the next start. Each arch is its own Velopack channel (`win-x64`, `win-arm64`).

## winget

After the release is published, fill `scripts/release/winget/*.yaml`:

```powershell
$v = '0.3.0'
$x64 = (Get-FileHash Ferry-win-x64-Setup.exe).Hash
$arm = (Get-FileHash Ferry-win-arm64-Setup.exe).Hash
New-Item -ItemType Directory out | Out-Null
Get-ChildItem scripts/release/winget/*.yaml | ForEach-Object {
  (Get-Content $_) -replace '{{VERSION}}', $v -replace '{{SHA256_X64}}', $x64 -replace '{{SHA256_ARM64}}', $arm |
    Set-Content "out/$($_.Name)"
}
winget validate out
```

Submit with `wingetcreate submit out` (or a PR to microsoft/winget-pkgs under `manifests/t/tranvix0910/Ferry/<version>/`). Unsigned installers are usually rejected, so sign first.
