// PoE2 Assistant — local server.
//  • Path of Building (PoE2) calculation engine in a child process (exact DPS / EHP / resistances / attributes)
//  • Assistant: plan vs. your character, slot values, divergence, new-drop impact
//  • Clipboard watcher (Ctrl+C an item in game → instant verdict), build-link fetching, optional Claude coaching
//  • UI: React app via Vite (dev) or ./dist (after `npm run build`)
// Start: npm start  →  http://localhost:5317
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';
import { spawn, execFile } from 'node:child_process';
import Anthropic from '@anthropic-ai/sdk';
import Engine from './src/lib/engine.js';
import { PobEngine, pobInstalled } from './pob-bridge/client.mjs';
import { Assistant } from './pob-bridge/assistant.mjs';
import { PoeAccount, defaultUserAgent } from './pob-bridge/poeapi.mjs';
import { ClientLogWatcher, findClientLog, findClientLogThorough } from './pob-bridge/clientlog.mjs';
import crypto from 'node:crypto';

const here = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const PORT = Number(process.env.PORT || 5317);
// Sonnet is plenty for game coaching and about half the price of Opus; override with POE2_HELPER_MODEL if you like.
const MODEL = process.env.POE2_HELPER_MODEL || 'claude-sonnet-5-5';
// POE2_CONFIG lets a test instance use its own settings (no shared account login)
const CONFIG_FILE = process.env.POE2_CONFIG || path.join(here, 'config.local.json');
const DATA_FILE = path.join(here, 'data', 'gamedata.json');
const DIST = path.join(here, 'dist');
const DEV = process.argv.includes('--dev') || !fs.existsSync(path.join(DIST, 'index.html'));

// ───────────── game data + PoB engine ─────────────
let gd = null;
function loadGameData() {
  try { gd = new Engine.GameData(JSON.parse(fs.readFileSync(DATA_FILE, 'utf8'))); } catch { gd = null; }
}
const pob = new PobEngine({ log: (s) => process.env.DEBUG_POB && process.stderr.write(s) });
const assistant = new Assistant(pob, null);

// ───────────── character tracking: PoE account sync (PoB's OAuth flow) + Client.txt ─────────────
// local state (synced character, app setup); POE2_STATE_DIR lets tests use a separate folder
const STATE_DIR = process.env.POE2_STATE_DIR || path.join(here, '.cache');
const CHAR_FILE = path.join(STATE_DIR, 'character.json');
const account = new PoeAccount({ configFile: CONFIG_FILE, userAgent: defaultUserAgent(path.join(here, 'vendor/pob')) });
const clientLog = new ClientLogWatcher();
const eventClients = new Set();
function broadcast(ev) { for (const res of eventClients) res.write(`data: ${JSON.stringify(ev)}\n\n`); }
function storedCharacter() { try { return JSON.parse(fs.readFileSync(CHAR_FILE, 'utf8')); } catch { return null; } }
let syncing = null;
async function syncCharacter(reason = 'manual') {
  if (syncing) return syncing;
  syncing = (async () => {
    const name = account.poe.character;
    if (!name) throw httpError(400, 'Pick a character first.');
    try {
      const data = await account.character(name);
      const json = JSON.stringify(data);
      const hash = crypto.createHash('sha1').update(json).digest('hex');
      const prev = storedCharacter();
      const changed = !prev || prev.hash !== hash;
      if (changed) { fs.mkdirSync(path.dirname(CHAR_FILE), { recursive: true }); fs.writeFileSync(CHAR_FILE, JSON.stringify({ hash, at: Date.now(), name, json })); }
      account.setPoe({ lastSync: Date.now(), lastError: null });
      const level = data.character?.level;
      broadcast({ type: 'character', changed, level, name, reason });
      return { changed, level, name };
    } catch (e) {
      account.setPoe({ lastError: e.message });
      broadcast({ type: 'account', error: e.message });
      throw e;
    } finally { syncing = null; }
  })();
  return syncing;
}
// periodic sync (never more often than every 5 minutes) + sync shortly after a level-up in the game log
setInterval(() => {
  const p = account.poe;
  if (!p.autoSync || !p.character || !p.refreshToken) return;
  const every = Math.max(5, p.intervalMin || 10) * 60_000;
  if (!p.lastSync || Date.now() - p.lastSync >= every) syncCharacter('interval').catch(() => {});
}, 60_000);
let levelTimer = null;
clientLog.on('level', (ev) => {
  broadcast({ type: 'level', ...ev });
  const p = account.poe;
  if (!p.autoSync || !p.character || ev.character !== p.character) return;
  clearTimeout(levelTimer);
  // wait a bit (people level up mid-fight), and keep at least 2 minutes between syncs
  const wait = Math.max(30_000, (p.lastSync || 0) + 120_000 - Date.now());
  levelTimer = setTimeout(() => syncCharacter('level-up').catch(() => {}), wait);
});
// Gear changes aren't in the log, but people swap gear around zone changes (town, hideout, next area) —
// so sync on zone change, and shortly after an item check said "equip it". Never more than once a minute.
let soonTimer = null;
function syncSoon(reason, delayMs) {
  const p = account.poe;
  if (!p.autoSync || !p.character || !p.refreshToken) return false;
  clearTimeout(soonTimer);
  const wait = Math.max(delayMs, (p.lastSync || 0) + 60_000 - Date.now());
  soonTimer = setTimeout(() => syncCharacter(reason).catch(() => {}), wait);
  return true;
}
clientLog.on('area', (ev) => { broadcast({ type: 'area', ...ev }); syncSoon('zone-change', 5_000); });
// Find the game log by itself: saved path → usual folders → registry / Steam libraries / running game process.
// If it isn't found (e.g. the game isn't installed where we look and isn't running), keep looking quietly every 30 s.
let logSearchTimer = null;
async function startClientLog() {
  clearTimeout(logSearchTimer);
  const saved = account.poe.logPath;
  if (saved && clientLog.start(saved)) return true;
  const file = findClientLog() || (await findClientLogThorough());
  if (file && clientLog.start(file)) {
    if (file !== saved) account.setPoe({ logPath: file });
    console.log('Following game log:', file);
    broadcast({ type: 'log', file });
    return true;
  }
  logSearchTimer = setTimeout(() => startClientLog().catch(() => {}), 30_000);
  return false;
}
function pobVersion() {
  try {
    const git = path.join(here, 'vendor/pob/.git');
    let head = fs.readFileSync(path.join(git, 'HEAD'), 'utf8').trim();
    const ref = /^ref: (.+)$/.exec(head);
    if (ref) {
      const loose = path.join(git, ref[1]);
      if (fs.existsSync(loose)) head = fs.readFileSync(loose, 'utf8').trim();
      else head = (fs.readFileSync(path.join(git, 'packed-refs'), 'utf8').split('\n').find((l) => l.endsWith(' ' + ref[1])) || '').split(' ')[0];
    }
    return head ? head.slice(0, 7) : null;
  } catch { return null; }
}

// ───────────── config / Claude client ─────────────
function readConfig() { try { return JSON.parse(fs.readFileSync(CONFIG_FILE, 'utf8')); } catch { return {}; } }
function writeConfig(c) { fs.writeFileSync(CONFIG_FILE, JSON.stringify(c, null, 2)); }
let client = null;
function getClient() {
  if (client) return client;
  const key = process.env.ANTHROPIC_API_KEY || readConfig().apiKey;
  if (!key) return null;
  client = new Anthropic({ apiKey: key });
  return client;
}
const aiAvailable = () => !!(process.env.ANTHROPIC_API_KEY || readConfig().apiKey);

const SYSTEM = `You are an expert Path of Exile 2 coach. You receive a player's character and their target build, analysed by
Path of Building (PoE2): exact DPS/EHP/resistance/attribute numbers, the measured impact of passives, supports, gem levels and items,
and realistic upgrade targets built from real item-mod tiers. Trust these numbers — they come from PoB's calculation engine.
Your job is judgment: what matters most right now for this character at this point of the game, in what order, and why.
Be concrete and specific (name the item slot, the mod, the passive, the support). Never invent items, mods, passives or gems that are
not in the data. Prefer cheap, available actions while leveling (vendors, crafting with common currency, runes, gem swaps).
Short sentences.`;

async function askClaude({ prompt, schema, effort = 'medium' }) {
  const c = getClient();
  if (!c) throw httpError(400, 'No Anthropic API key configured. Add one in Settings (or set ANTHROPIC_API_KEY) to use AI features.');
  const res = await c.beta.messages.create({
    model: MODEL,
    max_tokens: 16000,
    betas: ['server-side-fallback-2026-07-01'],
    fallbacks: 'default',
    system: SYSTEM,
    output_config: { effort, format: { type: 'json_schema', schema } },
    messages: [{ role: 'user', content: prompt }],
  });
  if (res.stop_reason === 'refusal') throw httpError(502, 'The model declined this request.');
  if (res.stop_reason === 'max_tokens') throw httpError(502, 'The AI response was cut off. Try again.');
  const text = res.content.filter((b) => b.type === 'text').map((b) => b.text).join('');
  try { return { data: JSON.parse(text), usage: res.usage }; } catch { throw httpError(502, 'The AI returned malformed output. Try again.'); }
}
const obj = (props) => ({ type: 'object', properties: props, required: Object.keys(props), additionalProperties: false });
const str = { type: 'string' };
const strArr = { type: 'array', items: str };
const SCHEMAS = {
  coach: obj({
    headline: str,
    priorities: { type: 'array', items: obj({
      area: { type: 'string', enum: ['gear', 'skills', 'gems', 'passives', 'defence', 'attributes', 'other'] },
      urgency: { type: 'string', enum: ['now', 'soon', 'later'] }, action: str, why: str,
    }) },
    where_you_diverge: strArr,
    warnings: strArr,
  }),
  item: obj({
    verdict: { type: 'string', enum: ['equip_now', 'equip_when_requirements_met', 'keep_for_later', 'sidegrade', 'skip'] },
    confidence: { type: 'string', enum: ['high', 'medium', 'low'] },
    summary: str, pros: strArr, cons: strArr,
  }),
};
const PROMPTS = {
  coach: (b) => `Coach this player. Analysis from Path of Building and the assistant:\n\n${b.context}\n\nGive the 4-8 most valuable actions across gear, skills/supports, gem levels, passives and defences, ordered by impact for where the player is now, plus where they diverge from the target build in ways that matter (and where divergence is fine while leveling).`,
  item: (b) => `The player just found this item. Path of Building's comparison is below. Should they equip it?\n\n${b.context}`,
};

// ───────────── helpers ─────────────
function httpError(status, message) { const e = new Error(message); e.status = status; return e; }
function send(res, status, body) {
  res.writeHead(status, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
  res.end(JSON.stringify(body));
}
async function readBody(req) {
  let size = 0; const chunks = [];
  for await (const c of req) { size += c.length; if (size > 5e6) throw httpError(413, 'Request too large'); chunks.push(c); }
  try { return JSON.parse(Buffer.concat(chunks).toString('utf8') || '{}'); } catch { throw httpError(400, 'Invalid JSON'); }
}
const MIME = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8', '.css': 'text/css; charset=utf-8', '.json': 'application/json', '.svg': 'image/svg+xml', '.png': 'image/png', '.woff2': 'font/woff2' };
function serveStatic(res, rel) {
  let file = path.normalize(path.join(DIST, rel));
  if (!file.startsWith(DIST)) return send(res, 403, { error: 'Forbidden' });
  if (!fs.existsSync(file) || fs.statSync(file).isDirectory()) file = path.join(DIST, 'index.html');
  res.writeHead(200, { 'Content-Type': MIME[path.extname(file)] || 'application/octet-stream' });
  fs.createReadStream(file).pipe(res);
}

async function fetchBuild(url) {
  let raw;
  const pobb = /pobb\.in\/(?:pob\/)?([\w-]+)/i.exec(url);
  const ninja = /poe\.ninja\/(?:poe2\/)?pob\/(?:raw\/)?([\w-]+)/i.exec(url);
  if (pobb) raw = `https://pobb.in/${pobb[1]}/raw`;
  else if (ninja) raw = `https://poe.ninja/poe2/pob/raw/${ninja[1]}`;
  else throw httpError(400, 'Supported links: pobb.in and poe.ninja. Otherwise paste a PoB code or load a .build file.');
  const r = await fetch(raw, { headers: { 'User-Agent': 'poe2-assistant/3.0' } });
  if (!r.ok) throw httpError(502, `Could not fetch build (${r.status}).`);
  const text = (await r.text()).trim();
  if (!/^[A-Za-z0-9_\-+/=\s]+$/.test(text) || text.length < 50) throw httpError(502, 'Link did not return a PoB code.');
  return text;
}

// ───────────── clipboard watcher ─────────────
// Runs only while a page is subscribed; forwards text that looks like a PoE item and nothing else.
const clipClients = new Set();
let clipProc = null, clipTimer = null, lastClip = null;
const looksLikeItem = (t) => /^(Item Class:|Rarity:)/m.test(t) && t.length < 8000;
function onClip(text) {
  text = text.replace(/\r/g, '').trim();
  if (lastClip === null) { lastClip = text; return; } // ignore what was on the clipboard before watching started
  if (text === lastClip) return;
  lastClip = text;
  if (!looksLikeItem(text)) return;
  for (const res of clipClients) res.write(`data: ${JSON.stringify({ text })}\n\n`);
}
function startClip() {
  if (clipProc || clipTimer) return;
  lastClip = null;
  if (process.platform === 'win32') {
    const ps = "$OutputEncoding=[Text.Encoding]::UTF8; $last=$null; while($true){ try { $t = Get-Clipboard -Raw } catch { $t = $null }; " +
      "if ($t -ne $last) { $last=$t; if ($t) { [Console]::Out.WriteLine([Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($t))) } else { [Console]::Out.WriteLine('-') }; [Console]::Out.Flush() }; Start-Sleep -Milliseconds 300 }";
    clipProc = spawn('powershell.exe', ['-NoProfile', '-NonInteractive', '-STA', '-Command', ps], { windowsHide: true });
    let buf = '';
    clipProc.stdout.on('data', (d) => {
      buf += d;
      let i;
      while ((i = buf.indexOf('\n')) >= 0) {
        const line = buf.slice(0, i).trim(); buf = buf.slice(i + 1);
        if (line) onClip(line === '-' ? '' : Buffer.from(line, 'base64').toString('utf8'));
      }
    });
    clipProc.on('exit', () => { clipProc = null; });
  } else {
    const [cmd, args] = process.platform === 'darwin' ? ['pbpaste', []] : ['sh', ['-c', 'wl-paste -n 2>/dev/null || xclip -o -selection clipboard 2>/dev/null || xsel -b 2>/dev/null']];
    clipTimer = setInterval(() => execFile(cmd, args, { timeout: 2000 }, (e, out) => { if (!e) onClip(out || ''); }), 400);
  }
}
function stopClip() {
  if (clipClients.size) return;
  if (clipProc) { clipProc.kill(); clipProc = null; }
  if (clipTimer) { clearInterval(clipTimer); clipTimer = null; }
}

// ───────────── routes ─────────────
let vite = null;
async function handleApi(req, res, url) {
  const p = url.pathname;
  if (p === '/api/status') {
    return send(res, 200, {
      ai: aiAvailable(), model: MODEL, data: gd ? gd.meta : null,
      pob: { installed: pobInstalled(), running: !!pob.child, bootMs: pob.bootMs || null, version: pobVersion(), lastError: pob.lastError },
    });
  }
  if (p === '/api/key' && req.method === 'POST') {
    const { apiKey } = await readBody(req);
    const cfg = readConfig();
    if (apiKey) cfg.apiKey = String(apiKey).trim(); else delete cfg.apiKey;
    writeConfig(cfg); client = null;
    if (apiKey) {
      try { await getClient().models.retrieve(MODEL); }
      catch (e) {
        delete cfg.apiKey; writeConfig(cfg); client = null;
        throw httpError(400, e instanceof Anthropic.AuthenticationError ? 'That API key was rejected.' : 'Could not verify the key: ' + e.message);
      }
    }
    return send(res, 200, { ai: aiAvailable() });
  }
  if (p === '/api/clipboard') {
    res.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-store', Connection: 'keep-alive' });
    res.write(': watching\n\n');
    clipClients.add(res); startClip();
    const ping = setInterval(() => res.write(': ping\n\n'), 20000);
    req.on('close', () => { clearInterval(ping); clipClients.delete(res); stopClip(); });
    return;
  }
  if (p === '/api/fetch-build') return send(res, 200, { code: await fetchBuild(url.searchParams.get('url') || '') });
  if (p === '/api/pob/classes') return send(res, 200, await pob.call('classes'));
  if (p === '/api/pob/tree') return send(res, 200, await assistant.treeLayout());
  if (p === '/api/events') {
    res.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-store', Connection: 'keep-alive' });
    res.write(': events\n\n');
    eventClients.add(res);
    const ping = setInterval(() => res.write(': ping\n\n'), 20000);
    req.on('close', () => { clearInterval(ping); eventClients.delete(res); });
    return;
  }
  if (p === '/api/account/status') {
    const stored = storedCharacter();
    return send(res, 200, {
      ...account.status(),
      stored: stored ? { name: stored.name, at: stored.at } : null,
      log: { file: clientLog.file, watching: !!clientLog.timer, ...clientLog.last },
    });
  }
  if (p === '/api/account/login' && req.method === 'POST') return send(res, 200, await account.beginLogin());
  if (p === '/api/account/logout' && req.method === 'POST') { account.logout(); return send(res, 200, { ok: true }); }
  if (p === '/api/account/characters') return send(res, 200, await account.characters());
  if (p === '/api/account/settings' && req.method === 'POST') {
    const b = await readBody(req), patch = {};
    if ('character' in b) patch.character = b.character || null;
    if ('autoSync' in b) patch.autoSync = !!b.autoSync;
    if ('intervalMin' in b) patch.intervalMin = Math.max(5, Math.min(120, Number(b.intervalMin) || 10));
    if ('logPath' in b) patch.logPath = b.logPath || null;
    account.setPoe(patch);
    if ('logPath' in b) startClientLog();
    if (patch.character) syncCharacter('character-selected').catch(() => {});
    return send(res, 200, account.status());
  }
  if (p === '/api/account/sync' && req.method === 'POST') return send(res, 200, await syncCharacter('manual'));
  if (p === '/api/account/sync-soon' && req.method === 'POST') return send(res, 200, { scheduled: syncSoon('after-item-check', 45_000) });
  if (p === '/api/assistant/analyze' && req.method === 'POST') {
    if (!pobInstalled()) throw httpError(503, 'Path of Building engine is not installed. Run `npm run setup`.');
    assistant.gd = gd;
    const body = await readBody(req);
    if (body.character === '@account') {
      const stored = storedCharacter();
      if (!stored) throw httpError(409, 'No synced character yet — connect your PoE account and pick a character.');
      body.characterSource = { kind: 'account', json: stored.json };
    }
    return send(res, 200, await assistant.analyze(body));
  }
  if (p === '/api/assistant/compare' && req.method === 'POST') return send(res, 200, await assistant.compare(await readBody(req)));
  if (p === '/api/assistant/last') return send(res, 200, assistant.last || null);
  // App setup (target build, act, pasted gear, history…) lives in the project folder so the browser app and the overlay share it.
  if (p === '/api/state') {
    const file = path.join(STATE_DIR, 'app-state.json');
    if (req.method === 'POST') {
      const body = await readBody(req);
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, JSON.stringify({ ...body, savedAt: Date.now() }));
      broadcast({ type: 'state' });
      return send(res, 200, { ok: true });
    }
    try { return send(res, 200, JSON.parse(fs.readFileSync(file, 'utf8'))); } catch { return send(res, 200, null); }
  }
  if (p === '/api/rebuild-data' && req.method === 'POST') {
    await require('./scripts/build-data.cjs').main();
    loadGameData();
    return send(res, 200, { ok: true });
  }
  const ai = /^\/api\/ai\/(coach|item)$/.exec(p);
  if (ai && req.method === 'POST') {
    const body = await readBody(req);
    return send(res, 200, await askClaude({ prompt: PROMPTS[ai[1]](body), schema: SCHEMAS[ai[1]], effort: ai[1] === 'coach' ? 'medium' : 'low' }));
  }
  return send(res, 404, { error: 'Unknown endpoint' });
}

const server = http.createServer(async (req, res) => {
  const url = new URL(req.url, 'http://localhost');
  try {
    if (url.pathname.startsWith('/api/')) return await handleApi(req, res, url);
    if (vite) return vite.middlewares(req, res, () => send(res, 404, { error: 'Not found' }));
    return serveStatic(res, url.pathname === '/' ? 'index.html' : url.pathname.slice(1));
  } catch (e) {
    let status = e.status || 500, msg = e.message || String(e);
    if (e instanceof Anthropic.AuthenticationError) { status = 401; msg = 'Anthropic API key was rejected.'; }
    else if (e instanceof Anthropic.RateLimitError) { status = 429; msg = 'Rate limited by the Anthropic API — wait a moment and retry.'; }
    else if (e instanceof Anthropic.APIError) { status = 502; msg = `Anthropic API error ${e.status}: ${e.message}`; }
    if (status >= 500) console.error(e);
    send(res, status, { error: msg });
  }
});

// ───────────── start ─────────────
if (!fs.existsSync(DATA_FILE)) {
  console.log('Game data missing — downloading from Path of Building (PoE2)…');
  try { await require('./scripts/build-data.cjs').main(); } catch (e) { console.error('Data download failed:', e.message); }
}
loadGameData();
if (DEV) {
  const { createServer } = await import('vite');
  vite = await createServer({ root: here, server: { middlewareMode: true, hmr: { port: PORT + 1 } }, appType: 'spa', logLevel: 'warn' });
}
if (pobInstalled()) pob.start().catch((e) => console.error('PoB engine failed to start:', e.message));
else console.log('Path of Building engine not installed — run `npm run setup`.');
startClientLog().then((ok) => { if (!ok) console.log('Game log not found yet — will keep looking (it is found as soon as the game is running).'); }).catch(() => {});
server.listen(PORT, '127.0.0.1', () => {
  console.log(`PoE2 Assistant running at http://localhost:${PORT}${DEV ? ' (dev)' : ''}`);
  console.log(aiAvailable() ? `AI coach: enabled (${MODEL})` : 'AI coach: off — add an Anthropic API key in Settings or set ANTHROPIC_API_KEY');
});
process.on('exit', () => pob.stop());
for (const sig of ['SIGINT', 'SIGTERM']) process.on(sig, () => { pob.stop(); process.exit(0); });
