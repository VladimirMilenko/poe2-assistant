// Turns Path of Building numbers into verdicts and ranked advice.
// "value" of a change = 1.0·ln(DPS ratio) + 0.8·ln(EHP ratio) + 1.5·Δmovement speed  (≈ % gain, scale-free)
import type { Analysis, CompareResult, Stats } from './types';

export const W = { dps: 1, ehp: 0.8, ms: 1.5 };
export const dpsOf = (s?: Stats | null) => (s ? s.FullDPS || s.CombinedDPS || (s.TotalDPS || 0) + (s.TotalDot || 0) : 0);
const ehpOf = (s?: Stats | null) => (s ? s.TotalEHP || (s.Life || 0) + (s.EnergyShield || 0) : 0);
const msOf = (s?: Stats | null) => (s ? s.EffectiveMovementSpeedMod || s.MovementSpeedMod || 1 : 1);
const ratio = (a: number, b: number) => Math.log((a + 1) / (b + 1));

export interface Delta {
  value: number; dpsPct: number; ehpPct: number; life: number; es: number; mana: number; msPct: number;
  res: { fire: number; cold: number; lightning: number; chaos: number };
  attrProblems: string[]; spiritProblem: string | null;
}
export function delta(after: Stats, before: Stats): Delta {
  const d = (k: keyof Stats) => (after[k] || 0) - (before[k] || 0);
  const attrProblems: string[] = [];
  for (const [a, r, label] of [['Str', 'ReqStr', 'Strength'], ['Dex', 'ReqDex', 'Dexterity'], ['Int', 'ReqInt', 'Intelligence']] as const) {
    const have = after[a] || 0, need = after[r] || 0, hadOk = (before[a] || 0) >= (before[r] || 0);
    if (need > have && hadOk) attrProblems.push(`${label} would drop to ${Math.round(have)} but you need ${Math.round(need)}`);
  }
  const su = after.SpiritUnreserved, sb = before.SpiritUnreserved;
  const spiritProblem = su != null && su < 0 && !(sb != null && sb < 0) ? `you'd be ${Math.round(-su)} spirit short` : null;
  return {
    value: W.dps * ratio(dpsOf(after), dpsOf(before)) + W.ehp * ratio(ehpOf(after), ehpOf(before)) + W.ms * (msOf(after) - msOf(before)),
    dpsPct: (dpsOf(after) / Math.max(dpsOf(before), 0.01) - 1) * 100,
    ehpPct: (ehpOf(after) / Math.max(ehpOf(before), 1) - 1) * 100,
    life: d('Life'), es: d('EnergyShield'), mana: d('Mana'), msPct: (msOf(after) - msOf(before)) * 100,
    res: { fire: d('FireResist'), cold: d('ColdResist'), lightning: d('LightningResist'), chaos: d('ChaosResist') },
    attrProblems, spiritProblem,
  };
}

export const signed = (x: number, digits = 0) => (x >= 0 ? '+' : '') + x.toFixed(digits);
export function impactText(d: Delta) {
  const parts: string[] = [];
  if (Math.abs(d.dpsPct) >= 0.5) parts.push(`damage ${signed(d.dpsPct)}%`);
  if (Math.abs(d.ehpPct) >= 0.5) parts.push(`tankiness ${signed(d.ehpPct)}%`);
  if (Math.abs(d.msPct) >= 0.5) parts.push(`movement ${signed(d.msPct)}%`);
  return parts.join(', ') || 'no real change';
}

// ───────── per-slot value (PoB): current item vs empty slot vs realistic rare at your level ─────────
export interface SlotValue { slot: string; current: number; realistic: number | null; efficiency: number | null; upgrade: Delta | null }
export function slotValues(a: Analysis): SlotValue[] {
  if (!a.slots) return [];
  const base = a.slots.base;
  return Object.entries(a.slots.slots).map(([slot, e]) => {
    const current = delta(base, e.empty).value;
    const realistic = e.ideal ? delta(e.ideal, e.empty).value : null;
    const upgrade = e.ideal ? delta(e.ideal, base) : null;
    const efficiency = realistic && realistic > 0.005 ? Math.max(0, Math.min(1, current / realistic)) : null;
    return { slot, current, realistic, efficiency, upgrade };
  });
}

// ───────── off-build passives: what to refund ─────────
export interface RefundBranch { id: number; name: string; ids: number[]; points: number; loss: Delta; ascendancy?: string }
export interface Connector { id: number; name: string; keeps: string[] }
/** Off-build passives grouped into refundable branches (least valuable first) and connectors you need to keep. */
export function refundPlan(a: Analysis): { branches: RefundBranch[]; connectors: Connector[] } {
  const r = a.divergence?.refunds;
  if (!r) return { branches: [], connectors: [] };
  const connectors = r.nodes.filter((n) => n.connector).map((n) => ({ id: n.id, name: n.name, keeps: n.keeps || [] }));
  const cands = r.nodes.filter((n) => !n.connector && n.branchIds && n.without).sort((x, y) => y.branchIds!.length - x.branchIds!.length);
  const covered = new Set<number>(), branches: RefundBranch[] = [];
  for (const n of cands) {
    if (n.branchIds!.every((id) => covered.has(id))) continue; // already part of a bigger branch
    n.branchIds!.forEach((id) => covered.add(id));
    branches.push({ id: n.id, name: n.name, ids: n.branchIds!, points: n.branchIds!.length, loss: delta(r.base, n.without!), ascendancy: n.ascendancy });
  }
  return { branches: branches.sort((x, y) => x.loss.value - y.loss.value), connectors };
}

// ───────── new drop verdict ─────────
export type VerdictKind = 'BIG UPGRADE' | 'UPGRADE' | 'SIDEGRADE' | 'DOWNGRADE' | 'KEEP FOR LATER' | "CAN'T USE";
export interface DropVerdict {
  kind: VerdictKind; slot: string; delta: Delta; reasons: string[]; vsRealistic: number | null; vsPlan: number | null; reqLevel: number;
  alternatives: { slot: string; delta: Delta }[];
}
export function dropVerdict(c: CompareResult, a: Analysis): DropVerdict | null {
  if (!c || c.error || !c.results?.length) return null;
  const level = a.you?.state.level || 1;
  const scored = c.results.map((r) => ({ slot: r.slot, valid: r.valid, delta: delta(r.stats, c.base) })).sort((x, y) => (y.valid ? 1 : 0) - (x.valid ? 1 : 0) || y.delta.value - x.delta.value);
  const best = scored[0];
  const reasons: string[] = [];
  const reqLevel = c.item.req?.level || 0;
  let kind: VerdictKind;
  const v = best.delta.value;
  if (!best.valid) { kind = "CAN'T USE"; reasons.push('This item type doesn\'t fit that slot for your character.'); }
  else if (v > 0.08) kind = 'BIG UPGRADE';
  else if (v > 0.02) kind = 'UPGRADE';
  else if (v > -0.02) kind = 'SIDEGRADE';
  else kind = 'DOWNGRADE';
  if (reqLevel > level && kind !== "CAN'T USE") {
    reasons.unshift(`Needs level ${reqLevel} (you're ${level}).`);
    if (v > 0.02) kind = 'KEEP FOR LATER';
  }
  if (best.delta.attrProblems.length || best.delta.spiritProblem) reasons.push(...best.delta.attrProblems.map((x) => 'Careful: ' + x + '.'), ...(best.delta.spiritProblem ? ['Careful: ' + best.delta.spiritProblem + '.'] : []));
  const slotE = a.slots?.slots[best.slot];
  let vsRealistic: number | null = null, vsPlan: number | null = null;
  if (slotE?.ideal) {
    const realistic = delta(slotE.ideal, slotE.empty).value;
    const cand = delta(c.results.find((r) => r.slot === best.slot)!.stats, slotE.empty).value;
    if (realistic > 0.005) vsRealistic = cand / realistic;
  }
  const planIt = a.divergence?.planItems[best.slot];
  if (planIt) {
    const planGain = delta(planIt.stats, planIt.base).value;
    if (planGain > 0.005) vsPlan = Math.max(0, v) / planGain;
  }
  return { kind, slot: best.slot, delta: best.delta, reasons, vsRealistic, vsPlan, reqLevel, alternatives: scored.slice(1).map((s) => ({ slot: s.slot, delta: s.delta })) };
}

// ───────── advice ─────────
export type Area = 'defence' | 'gear' | 'skills' | 'gems' | 'passives' | 'attributes' | 'build';
export type AdviceTab = 'gear' | 'skills' | 'passives' | 'stats' | 'setup';
export interface Advice {
  id: string; area: Area; title: string; why?: string; how?: string; detail?: string;
  impact?: Delta; impactNote?: string; score: number; tab: AdviceTab;
}

const SLOTN: Record<string, string> = { 'Weapon 1': 'weapon', 'Weapon 2': 'off-hand', 'Ring 1': 'left ring', 'Ring 2': 'right ring' };
const slotN = (x: string) => SLOTN[x] || x.toLowerCase();
const an = (w: string) => (/^[aeiou]/i.test(w) ? 'an ' : 'a ') + w;
const list = (xs: string[]) => (xs.length <= 1 ? xs.join('') : xs.slice(0, -1).join(', ') + ' and ' + xs[xs.length - 1]);

export function buildAdvice(a: Analysis): Advice[] {
  const out: Advice[] = [];
  const you = a.you?.state; if (!you) return out;
  const s = you.stats, level = you.level;
  const push = (x: Advice) => out.push(x);

  // defences
  const low = (['Fire', 'Cold', 'Lightning'] as const).map((e) => [e, Math.round(s[`${e}Resist`] || 0)] as const).filter(([, v]) => v < 75);
  if (low.length) {
    const gap = low.reduce((t, [, v]) => t + (75 - v), 0);
    push({
      id: 'res', area: 'defence', tab: 'gear', score: 0.05 + gap / 400,
      title: `Raise your ${list(low.map(([e]) => e.toLowerCase()))} resistance`,
      why: `You're at ${low.map(([e, v]) => `${e.toLowerCase()} ${v}%`).join(', ')}. Elemental hits hurt a lot more below 75%.`,
      how: 'Look for resistance rolls on rings, belt, boots and helmet. Socket resistance runes into empty sockets.',
    });
  }
  if ((s.ChaosResist || 0) < 0 && level >= 50) push({ id: 'chaos', area: 'defence', tab: 'gear', score: 0.04, title: 'Chaos resistance is negative', why: `It's ${Math.round(s.ChaosResist || 0)}%. Poison and chaos damage hit hard in later content.`, how: 'Pick up chaos resistance on rings, amulet or belt when you can.' });
  if (s.SpiritUnreserved != null && s.SpiritUnreserved < 0) push({
    id: 'spirit', area: 'skills', tab: 'skills', score: 0.2,
    title: 'One of your buffs is switched off (not enough spirit)',
    why: `Your persistent skills need ${Math.round(-s.SpiritUnreserved)} more spirit than you have, so at least one of them isn't active.`,
    how: 'Remove one herald/aura/buff, or find +Spirit on body armour, amulet or sceptre.',
  });
  for (const [k, r, label] of [['Str', 'ReqStr', 'Strength'], ['Dex', 'ReqDex', 'Dexterity'], ['Int', 'ReqInt', 'Intelligence']] as const) {
    if ((s[r] || 0) > (s[k] || 0)) push({
      id: 'attr-' + k, area: 'attributes', tab: 'stats', score: 0.25,
      title: `You need more ${label}`,
      why: `You have ${Math.round(s[k] || 0)} but your gear or gems need ${Math.round(s[r] || 0)}. Items or gems below their requirement don't work properly.`,
      how: `Take ${label} passives or wear gear with +${label}.`,
    });
  }

  // combat: misses, and the stat that helps your damage most (both measured by PoB on your character)
  const cb = a.combat;
  if (cb) {
    const hc = cb.profile.ailments.HitChance;
    const acc = cb.probes.find((p) => /Accuracy/.test(p.line));
    if (cb.profile.flags.attack && hc != null && hc < 90) push({
      id: 'accuracy', area: 'gear', tab: 'gear', score: 0.05 + (90 - hc) / 200,
      title: `You miss ${Math.round(100 - hc)}% of your attacks`,
      why: 'Every miss is lost damage, and accuracy falls behind as monsters get stronger.',
      how: 'Pick up accuracy on gloves, helmet, rings, amulet or the weapon, or accuracy passives.',
      impact: acc ? delta(acc.stats, cb.probeBase) : undefined, impactNote: acc ? acc.line : undefined,
    });
    const best = cb.probes.map((p) => ({ p, d: delta(p.stats, cb.probeBase) })).filter((x) => x.d.dpsPct > 2).sort((x, y) => y.d.dpsPct - x.d.dpsPct);
    if (best.length) push({
      id: 'best-stat', area: 'gear', tab: 'gear', score: 0.04,
      title: `Your best damage stat right now: ${best[0].p.line.replace(/^\+?\d+%? (to |increased )?/i, '').replace(/^Adds \d+ to \d+ /, 'added ')}`,
      why: `Measured on your character: ${best.slice(0, 3).map((x) => `${x.p.line} → +${x.d.dpsPct.toFixed(1)}% damage`).join('; ')}.`,
      how: 'Prefer these when choosing between items — the gear suggestions already do.',
    });
  }

  // gem levels
  const groups = a.you?.details.groups || [];
  const under = groups.flatMap((g) => g.gems.filter((x) => !x.support && x.maxLevel && x.maxLevel > x.level));
  if (under.length) {
    const imp = a.gemLevelImpact ? delta(a.gemLevelImpact.after, a.gemLevelImpact.before) : undefined;
    push({
      id: 'gems', area: 'gems', tab: 'skills', score: Math.max(0.05, imp ? imp.value : 0),
      title: `Level up ${under.length} skill gem${under.length > 1 ? 's' : ''}`,
      why: `${list(under.slice(0, 4).map((x) => `${x.name} (${x.level} → ${x.maxLevel})`))}${under.length > 4 ? ' and more' : ''} can be higher at your level.`,
      how: 'Use Uncut Skill Gems of the higher level on them (from drops or the vendor).',
      impact: imp, impactNote: imp ? 'main skill only' : undefined,
    });
  }

  const dv = a.divergence;
  if (dv) {
    if (!dv.classMatch || !dv.ascendancyMatch) push({ id: 'asc', area: 'build', tab: 'setup', score: 0.5, title: 'Your class doesn\'t match the target build', why: `You're ${you.ascendancy || you.className}, the build is ${a.plan?.state.ascendancy || a.plan?.state.className}. Most comparisons won't make sense.`, how: 'Check you picked the right character and build in Setup.' });
    // main skill: the best supports that fit your sockets (PoB-measured), not "everything the build uses"
    const sp = dv.supportPlan;
    if (sp) {
      const d = delta(sp.after, sp.before);
      const sockets = `${sp.slots} support socket${sp.slots === 1 ? '' : 's'}`;
      if (sp.add.length && d.value > 0.005) {
        const steps = sp.add.map((x, i) => (sp.remove[i] ? `replace ${sp.remove[i]} with ${x}` : `add ${x}`));
        for (const r of sp.remove.slice(sp.add.length)) steps.push(`remove ${r}`);
        push({
          id: 'supports', area: 'skills', tab: 'skills', score: d.value,
          title: `Better supports for ${sp.skill}`,
          why: `With your ${sockets}, this is the strongest combination available at your level.`,
          how: cap(list(steps)) + '.',
          impact: d,
        });
      }
      if (sp.planSupportCount > sp.slots) push({
        id: 'sockets', area: 'skills', tab: 'skills', score: 0.04,
        title: `Add a support socket to ${sp.skill}`,
        why: `The build runs ${sp.planSupportCount} supports on it; you have ${sockets}${sp.socketsKnown ? '' : ' (as far as we can tell)'}. Each extra socket fits one more support.`,
        how: "Use a Jeweller's Orb on the skill gem.",
      });
      if (sp.later.length) push({
        id: 'supports-later', area: 'skills', tab: 'skills', score: 0.01,
        title: `Supports for ${sp.skill} that unlock later`,
        why: list(sp.later.map((x) => `${x.name} (level ${x.level})`)) + '.',
      });
    }
    // other skills: only supports you can use now, and only "add" when there's a free socket
    for (const sk of dv.skills.filter((x) => x.have && !x.inPlanMain && (x.missingSupports.length || x.tierUpgrades.length))) {
      const free = sk.slots != null ? Math.max(0, sk.slots - sk.used) : 0;
      const ups = sk.tierUpgrades.map((t) => `upgrade ${t.from} to ${t.to}`);
      const adds = sk.missingSupports.slice(0, free).map((x) => 'add ' + x);
      const swaps = free < sk.missingSupports.length ? [`consider swapping in ${list(sk.missingSupports.slice(free))} (sockets are full)`] : [];
      push({
        id: 'sup-' + sk.skill, area: 'skills', tab: 'skills', score: 0.03,
        title: `Adjust the supports on ${sk.skill}`,
        why: sk.slots != null ? `${sk.used} of ${sk.slots} support sockets used.` : undefined,
        how: cap(list([...ups, ...adds, ...swaps])) + '.',
      });
    }
    const missingSkills = dv.skills.filter((x) => !x.have).map((x) => x.skill);
    if (missingSkills.length) push({ id: 'skills-missing', area: 'skills', tab: 'skills', score: 0.03, title: `The build also uses ${missingSkills.length} skill${missingSkills.length > 1 ? 's' : ''} you don't have yet`, why: list(missingSkills) + '.', how: 'Add them as you get the gems and enough spirit; some are meant for later.' });
    if (dv.offPlanSkills.length) push({ id: 'skills-off', area: 'skills', tab: 'skills', score: 0.01, title: `You use ${dv.offPlanSkills.length} skill${dv.offPlanSkills.length > 1 ? 's' : ''} the build doesn't`, why: list(dv.offPlanSkills) + '.', how: "Fine for levelling — swap to the build's setup when it's stronger." });

    const base = dv.base;
    const nexts = dv.missingNodes.filter((n) => n.pathStats && n.pathLen && !n.ascendancy).map((n) => ({ n, d: delta(n.pathStats!, base) })).filter((x) => x.d.value > 0.005)
      .sort((x, y) => y.d.value / y.n.pathLen! - x.d.value / x.n.pathLen!).slice(0, 3);
    if (nexts.length) push({
      id: 'passives-next', area: 'passives', tab: 'passives', score: nexts[0].d.value / Math.max(1, nexts[0].n.pathLen! / 4),
      title: `Spend your next passive points toward ${nexts[0].n.name}`,
      why: `It's the best-value notable in the build from where your tree is now (${nexts[0].n.pathLen} points).`,
      how: nexts.length > 1 ? `After that: ${list(nexts.slice(1).map((x) => `${x.n.name} (${x.n.pathLen} points)`))}.` : undefined,
      impact: nexts[0].d,
    });
    // off-build passives: refund the ones that give (almost) nothing; mention the useful ones to keep for now
    const rp = refundPlan(a);
    const cheap = rp.branches.filter((b) => b.loss.value < 0.01);
    const useful = rp.branches.filter((b) => b.loss.value >= 0.01);
    if (cheap.length) {
      const pts = cheap.reduce((t, b) => t + b.points, 0);
      push({
        id: 'passives-off', area: 'passives', tab: 'passives', score: 0.03 + pts * 0.01,
        title: `Refund ${pts} off-build passive point${pts > 1 ? 's' : ''}`,
        why: `${list(cheap.map((b) => (b.points > 1 ? `${b.name} (+${b.points - 1} on that branch)` : b.name)))} — not in the build and they add almost nothing now.`,
        how: "Respec them (gold) and spend the points on the build's next notables.",
        detail: useful.length ? `Keep for now (they still help): ${list(useful.map((b) => b.name))}.` : undefined,
      });
    }

    for (const [slot, p] of Object.entries(dv.planItems)) {
      if ((p.item.req?.level || 0) > level) continue;
      const d = delta(p.stats, p.base);
      if (d.value > 0.03) push({
        id: 'planitem-' + slot, area: 'gear', tab: 'gear', score: d.value,
        title: `Get the build's ${slotN(slot)} — you can already wear it`,
        why: `${p.item.rarity === 'UNIQUE' ? (p.item.title || p.item.name) : an(p.item.baseName).replace(/^a/, 'A') + ' like the build\'s'} needs level ${p.item.req.level}.`,
        how: p.item.rarity === 'UNIQUE' ? 'Buy it on trade or keep an eye out for it.' : 'Craft or buy one with the same kind of stats (see the Gear tab).',
        impact: d,
      });
    }
  }

  for (const sv of slotValues(a).filter((x) => x.upgrade && x.upgrade.value > 0.03).sort((x, y) => y.upgrade!.value - x.upgrade!.value).slice(0, 4)) {
    const es = a.items?.slots[sv.slot];
    push({
      id: 'gear-' + sv.slot, area: 'gear', tab: 'gear', score: sv.upgrade!.value * 0.9,
      title: `Upgrade your ${slotN(sv.slot)}`,
      why: `A normal level-${level} rare would be clearly better than what you wear.`,
      how: es?.ideal ? `Look for ${an(es.ideal.base.n)} with ${list(es.ideal.affixes.slice(0, 3).map((x) => x.text.replace(/\(([\d.]+)-([\d.]+)\)/g, '$1–$2')))}.` : undefined,
      impact: sv.upgrade!,
    });
  }
  return out.sort((x, y) => y.score - x.score);
}
const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
