// End-to-end: plan (.build) + character (PoB code) through the Assistant. Run: node test/assistant.test.mjs
import assert from 'node:assert';
import fs from 'node:fs';
import { PobEngine, pobInstalled } from '../pob-bridge/client.mjs';
import { Assistant } from '../pob-bridge/assistant.mjs';
import Engine from '../src/lib/engine.js';

if (!pobInstalled()) { console.log('PoB not installed — skipping'); process.exit(0); }
const fx = (f) => fs.readFileSync(new URL('./fixtures/' + f, import.meta.url), 'utf8');
const pob = new PobEngine();
const gd = new Engine.GameData(JSON.parse(fs.readFileSync(new URL('../data/gamedata.json', import.meta.url), 'utf8')));
const a = new Assistant(pob, gd);
const dps = (o) => (o && (o.FullDPS || o.CombinedDPS || o.TotalDPS)) || 0;
try {
  const t = Date.now();
  const r = await a.analyze({ plan: fx('target.build'), character: fx('user-build.txt'), act: '3' });
  console.log('analyze', Date.now() - t, 'ms, mode', r.mode);
  assert.equal(r.mode, 'character');
  assert.ok(r.plan && r.you && r.divergence);
  assert.ok(r.combat, 'combat profile present');
  assert.ok(dps(r.combat.clear) > dps(r.combat.boss), 'clearing damage > boss damage');
  assert.ok(r.combat.capabilities.shares.Cold > 0.5, 'cold build detected');
  assert.ok(r.combat.probes.length > 8, 'stat probes measured');
  console.log('combat: clear', dps(r.combat.clear).toFixed(1), 'boss', dps(r.combat.boss).toFixed(1), 'situations', r.combat.situations.length);
  console.log('you res (act 3):', r.you.state.stats.FireResist, r.you.state.stats.ColdResist, r.you.state.stats.LightningResist);
  console.log('gem level impact:', r.gemLevelImpact && [dps(r.gemLevelImpact.before), dps(r.gemLevelImpact.after)]);
  console.log('support impact:', r.divergence.supportImpact && [dps(r.divergence.supportImpact.before), dps(r.divergence.supportImpact.after)]);
  const top = r.divergence.missingNodes.filter((n) => n.pathStats).map((n) => ({ name: n.name, len: n.pathLen, gain: dps(n.pathStats) / dps(r.divergence.base) - 1 }))
    .sort((x, y) => y.gain / y.len - x.gain / x.len).slice(0, 5);
  console.log('best next notables (path-aware):', top.map((x) => `${x.name} (${x.len} pts, +${Math.round(x.gain * 100)}%)`).join('; '));
  console.log('skills:', r.divergence.skills.map((s) => `${s.skill}${s.have ? '' : ' [MISSING]'}${s.missingSupports.length ? ' -' + s.missingSupports.join('/') : ''}`).join(' | '));
  console.log('off-plan skills:', r.divergence.offPlanSkills.join(', '));
  console.log('slots:', Object.keys(r.slots.slots).join(', '));
  for (const [slot, e] of Object.entries(r.slots.slots)) {
    const cur = dps(r.slots.base), emp = dps(e.empty), ide = e.ideal ? dps(e.ideal) : null;
    console.log('   ', slot.padEnd(12), 'empty', Math.round(emp), 'current', Math.round(cur), 'realistic rare', ide == null ? '-' : Math.round(ide), '| EHP empty', Math.round(e.empty.TotalEHP), 'cur', Math.round(r.slots.base.TotalEHP), 'rare', e.ideal ? Math.round(e.ideal.TotalEHP) : '-', '|', r.items.slots[slot] ? r.items.slots[slot].ideal?.base.n : '');
  }
  console.log('skill tiers:', JSON.stringify(r.divergence.skills.filter(s=>s.tierUpgrades.length).map(s=>[s.skill,s.tierUpgrades])));
  // a drop
  const drop = `Item Class: Belts\nRarity: Rare\nGlyph Cord\nPlate Belt\n--------\nRequires: Level 24\n--------\nItem Level: 33\n--------\n+120 to Armour (implicit)\n--------\n+62 to maximum Life\n+31% to Fire Resistance\n+27% to Lightning Resistance`;
  const c = await a.compare({ key: r.key, raw: drop });
  const res0 = c.results[0];
  console.log(`drop belt -> ${res0.slot}: life ${c.base.Life} -> ${res0.stats.Life}, EHP ${Math.round(c.base.TotalEHP)} -> ${Math.round(res0.stats.TotalEHP)}, fire ${c.base.FireResist} -> ${res0.stats.FireResist}`);
  assert.ok(res0.stats.TotalEHP > c.base.TotalEHP);
  await assert.rejects(a.compare({ key: 'old', raw: drop }), /stale/);
  console.log('ASSISTANT OK');
} finally { pob.stop(); }
