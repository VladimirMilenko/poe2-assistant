@echo off
rem PoE2 Assistant (Rust + GPUI). Builds it on first run (needs Rust: https://rustup.rs).
rem On first start the app downloads Path of Building by itself (needs git).
cd /d "%~dp0"
if not exist rust\target\release\poe2-helper.exe (
  echo Building the app, this takes a few minutes the first time...
  pushd rust && cargo build --release && popd
)
start "" "rust\target\release\poe2-helper.exe"
