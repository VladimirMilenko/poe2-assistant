// Parent-side handle to the Path of Building (PoE2) engine running in a child process.
import { fork } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '..');
export const POB_SRC = path.join(root, 'vendor/pob/src');

export function pobInstalled() {
  return fs.existsSync(path.join(POB_SRC, 'HeadlessWrapper.lua')) &&
    (process.platform !== 'win32' || fs.existsSync(path.join(root, 'vendor/pob-runtime/lua51.dll')));
}

export class PobEngine {
  constructor({ timeoutMs = 60000, log = () => {} } = {}) {
    this.timeoutMs = timeoutMs; this.log = log;
    this.child = null; this.ready = null; this.pending = new Map(); this.seq = 0; this.lastError = null;
    this.queue = Promise.resolve();
  }
  start() {
    if (this.ready) return this.ready;
    this.ready = new Promise((resolve, reject) => {
      const child = fork(path.join(here, 'host.mjs'), [], { cwd: POB_SRC, stdio: ['ignore', 'pipe', 'pipe', 'ipc'] });
      this.child = child;
      let out = '';
      child.stdout.on('data', (d) => { out = (out + d).slice(-4000); });
      child.stderr.on('data', (d) => { out = (out + d).slice(-4000); this.log(String(d)); });
      child.on('message', (m) => {
        if (m.ready) { this.bootMs = m.bootMs; resolve(); return; }
        const p = this.pending.get(m.id); if (!p) return;
        this.pending.delete(m.id); clearTimeout(p.timer);
        m.ok ? p.resolve(m.result) : p.reject(new Error(m.error));
      });
      child.on('exit', (code) => {
        this.lastError = `PoB engine exited (${code}). ${out.split('\n').slice(-6).join(' ')}`;
        for (const p of this.pending.values()) { clearTimeout(p.timer); p.reject(new Error(this.lastError)); }
        this.pending.clear(); this.child = null; this.ready = null; this.loadedKey = null;
        reject(new Error(this.lastError));
      });
    });
    return this.ready;
  }
  /** Calls are serialised: PoB holds one build at a time. */
  call(fn, args) {
    const run = async () => {
      await this.start();
      const id = ++this.seq;
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => { this.pending.delete(id); reject(new Error(`PoB call ${fn} timed out`)); this.stop(); }, this.timeoutMs);
        this.pending.set(id, { resolve, reject, timer });
        this.child.send({ id, fn, args });
      });
    };
    const p = this.queue.then(run, run);
    this.queue = p.catch(() => {});
    return p;
  }
  stop() { if (this.child) this.child.kill(); }
}
