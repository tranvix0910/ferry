# Builds the Rust core for Windows. M0 adds: uniffi-bindgen-cs C# bindings.
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
foreach ($target in 'x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc') {
    rustup target add $target | Out-Null
    cargo build --release --target $target -p ferry-ffi -p ferry-cli
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
