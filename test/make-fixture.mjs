// Generates test/fixtures/sorc-spark.xml with PoB itself (a real, PoB-valid PoE2 build).  Run: node test/make-fixture.mjs
import fs from 'node:fs';
import { PobEngine } from '../pob-bridge/client.mjs';

const pob = new PobEngine();
try {
  const classes = await pob.call('classes');
  console.log(classes.map((c) => c.name + ' [' + c.ascendancies.join(', ') + ']').join('\n'));
  const st = await pob.call('newBuild', {
    className: 'Sorceress', ascendancy: 'Stormweaver', level: 24,
    skills: ['Spark 9/0  1\nLightning Infusion 1/0  1\n', 'Frost Wall 5/0  1\n'],
  });
  console.log('new build:', st.className, st.ascendancy, st.mainSkill, 'life', st.stats.Life, 'dps', st.stats.TotalDPS);
  const wand = `Rarity: RARE\nStorm Song\nAttuned Wand\nItem Level: 24\nLevelReq: 20\n+2 to Level of all Lightning Spell Skills\n30% increased Spell Damage\n+25 to maximum Mana\n10% increased Cast Speed`;
  const eq = await pob.call('equip', { items: { 'Weapon 1': wand } });
  console.log('with wand: dps', eq.stats.TotalDPS, 'errors', JSON.stringify(eq.errors));
  const { xml } = await pob.call('exportXML');
  fs.mkdirSync(new URL('./fixtures/', import.meta.url), { recursive: true });
  fs.writeFileSync(new URL('./fixtures/sorc-spark.xml', import.meta.url), xml);
  console.log('wrote fixture', xml.length, 'chars');
} finally { pob.stop(); }
