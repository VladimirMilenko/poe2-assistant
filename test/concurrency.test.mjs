// Regression: app + overlay analysing at the same time must never read the plan's gear as yours.
// Run: node test/concurrency.test.mjs
import assert from 'node:assert';
import fs from 'node:fs';
import { PobEngine, pobInstalled } from '../pob-bridge/client.mjs';
import { Assistant } from '../pob-bridge/assistant.mjs';
import Engine from '../src/lib/engine.js';

if (!pobInstalled()) { console.log('PoB not installed — skipping'); process.exit(0); }
const fx = (f) => fs.readFileSync(new URL('./fixtures/' + f, import.meta.url), 'utf8');
if (!fs.existsSync(new URL('./fixtures/target.build', import.meta.url))) { console.log('no plan fixture — skipping'); process.exit(0); }
const gd = new Engine.GameData(JSON.parse(fs.readFileSync(new URL('../data/gamedata.json', import.meta.url), 'utf8')));
const pob = new PobEngine();
const a = new Assistant(pob, gd);
const names = (items) => Object.values(items).map((i) => i.summary.title || i.summary.name).sort().join('|');
try {
  const base = { plan: fx('target.build'), character: fx('user-build.txt'), act: '3' };
  // reference: one analysis on its own
  const ref = await a.analyze({ ...base, combat: { mode: 'clear' } });
  const mine = names(ref.you.details.items), plan = names(ref.plan.details.items);
  assert.notEqual(mine, plan);
  // now three requests at once (different modes so none are de-duplicated) + an item check in between
  const drop = 'Item Class: Belts\nRarity: Rare\nGlyph Cord\nPlate Belt\n--------\nItem Level: 33\n--------\n+62 to maximum Life';
  const [r1, r2, r3, c] = await Promise.all([
    a.analyze({ ...base, combat: { mode: 'boss' } }),
    a.analyze({ ...base, combat: { mode: 'clear' } }),
    a.analyze({ ...base, combat: { mode: 'pinnacle' } }),
    a.compare({ key: ref.key, raw: drop }).catch((e) => e),
  ]);
  for (const r of [r1, r2, r3]) {
    assert.equal(names(r.you.details.items), mine, 'your gear stays yours');
    assert.equal(names(r.plan.details.items), plan, "the plan's gear stays the plan's");
  }
  // the item check either ran against your character or was told to refresh (never against the plan)
  if (!(c instanceof Error)) assert.notEqual(c.results[0].current?.title || c.results[0].current?.name, 'Plan Plate Belt');
  // identical request is served from the analysis PoB already holds
  const t = Date.now(); await a.analyze({ ...base, combat: { mode: 'pinnacle' } });
  assert.ok(Date.now() - t < 100, 'duplicate request reused');
  console.log('CONCURRENCY OK');
} finally { pob.stop(); }
