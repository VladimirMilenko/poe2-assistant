// Follows PoE2's logs/Client.txt (local, read-only) for level-ups and zone changes.
import fs from 'node:fs';
import path from 'node:path';
import { execFile } from 'node:child_process';
import { EventEmitter } from 'node:events';

const GAME_DIR = 'Path of Exile 2';
const logIn = (dir) => path.join(dir, 'logs', 'Client.txt');

/** Steam library folders from a Steam install (old and new libraryfolders.vdf locations). */
function steamLibraries(steamDir) {
  const libs = [steamDir];
  for (const f of [path.join(steamDir, 'steamapps', 'libraryfolders.vdf'), path.join(steamDir, 'config', 'libraryfolders.vdf')]) {
    try { for (const m of fs.readFileSync(f, 'utf8').matchAll(/"path"\s+"([^"]+)"/g)) libs.push(m[1].replace(/\\\\/g, '\\')); } catch { /* not there */ }
  }
  return libs;
}

/** Fast checks of the usual places (no external commands). */
function quickCandidates() {
  const dirs = [];
  const pf86 = process.env['ProgramFiles(x86)'] || 'C:\\Program Files (x86)', pf = process.env.ProgramFiles || 'C:\\Program Files';
  dirs.push(path.join(pf86, 'Grinding Gear Games', GAME_DIR), path.join(pf, 'Grinding Gear Games', GAME_DIR));
  for (const sd of [path.join(pf86, 'Steam'), path.join(pf, 'Steam')]) for (const lib of steamLibraries(sd)) dirs.push(path.join(lib, 'steamapps', 'common', GAME_DIR));
  if (process.platform === 'win32') {
    for (const d of 'CDEFGHIJKLMNOPQRSTUVWXYZ') {
      const root = `${d}:\\`;
      if (!fs.existsSync(root)) continue;
      for (const sub of ['SteamLibrary\\steamapps\\common', 'Steam\\steamapps\\common', 'Program Files (x86)\\Steam\\steamapps\\common', 'Program Files\\Steam\\steamapps\\common',
        'Games\\SteamLibrary\\steamapps\\common', 'Games', 'Program Files (x86)\\Grinding Gear Games', 'Program Files\\Grinding Gear Games', 'Grinding Gear Games', '']) {
        dirs.push(path.join(root, sub, GAME_DIR));
      }
    }
  } else {
    const home = process.env.HOME || '';
    dirs.push(path.join(home, '.steam/steam/steamapps/common', GAME_DIR), path.join(home, '.local/share/Steam/steamapps/common', GAME_DIR), path.join(home, 'Library/Application Support/Steam/steamapps/common', GAME_DIR));
  }
  return dirs;
}

/** Windows: where the game is installed according to the registry, and where it's running from right now. */
function systemCandidates() {
  if (process.platform !== 'win32') return Promise.resolve([]);
  const ps = [
    "$ErrorActionPreference='SilentlyContinue'",
    "foreach($k in 'HKLM:\\SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*','HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*','HKCU:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*'){ Get-ItemProperty $k | Where-Object { $_.DisplayName -like '*Path of Exile 2*' } | ForEach-Object { if($_.InstallLocation){ 'DIR|' + $_.InstallLocation } } }",
    "$s=(Get-ItemProperty 'HKCU:\\Software\\Valve\\Steam').SteamPath; if($s){ 'STEAM|' + $s }",
    "Get-CimInstance Win32_Process -Filter \"Name like 'PathOfExile%'\" | ForEach-Object { if($_.ExecutablePath){ 'RUN|' + (Split-Path $_.ExecutablePath) } }",
  ].join('; ');
  return new Promise((resolve) => {
    execFile('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', ps], { windowsHide: true, timeout: 15000 }, (err, out) => {
      const dirs = [];
      for (const line of String(out || '').split(/\r?\n/)) {
        const [kind, val] = [line.slice(0, line.indexOf('|')), line.slice(line.indexOf('|') + 1).trim()];
        if (!val) continue;
        if (kind === 'DIR' || kind === 'RUN') dirs.push(val);
        if (kind === 'STEAM') for (const lib of steamLibraries(val.replace(/\//g, '\\'))) dirs.push(path.join(lib, 'steamapps', 'common', GAME_DIR));
      }
      resolve(dirs);
    });
  });
}

/** Most recently written Client.txt among candidate folders (handles PoE1 + PoE2 installs side by side). */
function newestLog(dirs) {
  let best = null;
  for (const d of new Set(dirs)) {
    const f = logIn(d);
    try {
      const st = fs.statSync(f);
      // prefer PoE2 folders; a running "PathOfExile" exe could also be PoE1
      const score = st.mtimeMs + (/exile\s*2|poe\s*2/i.test(d) ? 1e13 : 0);
      if (!best || score > best.score) best = { f, score };
    } catch { /* not here */ }
  }
  return best ? best.f : null;
}

/** Synchronous quick search (used at startup). */
export function findClientLog() { return newestLog(quickCandidates()); }

/** Thorough search: quick places + registry + the running game process. */
export async function findClientLogThorough() {
  return newestLog([...quickCandidates(), ...(await systemCandidates())]);
}

// "... : Kalandra (Mercenary) is now level 33"   /   "... : You have entered Clearfell."   /   "[SCENE] Set Source [Clearfell]"
const LEVEL_RE = /\] : (.+?) \(([^)]+)\) is now level (\d+)/;
const AREA_RE = /\] : You have entered (.+?)\.?\s*$/;
const SCENE_RE = /\[SCENE\] Set Source \[(.+?)\]/;

export class ClientLogWatcher extends EventEmitter {
  constructor() { super(); this.file = null; this.pos = 0; this.timer = null; this.last = { level: null, character: null, area: null, at: null }; }

  start(file) {
    this.stop();
    this.file = file;
    if (!file || !fs.existsSync(file)) { this.emit('status', { ok: false, file }); return false; }
    // read the tail once to learn the latest level/area, then follow new lines
    const size = fs.statSync(file).size;
    this.pos = Math.max(0, size - 512 * 1024);
    this.readNew(true);
    this.timer = setInterval(() => this.readNew(false), 1500);
    this.emit('status', { ok: true, file });
    return true;
  }
  stop() { if (this.timer) clearInterval(this.timer); this.timer = null; }

  readNew(initial) {
    let size;
    try { size = fs.statSync(this.file).size; } catch { return; }
    if (size < this.pos) this.pos = 0; // log rotated
    if (size === this.pos) return;
    const fd = fs.openSync(this.file, 'r');
    try {
      const buf = Buffer.alloc(size - this.pos);
      fs.readSync(fd, buf, 0, buf.length, this.pos);
      this.pos = size;
      for (const line of buf.toString('utf8').split(/\r?\n/)) this.parse(line, initial);
    } finally { fs.closeSync(fd); }
  }

  parse(line, initial) {
    let m;
    if ((m = LEVEL_RE.exec(line))) {
      this.last = { ...this.last, character: m[1], className: m[2], level: +m[3], at: Date.now() };
      if (!initial) this.emit('level', { character: m[1], className: m[2], level: +m[3] });
    } else if ((m = AREA_RE.exec(line)) || (m = SCENE_RE.exec(line))) {
      const area = m[1].trim();
      if (!area || area === '(null)' || area === this.last.area) return;
      this.last = { ...this.last, area };
      if (!initial) this.emit('area', { area });
    }
  }
}
