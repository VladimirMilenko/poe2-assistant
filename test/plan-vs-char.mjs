// Plan (.build from the in-game planner) vs current character (PoB code), all through PoB.
// Run: node test/plan-vs-char.mjs [path-to-.build]
import fs from 'node:fs';
import { PobEngine } from '../pob-bridge/client.mjs';
import { parseBuildFile } from '../pob-bridge/buildfile.mjs';

const buildPath = process.argv[2] || new URL('./fixtures/target.build', import.meta.url);
const plan = parseBuildFile(fs.readFileSync(buildPath, 'utf8'));
const charXml = fs.readFileSync(new URL('./fixtures/user-build.xml', import.meta.url), 'utf8');
const pob = new PobEngine();
const r1 = (x) => Math.round((x || 0) * 10) / 10;
const dps = (o) => o.FullDPS || o.CombinedDPS || o.TotalDPS || 0;
try {
  console.log('Plan file:', plan.name, plan.ascendancy, plan.passiveCount, 'passives; items', Object.keys(plan.items).join(', '));
  console.log('Guide notes:', JSON.stringify(plan.notes));
  const p = await pob.call('importBuildFile', { json: plan.json, items: plan.items });
  console.log('\nPLAN in PoB:', p.className, p.ascendancy, 'lvl', p.level, 'main', p.mainSkill, 'points', p.pointsUsed);
  console.log('  warnings', JSON.stringify(p.warnings), 'item errors', JSON.stringify(p.errors));
  console.log(`  Life ${r1(p.stats.Life)} ES ${r1(p.stats.EnergyShield)} DPS ${r1(dps(p.stats))} EHP ${Math.round(p.stats.TotalEHP)} res ${p.stats.FireResist}/${p.stats.ColdResist}/${p.stats.LightningResist}/${p.stats.ChaosResist}`);
  const pd = await pob.call('details');
  console.log('  skills:', pd.groups.map((g) => g.gems.map((x) => x.name + ' ' + x.level).join(' + ')).join(' | '));

  const c = await pob.call('load', { xml: charXml });
  const cd = await pob.call('details');
  console.log('\nYOU:', c.className, c.ascendancy, 'lvl', c.level, 'main', c.mainSkill, `DPS ${r1(dps(c.stats))} Life ${r1(c.stats.Life)}`);

  const planIds = new Set(pd.nodeIds.map(String)), youIds = new Set(cd.nodeIds.map(String));
  const missing = pd.nodes.filter((n) => !youIds.has(String(n.id)));
  const offPlan = cd.nodes.filter((n) => !planIds.has(String(n.id)));
  const offSmall = cd.nodeIds.filter((id) => !planIds.has(String(id))).length;
  console.log(`\nPassives: you ${cd.nodeIds.length}, plan ${pd.nodeIds.length}; shared ${cd.nodeIds.filter((id) => planIds.has(String(id))).length}; off-plan ${offSmall}`);
  const imp = await pob.call('nodeImpact', { add: missing.map((n) => n.id), remove: offPlan.map((n) => n.id) });
  const rows = missing.map((n) => { const o = imp.add[String(n.id)]; return o && { n, d: (dps(o) / Math.max(dps(imp.base), 0.01) - 1) * 100, e: (o.TotalEHP / imp.base.TotalEHP - 1) * 100 }; }).filter(Boolean).sort((a, b) => b.d + b.e - a.d - a.e);
  console.log('Plan notables you lack (value if taken now):');
  for (const r of rows.slice(0, 12)) console.log(`  ${r.n.name.padEnd(30)} ${r.n.ascendancy ? '(asc) ' : ''}DPS +${r1(r.d)}%  EHP +${r1(r.e)}%`);
  console.log('Your notables NOT in plan (value they give now):');
  for (const n of offPlan) { const o = imp.remove[String(n.id)]; if (o) console.log(`  ${n.name.padEnd(30)} DPS ${r1((dps(imp.base) / Math.max(dps(o), 0.01) - 1) * 100)}%  EHP ${r1((imp.base.TotalEHP / o.TotalEHP - 1) * 100)}%`); }

  // skill divergence
  const main = (d) => d.groups.find((g) => g.main) || d.groups[0];
  const pm = main(pd), ym = main(cd);
  console.log('\nMain skill plan:', pm.gems.map((g) => g.name).join(' + '));
  console.log('Main skill you :', ym.gems.map((g) => g.name).join(' + '));
  const text = pm.gems.map((g) => `${g.name} ${g.support ? 1 : Math.min(g.level, ym.gems[0].maxLevel || g.level)}/0  1`).join('\n');
  const si = await pob.call('skillImpact', { text });
  console.log(`Using the plan's supports (at your gem level): DPS ${r1(dps(si.before))} -> ${r1(dps(si.after))}`, si.error || '');

  // plan items on you
  console.log('\nPlan items equipped on you now (PoB):');
  for (const [slot, raw] of Object.entries(plan.items)) {
    const cmp = await pob.call('compare', { raw, slot });
    const r = cmp.results?.[0]; if (!r) { console.log('  ', slot, cmp.error); continue; }
    console.log(`  ${slot.padEnd(12)} DPS ${r1((dps(r.stats) / Math.max(dps(cmp.base), 0.01) - 1) * 100)}%  EHP ${r1((r.stats.TotalEHP / cmp.base.TotalEHP - 1) * 100)}%  (req lvl ${cmp.item.req.level})`);
  }
} finally { pob.stop(); }
