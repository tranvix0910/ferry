# Release build for Windows: Rust core + publish Ferry.App (x64, ARM64) -> sign -> Velopack package per arch.
# Output: build/release/out (Ferry-win-<arch>-Setup.exe, *.nupkg, releases.win-<arch>.json, ...).
#
# Env (all optional, see docs/RELEASING.md):
#   FERRY_VERSION        e.g. 0.3.0 (default: GITHUB_REF_NAME without "v", else 0.0.0)
#   FERRY_ARCHES         comma list, default "x64,ARM64"
#   Azure Trusted Signing: AZURE_TENANT_ID, AZURE_CLIENT_ID, AZURE_CLIENT_SECRET (read by the signing dlib),
#                          FERRY_TS_ENDPOINT, FERRY_TS_ACCOUNT, FERRY_TS_PROFILE
#   PFX:                 FERRY_PFX_BASE64, FERRY_PFX_PASSWORD
#   GITHUB_TOKEN         lets vpk fetch the previous release for delta packages
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '../..')
$root = (Get-Location).Path

$version = if ($env:FERRY_VERSION) { $env:FERRY_VERSION } elseif ($env:GITHUB_REF_NAME) { $env:GITHUB_REF_NAME -replace '^v', '' } else { '0.0.0' }
if ($version -notmatch '^\d+\.\d+\.\d+([.-][0-9A-Za-z.]+)?$') { throw "bad version: $version" }
$arches = if ($env:FERRY_ARCHES) { $env:FERRY_ARCHES -split ',' } else { @('x64', 'ARM64') }
$rust = @{ 'x64' = 'x86_64-pc-windows-msvc'; 'ARM64' = 'aarch64-pc-windows-msvc' }
$rid = @{ 'x64' = 'win-x64'; 'ARM64' = 'win-arm64' }

$work = Join-Path $root 'build/release'
$out = Join-Path $work 'out'
Remove-Item -Recurse -Force $out -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $out | Out-Null

# vpk signs every binary in the package plus Setup.exe/Update.exe, through signtool.
$sign = @()
$pfx = $null
if ($env:FERRY_TS_ENDPOINT) {
    $meta = Join-Path $work 'trusted-signing.json'
    @{ Endpoint = $env:FERRY_TS_ENDPOINT; CodeSigningAccountName = $env:FERRY_TS_ACCOUNT; CertificateProfileName = $env:FERRY_TS_PROFILE } |
        ConvertTo-Json | Set-Content -Encoding utf8 $meta
    $sign = @('--azureTrustedSignFile', $meta)
    Write-Host 'signing: Azure Trusted Signing'
} elseif ($env:FERRY_PFX_BASE64) {
    $pfx = Join-Path ([IO.Path]::GetTempPath()) ([IO.Path]::GetRandomFileName() + '.pfx')
    [IO.File]::WriteAllBytes($pfx, [Convert]::FromBase64String($env:FERRY_PFX_BASE64))
    # shortcut: the PFX password ends up in signtool's argv on the build machine; use Trusted Signing to avoid it.
    $sign = @('--signParams', "/fd sha256 /td sha256 /tr http://timestamp.digicert.com /f `"$pfx`" /p `"$env:FERRY_PFX_PASSWORD`"")
    Write-Host 'signing: PFX certificate'
} else {
    Write-Host 'signing: none (unsigned build)'
}

try {
    # Bindgen always reads the x64 build.
    $env:FERRY_TARGETS = @(@($arches | ForEach-Object { $rust[$_] }) + $rust['x64'] | Select-Object -Unique) -join ','
    & (Join-Path $root 'scripts/build-windows.ps1')
    if ($LASTEXITCODE) { exit $LASTEXITCODE }

    dotnet tool update -g vpk --version 1.2.161 | Out-Null
    foreach ($arch in $arches) {
        $r = $rid[$arch]
        $publish = Join-Path $work "publish/$r"
        Remove-Item -Recurse -Force $publish -ErrorAction SilentlyContinue
        dotnet publish apps/windows/Ferry.App/Ferry.App.csproj -c Release "-p:Platform=$arch" -r $r --self-contained `
            "-p:Version=$version" -p:SkipRustBuild=true -o $publish
        if ($LASTEXITCODE) { exit $LASTEXITCODE }
        # Without these the installed app exits before its first window (v0.3.0 shipped that way).
        if (-not (Test-Path (Join-Path $publish 'resources.pri'))) { throw "resources.pri missing from $publish" }
        if (-not (Get-ChildItem $publish -Recurse -Filter *.xbf)) { throw "no compiled XAML (.xbf) in $publish" }
        # The app finds the CLI next to Ferry.exe (ferry-ffi ferry_cli()).
        Copy-Item "target/$($rust[$arch])/release/ferry.exe" $publish -Force

        $channel = $r
        if ($env:GITHUB_TOKEN) {
            # Previous release for delta packages; none yet on the first release.
            vpk download github --repoUrl "https://github.com/$($env:GITHUB_REPOSITORY ?? 'tranvix0910/ferry')" `
                --token $env:GITHUB_TOKEN --channel $channel -o $out
            if ($LASTEXITCODE) { Write-Host 'no previous release; full package only' }
        }
        vpk pack --packId Ferry --packTitle Ferry --packAuthors 'Ferry contributors' --packVersion $version `
            --packDir $publish --mainExe Ferry.exe --channel $channel --runtime $r --outputDir $out @sign
        if ($LASTEXITCODE) { exit $LASTEXITCODE }
    }
    # Drop the previous full packages fetched for deltas so only this version's files get uploaded.
    Get-ChildItem $out -Filter *.nupkg | Where-Object Name -NotLike "*-$version-*" | Remove-Item -Force
} finally {
    if ($pfx) { Remove-Item -Force $pfx -ErrorAction SilentlyContinue }
}
Get-ChildItem $out
