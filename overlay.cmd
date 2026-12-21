@echo off
rem Starts the in-game overlay (and the assistant server if it isn't running).
rem PoE2 must be set to Windowed Fullscreen / borderless for the overlay to show over the game.
cd /d "%~dp0"
if not exist node_modules call npm install
if not exist vendor\pob\src\HeadlessWrapper.lua call npm run setup
if not exist dist\overlay.html call npm run build
start "" /b npx electron overlay\main.cjs
