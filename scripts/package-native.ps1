# Builds the native app and packs a portable folder + zip:  dist-native\PoE2 Assistant\  (exe, item data, readme)
# On first start the exe downloads Path of Building by itself (needs git), so the package stays small.
# Usage: powershell -ExecutionPolicy Bypass -File scripts\package-native.ps1
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$cargo = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
if (-not (Test-Path $cargo)) { $cargo = "cargo" }

Push-Location (Join-Path $root "rust")
& $cargo build --release
if ($LASTEXITCODE -ne 0) { Pop-Location; throw "cargo build failed" }
Pop-Location

$out = Join-Path $root "dist-native\PoE2 Assistant"
if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Force (Join-Path $out "data") | Out-Null
Copy-Item (Join-Path $root "rust\target\release\poe2-helper.exe") (Join-Path $out "PoE2 Assistant.exe")
# version.txt: the app's self-update compares it (folder update source)
$ver = (Select-String -Path (Join-Path $root "rust\Cargo.toml") -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
[System.IO.File]::WriteAllText((Join-Path $out "version.txt"), $ver)
$data = Join-Path $root "data\gamedata.json"
if (Test-Path $data) { Copy-Item $data (Join-Path $out "data\gamedata.json") }
else { Set-Content -Encoding utf8 (Join-Path $out "data\README.txt") "Item data is built from Path of Building on first start." }
@"
PoE2 Assistant (native)

1. Start "PoE2 Assistant.exe". The first start downloads Path of Building's calculation engine
   (needs git: https://git-scm.com) into a "vendor" folder here - that takes a minute.
2. Setup tab: load your build (.build file or PoB code / link) and connect your PoE account.
3. Play. Ctrl+C on an item checks it; Ctrl+Shift+Space shows/hides the overlay.

Your settings stay in this folder (config.local.json, .cache). Logs: .cache\poe2-helper.log
"@ | Set-Content -Encoding utf8 (Join-Path $out "README.txt")

$zip = Join-Path $root "dist-native\PoE2-Assistant.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $out -DestinationPath $zip
Write-Host "Packed: $zip"
