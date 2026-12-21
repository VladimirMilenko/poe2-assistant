// PoE account access the same way Path of Building does it (Classes/PoEAPI.lua + LaunchServer.lua):
// OAuth 2 authorization-code flow with PKCE, client "pob", redirect to http://localhost:49082-49084,
// then api.pathofexile.com/character/poe2[/<name>]. Personal use; tokens stay in config.local.json.
import crypto from 'node:crypto';
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';

const CLIENT_ID = 'pob';
const SCOPES = ['account:profile', 'account:leagues', 'account:characters', 'account:trade']; // same scopes PoB requests
const AUTH_URL = 'https://www.pathofexile.com/oauth/authorize';
const TOKEN_URL = 'https://www.pathofexile.com/oauth/token';
const API = 'https://api.pathofexile.com';
const PORTS = [49082, 49083, 49084];
const b64url = (buf) => Buffer.from(buf).toString('base64').replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');

export class PoeAccount {
  constructor({ configFile, userAgent }) {
    this.configFile = configFile;
    this.userAgent = userAgent;
    this.pending = null;          // in-progress login
    this.blockedUntil = 0;        // rate-limit backoff (ms epoch)
  }
  cfg() { try { return JSON.parse(fs.readFileSync(this.configFile, 'utf8')); } catch { return {}; } }
  save(patch) { const c = { ...this.cfg(), ...patch }; fs.writeFileSync(this.configFile, JSON.stringify(c, null, 2)); return c; }
  get poe() { return this.cfg().poe || {}; }
  setPoe(patch) { return this.save({ poe: { ...this.poe, ...patch } }).poe; }

  status() {
    const p = this.poe;
    return {
      connected: !!p.refreshToken, character: p.character || null, autoSync: !!p.autoSync, intervalMin: p.intervalMin || 10,
      lastSync: p.lastSync || null, lastError: p.lastError || null, loginPending: !!this.pending,
      blockedUntil: this.blockedUntil > Date.now() ? this.blockedUntil : null, logPath: p.logPath || null,
    };
  }

  /** Starts the login: returns the URL to open; resolves tokens in the background when the browser redirects back. */
  async beginLogin() {
    if (this.pending) { this.pending.server.close(); this.pending = null; }
    const verifier = b64url(crypto.randomBytes(32));
    const challenge = b64url(crypto.createHash('sha256').update(verifier).digest());
    const state = crypto.randomBytes(8).toString('hex');
    let server, port;
    for (const p of PORTS) {
      try { server = await listen(p); port = p; break; } catch { /* port busy, try next */ }
    }
    if (!server) throw Object.assign(new Error('Ports 49082-49084 are busy (is Path of Building open and logging in?).'), { status: 409 });
    // Same as PoB: LaunchServer.lua appends the redirect for the port it managed to bind.
    const url = `${AUTH_URL}?client_id=${CLIENT_ID}&response_type=code&scope=${SCOPES.join('%20')}&state=${state}&code_challenge=${challenge}&code_challenge_method=S256&redirect_uri=http://localhost:${port}`;
    const timer = setTimeout(() => { server.close(); if (this.pending?.state === state) this.pending = null; }, 5 * 60 * 1000);
    this.pending = { state, server };
    server.on('request', async (req, res) => {
      const u = new URL(req.url, `http://localhost:${port}`);
      const code = u.searchParams.get('code');
      const ok = code && u.searchParams.get('state') === state;
      res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
      res.end(`<!doctype html><meta charset="utf-8"><title>PoE2 Assistant</title><body style="font:16px system-ui;background:#0f0d0b;color:#e6ddd0;display:grid;place-items:center;height:100vh;margin:0"><div>${ok ? '✔ Account connected. You can close this tab and return to the assistant.' : '✖ Login failed or was cancelled. Try again from the assistant.'}</div></body>`);
      if (!code) return;
      clearTimeout(timer); server.close(); this.pending = null;
      if (!ok) { this.setPoe({ lastError: 'OAuth state mismatch — try again.' }); return; }
      try {
        const body = new URLSearchParams({ client_id: CLIENT_ID, grant_type: 'authorization_code', code, redirect_uri: `http://localhost:${port}`, scope: SCOPES.join(' '), code_verifier: verifier });
        const tok = await this.tokenRequest(body);
        this.setPoe({ accessToken: tok.access_token, refreshToken: tok.refresh_token, expiry: Date.now() + tok.expires_in * 1000, lastError: null });
      } catch (e) { this.setPoe({ lastError: 'Login failed: ' + e.message }); }
    });
    return { url };
  }

  logout() { this.setPoe({ accessToken: null, refreshToken: null, expiry: 0, character: null, autoSync: false }); }

  async tokenRequest(body) {
    const r = await fetch(TOKEN_URL, { method: 'POST', headers: { 'Content-Type': 'application/x-www-form-urlencoded', 'User-Agent': this.userAgent }, body: body.toString() });
    const text = await r.text();
    if (!r.ok) throw new Error(`token endpoint ${r.status}: ${text.slice(0, 200)}`);
    return JSON.parse(text);
  }

  async token() {
    const p = this.poe;
    if (!p.refreshToken) throw Object.assign(new Error('Not connected to a PoE account.'), { status: 401 });
    if (p.accessToken && p.expiry > Date.now() + 60_000) return p.accessToken;
    const tok = await this.tokenRequest(new URLSearchParams({ client_id: CLIENT_ID, grant_type: 'refresh_token', refresh_token: p.refreshToken }));
    this.setPoe({ accessToken: tok.access_token, refreshToken: tok.refresh_token || p.refreshToken, expiry: Date.now() + tok.expires_in * 1000 });
    return tok.access_token;
  }

  // GGG rate limits are per policy (PoB: "character-list-request-limit-poe2" vs "character-request-limit-poe2").
  policyOf(endpoint) { return /^\/character\/poe2\/./.test(endpoint) ? 'character' : 'list'; }
  blockedFor(policy) { return Math.max(0, (this.blocked?.[policy] || 0) - Date.now()); }
  get blockedUntil() { return Math.max(0, ...Object.values(this.blocked || {})); }
  set blockedUntil(_) { /* legacy field; per-policy now */ }

  readLimits(policy, h) {
    // X-Rate-Limit-Rules: "Ip,Account"; X-Rate-Limit-Account: "hits:period:restrict,..."; ...-State: "hits:period:activeRestriction,..."
    this.blocked = this.blocked || {};
    let until = 0;
    for (const rule of (h.get('x-rate-limit-rules') || '').split(',').map((x) => x.trim()).filter(Boolean)) {
      const limits = (h.get(`x-rate-limit-${rule.toLowerCase()}`) || '').split(',').filter(Boolean).map((x) => x.split(':').map(Number));
      const states = (h.get(`x-rate-limit-${rule.toLowerCase()}-state`) || '').split(',').filter(Boolean).map((x) => x.split(':').map(Number));
      states.forEach(([hits, period, active], i) => {
        if (active > 0) until = Math.max(until, Date.now() + active * 1000);
        else if (limits[i] && hits >= limits[i][0]) until = Math.max(until, Date.now() + period * 1000);
      });
    }
    this.blocked[policy] = until;
  }

  async get(endpoint, retried = false) {
    const policy = this.policyOf(endpoint);
    let wait = this.blockedFor(policy);
    if (wait > 30_000) throw Object.assign(new Error(`Rate limited by GGG — retry in ${Math.ceil(wait / 1000)} s.`), { status: 429 });
    if (wait > 0) await new Promise((res) => setTimeout(res, wait + 250)); // short waits: just wait them out
    const r = await fetch(API + endpoint, { headers: { Authorization: 'Bearer ' + (await this.token()), 'User-Agent': this.userAgent } });
    if (r.status === 401 && !retried) { this.setPoe({ expiry: 0 }); return this.get(endpoint, true); }
    this.readLimits(policy, r.headers);
    if (r.status === 429) {
      wait = Number(r.headers.get('retry-after') || 60);
      this.blocked[policy] = Math.max(this.blocked[policy] || 0, Date.now() + wait * 1000);
      throw Object.assign(new Error(`Rate limited by GGG — retry in ${wait} s.`), { status: 429 });
    }
    const text = await r.text();
    if (!r.ok) throw Object.assign(new Error(`PoE API ${r.status}: ${text.slice(0, 200)}`), { status: 502 });
    return JSON.parse(text);
  }

  async characters() {
    const j = await this.get('/character/poe2');
    return (j.characters || []).map((c) => ({ name: c.name, class: c.class, level: c.level, league: c.league, current: !!c.current }));
  }
  async character(name) { return this.get('/character/poe2/' + encodeURIComponent(name)); }
}

function listen(port) {
  return new Promise((resolve, reject) => {
    const s = http.createServer();
    s.once('error', reject);
    s.listen(port, '127.0.0.1', () => resolve(s));
  });
}

export function defaultUserAgent(pobDir) {
  // Path of Building sends "Path of Building/<version>"; mirror it since this is PoB's flow.
  try {
    const m = /<Version number="([^"]+)"/.exec(fs.readFileSync(path.join(pobDir, 'manifest.xml'), 'utf8'));
    if (m) return 'Path of Building/' + m[1];
  } catch { /* manifest not checked out */ }
  return 'Path of Building/0.0';
}
