// Plain-language helpers: turn PoB numbers into words a casual player can act on.
import { delta, type Delta } from './assess';
import type { Analysis } from './types';

export type Tab = 'home' | 'item' | 'combat' | 'gear' | 'skills' | 'passives' | 'stats' | 'setup';

export type ImpactLevel = 'Huge' | 'Big' | 'Medium' | 'Small';
export function impactLevel(value: number): ImpactLevel {
  return value >= 0.25 ? 'Huge' : value >= 0.1 ? 'Big' : value >= 0.03 ? 'Medium' : 'Small';
}
export const impactColor: Record<ImpactLevel, string> = { Huge: 'red', Big: 'orange', Medium: 'yellow', Small: 'gray' };

/** "+34% damage, +8% tankiness" — only the parts that matter. */
export function phrases(d: Delta, { withRes = true } = {}): { good: string[]; bad: string[] } {
  const good: string[] = [], bad: string[] = [];
  const add = (v: number, txt: string, threshold = 1) => { if (v >= threshold) good.push(txt.replace('#', '+' + Math.round(v))); else if (v <= -threshold) bad.push(txt.replace('#', String(Math.round(v)))); };
  add(d.dpsPct, '#% damage');
  add(d.ehpPct, '#% tankiness');
  add(d.msPct, '#% movement speed');
  if (withRes) {
    for (const e of ['fire', 'cold', 'lightning', 'chaos'] as const) add(d.res[e], `#% ${e} resistance`, 3);
  }
  if (!d.dpsPct && !d.ehpPct) add(d.life, '# life', 5);
  for (const p of d.attrProblems) bad.push(p);
  if (d.spiritProblem) bad.push(d.spiritProblem);
  return { good, bad };
}
export function summary(d: Delta) {
  const { good, bad } = phrases(d);
  return [...good, ...bad].join(', ') || 'no real change';
}

/** Gear rating = how much a typical level-appropriate rare would improve on it (PoB-measured), so it never contradicts the upgrade badge. */
export function gearRating(upgradeValue: number | null | undefined, hasItem: boolean): { label: string; color: string } {
  if (!hasItem) return { label: 'Empty', color: 'red' };
  if (upgradeValue == null) return { label: 'OK', color: 'gray' };
  if (upgradeValue < 0.03) return { label: 'Great', color: 'teal' };
  if (upgradeValue < 0.1) return { label: 'Good', color: 'green' };
  if (upgradeValue < 0.25) return { label: 'Okay', color: 'yellow' };
  return { label: 'Weak', color: 'orange' };
}
export const SLOT_NAME: Record<string, string> = { 'Weapon 1': 'weapon', 'Weapon 2': 'off-hand', 'Body Armour': 'body armour', 'Ring 1': 'left ring', 'Ring 2': 'right ring' };
export const slotName = (s: string) => SLOT_NAME[s] || s.toLowerCase();
export const article = (w: string) => (/^[aeiou]/i.test(w) ? 'an ' : 'a ') + w;

export interface Health { key: string; label: string; ok: boolean; text: string; tab: Tab }
export function healthChecks(a: Analysis): Health[] {
  const s = a.you!.state.stats;
  const out: Health[] = [];
  const low = (['Fire', 'Cold', 'Lightning'] as const).filter((e) => (s[`${e}Resist`] || 0) < 75);
  out.push({
    key: 'res', label: 'Resistances', ok: !low.length, tab: 'gear',
    text: low.length ? `${low.map((e) => `${e} ${Math.round(s[`${e}Resist`] || 0)}%`).join(', ')} — aim for 75%` : 'Fire, cold, lightning capped',
  });
  const spirit = s.SpiritUnreserved;
  out.push({ key: 'spirit', label: 'Spirit', ok: spirit == null || spirit >= 0, tab: 'skills', text: spirit != null && spirit < 0 ? `${Math.round(-spirit)} short — a buff/herald isn't running` : 'Enough for your buffs' });
  const attr = (['Str', 'Dex', 'Int'] as const).filter((k) => (s[`Req${k}`] || 0) > (s[k] || 0));
  out.push({ key: 'attr', label: 'Attributes', ok: !attr.length, tab: 'stats', text: attr.length ? attr.map((k) => `${k} ${Math.round(s[k] || 0)}/${Math.round(s[`Req${k}`] || 0)}`).join(', ') : 'All requirements met' });
  const gems = (a.you!.details.groups || []).flatMap((g) => g.gems.filter((x) => !x.support && x.maxLevel && x.maxLevel > x.level));
  out.push({ key: 'gems', label: 'Gem levels', ok: !gems.length, tab: 'skills', text: gems.length ? `${gems.length} gem${gems.length > 1 ? 's' : ''} can be levelled up` : 'All at the level you can use' });
  const ms = s.EffectiveMovementSpeedMod;
  out.push({ key: 'ms', label: 'Movement speed', ok: (ms || 1) >= 1.1 || a.you!.state.level < 10, tab: 'gear', text: ms ? `${ms >= 1 ? '+' : ''}${Math.round((ms - 1) * 100)}%` + ((ms || 1) < 1.1 ? ' — boots with movement speed help a lot' : '') : '–' });
  return out;
}

export interface Progress { passives?: { shared: number; plan: number }; supports?: { have: number; plan: number; skill: string }; weakSlots: number; slots: number }
export function planProgress(a: Analysis, ratings: { label: string }[]): Progress {
  const dv = a.divergence;
  const main = dv?.skills.find((x) => x.inPlanMain);
  const planMainGroup = a.plan?.details.groups.find((g) => g.main);
  const planSupports = planMainGroup ? planMainGroup.gems.filter((x) => x.support && x.name).length : 0;
  return {
    passives: dv ? { shared: dv.sharedNodes, plan: a.plan!.details.nodeIds.length } : undefined,
    supports: main && planSupports ? { have: planSupports - main.missingSupports.length - main.tierUpgrades.length, plan: planSupports, skill: main.skill } : undefined,
    weakSlots: ratings.filter((r) => r.label === 'Weak' || r.label === 'Empty').length,
    slots: ratings.length,
  };
}

export const GLOSSARY: Record<string, string> = {
  damage: 'Damage per second of your main skill, as Path of Building calculates it.',
  tankiness: 'Effective HP: how much damage you can take before dying, counting life, energy shield, armour, evasion and resistances.',
  resistance: 'Each elemental resistance should be 75% (the cap). Later acts lower your resistances, so check this as you progress.',
  spirit: 'Spirit powers persistent skills (heralds, auras, buffs). If you reserve more than you have, some of them are off.',
  attributes: 'Gear and gems need Strength/Dexterity/Intelligence. Below the requirement, they don\'t work properly.',
};

export const verdictText = (kind: string, slot: string, reqLevel: number) => ({
  'BIG UPGRADE': { title: 'Equip it — big upgrade', color: 'teal', icon: 'up' },
  UPGRADE: { title: 'Equip it', color: 'green', icon: 'up' },
  SIDEGRADE: { title: 'About the same — your call', color: 'yellow', icon: 'side' },
  DOWNGRADE: { title: 'Skip it', color: 'red', icon: 'down' },
  'KEEP FOR LATER': { title: `Keep it — usable at level ${reqLevel}`, color: 'blue', icon: 'later' },
  "CAN'T USE": { title: `Can't use it in ${slot}`, color: 'gray', icon: 'down' },
} as Record<string, { title: string; color: string; icon: string }>)[kind];

export { delta };
