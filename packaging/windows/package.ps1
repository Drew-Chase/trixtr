# Makes Trixtr's downloads for Windows in dist\ from a finished release build:
# the portable .zip, setup.exe (needs NSIS) and setup.msi (needs WiX 5).
#   powershell -File packaging\windows\package.ps1 [-SkipMsi] [-Program path]
param([switch]$SkipMsi, [string]$Program = "target\release\trixtr.exe")
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..\..")

$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
$numeric = $version.Split("-")[0]
$name = "trixtr-v$version-windows-x86_64"
$dist = Join-Path $PWD "dist"
$source = Join-Path $PWD "target\package\windows"
$icon = Join-Path $PWD "packaging\icons\icon.ico"

Remove-Item $source -Recurse -Force -ErrorAction SilentlyContinue
New-Item $source, $dist -ItemType Directory -Force | Out-Null
Copy-Item $Program (Join-Path $source "trixtr.exe")
Copy-Item LICENSE (Join-Path $source "LICENSE.txt")

# The C++ runtime the ONNX Runtime needs, which a fresh Windows doesn't have
$runtime = Get-Item "$env:ProgramFiles\Microsoft Visual Studio\*\*\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT", "${env:ProgramFiles(x86)}\Microsoft Visual Studio\*\*\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT" -ErrorAction SilentlyContinue |
    Sort-Object { [version]$_.Parent.Parent.Name } | Select-Object -Last 1
if (-not $runtime) { throw "The Visual C++ runtime wasn't found. Install it with the Visual Studio Build Tools." }
foreach ($dll in "msvcp140.dll", "msvcp140_1.dll", "vcruntime140.dll", "vcruntime140_1.dll") {
    Copy-Item (Join-Path $runtime.FullName $dll) $source
}

$answer = & (Join-Path $source "trixtr.exe") --version
if ($answer -ne "trixtr $version") { throw "The program says it is '$answer' instead of $version" }

Compress-Archive (Join-Path $source "*") (Join-Path $dist "$name-portable.zip") -Force

$makensis = (Get-Command makensis -ErrorAction SilentlyContinue).Source
if (-not $makensis) { $makensis = "${env:ProgramFiles(x86)}\NSIS\makensis.exe" }
& $makensis /V2 /WX "/DAPP_VERSION=$version" "/DAPP_VERSION_NUMERIC=$numeric" "/DSOURCE_DIR=$source" "/DICON=$icon" "/DOUT_FILE=$dist\$name-setup.exe" packaging\windows\installer.nsi
if ($LASTEXITCODE -ne 0) { throw "makensis failed" }

if (-not $SkipMsi) {
    wix build packaging\windows\installer.wxs -arch x64 -d "Version=$numeric" -d "SourceDir=$source" -d "Icon=$icon" -pdbtype none -o "$dist\$name-setup.msi"
    if ($LASTEXITCODE -ne 0) { throw "wix failed" }
}
Get-ChildItem $dist | Format-Table Name, Length
