// PoE2 Assistant overlay (Electron).
// One transparent, click-through, always-on-top window over the game's screen. It never takes focus from the game.
// Reads nothing from the game itself: item verdicts come from the clipboard (you press Ctrl+C), status from the assistant server.
//   Ctrl+Shift+Space  show / hide the "what I'm lagging" panel
//   Ctrl+Shift+X      dismiss the item verdict
//   Drag a card by its header to move it (positions are remembered; tray menu → Reset overlay positions)
// Run: npm run overlay   (PoE2 must be in Windowed Fullscreen / borderless; overlays can't draw over exclusive fullscreen)
const { app, BrowserWindow, Menu, Tray, globalShortcut, ipcMain, nativeImage, screen, shell } = require('electron');
const path = require('node:path');
const { spawn } = require('node:child_process');
const { iconPng } = require('./icon.cjs');

const ROOT = path.resolve(__dirname, '..');
const PORT = Number(process.env.PORT || 5317);
const BASE = `http://localhost:${PORT}`;
let win = null, tray = null, serverProc = null;

if (!app.requestSingleInstanceLock()) { app.quit(); }

async function serverUp() {
  try { const r = await fetch(BASE + '/api/status'); return r.ok; } catch { return false; }
}
async function ensureServer() {
  if (await serverUp()) return;
  // prefer the system Node; fall back to Electron's built-in Node
  const tryNode = () => spawn('node', ['server.mjs'], { cwd: ROOT, stdio: 'ignore', windowsHide: true, env: { ...process.env, PORT: String(PORT) } });
  try { serverProc = tryNode(); } catch { serverProc = null; }
  if (!serverProc || serverProc.pid == null) {
    serverProc = spawn(process.execPath, ['server.mjs'], { cwd: ROOT, stdio: 'ignore', windowsHide: true, env: { ...process.env, PORT: String(PORT), ELECTRON_RUN_AS_NODE: '1' } });
  }
  for (let i = 0; i < 60; i++) { if (await serverUp()) return; await new Promise((r) => setTimeout(r, 500)); }
  throw new Error('The assistant server did not start.');
}

function displayFor(point) { return screen.getDisplayNearestPoint(point); }

function createWindow() {
  const d = displayFor(screen.getCursorScreenPoint());
  win = new BrowserWindow({
    ...d.bounds, transparent: true, frame: false, resizable: false, movable: false, skipTaskbar: true, focusable: false,
    alwaysOnTop: true, hasShadow: false, show: false, backgroundColor: '#00000000',
    webPreferences: { preload: path.join(__dirname, 'preload.cjs'), backgroundThrottling: false },
  });
  win.setAlwaysOnTop(true, 'screen-saver');
  win.setVisibleOnAllWorkspaces(true, { visibleOnFullScreen: true });
  win.setIgnoreMouseEvents(true, { forward: true });
  win.loadURL(BASE + '/overlay.html');
  if (process.env.OVERLAY_SMOKE) {
    // headless self-check: load the page, report, quit (never shows a window)
    win.webContents.once('did-finish-load', () => setTimeout(async () => {
      const text = await win.webContents.executeJavaScript('document.body.innerText').catch((e) => 'ERR ' + e.message);
      console.log('OVERLAY_SMOKE loaded:', JSON.stringify(text.slice(0, 200)));
      app.quit();
    }, 6000));
    win.webContents.once('did-fail-load', (_e, code, desc) => { console.log('OVERLAY_SMOKE failed:', code, desc); app.quit(); });
    return;
  }
  win.once('ready-to-show', () => win.showInactive());
  win.webContents.setWindowOpenHandler(({ url }) => { shell.openExternal(url); return { action: 'deny' }; });
}

// renderer asks to receive clicks while the mouse is over a card, and to be click-through otherwise
ipcMain.on('overlay:interactive', (_e, on) => { if (win) win.setIgnoreMouseEvents(!on, { forward: true }); });
// cursor position relative to the overlay; follow the game to another monitor if needed
ipcMain.handle('overlay:cursor', () => {
  const p = screen.getCursorScreenPoint();
  const d = displayFor(p);
  const b = win.getBounds();
  if (b.x !== d.bounds.x || b.y !== d.bounds.y || b.width !== d.bounds.width || b.height !== d.bounds.height) win.setBounds(d.bounds);
  const nb = win.getBounds();
  return { x: p.x - nb.x, y: p.y - nb.y, w: nb.width, h: nb.height };
});
ipcMain.on('overlay:open-app', () => shell.openExternal(BASE));

function setupTray() {
  tray = new Tray(nativeImage.createFromBuffer(iconPng(32)));
  tray.setToolTip('PoE2 Assistant overlay');
  tray.setContextMenu(Menu.buildFromTemplate([
    { label: 'Show / hide status panel   (Ctrl+Shift+Space)', click: () => win?.webContents.send('overlay:toggle-hud') },
    { label: 'Open the full assistant', click: () => shell.openExternal(BASE) },
    { label: 'Reset overlay positions', click: () => win?.webContents.send('overlay:reset-positions') },
    { type: 'separator' },
    { label: 'Quit overlay', click: () => app.quit() },
  ]));
}

app.whenReady().then(async () => {
  try { await ensureServer(); } catch (e) { console.error(e.message); }
  createWindow();
  setupTray();
  globalShortcut.register('CommandOrControl+Shift+Space', () => win?.webContents.send('overlay:toggle-hud'));
  globalShortcut.register('CommandOrControl+Shift+X', () => win?.webContents.send('overlay:dismiss'));
});
app.on('second-instance', () => win?.webContents.send('overlay:toggle-hud'));
app.on('window-all-closed', () => app.quit());
app.on('will-quit', () => { globalShortcut.unregisterAll(); if (serverProc) serverProc.kill(); });
