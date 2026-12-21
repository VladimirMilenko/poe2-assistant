// Combat understanding on top of Path of Building:
//  - infer which situations your build creates (chill/freeze/shock/ignite/armour break/…) from PoB's numbers for your main skill
//  - "clearing" vs "boss" presets → applied to PoB's Configuration so every calculation reflects real fights
//  - stat probes: measure what a typical roll of each stat does for YOU (PoB recalculation), used for priorities and item weights
import Engine from '../src/lib/engine.js';

const ELEMENTS = ['Physical', 'Fire', 'Cold', 'Lightning', 'Chaos'];
const dpsOf = (s) => (s ? s.FullDPS || s.CombinedDPS || (s.TotalDPS || 0) + (s.TotalDot || 0) : 0);
const ehpOf = (s) => (s ? s.TotalEHP || (s.Life || 0) + (s.EnergyShield || 0) : 0);
const msOf = (s) => (s ? s.EffectiveMovementSpeedMod || 1 : 1);
export const valueOf = (after, before) =>
  Math.log((dpsOf(after) + 1) / (dpsOf(before) + 1)) + 0.8 * Math.log((ehpOf(after) + 1) / (ehpOf(before) + 1)) + 1.5 * (msOf(after) - msOf(before));

export function damageShares(c) {
  const total = ELEMENTS.reduce((t, e) => t + (c.types[e] || 0), 0);
  return Object.fromEntries(ELEMENTS.map((e) => [e, total > 0 ? (c.types[e] || 0) / total : 0]));
}

/** What the build does to enemies, judged from PoB's numbers. */
export function capabilities(c) {
  const sh = damageShares(c), a = c.ailments || {};
  return {
    shares: sh,
    chill: sh.Cold > 0.05 || (a.CurrentChill || 0) > 0,
    freeze: (a.FreezeBuildupAvg || 0) > 0 || sh.Cold >= 0.3,
    freezeBosses: (a.FreezeBuildupAvg || 0) >= 25,
    shock: sh.Lightning > 0.05 || (a.CurrentShock || 0) > 0,
    electrocute: (a.ElectrocuteBuildupAvg || 0) > 0,
    ignite: (a.IgniteChance || 0) >= 5 || sh.Fire >= 0.3,
    armourBreak: (a.ArmourBreakPerHit || 0) > 0,
    poison: (a.PoisonChance || 0) >= 10,
    bleed: (a.BleedChance || 0) >= 10,
  };
}

// var → [clearing, boss] given capabilities. Vars not listed are "situational" (off unless you switch them on).
const RULES = {
  conditionEnemyChilled: (k) => [k.chill, k.chill],
  conditionEnemyChilledByYourHits: (k) => [k.chill, k.chill],
  conditionEnemyFrozen: (k) => [k.freeze, k.freezeBosses],
  conditionFrozenEnemyRecently: (k) => [k.freeze, k.freezeBosses],
  conditionEnemyBrittle: (k) => [k.chill, false],
  conditionEnemyShocked: (k) => [k.shock, k.shock],
  conditionEnemyElectrocuted: (k) => [k.electrocute, false],
  conditionEnemyIgnited: (k) => [k.ignite, k.ignite],
  conditionEnemyBurning: (k) => [k.ignite, k.ignite],
  conditionEnemyArmourBroken: (k) => [k.armourBreak, k.armourBreak],
  conditionEnemyPoisoned: (k) => [k.poison, k.poison],
  conditionEnemyBleeding: (k) => [k.bleed, k.bleed],
  conditionEnemyImmobilised: (k) => [k.freeze || k.electrocute, k.freezeBosses],
  conditionKilledRecently: () => [true, false],
  conditionEnemyMoving: () => [true, false],
  conditionEnemyFullLife: () => [false, false],
};
// always worth setting when plausible, even if no mod references them (e.g. shock makes enemies take more damage)
const CORE = ['conditionEnemyChilled', 'conditionEnemyFrozen', 'conditionEnemyShocked', 'conditionEnemyIgnited', 'conditionEnemyArmourBroken'];
export const MODES = { clear: { enemyIsBoss: 'None' }, boss: { enemyIsBoss: 'Boss' }, pinnacle: { enemyIsBoss: 'Pinnacle' } };

/** Configuration values for a mode, plus a description of each situation for the UI. */
export function presetFor(c, mode = 'clear', overrides = {}) {
  const k = capabilities(c);
  const idx = mode === 'clear' ? 0 : 1;
  const values = { ...MODES[mode] };
  const situations = [];
  const relevantVars = new Set(c.relevant.map((r) => r.var));
  for (const v of new Set([...CORE, ...relevantVars])) {
    const rule = RULES[v];
    const rel = c.relevant.find((r) => r.var === v);
    const auto = rule ? !!rule(k)[idx] : false;
    const on = v in overrides ? !!overrides[v] : auto;
    if (!rule && !rel) continue;
    values[v] = on;
    situations.push({ var: v, label: rel?.label || labelFor(v), auto, on, overridden: v in overrides, yourBuild: !!rule && rule(k).some(Boolean), referenced: !!rel, sources: rel?.sources || [] });
  }
  return { values, situations, capabilities: k };
}
const labelFor = (v) => v.replace(/^condition/, '').replace(/([A-Z])/g, ' $1').trim().replace(/^Enemy /, 'Enemy is ') + '?';

/** Probe catalogue for this build (typical rolls). */
export function probeLines(c, stats) {
  const sh = damageShares(c), f = c.flags || {};
  const els = ELEMENTS.filter((e) => sh[e] > 0.03);
  const L = new Set();
  for (const e of els) L.add(`25% increased ${e} Damage`);
  if (els.some((e) => e !== 'Physical' && e !== 'Chaos')) L.add('25% increased Elemental Damage');
  L.add('30% increased Critical Hit Chance'); L.add('20% increased Critical Damage Bonus');
  if (f.attack) {
    L.add('10% increased Attack Speed'); L.add('+100 to Accuracy Rating');
    for (const e of new Set(['Physical', ...els])) if (e !== 'Chaos') L.add(`Adds 5 to 10 ${e} Damage to Attacks`);
  }
  if (f.spell) { L.add('25% increased Spell Damage'); L.add('10% increased Cast Speed'); L.add('+1 to Level of all Spell Skills'); for (const e of els) if (e !== 'Physical') L.add(`+1 to Level of all ${e} Spell Skills`); }
  if (f.projectile) { L.add('25% increased Projectile Damage'); L.add('+1 to Level of all Projectile Skills'); }
  if (f.melee) { L.add('25% increased Melee Damage'); L.add('+1 to Level of all Melee Skills'); }
  if (f.area) L.add('20% increased Area of Effect');
  if (f.minion) { L.add('Minions deal 25% increased Damage'); L.add('+1 to Level of all Minion Skills'); }
  // defence & utility
  L.add('+50 to maximum Life');
  if ((stats.EnergyShield || 0) > 20) L.add('+40 to maximum Energy Shield');
  if ((stats.Armour || 0) > 50) L.add('+150 to Armour');
  if ((stats.Evasion || 0) > 50) L.add('+150 to Evasion Rating');
  for (const e of ['Fire', 'Cold', 'Lightning']) L.add(`+20% to ${e} Resistance`);
  L.add('10% increased Movement Speed');
  return [...L];
}

/** Turn probe results into PoB-measured item weights for the item engine (0–10 per stat template). */
export function probeWeights(lines, res, gd, level) {
  const unit = {};
  lines.forEach((line, i) => {
    const t = Engine.templ(line);
    if (Engine.resVector(t.key, 1)) return; // resistances are handled by the capped-resistance model
    const v = valueOf(res.lines[i], res.base);
    const ref = (gd && (gd.maxAt(t.key, null, level) || gd.maxAt(t.key, null, 100))) || t.value || 1;
    unit[t.key] = Math.max(0, v) * (ref / (t.value || 1));
    const local = /^adds # to # (\w+) damage to attacks$/.exec(t.key); // weapon-local flat damage behaves similarly
    if (local) unit[`adds # to # ${local[1]} damage`] = unit[t.key];
  });
  const max = Math.max(1e-6, ...Object.values(unit));
  return Object.fromEntries(Object.entries(unit).map(([k, v]) => [k, Math.min(10, (10 * v) / max)]));
}
