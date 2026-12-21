const zlib = require('zlib');
const item = (id, text) => `<Item id="${id}">\n${text}\n</Item>`;
const xml = `<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="90" className="Sorceress" ascendClassName="Stormweaver" mainSocketGroup="1">
    <PlayerStat stat="Life" value="1800"/>
  </Build>
  <Skills activeSkillSet="1">
    <SkillSet id="1" title="Leveling">
      <Skill enabled="true" mainActiveSkill="1">
        <Gem nameSpec="Spark" skillId="SparkPlayer" gemId="Metadata/Items/Gems/SkillGemSpark" level="10"/>
        <Gem nameSpec="Lightning Infusion" skillId="SupportLightningInfusion" gemId="Metadata/Items/Gems/SupportGemLightningInfusion" level="1"/>
      </Skill>
      <Skill enabled="true"><Gem nameSpec="Frost Wall" skillId="FrostWall" gemId="Metadata/Items/Gems/SkillGemFrostWall"/></Skill>
    </SkillSet>
  </Skills>
  <Items activeItemSet="2">
    ${item(1, `Rarity: RARE
Storm Song
Withered Wand
Item Level: 30
LevelReq: 25
Implicits: 1
{range:0.5}Grants Skill: Level 5 Chaos Bolt
{range:0.5}+(1-2) to Level of all Lightning Spell Skills
{range:1}(25-34)% increased Spell Damage
+(20-30) to maximum Mana
{range:0}(10-14)% increased Cast Speed`)}
    ${item(2, `Rarity: RARE
Doom Tread
Wrapped Sandals
Item Level: 30
{range:0.5}15% increased Movement Speed
+(30-40) to maximum Energy Shield
+(20-25)% to Lightning Resistance`)}
    ${item(3, `Rarity: RARE
Chaos Loop
Sapphire Ring
Implicits: 1
+(7-10)% to Cold Resistance
+(30-40) to maximum Mana
+(20-30)% to Fire Resistance`)}
    <ItemSet id="1" title="Endgame"><Slot name="Weapon 1" itemId="1"/></ItemSet>
    <ItemSet id="2" title="Level 25">
      <Slot name="Weapon 1" itemId="1"/><Slot name="Boots" itemId="2"/><Slot name="Ring 1" itemId="3"/>
    </ItemSet>
  </Items>
  <Tree activeSpec="1"><Spec title="Act 2"/></Tree>
  <Notes>Get +lightning levels &amp; cast speed.</Notes>
</PathOfBuilding2>`;

const code = zlib.deflateSync(Buffer.from(xml)).toString('base64').replace(/\+/g, '-').replace(/\//g, '_');

const gameWand = `Item Class: Wands
Rarity: Magic
Withered Wand of the Apprentice
--------
Requires: Level 5
--------
Item Level: 8
--------
Grants Skill: Level 1 Chaos Bolt
--------
12% increased Spell Damage`;

const gameBoots = `Item Class: Boots
Rarity: Rare
Gale Stride
Rawhide Boots
--------
Evasion Rating: 40 (augmented)
--------
Requires: Level 11, 15 Dex
--------
Sockets: S
--------
Item Level: 14
--------
+18(15-19) to maximum Life
+14% to Fire Resistance
{ Suffix Modifier "of the Whelpling" (Tier: 9) — Elemental, Cold, Resistance }
+11(6-11)% to Cold Resistance`;

const gameBow = `Item Class: Bows
Rarity: Rare
Grim Bane
Recurve Bow
--------
Physical Damage: 14-27 (augmented)
Lightning Damage: 2-30 (augmented)
Critical Hit Chance: 5.00%
Attacks per Second: 1.10
--------
Requires: Level 16, 38 Dex
--------
Item Level: 18
--------
44% increased Physical Damage
Adds 2 to 30 Lightning Damage
+12% to Lightning Resistance (rune)`;

module.exports = { xml, code, gameWand, gameBoots, gameBow };
