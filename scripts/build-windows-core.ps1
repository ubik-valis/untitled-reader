# Builds the Rust core for Windows (x64 and ARM64) next to the Windows app project.
# Needs: rustup target add x86_64-pc-windows-msvc aarch64-pc-windows-msvc
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..\core")
$targets = @{ "x64" = "x86_64-pc-windows-msvc"; "ARM64" = "aarch64-pc-windows-msvc" }
foreach ($platform in $targets.Keys) {
    $target = $targets[$platform]
    cargo build --release --lib --target $target
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed for $target" }
    $out = "..\windows\Reader\native\$platform"
    New-Item -ItemType Directory -Force -Path $out | Out-Null
    Copy-Item "target\$target\release\reader_core.dll" $out -Force
}
Write-Host "Built windows\Reader\native"
