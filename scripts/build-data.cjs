// Downloads PoE2 item data from Path of Building (PoE2) and converts it to compact JSON in ./data
// usage: node scripts/build-data.cjs [--ref dev] [--offline]   (offline = reuse files in .cache)
'use strict';
const fs = require('fs');
const path = require('path');

const ROOT = path.join(__dirname, '..');
const CACHE = path.join(ROOT, '.cache');
const OUT = path.join(ROOT, 'data');
const args = process.argv.slice(2);
const REF = args.includes('--ref') ? args[args.indexOf('--ref') + 1] : 'dev';
const OFFLINE = args.includes('--offline');
const RAW = `https://raw.githubusercontent.com/PathOfBuildingCommunity/PathOfBuilding-PoE2/${REF}/src/Data/`;
const BASE_FILES = ['amulet', 'axe', 'belt', 'body', 'boots', 'bow', 'claw', 'crossbow', 'dagger', 'flail', 'focus', 'gloves',
  'helmet', 'mace', 'quiver', 'ring', 'sceptre', 'shield', 'spear', 'staff', 'sword', 'talisman', 'wand'];

// ───────────── tiny Lua table-constructor parser ─────────────
function parseLuaTable(src, start) {
  let i = start;
  const ws = () => {
    for (;;) {
      while (i < src.length && /\s/.test(src[i])) i++;
      if (src.startsWith('--', i)) { while (i < src.length && src[i] !== '\n') i++; continue; }
      break;
    }
  };
  const str = () => {
    const q = src[i++]; let out = '';
    while (src[i] !== q) {
      if (src[i] === '\\') {
        const n = src[i + 1];
        out += n === 'n' ? '\n' : n === 't' ? '\t' : n; i += 2;
      } else out += src[i++];
    }
    i++; return out;
  };
  const value = () => {
    ws();
    const c = src[i];
    if (c === '{') return table();
    if (c === '"' || c === "'") return str();
    const m = /^-?(?:0x[0-9a-f]+|\d+\.?\d*(?:e[-+]?\d+)?|\.\d+)/i.exec(src.slice(i, i + 40));
    if (m) { i += m[0].length; return Number(m[0]); }
    const id = /^[A-Za-z_][\w.]*/.exec(src.slice(i, i + 80));
    if (id) { i += id[0].length; return id[0] === 'true' ? true : id[0] === 'false' ? false : id[0] === 'nil' ? null : id[0]; }
    throw new Error('Lua parse error at ' + i + ': ' + src.slice(i, i + 40));
  };
  const table = () => {
    i++; // {
    const arr = []; const map = {}; let hasMap = false;
    for (;;) {
      ws();
      if (src[i] === '}') { i++; break; }
      if (src[i] === '[') {
        i++; const k = value(); ws(); i++; /* ] */ ws(); i++; /* = */
        map[k] = value(); hasMap = true;
      } else {
        const save = i;
        const id = /^[A-Za-z_]\w*\s*=(?!=)/.exec(src.slice(i, i + 80));
        if (id) { i += id[0].length; map[id[0].replace(/\s*=$/, '')] = value(); hasMap = true; }
        else { i = save; arr.push(value()); }
      }
      ws();
      if (src[i] === ',' || src[i] === ';') i++;
    }
    if (!hasMap) return arr;
    if (arr.length) map._ = arr;
    return map;
  };
  i = start; ws();
  const v = table();
  return { value: v, end: i };
}

async function get(name) {
  const file = path.join(CACHE, name.replace(/\//g, '_'));
  if (OFFLINE && fs.existsSync(file)) return fs.readFileSync(file, 'utf8');
  const res = await fetch(RAW + name);
  if (!res.ok) throw new Error(`Download failed ${name}: ${res.status}`);
  const text = await res.text();
  fs.mkdirSync(CACHE, { recursive: true });
  fs.writeFileSync(file, text);
  return text;
}

function pairs(keys, vals) {
  const out = [];
  (keys || []).forEach((k, idx) => out.push([k, (vals || [])[idx] || 0]));
  return out;
}

async function main() {
  fs.mkdirSync(OUT, { recursive: true });
  console.log('Fetching mods…');
  const modSrc = await get('ModItem.lua');
  const modTable = parseLuaTable(modSrc, modSrc.indexOf('{', modSrc.indexOf('return'))).value;
  const mods = [];
  for (const [id, m] of Object.entries(modTable)) {
    if (m.type !== 'Prefix' && m.type !== 'Suffix') continue;
    const lines = (m._ || []).filter((x) => typeof x === 'string');
    if (!lines.length) continue;
    mods.push({
      id, t: m.type === 'Prefix' ? 'P' : 'S', a: m.affix || '', g: m.group || id, l: m.level || 1,
      x: lines, w: pairs(m.weightKey, m.weightVal), tg: m.modTags || []
    });
  }
  console.log(`  ${mods.length} prefix/suffix mods`);

  console.log('Fetching bases…');
  const bases = [];
  for (const f of BASE_FILES) {
    const src = await get('Bases/' + f + '.lua');
    const re = /itemBases\["([^"]+)"\]\s*=\s*\{/g; let m;
    while ((m = re.exec(src))) {
      const { value: b, end } = parseLuaTable(src, m.index + m[0].length - 1);
      re.lastIndex = end;
      if (!b.name || b.hidden) continue;
      const tags = Object.keys(b.tags || {}).filter((k) => b.tags[k]);
      bases.push({
        n: b.name, ty: b.type, st: b.subType || '', tags, imp: b.implicit || '', sk: b.socketLimit || 0,
        req: { l: (b.req && b.req.level) || 1, s: (b.req && b.req.str) || 0, d: (b.req && b.req.dex) || 0, i: (b.req && b.req.int) || 0 },
        ar: b.armour ? { a: b.armour.Armour || 0, e: b.armour.Evasion || 0, es: b.armour.EnergyShield || 0, bl: b.armour.BlockChance || 0 } : null,
        wp: b.weapon ? { mn: b.weapon.PhysicalMin || 0, mx: b.weapon.PhysicalMax || 0, cr: b.weapon.CritChanceBase || 0, aps: b.weapon.AttackRateBase || 0 } : null,
        sp: b.spirit || 0
      });
    }
  }
  console.log(`  ${bases.length} bases`);

  console.log('Fetching runes…');
  const runeSrc = await get('ModRunes.lua');
  const runeTable = parseLuaTable(runeSrc, runeSrc.indexOf('{', runeSrc.indexOf('return'))).value;
  const runes = [];
  for (const [name, slots] of Object.entries(runeTable)) {
    for (const [slot, r] of Object.entries(slots)) {
      if (!r || typeof r !== 'object') continue;
      const lines = (r._ || []).filter((x) => typeof x === 'string');
      if (!lines.length) continue;
      runes.push({ n: name, slot, ty: r.type || '', x: lines, l: r.levelReq || 1 });
    }
  }
  console.log(`  ${runes.length} rune/soul-core entries`);

  const meta = { source: 'PathOfBuilding-PoE2@' + REF, built: new Date().toISOString() };
  fs.writeFileSync(path.join(OUT, 'gamedata.json'), JSON.stringify({ meta, mods, bases, runes }));
  console.log('Wrote data/gamedata.json (' + Math.round(fs.statSync(path.join(OUT, 'gamedata.json')).size / 1024) + ' KB)');
}

if (require.main === module) main().catch((e) => { console.error(e); process.exit(1); });
module.exports = { parseLuaTable, main };
