// Child process that hosts Path of Building (PoE2)'s Lua engine via LuaJIT (FFI to PoB's own lua51.dll on Windows,
// or a system libluajit elsewhere). Talks to the parent over the Node IPC channel: { id, fn, args } -> { id, ok, result|error }.
// Must be started with cwd = vendor/pob/src (PoB loads its files relative to that).
import koffi from 'koffi';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '..');
const fwd = (p) => p.split(path.sep).join('/');

function findLuaJit() {
  const cands = process.platform === 'win32'
    ? [path.join(root, 'vendor/pob-runtime/lua51.dll')]
    : [process.env.LUAJIT_LIB, '/usr/lib/x86_64-linux-gnu/libluajit-5.1.so.2', '/usr/lib/libluajit-5.1.so.2', '/usr/local/lib/libluajit-5.1.dylib', '/opt/homebrew/lib/libluajit-5.1.dylib', '/usr/local/lib/libluajit-5.1.so.2'];
  const hit = cands.find((p) => p && fs.existsSync(p));
  if (!hit) throw new Error('LuaJIT library not found. Run `npm run setup-pob` (Windows) or install LuaJIT (macOS/Linux).');
  return hit;
}

const lib = koffi.load(findLuaJit());
const newstate = lib.func('void* luaL_newstate()');
const openlibs = lib.func('void luaL_openlibs(void*)');
const loadbuffer = lib.func('int luaL_loadbuffer(void*, const char*, size_t, const char*)');
const pcall = lib.func('int lua_pcall(void*, int, int, int)');
const tolstring = lib.func('const char* lua_tolstring(void*, int, _Out_ size_t*)');
const settop = lib.func('void lua_settop(void*, int)');
const pushlstring = lib.func('void lua_pushlstring(void*, const char*, size_t)');
const getfield = lib.func('void lua_getfield(void*, int, const char*)');
const LUA_GLOBALSINDEX = -10002;

const L = newstate();
openlibs(L);

function run(code, name = 'helper') {
  const buf = Buffer.from(code, 'utf8');
  const r = loadbuffer(L, buf, buf.length, name) || pcall(L, 0, 1, 0);
  const s = tolstring(L, -1, [0]);
  settop(L, 0);
  if (r) throw new Error(s);
  return s;
}
// Call Bridge.call(name, json) passing the JSON as a real Lua string (no escaping issues).
function callBridge(fn, args) {
  getfield(L, LUA_GLOBALSINDEX, 'Bridge');
  getfield(L, -1, 'call');
  const a = Buffer.from(fn, 'utf8'), b = Buffer.from(JSON.stringify(args ?? {}), 'utf8');
  pushlstring(L, a, a.length);
  pushlstring(L, b, b.length);
  const r = pcall(L, 2, 1, 0);
  const s = tolstring(L, -1, [0]);
  settop(L, 0);
  if (r) throw new Error(s);
  return JSON.parse(s);
}

// PoB's console output goes to stdout; keep it off the IPC channel and only forward errors when debugging.
const t0 = Date.now();
const rt = fwd(path.join(root, 'vendor/pob-runtime')), luaDir = fwd(path.join(root, 'vendor/pob/runtime/lua'));
run(`package.path = "${luaDir}/?.lua;${luaDir}/?/init.lua;" .. package.path
package.cpath = "${rt}/?.dll;" .. package.cpath
arg = {}
dofile("HeadlessWrapper.lua")
return "ok"`, 'boot');
run(fs.readFileSync(path.join(here, 'bridge.lua'), 'utf8'), 'bridge');
process.send({ ready: true, bootMs: Date.now() - t0 });

process.on('message', (msg) => {
  try {
    const res = callBridge(msg.fn, msg.args);
    process.send(res.ok ? { id: msg.id, ok: true, result: res.result } : { id: msg.id, ok: false, error: res.error });
  } catch (e) {
    process.send({ id: msg.id, ok: false, error: e.message });
  }
});
