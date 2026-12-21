@echo off
rem Starts the PoE2 Assistant and opens it in a compact app window (Chrome/Edge), handy on a second monitor.
cd /d "%~dp0"
if not exist node_modules call npm install
if not exist vendor\pob\src\HeadlessWrapper.lua call npm run setup
if not exist dist\index.html call npm run build
start "" /min cmd /c "node server.mjs"
timeout /t 4 /nobreak >nul
where chrome >nul 2>nul && (start "" chrome --app=http://localhost:5317 --window-size=1100,1000 & goto :eof)
if exist "%ProgramFiles%\Google\Chrome\Application\chrome.exe" (start "" "%ProgramFiles%\Google\Chrome\Application\chrome.exe" --app=http://localhost:5317 --window-size=1100,1000 & goto :eof)
if exist "%ProgramFiles(x86)%\Microsoft\Edge\Application\msedge.exe" (start "" "%ProgramFiles(x86)%\Microsoft\Edge\Application\msedge.exe" --app=http://localhost:5317 --window-size=1100,1000 & goto :eof)
start "" http://localhost:5317
