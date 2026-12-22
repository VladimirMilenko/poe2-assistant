//! Shapes returned by Path of Building (pob-bridge/bridge.lua) and by the assistant. Stats use PoB output names.
//! Lua tables come through dkjson, where an empty table is `[]` even when it is a map — hence the lenient helpers.
use serde::{de, Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

// ───────── lenient deserializers ─────────

/// A map that may arrive as `[]` (empty Lua table) or as an array (Lua table with 1..n keys).
pub fn de_map<'de, D, V>(d: D) -> Result<BTreeMap<String, V>, D::Error>
where
    D: Deserializer<'de>,
    V: Deserialize<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum M<V> {
        Map(BTreeMap<String, V>),
        Seq(Vec<Option<V>>),
        Null(()),
    }
    Ok(match M::<V>::deserialize(d)? {
        M::Map(m) => m,
        M::Seq(v) => v.into_iter().enumerate().filter_map(|(i, x)| x.map(|x| ((i + 1).to_string(), x))).collect(),
        M::Null(_) => BTreeMap::new(),
    })
}

/// Vec that may arrive as `{}`-ish map or null.
pub fn de_vec<'de, D, V>(d: D) -> Result<Vec<V>, D::Error>
where
    D: Deserializer<'de>,
    V: Deserialize<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum M<V> {
        Seq(Vec<V>),
        Map(BTreeMap<String, V>),
        Null(()),
    }
    Ok(match M::<V>::deserialize(d)? {
        M::Seq(v) => v,
        M::Map(m) => m.into_values().collect(),
        M::Null(_) => Vec::new(),
    })
}

fn id_from(v: &serde_json::Value) -> Option<i64> {
    match v {
        serde_json::Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        serde_json::Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}
pub fn de_id<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    id_from(&v).ok_or_else(|| de::Error::custom("bad id"))
}
pub fn de_ids<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<i64>, D::Error> {
    let v: Vec<serde_json::Value> = de_vec(d)?;
    Ok(v.iter().filter_map(id_from).collect())
}
pub fn de_opt_ids<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<i64>>, D::Error> {
    let v: Option<serde_json::Value> = Option::deserialize(d)?;
    Ok(match v {
        Some(serde_json::Value::Array(a)) => Some(a.iter().filter_map(id_from).collect()),
        Some(serde_json::Value::Object(m)) => Some(m.values().filter_map(id_from).collect()),
        _ => None,
    })
}
/// Number or missing/null/false → f64 (0 default).
pub fn de_num<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_f64().unwrap_or(0.0))
}
pub fn de_opt_num<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(v.and_then(|v| v.as_f64()))
}
/// String or missing/null/other → String.
pub fn de_str<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(match v {
        Some(serde_json::Value::String(s)) => s,
        Some(serde_json::Value::Number(n)) => n.to_string(),
        _ => String::new(),
    })
}
pub fn de_opt_str<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(match v {
        Some(serde_json::Value::String(s)) if !s.is_empty() => Some(s),
        _ => None,
    })
}

// ───────── stats ─────────

/// PoB output values by name ("Life", "FireResist", "FullDPS", …).
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Stats(pub BTreeMap<String, f64>);
impl<'de> Deserialize<'de> for Stats {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let m: BTreeMap<String, serde_json::Value> = de_map(d)?;
        Ok(Stats(m.into_iter().filter_map(|(k, v)| v.as_f64().map(|f| (k, f))).collect()))
    }
}
impl Stats {
    pub fn get(&self, k: &str) -> Option<f64> {
        self.0.get(k).copied()
    }
    /// value or 0
    pub fn g(&self, k: &str) -> f64 {
        self.get(k).unwrap_or(0.0)
    }
}
/// Optional stats: `false`/missing → None.
pub fn de_opt_stats<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Stats>, D::Error> {
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(match v {
        Some(v @ serde_json::Value::Object(_)) => serde_json::from_value(v).ok(),
        Some(serde_json::Value::Array(a)) if a.is_empty() => Some(Stats::default()),
        _ => None,
    })
}

// ───────── items / gems / passives ─────────

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Req {
    #[serde(default, deserialize_with = "de_num")]
    pub level: f64,
    #[serde(default, deserialize_with = "de_num")]
    pub str: f64,
    #[serde(default, deserialize_with = "de_num")]
    pub dex: f64,
    #[serde(default, deserialize_with = "de_num")]
    pub int: f64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ModLine {
    #[serde(default, deserialize_with = "de_str")]
    pub text: String,
    #[serde(default, deserialize_with = "de_str")]
    pub kind: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemSummary {
    #[serde(default, deserialize_with = "de_str")]
    pub name: String,
    #[serde(default, deserialize_with = "de_opt_str")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "de_str")]
    pub base_name: String,
    #[serde(default, rename = "type", deserialize_with = "de_str")]
    pub ty: String,
    #[serde(default, deserialize_with = "de_str")]
    pub rarity: String,
    #[serde(default, deserialize_with = "de_opt_str")]
    pub primary_slot: Option<String>,
    #[serde(default)]
    pub req: Req,
    #[serde(default, deserialize_with = "de_vec")]
    pub lines: Vec<ModLine>,
}
impl ItemSummary {
    pub fn display_name(&self) -> String {
        self.title.clone().unwrap_or_else(|| self.name.clone())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gem {
    #[serde(default, deserialize_with = "de_str")]
    pub name: String,
    #[serde(default, deserialize_with = "de_num")]
    pub level: f64,
    #[serde(default, deserialize_with = "de_opt_num")]
    pub quality: Option<f64>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub support: bool,
    #[serde(default, deserialize_with = "de_opt_num")]
    pub max_level: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_num")]
    pub req_level: Option<f64>,
    /// character level from which the skill can be had at all (a finished build has its gems at level 20)
    #[serde(default, deserialize_with = "de_opt_num")]
    pub min_level: Option<f64>,
}
impl Gem {
    pub fn can_level(&self) -> bool {
        !self.support && self.max_level.map_or(false, |m| m > self.level)
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    #[serde(default, deserialize_with = "de_num")]
    pub index: f64,
    #[serde(default, deserialize_with = "de_opt_str")]
    pub label: Option<String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, deserialize_with = "de_opt_str")]
    pub slot: Option<String>,
    #[serde(default, deserialize_with = "de_vec")]
    pub gems: Vec<Gem>,
    #[serde(default)]
    pub main: bool,
    #[serde(default)]
    pub from_item: bool,
}
impl Group {
    pub fn active(&self) -> Option<&Gem> {
        self.gems.iter().find(|g| !g.support && !g.name.is_empty())
    }
    /// Skill gems that can be higher now. A skill that comes with an item has no gem to level.
    pub fn to_level(&self) -> impl Iterator<Item = &Gem> {
        self.gems.iter().filter(|x| !self.from_item && x.can_level())
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PassiveNode {
    #[serde(deserialize_with = "de_id")]
    pub id: i64,
    #[serde(default, deserialize_with = "de_str")]
    pub name: String,
    #[serde(default, rename = "type", deserialize_with = "de_str")]
    pub ty: String,
    #[serde(default, deserialize_with = "de_opt_str")]
    pub ascendancy: Option<String>,
    #[serde(default, deserialize_with = "de_vec")]
    pub stats: Vec<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Counts {
    #[serde(default, deserialize_with = "de_num")]
    pub normal: f64,
    #[serde(default, deserialize_with = "de_num")]
    pub notable: f64,
    #[serde(default, deserialize_with = "de_num")]
    pub keystone: f64,
    #[serde(default, deserialize_with = "de_num")]
    pub ascendancy: f64,
    /// how many of these came for nothing: a weapon set point is spent once in each set
    #[serde(default, deserialize_with = "de_num")]
    pub shared: f64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DetailItem {
    #[serde(default, deserialize_with = "de_str")]
    pub raw: String,
    #[serde(default)]
    pub summary: ItemSummary,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    #[serde(default, deserialize_with = "de_num")]
    pub level: f64,
    #[serde(default, deserialize_with = "de_vec")]
    pub groups: Vec<Group>,
    #[serde(default, deserialize_with = "de_num")]
    pub main_socket_group: f64,
    #[serde(default, deserialize_with = "de_vec")]
    pub nodes: Vec<PassiveNode>,
    #[serde(default, deserialize_with = "de_ids")]
    pub node_ids: Vec<i64>,
    #[serde(default)]
    pub counts: Counts,
    #[serde(default, deserialize_with = "de_map")]
    pub items: BTreeMap<String, DetailItem>,
    /// what asks for the most of an attribute: "Int" → "Spark"
    #[serde(default, deserialize_with = "de_map")]
    pub needs: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct IdTitle {
    #[serde(deserialize_with = "de_id")]
    pub id: i64,
    #[serde(default, deserialize_with = "de_str")]
    pub title: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PobState {
    #[serde(default, deserialize_with = "de_num")]
    pub level: f64,
    #[serde(default, deserialize_with = "de_str")]
    pub class_name: String,
    #[serde(default, deserialize_with = "de_str")]
    pub ascendancy: String,
    #[serde(default, deserialize_with = "de_opt_str")]
    pub main_skill: Option<String>,
    #[serde(default)]
    pub stats: Stats,
    /// the minions whose damage `stats` counts, when the main skill is a minion skill
    #[serde(default, deserialize_with = "de_vec")]
    pub army: Vec<crate::army::Minions>,
    #[serde(default, deserialize_with = "de_opt_num")]
    pub points_used: Option<f64>,
    #[serde(default, deserialize_with = "de_vec")]
    pub specs: Vec<IdTitle>,
    #[serde(default, deserialize_with = "de_vec")]
    pub item_sets: Vec<IdTitle>,
    #[serde(default, deserialize_with = "de_opt_num")]
    pub active_spec: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_num")]
    pub active_item_set: Option<f64>,
    #[serde(default, deserialize_with = "de_map")]
    pub equipped: BTreeMap<String, ItemSummary>,
    #[serde(default, deserialize_with = "de_map")]
    pub errors: BTreeMap<String, String>,
}
impl PobState {
    pub fn who(&self) -> &str {
        if self.ascendancy.is_empty() { &self.class_name } else { &self.ascendancy }
    }
}

// ───────── PoB call results ─────────

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CompareRow {
    #[serde(default, deserialize_with = "de_str")]
    pub slot: String,
    #[serde(default)]
    pub valid: bool,
    #[serde(default)]
    pub stats: Stats,
    #[serde(default)]
    pub current: Option<ItemSummary>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CompareResult {
    #[serde(default, deserialize_with = "de_opt_str")]
    pub error: Option<String>,
    #[serde(default)]
    pub item: ItemSummary,
    #[serde(default)]
    pub base: Stats,
    #[serde(default, deserialize_with = "de_vec")]
    pub results: Vec<CompareRow>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SlotEval {
    #[serde(default)]
    pub empty: Stats,
    #[serde(default, deserialize_with = "de_opt_stats")]
    pub ideal: Option<Stats>,
    /// with each of the other items asked for (`false` = PoB can't read it)
    #[serde(default, skip_serializing, deserialize_with = "de_eval_results")]
    pub tries: Vec<Option<Stats>>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SlotEvals {
    #[serde(default)]
    pub base: Stats,
    #[serde(default, deserialize_with = "de_map")]
    pub slots: BTreeMap<String, SlotEval>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeImpact {
    #[serde(default)]
    pub base: Stats,
    #[serde(default, deserialize_with = "de_map")]
    pub add: BTreeMap<String, Stats>,
    #[serde(default, deserialize_with = "de_map")]
    pub remove: BTreeMap<String, Stats>,
    #[serde(default, deserialize_with = "de_map")]
    pub path: BTreeMap<String, f64>,
    #[serde(default, deserialize_with = "de_map")]
    pub path_stats: BTreeMap<String, Stats>,
    #[serde(default, deserialize_with = "de_map")]
    pub path_ids: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BeforeAfter {
    #[serde(default)]
    pub before: Stats,
    #[serde(default)]
    pub after: Stats,
    #[serde(default, deserialize_with = "de_opt_str")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Relevant {
    #[serde(default, deserialize_with = "de_str")]
    pub var: String,
    #[serde(default, deserialize_with = "de_str")]
    pub label: String,
    #[serde(default, deserialize_with = "de_vec")]
    pub sources: Vec<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CombatProfile {
    #[serde(default, deserialize_with = "de_opt_str")]
    pub skill: Option<String>,
    #[serde(default, deserialize_with = "de_map")]
    pub flags: BTreeMap<String, bool>,
    #[serde(default, deserialize_with = "de_map")]
    pub types: BTreeMap<String, f64>,
    #[serde(default)]
    pub ailments: Stats,
    #[serde(default, deserialize_with = "de_vec")]
    pub relevant: Vec<Relevant>,
    #[serde(default)]
    pub stats: Stats,
}
impl CombatProfile {
    pub fn flag(&self, k: &str) -> bool {
        self.flags.get(k).copied().unwrap_or(false)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NamedStats {
    #[serde(default, deserialize_with = "de_str")]
    pub name: String,
    #[serde(default)]
    pub stats: Stats,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Scenarios {
    #[serde(default)]
    pub base: Stats,
    #[serde(default, deserialize_with = "de_vec")]
    pub sets: Vec<NamedStats>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Probes {
    #[serde(default)]
    pub base: Stats,
    #[serde(default, deserialize_with = "de_vec")]
    pub lines: Vec<Stats>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EvalGroups {
    /// one entry per text; `None` when PoB rejected the group
    #[serde(default, deserialize_with = "de_eval_results")]
    pub results: Vec<Option<Stats>>,
}
fn de_eval_results<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Option<Stats>>, D::Error> {
    let v: Vec<serde_json::Value> = de_vec(d)?;
    Ok(v.into_iter()
        .map(|x| match x {
            serde_json::Value::Object(_) => serde_json::from_value(x).ok(),
            serde_json::Value::Array(a) if a.is_empty() => Some(Stats::default()),
            _ => None,
        })
        .collect())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NearbyNotable {
    #[serde(deserialize_with = "de_id")]
    pub id: i64,
    #[serde(default, deserialize_with = "de_str")]
    pub name: String,
    #[serde(default, deserialize_with = "de_num")]
    pub path_len: f64,
    #[serde(default, deserialize_with = "de_ids")]
    pub path_ids: Vec<i64>,
    #[serde(default, deserialize_with = "de_vec")]
    pub stats: Vec<String>,
    #[serde(default)]
    pub path_stats: Stats,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Nearby {
    #[serde(default)]
    pub base: Stats,
    #[serde(default, deserialize_with = "de_vec")]
    pub notables: Vec<NearbyNotable>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefundNode {
    #[serde(deserialize_with = "de_id")]
    pub id: i64,
    #[serde(default, deserialize_with = "de_str")]
    pub name: String,
    #[serde(default, deserialize_with = "de_opt_str")]
    pub ascendancy: Option<String>,
    #[serde(default)]
    pub connector: bool,
    #[serde(default, deserialize_with = "de_vec")]
    pub keeps: Vec<String>,
    #[serde(default, deserialize_with = "de_opt_ids")]
    pub branch_ids: Option<Vec<i64>>,
    #[serde(default, deserialize_with = "de_opt_stats")]
    pub without: Option<Stats>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Refunds {
    #[serde(default)]
    pub base: Stats,
    #[serde(default, deserialize_with = "de_vec")]
    pub nodes: Vec<RefundNode>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TreeNode {
    #[serde(deserialize_with = "de_id")]
    pub id: i64,
    #[serde(default, deserialize_with = "de_num")]
    pub x: f64,
    #[serde(default, deserialize_with = "de_num")]
    pub y: f64,
    #[serde(default, deserialize_with = "de_str")]
    pub t: String,
    #[serde(default, deserialize_with = "de_opt_str")]
    pub a: Option<String>,
    #[serde(default, deserialize_with = "de_str")]
    pub name: String,
    #[serde(default, deserialize_with = "de_vec")]
    pub sd: Vec<String>,
    /// PoB icon path (Art/2DArt/SkillIcons/...dds)
    #[serde(default, deserialize_with = "de_str")]
    pub ic: String,
    #[serde(default, deserialize_with = "de_num")]
    pub gx: f64,
    #[serde(default, deserialize_with = "de_num")]
    pub gy: f64,
    /// orbit index around (gx, gy)
    #[serde(default, deserialize_with = "de_num")]
    pub o: f64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TreeLayout {
    #[serde(default, deserialize_with = "de_str")]
    pub version: String,
    #[serde(default, deserialize_with = "de_vec")]
    pub nodes: Vec<TreeNode>,
    #[serde(default, deserialize_with = "de_edges")]
    pub edges: Vec<(i64, i64)>,
    /// per edge: PoE2 connection orbit (0 = straight / same-orbit arc; ±n = arc of orbit n's radius, sign = side)
    #[serde(default)]
    pub eo: Vec<f64>,
    /// orbit radii by orbit index
    #[serde(default)]
    pub radii: Vec<f64>,
}
fn de_edges<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<(i64, i64)>, D::Error> {
    let v: Vec<serde_json::Value> = de_vec(d)?;
    Ok(v.iter()
        .filter_map(|e| {
            let a = e.as_array()?;
            Some((id_from(a.first()?)?, id_from(a.get(1)?)?))
        })
        .collect())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ClassInfo {
    #[serde(default, deserialize_with = "de_str")]
    pub name: String,
    #[serde(default, deserialize_with = "de_vec")]
    pub ascendancies: Vec<String>,
}

// ───────── the assistant's analysis ─────────

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Situation {
    pub var: String,
    pub label: String,
    pub auto: bool,
    pub on: bool,
    pub overridden: bool,
    pub your_build: bool,
    pub referenced: bool,
    pub sources: Vec<String>,
    pub flipped: Option<Stats>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Capabilities {
    pub shares: BTreeMap<String, f64>,
    pub chill: bool,
    pub freeze: bool,
    pub freeze_bosses: bool,
    pub shock: bool,
    pub electrocute: bool,
    pub ignite: bool,
    pub armour_break: bool,
    pub poison: bool,
    pub bleed: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Probe {
    pub line: String,
    pub stats: Stats,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Combat {
    pub mode: String,
    pub profile: CombatProfile,
    pub capabilities: Capabilities,
    pub base: Stats,
    pub clear: Stats,
    pub boss: Stats,
    pub situations: Vec<Situation>,
    pub probes: Vec<Probe>,
    pub probe_base: Stats,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ExtraItem {
    pub id: String,
    pub name: String,
    pub rarity: String,
    pub note: Option<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Plan {
    pub name: String,
    pub state: PobState,
    pub details: Details,
    pub notes: BTreeMap<String, String>,
    pub extra: Vec<ExtraItem>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct You {
    pub state: PobState,
    pub details: Details,
}

/// Item-engine suggestion for one slot (realistic rare, bases, runes, vendor search).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BaseInfo {
    pub n: String,
    pub ty: String,
    pub st: String,
    pub req_level: f64,
    pub imp: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Affix {
    pub ty: String,
    pub affix: String,
    pub tier_level: f64,
    pub text: String,
    /// value of one point of each line for this character (same order as the " / "-separated lines); the trade
    /// search ranks listings by the weighted sum
    #[serde(default)]
    pub weights: Vec<f64>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct IdealItem {
    pub base: BaseInfo,
    pub affixes: Vec<Affix>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RuneOpt {
    pub name: String,
    pub text: String,
    pub level: f64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EngineSlot {
    pub slot: String,
    pub notes: Vec<String>,
    pub runes: Vec<RuneOpt>,
    pub regex: String,
    pub efficiency: f64,
    pub priority: f64,
    pub ideal: Option<IdealItem>,
    /// the stats `ideal` was chosen from
    #[serde(skip)]
    pub choice: Vec<Affix>,
    /// `ideal` as it was chosen for this slot by itself, and the character with it, where a plan in maps chose another one
    /// (`engine::with_rares`)
    #[serde(skip)]
    pub alone: Option<(IdealItem, Stats)>,
    pub best_base: Option<BaseInfo>,
    pub alt_bases: Vec<BaseInfo>,
    /// what to do with the item you wear there (currency, quality, sockets)
    #[serde(default)]
    pub craft: Vec<String>,
}
impl EngineSlot {
    /// The rare to look for, chosen for this slot by itself.
    pub fn by_itself(&self) -> Option<&IdealItem> {
        self.alone.as_ref().map(|x| &x.0).or(self.ideal.as_ref())
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ItemLayer {
    pub slots: BTreeMap<String, EngineSlot>,
    pub archetype: String,
    pub elements: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MissingNode {
    pub node: PassiveNode,
    pub stats1: Option<Stats>,
    pub path_len: Option<f64>,
    pub path_stats: Option<Stats>,
    pub path_ids: Option<Vec<i64>>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct OffPlanNode {
    pub node: PassiveNode,
    pub without: Option<Stats>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TierUp {
    pub from: String,
    pub to: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LaterSupport {
    pub name: String,
    pub level: f64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SkillDiff {
    pub skill: String,
    pub in_plan_main: bool,
    pub have: bool,
    pub your_main: bool,
    pub missing_supports: Vec<String>,
    pub tier_upgrades: Vec<TierUp>,
    pub extra_supports: Vec<String>,
    pub later_supports: Vec<LaterSupport>,
    pub slots: Option<usize>,
    pub used: usize,
    pub plan_support_count: usize,
    pub sockets_known: bool,
    pub your_level: Option<f64>,
    pub max_level: Option<f64>,
    pub plan_level: f64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SupportPlan {
    pub skill: String,
    pub slots: usize,
    pub sockets_known: bool,
    pub used: usize,
    pub current: Vec<String>,
    pub recommended: Vec<String>,
    pub add: Vec<String>,
    pub remove: Vec<String>,
    pub values: BTreeMap<String, f64>,
    pub later: Vec<LaterSupport>,
    pub plan_support_count: usize,
    pub before: Stats,
    pub after: Stats,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlanItem {
    pub item: ItemSummary,
    pub base: Stats,
    pub stats: Stats,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Divergence {
    pub base: Stats,
    pub shared_nodes: usize,
    pub off_plan_small: usize,
    pub ascendancy_match: bool,
    pub class_match: bool,
    pub missing_nodes: Vec<MissingNode>,
    pub off_plan_nodes: Vec<OffPlanNode>,
    pub skills: Vec<SkillDiff>,
    pub support_plan: Option<SupportPlan>,
    pub off_plan_skills: Vec<String>,
    pub plan_items: BTreeMap<String, PlanItem>,
    pub refunds: Option<Refunds>,
}

/// One stat, valued on your character: PoB measured `probe` (Combat.probes[probe]); `scale` converts that to a good
/// roll at your level. `slots` = where it can roll.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StatValue {
    pub probe: usize,
    pub line: String,
    pub key: String,
    pub roll: f64,
    pub roll_text: String,
    pub scale: f64,
    pub slots: Vec<String>,
}

/// One mod on a unique you wear: your stats without it, and skills that go with it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UniqueMod {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub without: Stats,
    #[serde(default, deserialize_with = "de_vec")]
    pub skills: Vec<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UniqueSlot {
    #[serde(default)]
    pub name: String,
    /// skills the item grants
    #[serde(default, deserialize_with = "de_vec")]
    pub skills: Vec<String>,
    #[serde(default, deserialize_with = "de_vec")]
    pub mods: Vec<UniqueMod>,
}
/// What the uniques you wear give you, mod by mod (what you'd lose by replacing them).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UniqueMods {
    #[serde(default)]
    pub base: Stats,
    #[serde(default, deserialize_with = "de_map")]
    pub slots: BTreeMap<String, UniqueSlot>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Analysis {
    pub key: Option<String>,
    pub at: i64,
    pub mode: String,
    pub plan: Option<Plan>,
    pub you: Option<You>,
    pub slots: Option<SlotEvals>,
    pub items: Option<ItemLayer>,
    pub gem_level_impact: Option<BeforeAfter>,
    pub divergence: Option<Divergence>,
    pub combat: Option<Combat>,
    pub nearby: Option<Nearby>,
    #[serde(default)]
    pub stat_values: Vec<StatValue>,
    #[serde(default)]
    pub unique_mods: Option<UniqueMods>,
    /// what it was asked for (`Request::maps`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maps: Option<crate::maps::Maps>,
}
impl Analysis {
    pub fn you(&self) -> &You {
        self.you.as_ref().expect("analysis without character")
    }
    pub fn level(&self) -> f64 {
        self.you.as_ref().map(|y| y.state.level).unwrap_or(1.0)
    }
}
