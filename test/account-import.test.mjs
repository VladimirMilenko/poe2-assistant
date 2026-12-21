// Character JSON (PoE API shape) → PoB import via Bridge.loadCharacter. Run: node test/account-import.test.mjs
import assert from 'node:assert';
import fs from 'node:fs';
import { PobEngine, pobInstalled } from '../pob-bridge/client.mjs';

if (!pobInstalled()) { console.log('PoB not installed — skipping'); process.exit(0); }
const xml = fs.readFileSync(new URL('./fixtures/sorc-spark.xml', import.meta.url), 'utf8');
const gem = (typeLine, level, support = false) => ({ support, typeLine, properties: [{ name: 'Level', values: [[String(level), 0]] }, { name: 'Quality', values: [['+0%', 0]] }] });
const item = (typeLine, inventoryId, mods, frameType = 2, name = 'Test Item') => ({ id: inventoryId + '-1', frameType, name, typeLine, baseType: typeLine, inventoryId, ilvl: 30, explicitMods: mods, properties: [] });
const character = {
  name: 'TestSorc', class: 'Stormweaver', level: 24, league: 'Standard',
  equipment: [
    item('Attuned Wand', 'Weapon', ['+2 to Level of all Lightning Spell Skills', '30% increased Spell Damage']),
    item('Wrapped Sandals', 'Boots', ['15% increased Movement Speed', '+40 to maximum Life', '+20% to Lightning Resistance']),
  ],
  skills: [
    { ...gem('Spark', 9), socketedItems: [gem('Lightning Infusion', 1, true)] },
    gem('Frost Wall', 5),
  ],
};
const pob = new PobEngine();
try {
  const st = await pob.call('loadCharacter', { json: JSON.stringify({ character }) });
  console.log(`${st.characterName}: ${st.className}/${st.ascendancy} lvl ${st.level}, main ${st.mainSkill}, life ${Math.round(st.stats.Life)}, MS ${st.stats.EffectiveMovementSpeedMod}, dps ${Math.round(st.stats.TotalDPS || 0)}`);
  console.log('equipped', Object.keys(st.equipped).join(', '));
  assert.equal(st.level, 24);
  assert.equal(st.mainSkill, 'Spark');
  assert.ok(st.equipped['Boots'] && st.equipped['Weapon 1']);
  assert.ok(st.stats.EffectiveMovementSpeedMod > 1.1);
  void xml;
  console.log('ACCOUNT IMPORT OK');
} finally { pob.stop(); }
