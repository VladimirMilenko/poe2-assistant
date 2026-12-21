// Shapes returned by the server (pob-bridge/assistant.mjs + bridge.lua). Stats use Path of Building output names.
export type Stats = Partial<Record<
  | 'Life' | 'LifeUnreserved' | 'EnergyShield' | 'Mana' | 'ManaUnreserved' | 'Spirit' | 'SpiritUnreserved' | 'Ward'
  | 'Str' | 'Dex' | 'Int' | 'ReqStr' | 'ReqDex' | 'ReqInt'
  | 'FireResist' | 'ColdResist' | 'LightningResist' | 'ChaosResist'
  | 'FireResistOverCap' | 'ColdResistOverCap' | 'LightningResistOverCap' | 'ChaosResistOverCap'
  | 'Armour' | 'Evasion' | 'BlockChance' | 'SpellBlockChance' | 'TotalEHP' | 'PhysicalMaximumHitTaken'
  | 'LifeRegenRecovery' | 'ManaRegenRecovery' | 'EffectiveMovementSpeedMod' | 'MovementSpeedMod'
  | 'TotalDPS' | 'CombinedDPS' | 'FullDPS' | 'TotalDot' | 'AverageHit' | 'AverageDamage' | 'Speed' | 'CritChance' | 'CritMultiplier' | 'HitChance' | 'ManaCost',
  number>>;

export interface ItemSummary {
  name: string; title?: string; baseName: string; type: string; rarity: string; primarySlot?: string;
  req: { level: number; str: number; dex: number; int: number };
  lines: { text: string; kind: 'implicit' | 'explicit' | 'rune' }[];
}
export interface Gem { name: string; level: number; quality?: number; enabled: boolean; support: boolean; maxLevel?: number; reqLevel?: number }
export interface Group { index: number; label?: string; enabled: boolean; slot?: string; gems: Gem[]; main: boolean; fromItem?: boolean }
export interface PassiveNode { id: number | string; name: string; type: string; ascendancy?: string; stats: string[] }
export interface Details {
  level: number; groups: Group[]; mainSocketGroup: number; nodes: PassiveNode[]; nodeIds: (number | string)[];
  counts: { normal: number; notable: number; keystone: number; ascendancy: number };
  items: Record<string, { raw: string; summary: ItemSummary }>;
}
export interface State {
  level: number; className: string; ascendancy: string; mainSkill?: string; stats: Stats; pointsUsed?: number;
  specs: { id: number; title: string }[]; itemSets: { id: number; title: string }[];
  equipped: Record<string, ItemSummary>; errors?: Record<string, string>;
}
export interface Base { n: string; ty: string; st: string; req: { l: number; s: number; d: number; i: number }; imp: string }
export interface EngineSlot {
  slot: string; notes: string[]; runes: { name: string; text: string; level: number }[]; regex: string; efficiency: number; priority: number;
  ideal: { base: Base; affixes: { type: string; affix: string; tierLevel: number; text: string }[] } | null;
  bestBase: Base | null; altBases: Base[];
}
export interface Situation { var: string; label: string; auto: boolean; on: boolean; overridden: boolean; yourBuild: boolean; referenced: boolean; sources: string[]; flipped: Stats | null }
export interface Combat {
  mode: 'clear' | 'boss' | 'pinnacle';
  profile: { skill: string | null; flags: Record<string, boolean>; types: Record<string, number>; ailments: Record<string, number>; relevant: { var: string; label: string }[] };
  capabilities: { shares: Record<string, number>; chill: boolean; freeze: boolean; freezeBosses: boolean; shock: boolean; electrocute: boolean; ignite: boolean; armourBreak: boolean; poison: boolean; bleed: boolean };
  base: Stats; clear: Stats; boss: Stats; situations: Situation[];
  probes: { line: string; stats: Stats }[]; probeBase: Stats;
}
export interface Analysis {
  key?: string; at?: number;
  nearby?: { base: Stats; notables: { id: number; name: string; type: string; pathLen: number; pathIds: number[]; stats: string[]; pathStats: Stats }[] };
  combat?: Combat;
  mode: 'character' | 'plan+gear' | 'new' | 'none';
  plan: null | { name: string; state: State; details: Details; notes: Record<string, string>; extra: { id: string; name: string; rarity: string; note: string | null }[] };
  you: null | { state: State; details: Details };
  slots: null | { base: Stats; slots: Record<string, { empty: Stats; ideal?: Stats }> };
  items: null | { slots: Record<string, EngineSlot>; profile: { archetype: string; elements: string[] } };
  gemLevelImpact?: { group: number; before: Stats; after: Stats; error?: string };
  divergence: null | {
    base: Stats; sharedNodes: number; offPlanSmall: number; ascendancyMatch: boolean; classMatch: boolean;
    missingNodes: (PassiveNode & { stats1: Stats | null; pathLen: number | null; pathStats: Stats | null; pathIds: (number | string)[] | null })[];
    offPlanNodes: (PassiveNode & { without: Stats | null })[];
    skills: {
      skill: string; inPlanMain: boolean; have: boolean; yourMain: boolean; missingSupports: string[]; extraSupports: string[];
      tierUpgrades: { from: string; to: string }[]; yourLevel: number | null; maxLevel: number | null; planLevel: number;
      laterSupports: { name: string; level: number }[]; slots: number | null; used: number; planSupportCount: number; socketsKnown: boolean;
    }[];
    supportPlan: null | {
      skill: string; slots: number; socketsKnown: boolean; used: number; current: string[]; recommended: string[]; add: string[]; remove: string[];
      values: Record<string, number>; later: { name: string; level: number }[]; planSupportCount: number; before: Stats; after: Stats;
    };
    offPlanSkills: string[];
    supportImpact: null | { skill: string; before: Stats; after: Stats; error?: string };
    planItems: Record<string, { item: ItemSummary; base: Stats; stats: Stats }>;
    refunds?: { base: Stats; nodes: { id: number; name: string; type: string; ascendancy?: string; connector?: boolean; keeps?: string[]; branchIds?: number[]; without?: Stats }[] };
  };
}
export interface CompareResult {
  error?: string;
  item: ItemSummary; base: Stats;
  results: { slot: string; valid: boolean; stats: Stats; current: ItemSummary | null }[];
}

export interface TreeLayout {
  version: string;
  nodes: { id: number; x: number; y: number; t: 'n' | 'N' | 'K' | 'M' | 'C' | 'A' | 'S'; a?: string; name: string; sd: string[]; attr?: boolean }[];
  edges: [number, number][];
}
