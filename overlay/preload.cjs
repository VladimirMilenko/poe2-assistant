// Minimal bridge for the overlay page (no Node access in the page).
const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('overlay', {
  setInteractive: (on) => ipcRenderer.send('overlay:interactive', !!on),
  cursor: () => ipcRenderer.invoke('overlay:cursor'),
  openApp: () => ipcRenderer.send('overlay:open-app'),
  onToggleHud: (cb) => { const h = () => cb(); ipcRenderer.on('overlay:toggle-hud', h); return () => ipcRenderer.removeListener('overlay:toggle-hud', h); },
  onDismiss: (cb) => { const h = () => cb(); ipcRenderer.on('overlay:dismiss', h); return () => ipcRenderer.removeListener('overlay:dismiss', h); },
  onResetPositions: (cb) => { const h = () => cb(); ipcRenderer.on('overlay:reset-positions', h); return () => ipcRenderer.removeListener('overlay:reset-positions', h); },
});
