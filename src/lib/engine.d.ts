export type Attr = 'str' | 'dex' | 'int';
export type Element = 'fire' | 'cold' | 'lightning' | 'chaos' | 'physical';
export type Archetype = 'spell' | 'attack' | 'minion' | 'generic';
export type Slot = 'Weapon 1' | 'Weapon 2' | 'Helmet' | 'Body Armour' | 'Gloves' | 'Boots' | 'Amulet' | 'Ring 1' | 'Ring 2' | 'Belt';
export type AttrMap = Record<Attr, number>;
export type ResMap = { fire: number; cold: number; lightning: number; chaos: number };

export interface Base {
  n: string; ty: string; st: string; tags: string[]; imp: string; sk: number;
  req: { l: number; s: number; d: number; i: number };
  ar: { a: number; e: number; es: number; bl: number } | null;
  wp: { mn: number; mx: number; cr: number; aps: number } | null;
  tagSet: Record<string, 1>;
}
export interface Mod { id: string; t: 'P' | 'S'; a: string; g: string; l: number; x: string[]; w: [string, number][]; tg: string[]; lines: { key: string; hi: number; lo: number }[] }

export class GameData {
  constructor(raw: unknown);
  meta: { source?: string; built?: string };
  mods: Mod[];
  bases: Base[];
  allKeys: string[];
  weight(mod: Mod, tagSet: Record<string, 1>): number;
  tags(key: string): string[];
  maxAt(key: string, tagSet: Record<string, 1> | null, lvl: number): number | null;
  canRoll(key: string, tagSet: Record<string, 1>): boolean;
  findBase(name: string): Base | null;
}

export interface ItemMod { text: string; kind: 'explicit' | 'implicit' | 'rune' | 'enchant'; key: string; value: number }
export interface WeaponStats { pdps: number; edps: number; dps: number; aps: number; crit: number | null; computed: boolean }
export interface Item {
  raw: string; source: 'game' | 'pob'; rarity: string; name: string; base: string; displayName: string;
  itemLevel: number | null; reqLevel: number | null; reqUnmet: boolean; quality: number; sockets: number; runeCount: number;
  mods: ItemMod[]; stats: Record<string, number>; flags: string[];
  baseData: Base | null; type: string | null; slot: Slot | 'Ring' | null;
  weapon: WeaponStats | null;
  req: { level: number } & AttrMap; attrs: AttrMap;
}

export interface Gem { name: string; support: boolean; level: number | null }
export interface Build {
  level: number | null; className: string; ascendancy: string; mainSocketGroup: number;
  playerStats: Record<string, number>;
  skillSets: { id: string; title: string; groups: { label: string; enabled: boolean; gems: Gem[] }[] }[];
  activeSkillSet: string | null;
  itemSets: { id: string; title: string; slots: Record<string, string> }[];
  activeItemSet: string | null;
  items: Record<string, Item>;
  specs: string[]; notes: string;
}

export interface Profile {
  archetype: Archetype; elements: Element[]; weaponType: string | null; mainSkill: string;
  defence: { armour: number; evasion: number; energy_shield: number };
}
export interface IdealAffix { type: 'Prefix' | 'Suffix'; affix: string; tierLevel: number; text: string; keys: string[]; value: number }
export interface SlotAnalysis {
  slot: Slot; current: Item | null; target: Item | null;
  ideal: { base: Base; total: number; affixes: IdealAffix[] } | null;
  bestBase: Base | null; altBases: Base[];
  value: number; potential: number; efficiency: number; priority: number;
  notes: string[]; runes: { name: string; text: string; level: number }[]; missing: string[]; regex: string;
  weightOf(key: string): number;
}
export interface Attributes {
  known: boolean; total: AttrMap; fromGear: AttrMap; base: AttrMap; required: AttrMap; upcoming: AttrMap; need: AttrMap;
  unmet: { slot: Slot; attr: Attr; need: number; have: number }[];
}
export interface Analysis {
  profile: Profile; mainSkill: string; targets: Partial<Record<Slot, Item>>; res: ResMap; attrs: Attributes;
  slots: SlotAnalysis[]; ranked: SlotAnalysis[]; level: number;
  ctx: { w(key: string, slot: Slot): number };
}
export interface Comparison {
  error?: string;
  slot: Slot; verdict: string; deltaPct: number; delta: number; blockers: string[]; warnings: string[];
  diff: { key: string; from: number; to: number; weight: number }[];
  weapon: { new: WeaponStats; old: WeaponStats | null } | null;
  current: Item | null;
}
export interface AnalyzeOptions {
  level: number; resPenalty?: number; itemSet?: string | null; skillSet?: string; mainSkill?: string;
  archetype?: string; element?: string; elements?: string[] | null; aiWeights?: Record<string, number> | null;
  attributes?: AttrMap;
}

declare const Engine: {
  GameData: typeof GameData;
  templ(line: string): { key: string; text: string; value: number; lo: number; hi: number };
  resVector(key: string, value: number): ResMap | null;
  attrVector(key: string, value: number): AttrMap | null;
  parseItem(text: string, gd: GameData | null): Item | null;
  splitItems(blob: string): string[];
  parseBuildCode(code: string, gd: GameData): Promise<Build>;
  activeSkills(build: Build, setId: string): { name: string; group: number; supports: string[]; enabled: boolean }[];
  defaultMainSkill(build: Build, setId: string): string;
  guessItemSet(build: Build, level: number): string | null;
  targetItems(build: Build | null, setId: string | null): Partial<Record<Slot, Item>>;
  analyze(gd: GameData, build: Build | null, gear: Partial<Record<Slot, Item>>, opts: AnalyzeOptions): Analysis;
  compareItem(gd: GameData, analysis: Analysis, gear: Partial<Record<Slot, Item>>, candidate: Item): Comparison;
  itemText(item: Item | null): string;
  SLOTS: Slot[];
  RES_CAP: number;
};
export default Engine;
