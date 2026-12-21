// Run: node test/test.mjs   (needs data/gamedata.json — run `npm run data` first)
import assert from 'node:assert';
import fs from 'node:fs';
import E from '../src/lib/engine.js';
import fx from './fixtures.cjs';
const gd = new E.GameData(JSON.parse(fs.readFileSync(new URL('../data/gamedata.json', import.meta.url), 'utf8')));
const { code, gameWand, gameBoots, gameBow } = fx;

const t = (name, fn) => { try { fn(); console.log('  ok  ' + name); } catch (e) { console.error('  FAIL ' + name + '\n', e); process.exitCode = 1; } };

(async () => {
  console.log('templates');
  t('data and game text map to the same key', () => {
    assert.equal(E.templ('+(10-19) to maximum Life').key, E.templ('+18 to maximum Life').key);
    assert.equal(E.templ('Adds (2-3) to (5-6) Fire Damage').key, 'adds # to # fire damage');
    assert.equal(E.templ('Adds 2 to 30 Lightning Damage').value, 16);
    assert.deepEqual(E.resVector('+#% to all elemental resistances', 10), { fire: 10, cold: 10, lightning: 10, chaos: 0 });
  });
  t('game data tiers respect item level and base', () => {
    const boots = gd.findBase('Rawhide Boots') || gd.bases.find(b => b.ty === 'Boots');
    assert.equal(gd.maxAt('#% increased movement speed', boots.tagSet, 10), 10);
    assert.equal(gd.maxAt('#% increased movement speed', boots.tagSet, 20), 15);
    const helm = gd.bases.find(b => b.ty === 'Helmet');
    assert.equal(gd.maxAt('#% increased movement speed', helm.tagSet, 80), null);
    const withered = gd.findBase('Withered Wand');
    assert.equal(gd.canRoll('+# to level of all lightning spell skills', withered.tagSet), false);
  });

  const build = await E.parseBuildCode(code, gd);
  console.log('build');
  t('parses PoB build', () => {
    assert.equal(build.ascendancy, 'Stormweaver');
    assert.equal(E.defaultMainSkill(build, '1'), 'Spark');
    assert.equal(build.items[1].type, 'Wand');
    assert.equal(build.items[2].slot, 'Boots');
    assert.equal(E.guessItemSet(build, 22), '2');
  });

  const parts = E.splitItems([gameWand, gameBoots, gameBow].join('\n'));
  const [w, b, bow] = parts.map(p => E.parseItem(p, gd));
  console.log('items');
  t('parses in-game items', () => {
    assert.equal(w.slot, 'Weapon 1'); assert.equal(w.type, 'Wand');
    assert.equal(b.slot, 'Boots'); assert.equal(b.stats['+# to maximum life'], 18); assert.equal(b.sockets, 1);
    assert.equal(bow.weapon.pdps, 22.6); assert.equal(bow.runeCount, 1);
  });

  const gear = { 'Weapon 1': w, Boots: b };
  const a = E.analyze(gd, build, gear, { level: 24, itemSet: '2', skillSet: '1' });
  console.log('analysis');
  t('profile is a lightning caster', () => {
    assert.equal(a.profile.archetype, 'spell');
    assert.ok(a.profile.elements.includes('lightning'), a.profile.elements);
  });
  t('weapon is the top priority and ideal wand has +lightning levels', () => {
    assert.equal(a.ranked[0].slot, 'Weapon 1');
    const wand = a.slots.find(s => s.slot === 'Weapon 1');
    assert.ok(wand.ideal.affixes.some(x => /Lightning Spell/.test(x.text)), JSON.stringify(wand.ideal.affixes.map(x => x.text)));
    assert.ok(wand.notes.some(n => /can never roll/.test(n)), wand.notes);
  });
  t('ideal boots have movement speed and an empty-socket rune suggestion', () => {
    const boots = a.slots.find(s => s.slot === 'Boots');
    assert.ok(boots.ideal.affixes.some(x => /Movement Speed/.test(x.text)));
    assert.ok(boots.runes.length > 0);
  });
  for (const s of a.ranked) {
    console.log(`    ${s.slot.padEnd(12)} prio ${s.priority.toFixed(1).padStart(5)}  eff ${(s.efficiency * 100).toFixed(0).padStart(3)}%  base ${s.bestBase && s.bestBase.n}`);
    console.log('       ideal: ' + (s.ideal ? s.ideal.affixes.map(x => x.text).join(' | ') : '-'));
    if (s.notes.length) console.log('       notes: ' + s.notes.join(' '));
    console.log('       regex: ' + s.regex);
  }

  console.log('equip check');
  t('better boots are an upgrade', () => {
    const better = E.parseItem(`Item Class: Boots
Rarity: Rare
Storm Tread
Rawhide Boots
--------
Requires: Level 20
--------
Item Level: 24
--------
15% increased Movement Speed
+45 to maximum Life
+25% to Lightning Resistance
+14% to Fire Resistance`, gd);
    const r = E.compareItem(gd, a, gear, better);
    console.log('    ', r.verdict, r.deltaPct.toFixed(1) + '%');
    assert.equal(r.slot, 'Boots'); assert.ok(r.verdict.startsWith('UPGRADE'));
  });
  t('worse boots are a downgrade', () => {
    const worse = E.parseItem(`Item Class: Boots\nRarity: Magic\nRawhide Boots of the Brute\n--------\nItem Level: 5\n--------\n+5 to Strength`, gd);
    const r = E.compareItem(gd, a, gear, worse);
    assert.equal(r.verdict, 'DOWNGRADE');
  });
  t('attack build: bow dps counts', () => {
    const a2 = E.analyze(gd, null, { 'Weapon 1': bow }, { level: 20, archetype: 'attack' });
    const s = a2.slots.find(x => x.slot === 'Weapon 1');
    assert.ok(s.valueParts.some(p => p.key === '__weapon_dps'));
  });
  console.log('attributes & weapon types');
  t('bow on a lightning caster is a downgrade', () => {
    const r = E.compareItem(gd, a, gear, bow);
    assert.equal(r.verdict, 'DOWNGRADE'); assert.ok(r.warnings.length);
  });
  t('item requirements parsed from game text and base data', () => {
    assert.deepEqual([b.req.level, b.req.dex], [11, 15]);
    assert.ok(build.items[1].req.int >= 0);
    assert.deepEqual(E.attrVector('+# to strength and dexterity', 5), { str: 5, dex: 5, int: 0 });
  });
  t('swapping away a +Dex ring flags an unmet requirement', () => {
    const dexRing = E.parseItem(`Item Class: Rings
Rarity: Magic
Iron Ring of the Lynx
--------
Item Level: 20
--------
+15 to Dexterity`, gd);
    const plainRing = E.parseItem(`Item Class: Rings
Rarity: Magic
Iron Ring of the Brute
--------
Item Level: 20
--------
+10 to Strength`, gd);
    const g = { Boots: b, 'Ring 1': dexRing, 'Ring 2': dexRing };
    const an = E.analyze(gd, null, g, { level: 20, attributes: { str: 10, dex: 29, int: 10 } });
    assert.equal(an.attrs.unmet.length, 0);
    const r = E.compareItem(gd, an, g, plainRing);
    assert.ok(r.warnings.some(w => /Boots needs 15 Dex/.test(w)), JSON.stringify(r.warnings));
    const bigBoots = E.parseItem(`Item Class: Boots
Rarity: Rare
X
Laced Boots
--------
Requires: Level 11, 40 Dex
--------
Item Level: 20
--------
+60 to maximum Life`, gd);
    const r2 = E.compareItem(gd, an, g, bigBoots);
    assert.ok(r2.blockers.some(x => /Needs 40 Dex/.test(x)), JSON.stringify(r2.blockers));
  });
  t('attribute shortfall raises the value of that attribute', () => {
    const an = E.analyze(gd, null, { Boots: b }, { level: 20, attributes: { str: 10, dex: 8, int: 10 } });
    assert.ok(an.attrs.need.dex > 0);
    assert.ok(an.ctx.w('+# to dexterity', 'Ring 1') > 3);
  });
  console.log(process.exitCode ? 'FAILED' : 'ALL TESTS PASSED');
})();
