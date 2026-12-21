@echo off
rem PoE2 Assistant - native app (Rust + GPUI). Builds it on first run (needs Rust: https://rustup.rs).
cd /d "%~dp0"
if not exist vendor\pob\src\HeadlessWrapper.lua (
  echo Path of Building is not installed yet - running setup...
  call npm install && call npm run setup
)
if not exist rust\target\release\poe2-helper.exe (
  echo Building the native app, this takes a few minutes the first time...
  pushd rust && cargo build --release && popd
)
start "" "rust\target\release\poe2-helper.exe"
