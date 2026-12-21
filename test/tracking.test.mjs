// Character tracking pieces that don't need a real login. Run: node test/tracking.test.mjs
import assert from 'node:assert';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { ClientLogWatcher } from '../pob-bridge/clientlog.mjs';
import { PoeAccount } from '../pob-bridge/poeapi.mjs';

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'poe2-assist-'));
try {
  // 1) game log watcher
  const log = path.join(tmp, 'Client.txt');
  fs.writeFileSync(log, '2026/12/20 10:00:00 1 [INFO Client 1] : Kalandra (Mercenary) is now level 31\n');
  const w = new ClientLogWatcher();
  const events = [];
  w.on('level', (e) => events.push(['level', e])); w.on('area', (e) => events.push(['area', e]));
  assert.ok(w.start(log));
  assert.equal(w.last.level, 31, 'reads the latest level from the existing log');
  fs.appendFileSync(log, '2026/12/20 10:05:00 2 [INFO Client 1] : You have entered Clearfell.\n2026/12/20 10:09:00 3 [INFO Client 1] : Kalandra (Mercenary) is now level 32\n');
  await new Promise((r) => setTimeout(r, 1800));
  w.stop();
  assert.deepEqual(events.map((e) => e[0]), ['area', 'level']);
  assert.equal(events[1][1].level, 32);
  console.log('  ok  game log: level-ups and zones');

  // 2) OAuth login start: URL like PoB's, local redirect listener, state check
  const acc = new PoeAccount({ configFile: path.join(tmp, 'config.json'), userAgent: 'Path of Building/test' });
  const { url } = await acc.beginLogin();
  const u = new URL(url);
  assert.equal(u.searchParams.get('client_id'), 'pob');
  assert.equal(u.searchParams.get('code_challenge_method'), 'S256');
  assert.match(u.searchParams.get('scope'), /account:characters/);
  const port = acc.pending.server.address().port;
  assert.ok([49082, 49083, 49084].includes(port));
  assert.equal(u.searchParams.get('redirect_uri'), `http://localhost:${port}`, 'redirect_uri must be sent (PoB appends it)');
  const r = await fetch(`http://localhost:${port}/?code=abc&state=wrong`);
  assert.equal(r.status, 200);
  await new Promise((res) => setTimeout(res, 100));
  assert.match(acc.poe.lastError || '', /state mismatch/);
  assert.equal(acc.status().connected, false);
  console.log('  ok  OAuth login: PoB client + PKCE, redirect listener, state check');

  // 3) rate limits are tracked per policy and only block when a window is actually exhausted
  const H = (o) => new Headers(o);
  acc.readLimits('list', H({ 'x-rate-limit-rules': 'Ip,Account', 'x-rate-limit-account': '2:10:60', 'x-rate-limit-account-state': '1:10:0', 'x-rate-limit-ip': '10:60:120', 'x-rate-limit-ip-state': '1:60:0' }));
  assert.equal(acc.blockedFor('list'), 0, '1 of 2 used → not blocked');
  assert.equal(acc.blockedFor('character'), 0, 'other policy unaffected');
  acc.readLimits('list', H({ 'x-rate-limit-rules': 'Account', 'x-rate-limit-account': '2:10:60', 'x-rate-limit-account-state': '2:10:0' }));
  assert.ok(acc.blockedFor('list') > 9000 && acc.blockedFor('list') <= 10000, 'exhausted window → wait the period');
  assert.equal(acc.blockedFor('character'), 0, 'character download still allowed');
  acc.readLimits('character', H({ 'x-rate-limit-rules': 'Account', 'x-rate-limit-account': '5:60:300', 'x-rate-limit-account-state': '1:60:42' }));
  assert.ok(acc.blockedFor('character') > 41000, 'active restriction honoured');
  console.log('  ok  rate limits: per policy, exhausted windows and active restrictions');
  console.log('TRACKING OK');
} finally { fs.rmSync(tmp, { recursive: true, force: true }); }
