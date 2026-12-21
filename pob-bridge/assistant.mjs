// Orchestrates Path of Building (PoE2) calls for the assistant: plan vs. your character, slot values, divergence,
// "what if" impacts, and new-drop comparisons. All game math comes from PoB; this file only sequences calls.
import crypto from 'node:crypto';
import zlib from 'node:zlib';
import { parseBuildFile, isBuildFile } from './buildfile.mjs';
import Engine from '../src/lib/engine.js';
import { presetFor, probeLines, probeWeights, valueOf } from './combat.mjs';

const SLOTS = ['Weapon 1', 'Weapon 2', 'Helmet', 'Body Armour', 'Gloves', 'Boots', 'Amulet', 'Ring 1', 'Ring 2', 'Belt'];
// Support tiers: "Ice Bite I" and "Ice Bite II" are the same support at different tiers.
const family = (name) => String(name || '').replace(/\s+(I|II|III|IV|V)$/, '');
const tierOf = (name) => { const m = /\s+(I|II|III|IV|V)$/.exec(name || ''); return m ? ['I', 'II', 'III', 'IV', 'V'].indexOf(m[1]) + 1 : 0; };

/** Support sockets per skill gem from the account character JSON (each skill gem lists its sockets). */
function socketsFromAccount(json) {
  const out = {};
  if (!json) return out;
  try {
    const c = JSON.parse(json);
    for (const g of (c.character || c).skills || []) if (!g.support && g.typeLine) out[g.typeLine] = (g.sockets || []).length;
  } catch { /* not account data */ }
  return out;
}

function baseInfo(b) { return b ? { n: b.n, ty: b.ty, st: b.st, req: b.req, imp: b.imp } : null; }
function serializeEngineSlot(s) {
  return {
    slot: s.slot, notes: s.notes, runes: s.runes, regex: s.regex, efficiency: s.efficiency, priority: s.priority,
    ideal: s.ideal ? { base: baseInfo(s.ideal.base), affixes: s.ideal.affixes } : null,
    bestBase: baseInfo(s.bestBase), altBases: (s.altBases || []).map(baseInfo),
  };
}

const sha = (x) => crypto.createHash('sha1').update(typeof x === 'string' ? x : JSON.stringify(x)).digest('hex').slice(0, 16);
export const ACT_PENALTY = { 1: 0, 2: -10, 3: -20, 4: -30, 5: -40, 6: -50, endgame: -60 };

export function decodePob(input) {
  const t = String(input || '').trim();
  if (!t) return null;
  if (t.startsWith('<')) return t;
  const b64 = t.replace(/\s+/g, '').replace(/-/g, '+').replace(/_/g, '/');
  try { return zlib.inflateSync(Buffer.from(b64, 'base64')).toString('utf8'); }
  catch { throw Object.assign(new Error('Not a valid Path of Building code.'), { status: 400 }); }
}

/** A source is { kind: 'build', text } (.build JSON), { kind: 'pob', code } or { kind: 'new', className, ascendancy, skills } */
async function loadSource(pob, src) {
  if (src.kind === 'build') {
    const plan = parseBuildFile(src.text);
    const st = await pob.call('importBuildFile', { json: plan.json, items: plan.items });
    return { st, notes: plan.notes, extra: plan.extra, name: plan.name, items: plan.items };
  }
  if (src.kind === 'new') return { st: await pob.call('newBuild', src), notes: {}, extra: [], name: 'New character' };
  if (src.kind === 'account') return { st: await pob.call('loadCharacter', { json: src.json }), notes: {}, extra: [], name: null };
  const xml = decodePob(src.code);
  return { st: await pob.call('load', { xml }), notes: {}, extra: [], name: null, xml };
}

export function detectSource(text) {
  if (!text || !String(text).trim()) return null;
  return isBuildFile(text) ? { kind: 'build', text } : { kind: 'pob', code: String(text).trim() };
}

const pickStage = (list, level, fallback) => {
  const scored = (list || []).map((s) => {
    const t = s.title || ''; let lv = null;
    const m = /(?:lv?l|level)\s*\.?\s*(\d+)/i.exec(t), a = /act\s*(\d)/i.exec(t), n = /\b(\d{1,2})\b/.exec(t);
    if (m) lv = +m[1]; else if (a) lv = [0, 8, 20, 33, 45, 55, 62][+a[1]] || null; else if (n) lv = +n[1];
    return { id: s.id, lv };
  }).filter((x) => x.lv != null);
  if (!scored.length || !level) return fallback;
  const ok = scored.filter((x) => x.lv <= level + 5).sort((a, b) => b.lv - a.lv);
  return ok.length ? ok[0].id : scored.sort((a, b) => a.lv - b.lv)[0].id;
};

function groupText(groups, levelCap) {
  return groups.map((g) => `${g.name} ${g.support ? Math.max(1, g.level || 1) : Math.max(1, Math.min(g.level || 1, levelCap || g.level || 1))}/${g.quality || 0}  1`).join('\n');
}

export class Assistant {
  /** gd: Engine.GameData (real PoE2 mod tiers / bases / runes) for the "realistic rare" layer; optional. */
  constructor(pob, gd = null) { this.pob = pob; this.gd = gd; this.youKey = null; this.queue = Promise.resolve(); }

  /**
   * PoB holds ONE build at a time and an analysis loads the plan, then your character, then reads it.
   * Several clients (app + overlay) can ask at once, so whole analyses / item checks run one after another —
   * otherwise one request could load the plan in the middle of another and read the plan's gear as yours.
   */
  exclusive(fn) {
    const run = this.queue.then(fn, fn);
    this.queue = run.catch(() => {});
    return run;
  }
  keyFor(p) {
    return sha({ plan: p.plan, character: p.character, account: p.characterSource ? sha(p.characterSource.json) : null, gear: p.gear, level: p.level, act: p.act, newChar: p.newChar, combat: p.combat || null });
  }
  /** Same request as the analysis PoB currently holds → reuse it (the app and the overlay often ask together). */
  analyze(p) {
    const key = this.keyFor(p);
    return this.exclusive(() => (this.last && this.youKey === key ? this.last : this.runAnalysis(p)));
  }

  // Realistic rares, best bases, runes and vendor search per slot from the item engine.
  itemLayer(youDetails, planDetails, level, penalty, pobWeights = null) {
    if (!this.gd) return null;
    const gd = this.gd, parse = (raw) => Engine.parseItem(raw, gd);
    const gear = {}, targets = {};
    for (const [s, it] of Object.entries(youDetails.items || {})) { const x = parse(it.raw); if (x) gear[s] = x; }
    for (const [s, it] of Object.entries(planDetails?.items || {})) { const x = parse(it.raw); if (x) targets[s] = x; }
    const main = youDetails.groups.find((g) => g.main) || youDetails.groups[0];
    const gemNames = youDetails.groups.flatMap((g) => g.gems.filter((x) => !x.support).map((x) => x.name));
    const ea = Engine.analyze(gd, null, gear, {
      level, resPenalty: -penalty, targets, mainSkill: main?.gems.find((g) => !g.support)?.name || '', gemNames,
      aiWeights: pobWeights, // PoB-measured stat values for this character (blended with the engine's heuristics)
    });
    const ideal = {};
    for (const s of ea.slots) { const t = Engine.idealItemText(s, level); if (t) ideal[s.slot] = t; }
    return { ideal, slots: Object.fromEntries(ea.slots.map((s) => [s.slot, serializeEngineSlot(s)])), profile: { archetype: ea.profile.archetype, elements: ea.profile.elements } };
  }

  /**
   * payload: { plan?: text, character?: text, newChar?: {className, ascendancy, skills}, gear?: {slot: raw},
   *            level?: number, act?: '1'..'6'|'endgame', ideal?: {slot: raw} }
   */
  async runAnalysis(p) {
    const pob = this.pob;
    const planSrc = detectSource(p.plan);
    const charSrc = p.characterSource || detectSource(p.character);
    const penalty = ACT_PENALTY[p.act] ?? 0;
    const out = { plan: null, you: null, slots: null, divergence: null };

    // ── plan (target build) ──
    let planDetails = null;
    if (planSrc) {
      const l = await loadSource(pob, planSrc);
      const spec = pickStage(l.st.specs, p.level, l.st.activeSpec);
      const set = pickStage(l.st.itemSets, p.level, l.st.activeItemSet);
      const st = await pob.call('configure', { spec, itemSet: set, level: planSrc.kind === 'build' ? 90 : l.st.level || 90 });
      // the plan in the same kind of fight as you (its own skills decide what it applies), endgame resistance penalty
      const planPreset = presetFor(await pob.call('combat'), p.combat?.mode || 'clear');
      const st2 = await pob.call('setConfig', { values: { ...planPreset.values, resistancePenalty: -60 } });
      planDetails = await pob.call('details');
      out.plan = { name: l.name || `${st.ascendancy || st.className} plan`, state: st2, details: planDetails, notes: l.notes, extra: l.extra, stage: { spec, itemSet: set } };
    }

    // ── you ──
    let youSt;
    if (charSrc) {
      youSt = (await loadSource(pob, charSrc)).st;
      if (p.level && p.levelOverride) youSt = await pob.call('configure', { level: p.level });
      if (p.gear && Object.keys(p.gear).length) youSt = await pob.call('equip', { items: p.gear });
      out.mode = 'character';
    } else if (planSrc) {
      // No character export: assume you follow the plan's skills/tree stage, with your pasted gear.
      await loadSource(pob, planSrc);
      youSt = await pob.call('configure', { spec: out.plan.stage.spec, itemSet: out.plan.stage.itemSet, level: p.level || 1 });
      youSt = await pob.call('equip', { items: p.gear || {}, clear: true });
      out.mode = 'plan+gear';
    } else if (p.newChar && p.newChar.className) {
      youSt = (await loadSource(pob, { kind: 'new', ...p.newChar, level: p.level || 1 })).st;
      youSt = await pob.call('equip', { items: p.gear || {}, clear: true });
      out.mode = 'new';
    } else {
      out.mode = 'none';
      this.youKey = null;
      return out;
    }
    // ── combat: what your build does to enemies → realistic fight conditions for every calculation ──
    const mode = p.combat?.mode || 'clear';
    const overrides = p.combat?.overrides || {};
    const c0 = await pob.call('combat');
    const preset = presetFor(c0, mode, overrides);
    youSt = await pob.call('setConfig', { values: { ...preset.values, resistancePenalty: penalty } });
    const c1 = await pob.call('combat');
    const sets = [
      { name: '__clear', values: presetFor(c0, 'clear', overrides).values },
      { name: '__boss', values: presetFor(c0, 'boss', overrides).values },
      ...preset.situations.map((s) => ({ name: s.var, values: { [s.var]: !s.on } })),
    ];
    const sc = await pob.call('scenarios', { sets });
    const lines = probeLines(c1, youSt.stats);
    const pr = await pob.call('probeStats', { lines });
    const pobWeights = probeWeights(lines, pr, this.gd, youSt.level || p.level || 1);
    out.combat = {
      mode, profile: c1, capabilities: preset.capabilities, base: sc.base,
      clear: sc.sets[0].stats, boss: sc.sets[1].stats,
      situations: preset.situations.map((s) => ({ ...s, flipped: sc.sets.find((x) => x.name === s.var)?.stats || null })),
      probes: lines.map((line, i) => ({ line, stats: pr.lines[i] })), probeBase: pr.base,
    };
    const youDetails = await pob.call('details');
    // best notables within reach of your current tree (any notable, not just the plan's), valued with their whole path
    // (only without a target build — with one, suggestions come from the build's own notables)
    out.nearby = planDetails ? null : await pob.call('nearbyNotables', { maxDist: 7, limit: 45 });
    out.you = { state: youSt, details: youDetails };

    // ── per-slot values: current vs empty vs realistic rare (rare built from real mod tiers, valued by PoB) ──
    const level = youSt.level || p.level || 1;
    const layer = this.itemLayer(youDetails, planDetails, level, penalty, pobWeights);
    out.items = layer ? { slots: layer.slots, profile: layer.profile } : null;
    const slotReq = {};
    for (const s of SLOTS) slotReq[s] = { ideal: layer?.ideal[s] || null };
    out.slots = await pob.call('evaluateSlots', { slots: slotReq });

    // ── gem levels: what leveling gems would give ──
    const main = youDetails.groups.find((g) => g.main) || youDetails.groups[0];
    if (main) {
      const capLevel = Math.max(...main.gems.filter((g) => !g.support).map((g) => g.maxLevel || g.level || 1));
      const leveled = main.gems.map((g) => ({ ...g, level: g.support ? g.level : g.maxLevel || g.level }));
      if (main.gems.some((g) => !g.support && g.maxLevel > g.level)) {
        out.gemLevelImpact = { group: main.index, ...(await pob.call('skillImpact', { text: groupText(leveled, capLevel) })) };
      }
    }

    // ── divergence from plan ──
    if (planDetails) {
      const planIds = new Set(planDetails.nodeIds.map(String)), youIds = new Set(youDetails.nodeIds.map(String));
      const missing = planDetails.nodes.filter((n) => !youIds.has(String(n.id)));
      const offPlan = youDetails.nodes.filter((n) => !planIds.has(String(n.id)));
      const impact = await pob.call('nodeImpact', { add: missing.map((n) => n.id), remove: offPlan.map((n) => n.id) });
      const offPlanSmall = youDetails.nodeIds.filter((id) => !planIds.has(String(id))).length - offPlan.length;
      // every off-build passive: refundable branch (with measured loss) or connector to build passives
      const refunds = await pob.call('refundCandidates', { planIds: planDetails.nodeIds });

      // skills: match groups by active gem
      // item-granted skills (e.g. from a unique amulet) and empty groups are not gem choices
      const actives = (d) => d.groups.filter((g) => !g.fromItem).map((g) => ({ g, active: g.gems.find((x) => !x.support && x.name) })).filter((x) => x.active);
      const yours = actives(youDetails), plans = actives(planDetails);
      // Support sockets per skill: from your account data (each skill gem's sockets); otherwise what you use now (min. 2).
      const sockets = socketsFromAccount(p.characterSource?.json);
      const lvlNow = youSt.level || 1;
      const slotsFor = (name, used) => sockets[name] ?? Math.max(used, 2);
      const skillDiff = plans.map(({ g, active }) => {
        const mine = yours.find((y) => y.active.name === active.name);
        const planSupG = g.gems.filter((x) => x.support && x.name);
        const usable = planSupG.filter((x) => (x.reqLevel || 0) <= lvlNow).map((x) => x.name);
        const later = planSupG.filter((x) => (x.reqLevel || 0) > lvlNow).map((x) => ({ name: x.name, level: x.reqLevel }));
        const mySup = mine ? mine.g.gems.filter((x) => x.support && x.name).map((x) => x.name) : [];
        const tierUps = [], missing = [];
        for (const s of usable) {
          if (mySup.includes(s)) continue;
          const have = mySup.find((m) => family(m) === family(s));
          if (have && tierOf(have) < tierOf(s)) tierUps.push({ from: have, to: s }); else if (!have) missing.push(s);
        }
        const extra = mySup.filter((m) => !planSupG.some((s) => s.name === m || family(s.name) === family(m)));
        const slots = mine ? slotsFor(active.name, mySup.length) : null;
        return {
          skill: active.name, inPlanMain: g.main, have: !!mine, yourMain: mine ? mine.g.main : false,
          missingSupports: missing, tierUpgrades: tierUps, extraSupports: extra, laterSupports: later,
          slots, used: mySup.length, planSupportCount: planSupG.length, socketsKnown: active.name in sockets,
          yourLevel: mine ? mine.active.level : null, maxLevel: mine ? mine.active.maxLevel : null, planLevel: active.level,
        };
      });
      const offPlanSkills = yours.filter((y) => !plans.some((pl) => pl.active.name === y.active.name)).map((y) => y.active.name);

      // Main skill: the best supports that fit YOUR sockets, from what you have + the build's supports usable at your level.
      // PoB measures each candidate against your current setup; the top ones (as many as you have sockets) are recommended.
      let supportPlan = null;
      const planMain = plans.find((x) => x.g.main) || plans[0];
      const myMain = planMain && yours.find((y) => y.active.name === planMain.active.name);
      if (planMain && myMain) {
        const d = skillDiff.find((x) => x.skill === planMain.active.name);
        const current = myMain.g.gems.filter((x) => x.support && x.name);
        const usablePlan = planMain.g.gems.filter((x) => x.support && x.name && (x.reqLevel || 0) <= lvlNow);
        const byFamily = new Map();
        for (const x of [...current, ...usablePlan]) { const f = family(x.name), cur = byFamily.get(f); if (!cur || tierOf(x.name) > tierOf(cur.name)) byFamily.set(f, x); }
        const candidates = [...byFamily.values()];
        const txt = (sups) => groupText([myMain.active, ...sups]);
        const texts = [txt(current)];
        for (const c of candidates) {
          if (current.some((x) => x.name === c.name)) texts.push(txt(current.filter((x) => x.name !== c.name)));
          else texts.push(txt([...current.filter((x) => family(x.name) !== family(c.name)), c]));
        }
        const ev = await pob.call('evalGroups', { texts });
        const base = ev.results[0];
        if (base) {
          const marg = candidates.map((c, i) => {
            const r = ev.results[i + 1];
            const inCur = current.some((x) => x.name === c.name);
            return { c, v: r ? (inCur ? valueOf(base, r) : valueOf(r, base)) : 0 };
          }).sort((x, y) => y.v - x.v);
          let chosen = marg.filter((m) => m.v > 0.001).slice(0, d.slots).map((m) => m.c);
          const after = chosen.length ? (await pob.call('evalGroups', { texts: [txt(chosen)] })).results[0] || base : base;
          let final = after;
          if (!chosen.length || valueOf(after, base) <= 0.002) { chosen = current; final = base; } // keep what you have if it's as good
          const names = (xs) => xs.map((x) => x.name);
          supportPlan = {
            skill: planMain.active.name, slots: d.slots, socketsKnown: d.socketsKnown, used: current.length,
            current: names(current), recommended: names(chosen),
            add: names(chosen.filter((x) => !current.some((y) => y.name === x.name))),
            remove: names(current.filter((x) => !chosen.some((y) => y.name === x.name))),
            values: Object.fromEntries(marg.map((m) => [m.c.name, m.v])),
            later: d.laterSupports, planSupportCount: d.planSupportCount, before: base, after: final,
          };
        }
      }
      const supportImpact = supportPlan ? { skill: supportPlan.skill, before: supportPlan.before, after: supportPlan.after } : null;

      // plan items on you
      const planItems = {};
      for (const [slot, it] of Object.entries(planDetails.items || {})) {
        const c = await pob.call('compare', { raw: it.raw, slot });
        if (c.results && c.results[0]) planItems[slot] = { item: c.item, base: c.base, stats: c.results[0].stats };
      }
      out.divergence = {
        missingNodes: missing.map((n) => ({ ...n, stats1: impact.add[String(n.id)] || null, pathLen: impact.path[String(n.id)] || null, pathStats: impact.pathStats[String(n.id)] || null, pathIds: impact.pathIds?.[String(n.id)] || null })),
        offPlanNodes: offPlan.map((n) => ({ ...n, without: impact.remove[String(n.id)] || null })),
        offPlanSmall, base: impact.base, sharedNodes: youDetails.nodeIds.filter((id) => planIds.has(String(id))).length,
        skills: skillDiff, offPlanSkills, supportImpact, supportPlan, planItems, refunds,
        ascendancyMatch: (out.plan.state.ascendancy || '') === (youSt.ascendancy || ''),
        classMatch: out.plan.state.className === youSt.className,
      };
    }
    this.youKey = this.keyFor(p);
    out.key = this.youKey;
    out.at = Date.now();
    this.last = out; // shared with the overlay
    return out;
  }

  /** Passive tree layout (from PoB's tree data), cached; runs in turn with analyses since it reads the loaded build. */
  treeLayout() {
    if (this.treeCache) return Promise.resolve(this.treeCache);
    return this.exclusive(async () => (this.treeCache = this.treeCache || (await this.pob.call('treeLayout'))));
  }

  /** Compare a dropped item against the character currently loaded by analyze(). */
  compare({ key, raw, slot }) {
    return this.exclusive(() => {
      if (!this.youKey || key !== this.youKey) throw Object.assign(new Error('stale'), { status: 409 });
      return this.pob.call('compare', { raw, slot });
    });
  }
}
