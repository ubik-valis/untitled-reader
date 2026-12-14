# Builds Microsoft Store packages (MSIX, one per architecture, plus a bundle) from the published
# app folders (dotnet publish output in out\win-x64 and out\win-arm64). Windows PowerShell or pwsh.
#   packaging\windows\build-msix.ps1 -Version 0.1.3 -Out dist
# The packages are NOT signed: the Store signs them when they're submitted. For a local test,
# sign with a test certificate whose subject equals -Publisher (see the CI step "MSIX test install").
# Identity values come from Partner Center > the app > Product identity; until the app is
# reserved there, the placeholders below are used (fine for testing, not for submitting).
param(
  [Parameter(Mandatory)][string]$Version,
  [string]$Out = "dist",
  [string]$Name = "UntitledReader.Placeholder",
  [string]$Publisher = "CN=Untitled Reader Placeholder",
  [string]$PublisherDisplay = "Untitled Reader contributors",
  [string]$Display = "Untitled Reader",
  [string]$Icon = "design\rendered\icon-light-512.png"
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$kit = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" | Sort-Object FullName -Descending | Select-Object -First 1
if (-not $kit) { throw "makeappx.exe not found (Windows SDK)" }
$makeappx = $kit.FullName
# Store versions have four parts and the last must be 0.
$v = ($Version -replace '[^0-9.].*$', '').Split('.') + @('0', '0', '0')
$msixVersion = "$($v[0]).$($v[1]).$($v[2]).0"
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$work = Join-Path $env:TEMP "msix-$([guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory -Force "$work\bundle" | Out-Null

function Logo($src, $dst, $w, $h) {
  $img = [System.Drawing.Image]::FromFile((Resolve-Path $src).Path)
  $bmp = New-Object System.Drawing.Bitmap $w, $h
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.InterpolationMode = 'HighQualityBicubic'; $g.Clear([System.Drawing.Color]::Transparent)
  $s = [Math]::Min($w, $h)
  $g.DrawImage($img, [int](($w - $s) / 2), [int](($h - $s) / 2), $s, $s)
  $bmp.Save($dst, [System.Drawing.Imaging.ImageFormat]::Png)
  $g.Dispose(); $bmp.Dispose(); $img.Dispose()
}

foreach ($arch in @('x64', 'arm64')) {
  $src = "out\win-$arch"
  if (-not (Test-Path "$src\UntitledReader.exe")) { Write-Host "skipped $arch (no $src)"; continue }
  $dir = "$work\$arch"
  Copy-Item -Recurse $src $dir
  New-Item -ItemType Directory -Force "$dir\Assets" | Out-Null
  Logo $Icon "$dir\Assets\StoreLogo.png" 50 50
  Logo $Icon "$dir\Assets\Square44x44Logo.png" 44 44
  Logo $Icon "$dir\Assets\Square150x150Logo.png" 150 150
  Logo $Icon "$dir\Assets\Wide310x150Logo.png" 310 150
  $esc = { param($s) [System.Security.SecurityElement]::Escape($s) }
  (Get-Content -Raw "packaging\windows\msix\AppxManifest.xml") `
    -replace '\{\{NAME\}\}', (& $esc $Name) -replace '\{\{PUBLISHER\}\}', (& $esc $Publisher) `
    -replace '\{\{PUBLISHER_DISPLAY\}\}', (& $esc $PublisherDisplay) -replace '\{\{DISPLAY\}\}', (& $esc $Display) `
    -replace '\{\{VERSION\}\}', $msixVersion -replace '\{\{ARCH\}\}', $arch |
    Set-Content -Encoding UTF8 "$dir\AppxManifest.xml"
  $pkg = "$work\bundle\UntitledReader-windows-$arch.msix"
  & $makeappx pack /o /d $dir /p $pkg | Out-Host
  if ($LASTEXITCODE -ne 0) { throw "makeappx pack failed for $arch" }
  Copy-Item $pkg "$Out\UntitledReader-$Version-windows-$arch-store.msix"
}
& $makeappx bundle /o /bv $msixVersion /d "$work\bundle" /p "$Out\UntitledReader-$Version-windows-store.msixbundle" | Out-Host
if ($LASTEXITCODE -ne 0) { throw "makeappx bundle failed" }
Remove-Item -Recurse -Force $work
Get-ChildItem $Out -Filter *.msix* | ForEach-Object { Write-Host "$($_.Name) $([int]($_.Length / 1MB)) MB" }
