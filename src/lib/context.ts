// Compact text of the analysis for the AI coach.
import { buildAdvice, delta, dpsOf, impactText, slotValues } from './assess';
import type { Analysis, CompareResult, ItemSummary, Stats } from './types';

const r = (x?: number) => (x == null ? '?' : Math.round(x));
export function statLine(s: Stats) {
  return `DPS ${r(dpsOf(s))}, Life ${r(s.Life)}, ES ${r(s.EnergyShield)}, Mana ${r(s.Mana)}, EHP ${r(s.TotalEHP)}, Spirit unreserved ${r(s.SpiritUnreserved)}, ` +
    `Res F/C/L/Ch ${r(s.FireResist)}/${r(s.ColdResist)}/${r(s.LightningResist)}/${r(s.ChaosResist)}, Str ${r(s.Str)}/${r(s.ReqStr)} Dex ${r(s.Dex)}/${r(s.ReqDex)} Int ${r(s.Int)}/${r(s.ReqInt)}, ` +
    `move ${s.EffectiveMovementSpeedMod ? Math.round((s.EffectiveMovementSpeedMod - 1) * 100) + '%' : '?'}`;
}
export function itemLine(it?: ItemSummary | null) {
  if (!it) return '(empty)';
  return `${it.rarity} ${it.title || it.name} (${it.baseName}, req ${it.req.level}): ` + it.lines.map((l) => (l.kind !== 'explicit' ? `(${l.kind}) ` : '') + l.text).join('; ');
}

export function analysisContext(a: Analysis) {
  const L: string[] = [];
  const you = a.you!;
  L.push(`# Character: ${you.state.ascendancy || you.state.className} level ${you.state.level}, main skill ${you.state.mainSkill || '?'}`);
  L.push('Stats (PoB): ' + statLine(you.state.stats));
  L.push('Skill groups: ' + you.details.groups.filter((g) => g.gems.length).map((g) => (g.main ? '*' : '') + g.gems.map((x) => `${x.name} ${x.level}${x.maxLevel && x.maxLevel > x.level ? '(max ' + x.maxLevel + ')' : ''}`).join(' + ')).join(' | '));
  L.push('Gear:'); for (const [slot, it] of Object.entries(you.details.items)) L.push(`  ${slot}: ${itemLine(it.summary)}`);
  if (a.plan) {
    L.push(`\n# Target build: ${a.plan.name} (${a.plan.state.ascendancy || a.plan.state.className}); endgame PoB stats: ${statLine(a.plan.state.stats)}`);
    L.push('Plan skills: ' + a.plan.details.groups.filter((g) => g.gems.length && !g.fromItem).map((g) => g.gems.map((x) => x.name).join(' + ')).join(' | '));
    if (Object.keys(a.plan.notes).length) L.push('Guide notes: ' + Object.entries(a.plan.notes).map(([s, n]) => `${s}: ${n}`).join(' / '));
    L.push('Plan gear:'); for (const [slot, it] of Object.entries(a.plan.details.items)) L.push(`  ${slot}: ${itemLine(it.summary)}`);
  }
  L.push('\n# Measured by PoB');
  for (const sv of slotValues(a)) if (sv.upgrade) L.push(`  ${sv.slot}: realistic level-${you.state.level} rare would give ${impactText(sv.upgrade)}; current item is ${sv.efficiency == null ? '?' : Math.round(sv.efficiency * 100) + '%'} of it`);
  if (a.items) for (const [slot, e] of Object.entries(a.items.slots)) if (e.ideal) L.push(`  ${slot} realistic rare: ${e.ideal.base.n} — ${e.ideal.affixes.map((x) => x.text).join('; ')}`);
  L.push('\n# Assistant findings (ranked)');
  for (const ad of buildAdvice(a)) L.push(`- [${ad.area}] ${ad.title}${ad.impact ? ' (' + impactText(ad.impact) + ')' : ''}${ad.why ? ' — ' + ad.why : ''}${ad.how ? ' How: ' + ad.how : ''}`);
  return L.join('\n');
}

export function dropContext(a: Analysis, c: CompareResult, slot: string) {
  const res = c.results.find((x) => x.slot === slot) || c.results[0];
  const d = delta(res.stats, c.base);
  return [
    `Character: ${a.you?.state.ascendancy || a.you?.state.className} level ${a.you?.state.level}, main skill ${a.you?.state.mainSkill}`,
    'Current stats: ' + statLine(c.base),
    `New item: ${itemLine(c.item)}`,
    `Currently in ${res.slot}: ${itemLine(res.current)}`,
    `With the new item (PoB): ${statLine(res.stats)}`,
    `Change: ${impactText(d)}; life ${Math.round(d.life)}, ES ${Math.round(d.es)}, res F/C/L/Ch ${d.res.fire}/${d.res.cold}/${d.res.lightning}/${d.res.chaos}. ${d.attrProblems.join(' ')} ${d.spiritProblem || ''}`,
    a.divergence?.planItems[res.slot] ? `Plan's item for this slot: ${itemLine(a.divergence.planItems[res.slot].item)}` : '',
  ].filter(Boolean).join('\n');
}
