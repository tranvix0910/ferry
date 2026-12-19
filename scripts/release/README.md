# Release scripts

- `build-macos.sh`: universal Ferry.app, Developer ID or ad-hoc signing, notarization, `.dmg`, Sparkle appcast.
- `build-windows.ps1`: x64 + ARM64 publish, signing (Azure Trusted Signing or PFX), Velopack packages.
- `winget/`: winget manifest template.

Run by `.github/workflows/release.yml` on a `v*` tag. Secrets and steps: docs/RELEASING.md.
