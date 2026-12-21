// Installs / updates the Path of Building (PoE2) calculation engine used by the assistant.
//  - PoB-PoE2 source (src/ + runtime/lua) → vendor/pob   (git sparse checkout, or tarball fallback)
//  - Windows: PoB's LuaJIT runtime DLLs → vendor/pob-runtime   (macOS/Linux: install LuaJIT via your package manager)
// Usage: node scripts/setup-pob.mjs [--ref dev]
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const REPO = 'PathOfBuildingCommunity/PathOfBuilding-PoE2';
const ref = process.argv.includes('--ref') ? process.argv[process.argv.indexOf('--ref') + 1] : 'dev';
const vendor = path.join(root, 'vendor');
const pobDir = path.join(vendor, 'pob');
const rtDir = path.join(vendor, 'pob-runtime');
fs.mkdirSync(vendor, { recursive: true });

const sh = (cmd, args, opts = {}) => execFileSync(cmd, args, { stdio: 'inherit', ...opts });
const hasGit = (() => { try { execFileSync('git', ['--version'], { stdio: 'ignore' }); return true; } catch { return false; } })();

if (hasGit) {
  if (fs.existsSync(path.join(pobDir, '.git'))) {
    console.log('Updating Path of Building (PoE2)…');
    sh('git', ['-C', pobDir, 'fetch', '--depth', '1', 'origin', ref]);
    sh('git', ['-C', pobDir, 'reset', '--hard', 'FETCH_HEAD']);
  } else {
    console.log('Downloading Path of Building (PoE2) source…');
    sh('git', ['clone', '--depth', '1', '--branch', ref, '--filter=blob:none', '--sparse', `https://github.com/${REPO}.git`, pobDir]);
    sh('git', ['-C', pobDir, 'sparse-checkout', 'set', 'src', 'runtime/lua']);
  }
} else {
  console.log('git not found — downloading a tarball instead…');
  const res = await fetch(`https://codeload.github.com/${REPO}/tar.gz/refs/heads/${ref}`);
  if (!res.ok) throw new Error('Download failed: ' + res.status);
  const tgz = path.join(vendor, 'pob.tar.gz');
  fs.writeFileSync(tgz, Buffer.from(await res.arrayBuffer()));
  fs.rmSync(pobDir, { recursive: true, force: true });
  fs.mkdirSync(pobDir, { recursive: true });
  sh('tar', ['-xzf', tgz, '-C', pobDir, '--strip-components=1']);
  fs.rmSync(tgz);
}

if (process.platform === 'win32') {
  console.log('Downloading LuaJIT runtime (from PoB)…');
  fs.mkdirSync(rtDir, { recursive: true });
  for (const f of ['lua51.dll', 'lua-utf8.dll']) {
    const r = await fetch(`https://github.com/${REPO}/raw/${ref}/runtime/${f}`);
    if (!r.ok) throw new Error(`Download of ${f} failed: ${r.status}`);
    fs.writeFileSync(path.join(rtDir, f), Buffer.from(await r.arrayBuffer()));
  }
} else {
  console.log('macOS/Linux: make sure LuaJIT (libluajit-5.1) and luautf8 are installed, e.g. `brew install luajit` / `apt install libluajit-5.1-2 lua-utf8`.');
  console.log('Set LUAJIT_LIB=/path/to/libluajit-5.1.so if it is in a non-standard place.');
}
console.log('Path of Building engine ready.');
