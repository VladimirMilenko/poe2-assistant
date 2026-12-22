# Builds the native app and packs a portable folder + zip:  dist-native\PoE2 Assistant\  (exe, item data, readme)
# On first start the exe downloads Path of Building by itself, so the package stays small.
# Usage: powershell -ExecutionPolicy Bypass -File scripts\package-native.ps1 [-NoBuild]
#   -NoBuild: pack rust\target\release\poe2-helper.exe as it is (the build server may have signed it)
param([switch]$NoBuild)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$cargo = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
if (-not (Test-Path $cargo)) { $cargo = "cargo" }

if (-not $NoBuild) {
  Push-Location (Join-Path $root "rust")
  & $cargo build --release
  if ($LASTEXITCODE -ne 0) { Pop-Location; throw "cargo build failed" }
  Pop-Location
}

$out = Join-Path $root "dist-native\PoE2 Assistant"
# Never delete the folder: a copy in use keeps its state (.cache), login (config.local.json) and Path of Building (vendor) there.
New-Item -ItemType Directory -Force (Join-Path $out "data") | Out-Null
$exe = Join-Path $out "PoE2 Assistant.exe"
if (Test-Path $exe) {
  # a running exe can't be overwritten but can be renamed; the new one is used from the next start
  $old = Join-Path $out "PoE2 Assistant.old.exe"
  if (Test-Path $old) { Remove-Item -Force $old -ErrorAction SilentlyContinue }
  Move-Item -Force $exe $old
}
Copy-Item (Join-Path $root "rust\target\release\poe2-helper.exe") $exe
# version.txt: the app's self-update compares it (folder update source)
$ver = (Select-String -Path (Join-Path $root "rust\Cargo.toml") -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
[System.IO.File]::WriteAllText((Join-Path $out "version.txt"), $ver)
$data = Join-Path $root "data\gamedata.json"
if (Test-Path $data) { Copy-Item $data (Join-Path $out "data\gamedata.json") }
else { Set-Content -Encoding utf8 (Join-Path $out "data\README.txt") "Item data is built from Path of Building on first start." }
@"
PoE2 Assistant (native)

1. Start "PoE2 Assistant.exe". The first start downloads Path of Building's calculation engine
   (about 30 MB) into a "vendor" folder here - that takes a minute.
2. Setup tab: load your build (.build file or PoB code / link) and connect your PoE account.
3. Play. Ctrl+C on an item checks it; Ctrl+Shift+Space shows/hides the overlay.

Your settings stay in this folder (config.local.json, .cache). Logs: .cache\poe2-helper.log
"@ | Set-Content -Encoding utf8 (Join-Path $out "README.txt")

$zip = Join-Path $root "dist-native\PoE2-Assistant.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
# zip only the app files - never the state, login or downloaded engine sitting next to them
$stage = Join-Path $env:TEMP ("poe2-pack-" + [guid]::NewGuid())
$sdir = Join-Path $stage "PoE2 Assistant"
New-Item -ItemType Directory -Force (Join-Path $sdir "data") | Out-Null
Copy-Item $exe, (Join-Path $out "README.txt"), (Join-Path $out "version.txt") $sdir
Copy-Item (Join-Path $root "LICENSE") (Join-Path $sdir "LICENSE.txt")
Copy-Item (Join-Path $root "THIRD-PARTY-NOTICES.md") $sdir
Get-ChildItem (Join-Path $out "data") -File | Where-Object { $_.Name -in @("gamedata.json", "README.txt") } | Copy-Item -Destination (Join-Path $sdir "data")
Compress-Archive -Path $sdir -DestinationPath $zip
Remove-Item -Recurse -Force $stage
Write-Host "Packed: $zip"
