// Exploratory: combat profile, relevant situations and stat probes for the user's character. Run: node test/combat-probe.mjs
import fs from 'node:fs';
import { PobEngine } from '../pob-bridge/client.mjs';

const fx = (f) => fs.readFileSync(new URL('./fixtures/' + f, import.meta.url), 'utf8');
const pob = new PobEngine();
const dps = (o) => o.FullDPS || o.CombinedDPS || (o.TotalDPS || 0) + (o.TotalDot || 0);
try {
  const zlib = await import('node:zlib');
  const xml = zlib.inflateSync(Buffer.from(fx('user-build.txt').trim().replace(/-/g, '+').replace(/_/g, '/'), 'base64')).toString();
  await pob.call('load', { xml });
  await pob.call('setConfig', { values: { resistancePenalty: -20 } });
  const keys = await pob.call('outputKeys', { pattern: '.' });
  console.log('KEYS', Object.keys(keys).length, JSON.stringify(Object.keys(keys).filter((k) => /Cold|Phys|Freeze|Chill|Shock|Ignite|Average|HitChance|Min$|Max$|Electro|Pin|Break|Armour/.test(k)).sort()));
  let t = Date.now();
  const c = await pob.call('combat');
  console.log('combat()', Date.now() - t, 'ms  skill', c.skill, JSON.stringify(c.flags));
  console.log('types', JSON.stringify(c.types), 'ailments', JSON.stringify(c.ailments), 'boss', c.enemyIsBoss);
  console.log('relevant situations:'); for (const r of c.relevant) console.log(`  ${r.on ? '[x]' : '[ ]'} ${r.var} — ${r.label} ${r.sources.length ? '← ' + r.sources.join(', ') : ''}`);
  t = Date.now();
  const sets = c.relevant.map((r) => ({ name: r.var, values: { [r.var]: true } }));
  sets.push({ name: 'boss', values: { enemyIsBoss: 'Boss' } }, { name: 'normal', values: { enemyIsBoss: 'None' } });
  const sc = await pob.call('scenarios', { sets });
  console.log(`scenarios x${sets.length}`, Date.now() - t, 'ms; base dps', dps(sc.base).toFixed(1));
  for (const s of sc.sets) console.log(`  ${s.name.padEnd(36)} dps ${dps(s.stats).toFixed(1)}  (${((dps(s.stats) / dps(sc.base) - 1) * 100).toFixed(1)}%)  ehp ${Math.round(s.stats.TotalEHP)}`);
  t = Date.now();
  const lines = ['25% increased Cold Damage', '25% increased Physical Damage', '25% increased Projectile Damage', '10% increased Attack Speed', 'Adds 5 to 10 Cold Damage to Attacks', 'Adds 5 to 10 Physical Damage to Attacks', '+100 to Accuracy Rating', '30% increased Critical Hit Chance', '20% increased Critical Damage Bonus', '+1 to Level of all Projectile Skills', '+50 to maximum Life', '+20% to Cold Resistance'];
  const pr = await pob.call('probeStats', { lines });
  console.log(`probes x${lines.length}`, Date.now() - t, 'ms');
  lines.forEach((l, i) => console.log(`  ${l.padEnd(42)} dps ${((dps(pr.lines[i]) / dps(pr.base) - 1) * 100).toFixed(1)}%  ehp ${((pr.lines[i].TotalEHP / pr.base.TotalEHP - 1) * 100).toFixed(1)}%`));
} finally { pob.stop(); }
