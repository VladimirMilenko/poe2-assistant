// Integration test for the Path of Building bridge. Run: node test/pob.test.mjs
import assert from 'node:assert';
import zlib from 'node:zlib';
import { PobEngine, pobInstalled } from '../pob-bridge/client.mjs';
import fx from './fixtures.cjs';

if (!pobInstalled()) { console.log('PoB not installed — run `npm run setup-pob`. Skipping.'); process.exit(0); }
const pob = new PobEngine({ log: () => {} });
const t = Date.now();
try {
  const st = await pob.call('load', { xml: fx.xml });
  console.log('boot+load', Date.now() - t, 'ms; boot', pob.bootMs, 'ms');
  console.log('class', st.className, st.ascendancy, 'skill', st.mainSkill, 'level', st.level);
  console.log('plan stats', JSON.stringify(st.stats));
  const c = await pob.call('configure', { level: 24 });
  assert.equal(c.level, 24);
  const eq = await pob.call('equip', { items: { 'Weapon 1': fx.gameWand, Boots: fx.gameBoots }, clear: true });
  console.log('equip errors', JSON.stringify(eq.errors), 'equipped', Object.keys(eq.equipped));
  console.log('your stats', JSON.stringify(eq.stats));
  const better = `Item Class: Boots\nRarity: Rare\nStorm Tread\nRawhide Boots\n--------\nRequires: Level 20\n--------\nItem Level: 24\n--------\n15% increased Movement Speed\n+45 to maximum Life\n+25% to Lightning Resistance\n+14% to Fire Resistance`;
  const cmp = await pob.call('compare', { raw: better });
  console.log('compare boots', JSON.stringify(cmp.results.map(r => ({ slot: r.slot, life: [cmp.base.Life, r.stats.Life], light: [cmp.base.LightningResist, r.stats.LightningResist], ms: [cmp.base.EffectiveMovementSpeedMod, r.stats.EffectiveMovementSpeedMod] }))));
  assert.ok(cmp.results[0].stats.Life > cmp.base.Life);
  const pi = await pob.call('parseItem', { raw: fx.gameBow });
  console.log('parsed bow', JSON.stringify(pi.req), pi.type);
  console.log('POB BRIDGE OK');
} finally { pob.stop(); }
