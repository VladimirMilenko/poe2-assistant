// Loads the user's real build through the PoB bridge and prints what PoB computes.  Run: node test/user-build.mjs
import fs from 'node:fs';
import { PobEngine } from '../pob-bridge/client.mjs';

const xml = fs.readFileSync(new URL('./fixtures/user-build.xml', import.meta.url), 'utf8');
const pob = new PobEngine();
const r1 = (x) => Math.round(x * 10) / 10;
try {
  const st = await pob.call('load', { xml });
  const s = st.stats;
  console.log(`${st.className} / ${st.ascendancy} lvl ${st.level}, main skill: ${st.mainSkill}, passives: ${st.pointsUsed}`);
  console.log(`Life ${r1(s.Life)}  ES ${r1(s.EnergyShield)}  Mana ${r1(s.Mana)}  Spirit ${s.Spirit} (unreserved ${s.SpiritUnreserved})  EHP ${Math.round(s.TotalEHP)}`);
  console.log(`DPS total ${r1(s.TotalDPS)} combined ${r1(s.CombinedDPS)} full ${r1(s.FullDPS)}  hit ${r1(s.AverageHit)} x ${r1(s.Speed)}/s  crit ${r1(s.CritChance)}%`);
  console.log(`Res F/C/L/Ch ${s.FireResist}/${s.ColdResist}/${s.LightningResist}/${s.ChaosResist}  Armour ${r1(s.Armour)} Evasion ${r1(s.Evasion)}  MS ${r1(s.EffectiveMovementSpeedMod)}`);
  console.log(`Attributes Str ${s.Str}/${s.ReqStr}  Dex ${s.Dex}/${s.ReqDex}  Int ${s.Int}/${s.ReqInt}   (have/required)`);
  const d = await pob.call('details');
  console.log('\nSkill groups:');
  for (const g of d.groups) console.log(` ${g.main ? '*' : ' '} [${g.slot || '-'}] ` + g.gems.map((x) => `${x.name}${x.support ? '' : ''} L${x.level}${x.maxLevel && x.maxLevel > x.level ? '(can be ' + x.maxLevel + ')' : ''}`).join(', ') + (g.enabled ? '' : ' (disabled)'));
  console.log('\nPassives:', JSON.stringify(d.counts));
  console.log('Notables/keystones/ascendancy:', d.nodes.map((n) => n.name + (n.ascendancy ? ' (asc)' : n.type === 'Keystone' ? ' (KS)' : '')).join(', '));
  console.log('\nGear:');
  for (const [slot, it] of Object.entries(d.items)) console.log(` ${slot.padEnd(12)} ${it.summary.rarity} ${it.summary.title || it.summary.name} — ${it.summary.baseName}  req ${it.summary.req.level}/${it.summary.req.str}s/${it.summary.req.dex}d/${it.summary.req.int}i`);
  // what does each notable give? (remove impact)
  const t = Date.now();
  const imp = await pob.call('nodeImpact', { remove: d.nodes.filter((n) => !n.ascendancy).map((n) => n.id) });
  const dps = (o) => o.FullDPS || o.CombinedDPS || o.TotalDPS || 0;
  console.log(`\nNotable value (removing each, ${Date.now() - t} ms):`);
  for (const n of d.nodes.filter((n) => !n.ascendancy)) {
    const o = imp.remove[String(n.id)]; if (!o) continue;
    console.log(`  ${n.name.padEnd(28)} DPS ${r1((dps(imp.base) / Math.max(dps(o), 0.01) - 1) * 100)}%  EHP ${r1((imp.base.TotalEHP / Math.max(o.TotalEHP, 1) - 1) * 100)}%`);
  }
} finally { pob.stop(); }
