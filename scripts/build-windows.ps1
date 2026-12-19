# Builds the Rust core for Windows x64 + ARM64, regenerates the UniFFI C# bindings,
# and copies ferry_ffi.dll into apps/windows/Ferry.Core/native/<rid>/ (picked up by Ferry.Core.csproj).
# Needs: rustup, MSVC build tools for x64 and ARM64, uniffi-bindgen-cs (see apps/windows/README.md).
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

$targets = @{ 'x86_64-pc-windows-msvc' = 'win-x64'; 'aarch64-pc-windows-msvc' = 'win-arm64' }
# CI sets FERRY_TARGETS to build fewer arches (bindgen always needs x64).
$selected = if ($env:FERRY_TARGETS) { $env:FERRY_TARGETS -split ',' } else { $targets.Keys }
foreach ($target in $selected) {
    rustup target add $target | Out-Null
    cargo build --release --target $target -p ferry-ffi -p ferry-cli
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    $dest = "apps/windows/Ferry.Core/native/$($targets[$target])"
    New-Item -ItemType Directory -Force $dest | Out-Null
    Copy-Item "target/$target/release/ferry_ffi.dll" $dest -Force
}

# Bindings are the same for both arches; generate from the x64 build.
$bindgen = Get-Command uniffi-bindgen-cs -ErrorAction SilentlyContinue
if (-not $bindgen) {
    throw 'uniffi-bindgen-cs not found. Install: cargo install uniffi-bindgen-cs --git https://github.com/NordSecurity/uniffi-bindgen-cs --tag v0.12.1+v0.32.2'
}
$gen = Join-Path ([IO.Path]::GetTempPath()) ([IO.Path]::GetRandomFileName())
try {
    & $bindgen.Source --library target/x86_64-pc-windows-msvc/release/ferry_ffi.dll --crate ferry_ffi --out-dir $gen
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    # Committed bindings: copy only on change so MSBuild does not recompile every build.
    $out = Join-Path (Get-Location) 'apps/windows/Ferry.Core/Generated'
    New-Item -ItemType Directory -Force $out | Out-Null
    foreach ($f in Get-ChildItem $gen -Filter *.cs) {
        $existing = Join-Path $out $f.Name
        if (-not (Test-Path $existing) -or [IO.File]::ReadAllText($existing) -ne [IO.File]::ReadAllText($f.FullName)) {
            Copy-Item $f.FullName $existing -Force
        }
    }
} finally {
    Remove-Item -Recurse -Force $gen -ErrorAction SilentlyContinue
}
Write-Host 'built ferry_ffi.dll (win-x64, win-arm64) and C# bindings'
