/* PoE2 Gear Helper — engine (no DOM). ES module shared by the UI and the tests.
 *
 * Model
 *  - Every mod line is reduced to a template ("+# to maximum Life") + value. Works for any mod in the game.
 *  - Game data (PoB-PoE2 export) tells us, per template, which tiers can roll on which bases at which item level.
 *    A stat's value is normalised against the best roll available on that base at your level (n = value / maxAt).
 *  - Weights w(stat) come from the build: stats on the planner's gear, mod tags that match the build profile,
 *    leveling universals (life, movement speed), and optionally AI-assigned weights.
 *  - Resistances use a capped utility: only resistance below the cap counts.
 *  - U(gear) = Σ_items Σ_stats w·n + base quality + R(resistances). Slot priority = U(ideal rare at your level) − U(current).
 */

  // ───────────────────────── templates ─────────────────────────
  var NUM_RE = /(\d+(?:\.\d+)?)/g;
  function templ(line) {
    var lo = [], hi = [];
    var t = String(line)
      .replace(/\((-?\d+(?:\.\d+)?)\s*[-–]\s*(-?\d+(?:\.\d+)?)\)/g, function (m, a, b) { lo.push(+a); hi.push(+b); return '#'; })
      .replace(NUM_RE, function (m) {
        // numbers already replaced by '#' are gone; remaining are literal values
        lo.push(+m); hi.push(+m); return '#';
      });
    // keep relative order of numbers: re-run to compute order-correct arrays
    var order = [], re = /\((-?\d+(?:\.\d+)?)\s*[-–]\s*(-?\d+(?:\.\d+)?)\)|(\d+(?:\.\d+)?)/g, m;
    while ((m = re.exec(line))) order.push(m[3] !== undefined ? [+m[3], +m[3]] : [+m[1], +m[2]]);
    lo = order.map(function (x) { return x[0]; }); hi = order.map(function (x) { return x[1]; });
    var key = t.replace(/\s+/g, ' ').trim().toLowerCase();
    var combine = function (arr) {
      if (!arr.length) return 0;
      if (arr.length >= 2 && /# to #/.test(key)) return (arr[0] + arr[1]) / 2;
      return arr[0];
    };
    return { key: key, text: t.trim(), value: combine(hi.map(function (h, i) { return (h + lo[i]) / 2; })), lo: combine(lo), hi: combine(hi) };
  }

  var RES_RE = /^\+?#% to (all elemental|fire|cold|lightning|chaos)(?: and (fire|cold|lightning|chaos))? resistances?$/;
  function resVector(key, value) {
    var m = RES_RE.exec(key);
    if (!m) return null;
    var v = { fire: 0, cold: 0, lightning: 0, chaos: 0 };
    if (m[1] === 'all elemental') { v.fire = v.cold = v.lightning = value; }
    else { v[m[1]] += value; if (m[2]) v[m[2]] += value; }
    return v;
  }

  var ATTR_RE = /^\+?# to (all attributes|strength|dexterity|intelligence)(?: and (strength|dexterity|intelligence))?$/;
  var ATTR_SHORT = { strength: 'str', dexterity: 'dex', intelligence: 'int' };
  function attrVector(key, value) {
    var m = ATTR_RE.exec(key);
    if (!m) return null;
    var v = { str: 0, dex: 0, int: 0 };
    if (m[1] === 'all attributes') { v.str = v.dex = v.int = value; }
    else { v[ATTR_SHORT[m[1]]] += value; if (m[2]) v[ATTR_SHORT[m[2]]] += value; }
    return v;
  }

  // ───────────────────────── game data ─────────────────────────
  function GameData(raw) {
    var self = this;
    this.meta = raw.meta || {};
    this.mods = raw.mods;
    this.bases = raw.bases;
    this.runes = raw.runes || [];
    this.byKey = {};
    this.tagsByKey = {};
    this.mods.forEach(function (m, mi) {
      m.lines = m.x.map(templ);
      m.spawnable = m.w.some(function (p) { return p[1] > 0; });
      m.lines.forEach(function (ln, li) {
        (self.byKey[ln.key] = self.byKey[ln.key] || []).push({ mi: mi, li: li, l: m.l, hi: ln.hi, lo: ln.lo });
        var ts = self.tagsByKey[ln.key] = self.tagsByKey[ln.key] || {};
        m.tg.forEach(function (t) { ts[t] = 1; });
      });
    });
    Object.keys(this.byKey).forEach(function (k) { self.byKey[k].sort(function (a, b) { return a.l - b.l; }); });
    this.baseByName = {};
    this.bases.forEach(function (b) {
      b.tagSet = {}; b.tags.forEach(function (t) { b.tagSet[t] = 1; });
      var k = b.n.toLowerCase();
      if (!self.baseByName[k]) self.baseByName[k] = b;
    });
    this.baseNamesByLen = Object.keys(this.baseByName).sort(function (a, b) { return b.length - a.length; });
    this.runes.forEach(function (r) { r.lines = r.x.map(templ); });
    this.allKeys = Object.keys(this.byKey);
  }
  GameData.prototype.weight = function (mod, tagSet) {
    for (var i = 0; i < mod.w.length; i++) if (tagSet[mod.w[i][0]]) return mod.w[i][1];
    return 0;
  };
  GameData.prototype.tags = function (key) { return Object.keys(this.tagsByKey[key] || {}); };
  // Best roll of a template available on a base (tagSet) at item level `lvl`. tagSet null = any base.
  GameData.prototype.maxAt = function (key, tagSet, lvl) {
    var list = this.byKey[key]; if (!list) return null;
    var best = null;
    for (var i = 0; i < list.length; i++) {
      var e = list[i]; if (e.l > lvl) break;
      var mod = this.mods[e.mi];
      if (tagSet ? this.weight(mod, tagSet) > 0 : mod.spawnable) { if (best === null || e.hi > best) best = e.hi; }
    }
    return best;
  };
  GameData.prototype.canRoll = function (key, tagSet) {
    var list = this.byKey[key]; if (!list) return false;
    for (var i = 0; i < list.length; i++) if (this.weight(this.mods[list[i].mi], tagSet) > 0) return true;
    return false;
  };
  GameData.prototype.findBase = function (name) {
    if (!name) return null;
    var n = name.toLowerCase().trim();
    if (this.baseByName[n]) return this.baseByName[n];
    for (var i = 0; i < this.baseNamesByLen.length; i++) {
      var bn = this.baseNamesByLen[i];
      if (n.indexOf(bn) !== -1) return this.baseByName[bn];
    }
    return null;
  };

  // ───────────────────────── XML / PoB ─────────────────────────
  function decodeEntities(s) {
    return s.replace(/&(#x[0-9a-f]+|#\d+|amp|lt|gt|quot|apos);/gi, function (m, e) {
      var l = e.toLowerCase();
      if (l === 'amp') return '&'; if (l === 'lt') return '<'; if (l === 'gt') return '>';
      if (l === 'quot') return '"'; if (l === 'apos') return "'";
      if (l[1] === 'x') return String.fromCodePoint(parseInt(l.slice(2), 16));
      return String.fromCodePoint(parseInt(l.slice(1), 10));
    });
  }
  function parseAttrs(s) {
    var out = {}, re = /([^\s=\/>]+)\s*=\s*("([^"]*)"|'([^']*)')/g, m;
    while ((m = re.exec(s))) out[m[1]] = decodeEntities(m[3] !== undefined ? m[3] : m[4]);
    return out;
  }
  function parseXML(src) {
    var rootN = { name: '#root', attrs: {}, children: [], text: '' }, stack = [rootN];
    var re = /<!--[\s\S]*?-->|<!\[CDATA\[([\s\S]*?)\]\]>|<\?[\s\S]*?\?>|<\/([^\s>]+)\s*>|<([^\s\/>!?]+)((?:\s+[^\s=\/>]+\s*=\s*(?:"[^"]*"|'[^']*'))*)\s*(\/?)>|([^<]+)/g, m;
    while ((m = re.exec(src))) {
      var top = stack[stack.length - 1];
      if (m[1] !== undefined) top.text += m[1];
      else if (m[2]) { for (var k = stack.length - 1; k > 0; k--) if (stack[k].name === m[2]) { stack.length = k; break; } }
      else if (m[3]) { var node = { name: m[3], attrs: parseAttrs(m[4] || ''), children: [], text: '' }; top.children.push(node); if (!m[5]) stack.push(node); }
      else if (m[6] !== undefined) top.text += decodeEntities(m[6]);
    }
    return rootN;
  }
  function kids(n, name) { return n ? n.children.filter(function (c) { return c.name === name; }) : []; }
  function kid(n, name) { return kids(n, name)[0] || null; }
  function deep(n, name) {
    if (!n) return null;
    for (var i = 0; i < n.children.length; i++) { var c = n.children[i]; if (c.name === name) return c; var d = deep(c, name); if (d) return d; }
    return null;
  }
  async function decodePobCode(input) {
    var t = (input || '').trim();
    if (!t) throw new Error('Empty build code.');
    if (t[0] === '<') return t;
    var s = t.replace(/\s+/g, '').replace(/-/g, '+').replace(/_/g, '/');
    while (s.length % 4) s += '=';
    var bytes;
    try { var bin = atob(s); bytes = new Uint8Array(bin.length); for (var i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i); }
    catch (e) { throw new Error('That is not a Path of Building code (base64 decode failed).'); }
    try {
      var stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream('deflate'));
      return await new Response(stream).text();
    } catch (e) { throw new Error('Could not decompress the build code — copy the full code from PoB (Import/Export Build → Generate).'); }
  }

  // ───────────────────────── items ─────────────────────────
  var SLOTS = ['Weapon 1', 'Weapon 2', 'Helmet', 'Body Armour', 'Gloves', 'Boots', 'Amulet', 'Ring 1', 'Ring 2', 'Belt'];
  var CASTER_TYPES = { Wand: 1, Staff: 1, Sceptre: 1 };
  var OFFHAND_TYPES = { Shield: 1, Focus: 1, Quiver: 1 };
  var ARMOUR_TYPES = { Helmet: 1, 'Body Armour': 1, Gloves: 1, Boots: 1, Shield: 1 };
  var CLASS_TYPE = {
    'body armours': 'Body Armour', helmets: 'Helmet', gloves: 'Gloves', boots: 'Boots', rings: 'Ring', amulets: 'Amulet', belts: 'Belt',
    shields: 'Shield', bucklers: 'Shield', foci: 'Focus', quivers: 'Quiver', wands: 'Wand', staves: 'Staff', quarterstaves: 'Staff',
    sceptres: 'Sceptre', bows: 'Bow', crossbows: 'Crossbow', spears: 'Spear', talismans: 'Talisman', flails: 'Flail', claws: 'Claw', daggers: 'Dagger',
    'one hand maces': 'One Hand Mace', 'two hand maces': 'Two Hand Mace', 'one hand swords': 'One Hand Sword', 'two hand swords': 'Two Hand Sword',
    'one hand axes': 'One Hand Axe', 'two hand axes': 'Two Hand Axe'
  };
  function typeToSlot(ty) {
    if (!ty) return null;
    if (ty === 'Ring') return 'Ring';
    if (ty === 'Helmet' || ty === 'Body Armour' || ty === 'Gloves' || ty === 'Boots' || ty === 'Amulet' || ty === 'Belt') return ty;
    if (OFFHAND_TYPES[ty]) return 'Weapon 2';
    return 'Weapon 1';
  }

  var TAG_WORDS = ['implicit', 'rune', 'enchant', 'crafted', 'desecrated', 'fractured', 'augmented', 'unmet', 'veiled'];
  function resolveRanges(line, range) {
    line = line.replace(/(\d)\((-?\d+(?:\.\d+)?)[-–](-?\d+(?:\.\d+)?)\)/g, '$1');
    return line.replace(/\((-?\d+(?:\.\d+)?)[-–](-?\d+(?:\.\d+)?)\)/g, function (m, a, b) {
      var lo = +a, h = +b, v = lo + (h - lo) * (range == null ? 0.5 : range);
      return /\./.test(a + b) ? v.toFixed(1) : String(Math.round(v));
    });
  }
  function buildMod(raw, kind) {
    var line = raw.trim(), tags = [], range = null;
    line = line.replace(/\{([^}]*)\}/g, function (m, inner) {
      var p = inner.split(':');
      if (p[0] === 'range') range = parseFloat(p[1]); else if (TAG_WORDS.indexOf(p[0]) !== -1) tags.push(p[0]);
      return '';
    });
    line = line.replace(/\s*\((implicit|rune|enchant|crafted|desecrated|fractured|augmented|veiled)\)\s*$/i, function (m, t) { tags.push(t.toLowerCase()); return ''; });
    line = resolveRanges(line, range).replace(/[−–]/g, '-').trim();
    if (tags.indexOf('implicit') !== -1) kind = 'implicit';
    if (tags.indexOf('rune') !== -1) kind = 'rune';
    if (tags.indexOf('enchant') !== -1) kind = 'enchant';
    var t = templ(line);
    return { text: line, kind: kind, key: t.key, value: t.value };
  }

  var PROP_RE = /^(Item Class|Rarity|Quality|Armour|Evasion Rating|Evasion|Energy Shield|Ward|Block chance|Spirit|Physical Damage|Elemental Damage|Fire Damage|Cold Damage|Lightning Damage|Chaos Damage|Critical Hit Chance|Attacks per Second|Reload Time|Weapon Range|Item Level|Requires|Requirements|Level|Str|Dex|Int|Sockets|Stack Size|Charm Slots|Limited to|Radius|Note|Unique ID|LevelReq|Implicits|Selected Variant|Variant|League|Source|Upgrade|Crafted|Prefix|Suffix|Catalyst\w*|Talisman Tier|Has Alt Variant\w*|\w*BasePercentile|Rune|Corrupted|Mirrored|Unidentified|Currently has)\s*:/i;
  function parseRange(s) { var m = /(\d+)\s*[-–]\s*(\d+)/.exec(s); return m ? [+m[1], +m[2]] : null; }

  function newItem(raw, source) {
    return { raw: raw, source: source, rarity: 'NORMAL', name: '', base: '', itemClass: '', itemLevel: null, reqLevel: null, reqAttr: {}, reqUnmet: false, quality: 0, sockets: 0, props: {}, mods: [], flags: [] };
  }
  function readProp(item, k, v) {
    var kl = k.toLowerCase(), num = parseFloat(v.replace(/[^\d.\-]/g, ''));
    if (kl === 'item class') item.itemClass = v;
    else if (kl === 'rarity') item.rarity = v.toUpperCase();
    else if (kl === 'item level') item.itemLevel = num;
    else if (kl === 'quality') item.quality = num;
    else if (kl === 'requires') {
      var lm = /Level\s*(\d+)/i.exec(v); if (lm) item.reqLevel = +lm[1];
      if (/unmet/i.test(v)) item.reqUnmet = true;
      var am, are = /(\d+)\s*(?:\(\w+\)\s*)?(Str|Dex|Int)\b/gi;
      while ((am = are.exec(v))) item.reqAttr[am[2].toLowerCase()] = +am[1];
    }
    else if (kl === 'level' || kl === 'levelreq') item.reqLevel = num;
    else if (kl === 'str' || kl === 'dex' || kl === 'int') item.reqAttr[kl] = num;
    else if (kl === 'sockets') item.sockets = (v.match(/S/g) || []).length || num || 0;
    else if (kl === 'physical damage') item.props.phys = parseRange(v);
    else if (/^(fire|cold|lightning|chaos|elemental) damage$/.test(kl)) item.props.ele = (item.props.ele || []).concat(v.split(',').map(parseRange).filter(Boolean));
    else if (kl === 'attacks per second') item.props.aps = num;
    else if (kl === 'critical hit chance') item.props.crit = num;
    else if (kl === 'armour') item.props.armour = num;
    else if (kl === 'evasion rating' || kl === 'evasion') item.props.evasion = num;
    else if (kl === 'energy shield') item.props.es = num;
  }

  function parseGameItem(text) {
    var item = newItem(text, 'game');
    var sections = text.split(/\n-{4,}\n?/).map(function (s) { return s.split('\n').map(function (l) { return l.trim(); }).filter(Boolean); }).filter(function (s) { return s.length; });
    if (!sections.length) return null;
    var head = sections[0], names = [];
    head.forEach(function (l) { var kv = /^([^:]+):\s*(.*)$/.exec(l); if (kv && PROP_RE.test(l)) readProp(item, kv[1].trim(), kv[2].trim()); else names.push(l); });
    item.name = names[0] || ''; item.base = names[1] || names[0] || '';
    for (var si = 1; si < sections.length; si++) {
      var sec = sections[si], mods = [], anyDigit = false, implicitSec = false;
      sec.forEach(function (l) {
        if (l[0] === '{') return;
        var kv = /^([^:]+):\s*(.*)$/.exec(l);
        if (kv && PROP_RE.test(l)) { readProp(item, kv[1].trim(), kv[2].trim()); return; }
        if (/^(Corrupted|Unidentified|Mirrored|Unmodifiable|Sanctified)$/i.test(l)) { item.flags.push(l); return; }
        if (/^(Place into|Can be|Right click|Travel to|Shift click|Use this|This item|Grants Skill:)/i.test(l)) return;
        if (/\d/.test(l)) anyDigit = true;
        mods.push(buildMod(l, 'explicit'));
      });
      if (mods.length && anyDigit) item.mods = item.mods.concat(mods);
    }
    return item;
  }

  function parsePobItem(text) {
    var lines = text.split('\n').map(function (l) { return l.trim(); }).filter(Boolean);
    var item = newItem(text, 'pob'), i = 0;
    if (/^Rarity:/i.test(lines[0])) { item.rarity = lines[0].split(':')[1].trim().toUpperCase(); i = 1; }
    var names = [];
    while (i < lines.length && names.length < 2 && !PROP_RE.test(lines[i]) && !/^\{/.test(lines[i])) {
      names.push(lines[i]); i++;
      if (item.rarity === 'NORMAL' || item.rarity === 'MAGIC') break;
    }
    item.name = names[0] || ''; item.base = names[1] || names[0] || '';
    var implicits = 0;
    for (; i < lines.length; i++) {
      var l = lines[i], kv = /^([^:]+):\s*(.*)$/.exec(l);
      if (kv && PROP_RE.test(l)) {
        if (/^Implicits$/i.test(kv[1].trim())) { implicits = parseInt(kv[2], 10) || 0; continue; }
        readProp(item, kv[1].trim(), kv[2].trim()); continue;
      }
      if (/^(Corrupted|Mirrored|Sanctified)$/i.test(l)) { item.flags.push(l); continue; }
      if (/^Grants Skill:/i.test(l.replace(/\{[^}]*\}/g, ''))) { if (implicits > 0) implicits--; continue; }
      var kind = implicits > 0 ? 'implicit' : 'explicit';
      if (implicits > 0) implicits--;
      item.mods.push(buildMod(l, kind));
    }
    return item;
  }

  function finishItem(item, gd) {
    var b = gd ? gd.findBase(item.base) || gd.findBase(item.name) : null;
    item.baseData = b;
    item.type = b ? b.ty : (CLASS_TYPE[(item.itemClass || '').toLowerCase()] || null);
    item.slot = typeToSlot(item.type);
    item.runeCount = item.mods.filter(function (m) { return m.kind === 'rune'; }).length;
    if (!item.sockets && item.runeCount) item.sockets = item.runeCount;
    item.stats = {};
    item.mods.forEach(function (m) { if (m.key) item.stats[m.key] = (item.stats[m.key] || 0) + m.value; });
    item.weapon = weaponStats(item, b);
    var br = b ? b.req : { l: 0, s: 0, d: 0, i: 0 };
    var hasAttr = Object.keys(item.reqAttr).length > 0;
    item.req = {
      level: item.reqLevel || br.l || 0,
      str: hasAttr ? item.reqAttr.str || 0 : br.s, dex: hasAttr ? item.reqAttr.dex || 0 : br.d, int: hasAttr ? item.reqAttr.int || 0 : br.i
    };
    item.attrs = { str: 0, dex: 0, int: 0 };
    Object.keys(item.stats).forEach(function (k) { var v = attrVector(k, item.stats[k]); if (v) { item.attrs.str += v.str; item.attrs.dex += v.dex; item.attrs.int += v.int; } });
    item.displayName = item.name && item.base && item.name !== item.base ? item.name + ' — ' + item.base : (item.name || item.base || 'Unknown item');
    return item;
  }

  // Weapon DPS: use in-game numbers if present, otherwise compute from base + local mods (PoB items).
  function weaponStats(item, b) {
    var p = item.props;
    if (p.aps && (p.phys || p.ele)) {
      var pd = p.phys ? (p.phys[0] + p.phys[1]) / 2 : 0;
      var ed = (p.ele || []).reduce(function (s, r) { return s + (r[0] + r[1]) / 2; }, 0);
      return { pdps: r1(pd * p.aps), edps: r1(ed * p.aps), dps: r1((pd + ed) * p.aps), aps: p.aps, crit: p.crit || null, computed: false };
    }
    if (!b || !b.wp || !b.wp.aps) return null;
    var st = item.stats, add = function (k) { return st[k] || 0; };
    var physInc = add('#% increased physical damage');
    var flatPhys = add('adds # to # physical damage');
    var ele = ['fire', 'cold', 'lightning', 'chaos'].reduce(function (s, e) { return s + add('adds # to # ' + e + ' damage'); }, 0);
    var aps = b.wp.aps * (1 + add('#% increased attack speed') / 100);
    var phys = ((b.wp.mn + b.wp.mx) / 2 + flatPhys) * (1 + (physInc + (item.quality || 0)) / 100);
    return { pdps: r1(phys * aps), edps: r1(ele * aps), dps: r1((phys + ele) * aps), aps: r1(aps), crit: b.wp.cr, computed: true };
  }
  function r1(x) { return Math.round(x * 10) / 10; }

  function parseItem(text, gd) {
    var t = (text || '').replace(/\r/g, '').trim();
    if (!t) return null;
    var item = (/^Item Class:/im.test(t) || /\n-{4,}\n/.test(t)) ? parseGameItem(t) : parsePobItem(t);
    return item ? finishItem(item, gd) : null;
  }
  function splitItems(blob) {
    var t = (blob || '').replace(/\r/g, '');
    var parts = t.split(/\n(?=Item Class:)/);
    if (parts.length === 1 && !/^Item Class:/m.test(t)) parts = t.split(/\n\s*\n(?=Rarity:)/);
    return parts.map(function (s) { return s.trim(); }).filter(Boolean);
  }

  // ───────────────────────── build ─────────────────────────
  function parseBuildXML(xml, gd) {
    var doc = parseXML(xml);
    var pob = deep(doc, 'PathOfBuilding2') || deep(doc, 'PathOfBuilding');
    if (!pob) throw new Error('Decoded data is not a Path of Building build.');
    var b = kid(pob, 'Build') || { attrs: {}, children: [] };
    var build = {
      level: parseInt(b.attrs.level, 10) || null, className: b.attrs.className || '',
      ascendancy: b.attrs.ascendClassName && b.attrs.ascendClassName !== 'None' ? b.attrs.ascendClassName : '',
      mainSocketGroup: parseInt(b.attrs.mainSocketGroup, 10) || 1, playerStats: {},
      skillSets: [], activeSkillSet: null, itemSets: [], activeItemSet: null, items: {}, specs: [], notes: ''
    };
    kids(b, 'PlayerStat').forEach(function (s) { build.playerStats[s.attrs.stat] = parseFloat(s.attrs.value); });
    var skills = kid(pob, 'Skills');
    if (skills) {
      var sets = kids(skills, 'SkillSet');
      if (!sets.length) sets = [{ attrs: { id: '1', title: 'Default' }, children: skills.children }];
      sets.forEach(function (ss, idx) {
        var set = { id: ss.attrs.id || String(idx + 1), title: ss.attrs.title || ('Skill set ' + (idx + 1)), groups: [] };
        kids(ss, 'Skill').forEach(function (sk) {
          set.groups.push({
            label: sk.attrs.label || '', enabled: sk.attrs.enabled !== 'false',
            gems: kids(sk, 'Gem').map(function (g) {
              return { name: g.attrs.nameSpec || g.attrs.skillId || '', support: /support/i.test(g.attrs.gemId || '') || /^support/i.test(g.attrs.skillId || ''), level: parseInt(g.attrs.level, 10) || null };
            })
          });
        });
        build.skillSets.push(set);
      });
      build.activeSkillSet = skills.attrs.activeSkillSet || (build.skillSets[0] && build.skillSets[0].id);
    }
    var items = kid(pob, 'Items');
    if (items) {
      kids(items, 'Item').forEach(function (it) { var p = parseItem(it.text, gd); if (p) { p.source = 'pob'; build.items[it.attrs.id] = p; } });
      var isets = kids(items, 'ItemSet');
      if (!isets.length) isets = [{ attrs: { id: '1', title: 'Default' }, children: items.children }];
      isets.forEach(function (is, idx) {
        var set = { id: is.attrs.id || String(idx + 1), title: is.attrs.title || ('Item set ' + (idx + 1)), slots: {} };
        kids(is, 'Slot').forEach(function (s) { if (s.attrs.itemId && s.attrs.itemId !== '0') set.slots[s.attrs.name] = s.attrs.itemId; });
        build.itemSets.push(set);
      });
      build.activeItemSet = items.attrs.activeItemSet || (build.itemSets[0] && build.itemSets[0].id);
    }
    var tree = kid(pob, 'Tree');
    if (tree) kids(tree, 'Spec').forEach(function (sp, i) { build.specs.push(sp.attrs.title || ('Tree ' + (i + 1))); });
    var notes = kid(pob, 'Notes');
    if (notes) build.notes = notes.text.trim();
    return build;
  }
  async function parseBuildCode(code, gd) { return parseBuildXML(await decodePobCode(code), gd); }

  function activeSkills(build, setId) {
    var set = build.skillSets.filter(function (s) { return s.id === setId; })[0] || build.skillSets[0];
    var out = [];
    if (set) set.groups.forEach(function (g, gi) {
      var supports = g.gems.filter(function (x) { return x.support; }).map(function (x) { return x.name; });
      g.gems.filter(function (x) { return !x.support && x.name; }).forEach(function (x) { out.push({ name: x.name, group: gi + 1, supports: supports, enabled: g.enabled }); });
    });
    return out;
  }
  function defaultMainSkill(build, setId) {
    var all = activeSkills(build, setId);
    if (!all.length) return '';
    var g = all.filter(function (s) { return s.group === build.mainSocketGroup; });
    if (g.length) return g[0].name;
    return all.slice().sort(function (a, b) { return b.supports.length - a.supports.length; })[0].name;
  }
  function guessItemSet(build, level) {
    var sets = build.itemSets;
    if (!sets.length) return null;
    var scored = sets.map(function (s) {
      var lv = null, m = /(?:lv?l|level)\s*\.?\s*(\d+)/i.exec(s.title), a = /act\s*(\d)/i.exec(s.title), n = /\b(\d{1,2})\b/.exec(s.title);
      if (m) lv = +m[1]; else if (a) lv = [0, 8, 20, 33, 45, 55, 62][+a[1]] || null; else if (n) lv = +n[1];
      if (lv == null && /endgame|end game|maps?|final|late/i.test(s.title)) lv = 80;
      if (lv == null && /early|leveling|levelling|campaign|start/i.test(s.title)) lv = 20;
      return { id: s.id, lv: lv };
    }).filter(function (x) { return x.lv != null; });
    if (!scored.length || !level) return build.activeItemSet;
    var ok = scored.filter(function (x) { return x.lv <= level + 5; }).sort(function (a, b) { return b.lv - a.lv; });
    return ok.length ? ok[0].id : scored.sort(function (a, b) { return a.lv - b.lv; })[0].id;
  }
  function targetItems(build, setId) {
    var out = {};
    if (!build) return out;
    var set = build.itemSets.filter(function (s) { return s.id === setId; })[0] || build.itemSets[0];
    if (!set) return out;
    SLOTS.forEach(function (sl) { var id = set.slots[sl]; if (id && build.items[id]) out[sl] = build.items[id]; });
    return out;
  }

  // ───────────────────────── profile & weights ─────────────────────────
  var ELEMENTS = ['fire', 'cold', 'lightning', 'chaos', 'physical'];
  var GENERIC_TAGS = { damage: 1, elemental: 1, resource: 1, defences: 1, attribute: 1, drop: 1, has_attack_mod: 1, mutatedunique_vaal: 1, blue_herring: 1, chaos_warband: 1, skill: 1, resistance: 1, elemental_resistance: 1, fire_resistance: 1, cold_resistance: 1, lightning_resistance: 1, chaos_resistance: 1 };
  var SKILL_WORDS = [
    [/fire|flame|burn|ignit|incin|solar|ember|volcan|magma|molten|ash|pyre|infern/i, 'fire'],
    [/ice|frost|cold|glacial|freez|chill|winter|hail|snow|frozen/i, 'cold'],
    [/lightning|spark|\barc\b|storm|shock|thunder|galvanic|volt|electr|tempest|static/i, 'lightning'],
    [/chaos|poison|toxic|vile|plague|blight|wither|despair|venom|gas|contagion|essence drain|hex/i, 'chaos'],
    [/bone|slam|strike|cleave|bleed|impale|physical|shatter/i, 'physical'],
    [/skelet|zombie|minion|spectre|summon|raise|companion|command/i, 'minion']
  ];

  function deriveProfile(gd, build, targets, opts) {
    opts = opts || {};
    var prof = {}, targetAll = {}, targetBySlot = {};
    var add = function (t, v) { prof[t] = (prof[t] || 0) + v; };
    Object.keys(targets).forEach(function (sl) {
      var it = targets[sl]; targetBySlot[sl] = {};
      Object.keys(it.stats).forEach(function (k) {
        targetAll[k] = 1; targetBySlot[sl][k] = 1;
        if (resVector(k, 1)) return; // resistances say nothing about the damage profile
        gd.tags(k).forEach(function (t) { add(t, 1); });
      });
    });
    var main = opts.mainSkill || '';
    var gemNames = opts.gemNames || (build ? activeSkills(build, opts.skillSet).map(function (s) { return s.name; }) : []);
    SKILL_WORDS.forEach(function (sw) { if (sw[0].test(main)) add(sw[1], 6); gemNames.forEach(function (g) { if (sw[0].test(g)) add(sw[1], 1); }); });
    var w1 = targets['Weapon 1'] || opts.currentWeapon;
    var wType = w1 && w1.type;
    var votes = { spell: (prof.caster || 0) + (prof.caster_damage || 0), attack: (prof.attack || 0) * 1.0, minion: (prof.minion || 0) * 1.5 };
    if (wType) { if (CASTER_TYPES[wType] && !(w1.baseData && w1.baseData.st === 'Warstaff')) votes.spell += 4; else votes.attack += 6; }
    if (/arrow|shot|strike|slam|bolt(s)? |rounds|volley|palm|cleave|lance|spear|leap/i.test(main) && !/frostbolt/i.test(main)) votes.attack += 6;
    if (/skelet|zombie|minion|spectre|summon|raise|companion/i.test(main)) votes.minion += 10;
    var arche = opts.archetype && opts.archetype !== 'auto' ? opts.archetype
      : votes.minion > Math.max(votes.spell, votes.attack) ? 'minion' : votes.attack > votes.spell ? 'attack' : votes.spell > 0 ? 'spell' : (build ? 'attack' : 'generic');
    var elems = ELEMENTS.map(function (e) { return [e, prof[e] || 0]; }).filter(function (x) { return x[1] > 0; }).sort(function (a, b) { return b[1] - a[1]; });
    var top = elems.length ? elems[0][1] : 0;
    var elements = elems.filter(function (x) { return x[1] >= top * 0.35; }).map(function (x) { return x[0]; }).slice(0, 3);
    if (opts.elements && opts.elements.length) elements = opts.elements.slice();
    if (opts.element && opts.element !== 'auto') elements = [opts.element];
    var maxP = Math.max.apply(null, [1].concat(Object.keys(prof).filter(function (t) { return !GENERIC_TAGS[t]; }).map(function (t) { return prof[t]; })));
    var norm = {}; Object.keys(prof).forEach(function (t) { norm[t] = Math.min(1, prof[t] / maxP); });
    // defence type from target armour bases
    var def = { armour: 0, evasion: 0, energy_shield: 0 };
    ['Helmet', 'Body Armour', 'Gloves', 'Boots'].forEach(function (sl) {
      var b = targets[sl] && targets[sl].baseData; if (!b || !b.ar) return;
      if (b.ar.a) def.armour++; if (b.ar.e) def.evasion++; if (b.ar.es) def.energy_shield++;
    });
    return { archetype: arche, elements: elements, tagProfile: norm, targetAll: targetAll, targetBySlot: targetBySlot, defence: def, weaponType: wType || null, mainSkill: main };
  }

  function statWeight(gd, key, slot, P, ai) {
    if (resVector(key, 1)) return 0; // resistances handled by the capped resistance model
    var tags = gd.tags(key), tagSet = {}; tags.forEach(function (t) { tagSet[t] = 1; });
    var w = 0.5;
    if (P.targetAll[key]) w += 4;
    var ts = P.targetBySlot[slot] || (slot === 'Ring 2' ? P.targetBySlot['Ring 1'] : slot === 'Ring 1' ? P.targetBySlot['Ring 2'] : null);
    if (ts && ts[key]) w += 2;
    var interest = tags.filter(function (t) { return !GENERIC_TAGS[t]; });
    if (interest.length) w += 4 * interest.reduce(function (s, t) { return s + (P.tagProfile[t] || 0); }, 0) / interest.length;
    var A = P.archetype;
    var keyElems = ELEMENTS.filter(function (e) { return tagSet[e]; });
    var elemOk = !keyElems.length || !P.elements.length || keyElems.some(function (e) { return P.elements.indexOf(e) !== -1; });
    if (A === 'spell' && tagSet.gem && tagSet.caster && elemOk) w = Math.max(w, 9);
    if (A === 'minion' && tagSet.gem && tagSet.minion) w = Math.max(w, 9);
    var isCaster = tagSet.caster || tagSet.caster_damage || tagSet.caster_speed || tagSet.caster_critical;
    if (isCaster && A !== 'spell' && !(A === 'minion' && tagSet.minion)) w *= 0.3;
    if (tagSet.attack && A !== 'attack' && A !== 'generic') w *= 0.3;
    if (tagSet.minion && A !== 'minion') w *= 0.2;
    if ((tagSet.damage || tagSet.gem || tagSet.ailment) && !elemOk) w *= 0.3;
    if (key === '+# to maximum life') w = Math.max(w, 8);
    if (key === '#% increased maximum life') w = Math.max(w, 6);
    if (key === '#% increased movement speed') w = Math.max(w, 9);
    if (key === '+# to maximum mana' && A === 'spell') w = Math.max(w, 3);
    if (key === '+# to spirit' && A === 'minion') w = Math.max(w, 7);
    var d = P.defence, dsum = d.armour + d.evasion + d.energy_shield;
    if (dsum) {
      if (tagSet.energy_shield && !tagSet.life) w = Math.max(w, 1 + 5 * d.energy_shield / dsum);
      if (tagSet.armour && !tagSet.life) w = Math.max(w, 1 + 3 * d.armour / dsum);
      if (tagSet.evasion && !tagSet.life) w = Math.max(w, 1 + 3 * d.evasion / dsum);
    }
    if (tagSet.attribute) w = Math.max(w, 1.5);
    if (tagSet.drop) w = Math.min(w, 1);
    w = Math.min(w, 10);
    if (ai && ai[key] != null) w = 0.7 * ai[key] + 0.3 * w;
    return w;
  }

  // ───────────────────────── math ─────────────────────────
  var RES_CAP = 75, W_ELE_RES = 9, PER_RES = 30;
  function resTotals(gear, penalty) {
    var t = { fire: -penalty, cold: -penalty, lightning: -penalty, chaos: -penalty };
    Object.keys(gear).forEach(function (sl) {
      var it = gear[sl]; if (!it) return;
      Object.keys(it.stats).forEach(function (k) { var v = resVector(k, it.stats[k]); if (v) ELEMENTS.slice(0, 4).forEach(function (e) { t[e] += v[e]; }); });
    });
    return t;
  }
  function resUtility(t, level) {
    var wc = level >= 40 ? 3 : 1.5, u = 0;
    ['fire', 'cold', 'lightning'].forEach(function (e) { u += W_ELE_RES * Math.max(0, Math.min(t[e], RES_CAP)) / PER_RES + 0.05 * Math.max(0, t[e] - RES_CAP) / PER_RES; });
    u += wc * Math.max(0, Math.min(t.chaos, RES_CAP)) / PER_RES;
    return u;
  }

  function Ctx(gd, P, opts) {
    this.gd = gd; this.P = P; this.level = opts.level || 1; this.ai = opts.aiWeights || null; this.penalty = opts.resPenalty || 0;
    this._w = {};
  }
  Ctx.prototype.w = function (key, slot) {
    var k = slot + '|' + key;
    if (!(k in this._w)) {
      var w = statWeight(this.gd, key, slot, this.P, this.ai);
      var av = this.attrNeed && attrVector(key, 1);
      if (av) {
        var need = 0, n = this.attrNeed;
        ['str', 'dex', 'int'].forEach(function (a) { if (av[a]) need += Math.min(n[a] || 0, 40); });
        if (need > 0) w = Math.max(w, Math.min(9, 2 + 6 * need / 40));
      }
      this._w[k] = w;
    }
    return this._w[k];
  };
  Ctx.prototype.ref = function (key, tagSet) {
    var lvl = Math.max(this.level, 1);
    return this.gd.maxAt(key, tagSet, lvl) || this.gd.maxAt(key, null, lvl) || this.gd.maxAt(key, null, 100);
  };

  function slotTags(item, fallbackBase) {
    var b = (item && item.baseData) || fallbackBase;
    return b ? b.tagSet : null;
  }

  // Value of an item's own stats (no resistances), plus base quality term.
  function itemValue(ctx, item, slot, ideal) {
    if (!item) return { total: 0, parts: [] };
    var tags = slotTags(item, ideal && ideal.base);
    var parts = [], total = 0;
    var attackWeapon = slot === 'Weapon 1' && ctx.P.archetype === 'attack' && item.type && !CASTER_TYPES[item.type] || (item.baseData && item.baseData.st === 'Warstaff' && ctx.P.archetype === 'attack');
    Object.keys(item.stats).forEach(function (k) {
      if (resVector(k, 1)) return;
      var w = ctx.w(k, slot); if (!w) return;
      var ref = ctx.ref(k, tags);
      var n = ref ? Math.min(item.stats[k] / ref, 1.5) : 0.6;
      if (n <= 0) return;
      // local weapon damage mods are reflected in the DPS term
      if (attackWeapon && /^(#% increased physical damage|adds # to # \w+ damage|#% increased attack speed)$/.test(k)) { w *= 0.3; }
      var pts = w * n; total += pts; parts.push({ key: k, value: item.stats[k], ref: ref, w: w, pts: pts });
    });
    var bq = baseQuality(ctx, item, slot, attackWeapon);
    if (bq) { total += bq.pts; parts.push(bq); }
    parts.sort(function (a, b) { return b.pts - a.pts; });
    return { total: total, parts: parts, attackWeapon: attackWeapon };
  }

  function bestBases(ctx, slot, type, subType) {
    var lvl = ctx.level, gd = ctx.gd, P = ctx.P;
    var list = gd.bases.filter(function (b) { return b.ty === type && b.req.l <= lvl && !/Runeforged|Verisium/i.test(b.n + b.tags.join(' ')); });
    if (subType != null) { var s = list.filter(function (b) { return b.st === subType; }); if (s.length) list = s; }
    var score;
    if (list.length && list[0].wp && !CASTER_TYPES[type]) score = function (b) { return (b.wp.mn + b.wp.mx) / 2 * b.wp.aps; };
    else if (CASTER_TYPES[type] || type === 'Focus') {
      score = function (b) {
        var blocked = P.elements.some(function (e) { return b.tagSet['no_' + e + '_spell_mods']; }) && P.archetype === 'spell';
        return (blocked ? -100 : 0) + b.req.l + implicitScore(ctx, b, slot);
      };
    } else if (list.length && list[0].ar) score = function (b) { return b.ar.a + b.ar.e + b.ar.es * 2 + implicitScore(ctx, b, slot) * 5; };
    else score = function (b) { return implicitScore(ctx, b, slot) * 10 + b.req.l * 0.01; };
    return list.map(function (b) { return { b: b, s: score(b) }; }).sort(function (a, c) { return c.s - a.s; }).map(function (x) { return x.b; });
  }
  function implicitScore(ctx, b, slot) {
    if (!b.imp) return 0;
    var t = templ(b.imp), rv = resVector(t.key, t.value);
    if (rv) return (rv.fire + rv.cold + rv.lightning) / PER_RES * W_ELE_RES * 0.5;
    var ref = ctx.ref(t.key, null) || t.value || 1;
    return ctx.w(t.key, slot) * Math.min(t.value / ref, 1);
  }

  function baseQuality(ctx, item, slot, attackWeapon) {
    var b = item.baseData; if (!b) return null;
    if (attackWeapon && item.weapon) {
      var best = bestBases(ctx, slot, b.ty, b.st)[0] || b;
      var bestDps = (best.wp.mn + best.wp.mx) / 2 * best.wp.aps * 1.9; // a decent rare roughly doubles base dps
      var n = Math.min(item.weapon.dps / Math.max(bestDps, 1), 1.5);
      return { key: '__weapon_dps', label: 'Weapon DPS ' + item.weapon.dps + ' (vs ~' + Math.round(bestDps) + ' for a good rare at your level)', w: 14, value: item.weapon.dps, pts: 14 * n };
    }
    if (b.ar && ARMOUR_TYPES[b.ty]) {
      var bb = bestBases(ctx, slot, b.ty, b.st)[0];
      if (!bb) return null;
      var cur = b.ar.a + b.ar.e + b.ar.es, top = bb.ar.a + bb.ar.e + bb.ar.es;
      return { key: '__base_def', label: 'Base defences (' + b.n + ' vs ' + bb.n + ')', w: 2, value: cur, pts: 2 * Math.min(cur / Math.max(top, 1), 1.2) };
    }
    return null;
  }

  // Best realistic rare for this slot at your level: top 3 prefixes + top 3 suffixes from the real mod pool.
  function idealRare(ctx, slot, base, resNeedWithoutSlot) {
    if (!base) return null;
    var gd = ctx.gd, lvl = ctx.level, tags = base.tagSet, groups = {};
    gd.mods.forEach(function (m) {
      if (m.l > lvl || gd.weight(m, tags) <= 0) return;
      var g = groups[m.g];
      if (!g || m.l > g.l) groups[m.g] = m;
    });
    var need = Object.assign({}, resNeedWithoutSlot);
    var attackWeapon = slot === 'Weapon 1' && ctx.P.archetype === 'attack' && (!CASTER_TYPES[base.ty] || base.st === 'Warstaff');
    var cands = Object.keys(groups).map(function (gname) {
      var m = groups[gname], val = 0, lines = [];
      m.lines.forEach(function (ln) {
        var roll = ln.lo + (ln.hi - ln.lo) * 0.7;
        var rv = resVector(ln.key, roll), pts;
        if (rv) {
          pts = 0;
          ['fire', 'cold', 'lightning', 'chaos'].forEach(function (e) {
            if (!rv[e]) return;
            var useful = Math.max(0, Math.min(rv[e], need[e]));
            pts += (e === 'chaos' ? (lvl >= 40 ? 3 : 1.5) : W_ELE_RES) * useful / PER_RES + 0.05 * (rv[e] - useful) / PER_RES;
          });
        } else {
          var w = ctx.w(ln.key, slot);
          var ref = ctx.ref(ln.key, tags) || ln.hi || 1;
          if (attackWeapon && /^(#% increased physical damage|#% increased attack speed)$/.test(ln.key)) w = Math.max(w, 9);
          var addEl = /^adds # to # (\w+) damage$/.exec(ln.key);
          // flat damage on the weapon only matters for elements the build actually uses (physical always helps attacks)
          if (attackWeapon && addEl && (addEl[1] === 'physical' || !ctx.P.elements.length || ctx.P.elements.indexOf(addEl[1]) !== -1)) w = Math.max(w, 9);
          pts = w * Math.min(roll / ref, 1.5);
        }
        val += pts; lines.push(ln);
      });
      return { mod: m, value: val, res: m.lines.map(function (ln) { return resVector(ln.key, ln.lo + (ln.hi - ln.lo) * 0.7); }).filter(Boolean) };
    });
    var pick = function (t) {
      var out = [], localNeed = Object.assign({}, need);
      var pool = cands.filter(function (c) { return c.mod.t === t; });
      for (var n = 0; n < 3 && pool.length; n++) {
        // re-score resistances against the remaining need so we don't stack res past the cap
        pool.forEach(function (c) {
          if (!c.res.length) return;
          c.value = 0;
          c.res.forEach(function (rv) {
            ['fire', 'cold', 'lightning', 'chaos'].forEach(function (e) {
              if (!rv[e]) return;
              var useful = Math.max(0, Math.min(rv[e], localNeed[e]));
              c.value += (e === 'chaos' ? (lvl >= 40 ? 3 : 1.5) : W_ELE_RES) * useful / PER_RES + 0.05 * (rv[e] - useful) / PER_RES;
            });
          });
        });
        pool.sort(function (a, b) { return b.value - a.value; });
        var best = pool.shift();
        if (best.value <= 0.05) break;
        out.push(best);
        best.res.forEach(function (rv) { ['fire', 'cold', 'lightning', 'chaos'].forEach(function (e) { localNeed[e] = Math.max(0, localNeed[e] - (rv[e] || 0)); }); });
      }
      return out;
    };
    var prefixes = pick('P'), suffixes = pick('S');
    var affixes = prefixes.concat(suffixes);
    var total = affixes.reduce(function (s, c) { return s + c.value; }, 0);
    if (attackWeapon && base.wp) total += 14; // ideal weapon dps term ≈ 1.0
    else if (base.ar && ARMOUR_TYPES[base.ty]) total += 2;
    return {
      base: base, total: total,
      affixes: affixes.map(function (c) {
        return { type: c.mod.t === 'P' ? 'Prefix' : 'Suffix', affix: c.mod.a, tierLevel: c.mod.l, text: c.mod.x.join(' / '), keys: c.mod.lines.map(function (l) { return l.key; }), value: c.value };
      })
    };
  }

  function runeOptions(ctx, item, slot, need) {
    if (!item || !item.baseData) return [];
    var ty = item.baseData.ty.toLowerCase(), isW = slot === 'Weapon 1' || (slot === 'Weapon 2' && !ARMOUR_TYPES[item.baseData.ty] && item.baseData.ty !== 'Focus');
    var keys = [ty];
    if (ARMOUR_TYPES[item.baseData.ty]) keys.push('armour');
    if (isW) keys.push(CASTER_TYPES[item.baseData.ty] ? 'caster' : 'weapon');
    if (item.baseData.st === 'Warstaff') keys.push('quarterstaff', 'weapon');
    var best = {};
    ctx.gd.runes.forEach(function (r) {
      if (r.l > ctx.level || keys.indexOf(r.slot) === -1 || (r.ty !== 'Rune' && r.ty !== 'SoulCore')) return;
      var v = 0;
      r.lines.forEach(function (ln) {
        var rv = resVector(ln.key, ln.value);
        if (rv) ['fire', 'cold', 'lightning', 'chaos'].forEach(function (e) { if (rv[e]) v += (e === 'chaos' ? 1.5 : W_ELE_RES) * Math.min(rv[e], need[e]) / PER_RES; });
        else { var ref = ctx.ref(ln.key, item.baseData.tagSet) || ln.value || 1; v += ctx.w(ln.key, slot) * Math.min(ln.value / ref, 1.5); }
      });
      var specific = r.slot === ty ? 1 : 0;
      if (!best[r.n] || v > best[r.n].v || (v === best[r.n].v && specific)) best[r.n] = { name: r.n, text: r.x.join(' / '), level: r.l, v: v };
    });
    return Object.keys(best).map(function (k) { return best[k]; }).filter(function (r) { return r.v > 0.3; }).sort(function (a, b) { return b.v - a.v; }).slice(0, 3);
  }

  // ───────────────────────── vendor search tokens ─────────────────────────
  // Shortest word sequence of the mod text that rarely matches other mods (fewest collisions, then shortest).
  var STOP = /^(to|of|the|a|an|with|and|for|all|#)$/;
  var tokenCache = {};
  function searchToken(key, allKeys) {
    if (tokenCache[key]) return tokenCache[key];
    // Words as they appear in game text; a token may not span a number ("adds 1 to 3 lightning" can't match "adds to lightning").
    var words = key.replace(/%/g, ' ').replace(/\s+/g, ' ').trim().split(' ');
    var best = null;
    for (var len = 1; len <= Math.min(4, words.length); len++) {
      for (var i = 0; i + len <= words.length; i++) {
        var seq = words.slice(i, i + len);
        if (seq.some(function (w) { return /[#+]/.test(w); })) continue;
        if (STOP.test(seq[0]) || STOP.test(seq[seq.length - 1])) continue;
        var c = seq.join(' ');
        if (c.length < 5 || (len === 1 && c.length < 8)) continue;
        var coll = 0;
        for (var j = 0; j < allKeys.length && coll < 50; j++) if (allKeys[j] !== key && allKeys[j].indexOf(c) !== -1) coll++;
        var score = coll * 12 + c.length;
        if (!best || score < best.score) best = { c: c, score: score };
      }
    }
    return (tokenCache[key] = best ? best.c : words.filter(function (w) { return !STOP.test(w) && !/[#+]/.test(w); }).join(' '));
  }
  function vendorRegex(keys, allKeys, max) {
    var toks = [];
    keys.forEach(function (k) { var t = searchToken(k, allKeys); if (t && toks.indexOf(t) === -1) toks.push(t); });
    var out = '';
    toks.forEach(function (t) { var n = out ? out + '|' + t : t; if (n.length + 2 <= (max || 250)) out = n; });
    return out ? '"' + out + '"' : '';
  }

  // ───────────────────────── attributes ─────────────────────────
  function cap1(a) { return a.charAt(0).toUpperCase() + a.slice(1); }
  function attrTotals(base, gear) {
    var t = { str: base.str, dex: base.dex, int: base.int };
    Object.keys(gear).forEach(function (sl) { var it = gear[sl]; if (it && it.attrs) { t.str += it.attrs.str; t.dex += it.attrs.dex; t.int += it.attrs.int; } });
    return t;
  }
  // sheet = attributes shown on the character sheet (includes gear + tree). Item requirements are checked
  // conservatively: an item's own attribute bonus does not count towards its own requirement.
  function attributeModel(gd, gear, sheet, level, targets, P) {
    var fromGear = attrTotals({ str: 0, dex: 0, int: 0 }, gear);
    var known = !!(sheet && (sheet.str || sheet.dex || sheet.int));
    var total = known ? { str: +sheet.str || 0, dex: +sheet.dex || 0, int: +sheet.int || 0 } : fromGear;
    var base = { str: total.str - fromGear.str, dex: total.dex - fromGear.dex, int: total.int - fromGear.int };
    var required = { str: 0, dex: 0, int: 0 }, unmet = [], need = { str: 0, dex: 0, int: 0 };
    Object.keys(gear).forEach(function (sl) {
      var it = gear[sl]; if (!it || !it.req) return;
      ['str', 'dex', 'int'].forEach(function (a) {
        required[a] = Math.max(required[a], it.req[a] || 0);
        var have = total[a] - it.attrs[a];
        if (known && it.req[a] > have) unmet.push({ slot: sl, attr: a, need: it.req[a], have: have });
      });
    });
    // what the next upgrades will ask for: planned gear and gear around your level
    var upcoming = { str: 0, dex: 0, int: 0 };
    Object.keys(targets).forEach(function (sl) {
      var t = targets[sl]; if (!t || !t.req || t.req.level > level + 8) return;
      ['str', 'dex', 'int'].forEach(function (a) { upcoming[a] = Math.max(upcoming[a], t.req[a] || 0); });
    });
    ['str', 'dex', 'int'].forEach(function (a) {
      if (known) need[a] = Math.max(0, Math.max(required[a], upcoming[a]) - total[a]);
    });
    return { known: known, total: total, fromGear: fromGear, base: base, required: required, upcoming: upcoming, unmet: unmet, need: need };
  }

  // ───────────────────────── analysis ─────────────────────────
  var SLOT_IMPORTANCE = { 'Weapon 1': 1.8, 'Weapon 2': 1, 'Body Armour': 1.1, Boots: 1.1, Amulet: 1.05, Helmet: 1, Gloves: 1, 'Ring 1': 1, 'Ring 2': 1, Belt: 0.9 };
  var DEFAULT_TYPE = { Helmet: 'Helmet', 'Body Armour': 'Body Armour', Gloves: 'Gloves', Boots: 'Boots', Amulet: 'Amulet', 'Ring 1': 'Ring', 'Ring 2': 'Ring', Belt: 'Belt' };

  function profileSubType(P) {
    var d = P.defence, s = [];
    if (d.armour) s.push('Armour'); if (d.evasion) s.push('Evasion'); if (d.energy_shield) s.push('Energy Shield');
    if (!s.length) return null;
    return s.length === 1 ? s[0] : s.slice(0, 2).join('/');
  }

  function analyze(gd, build, gear, opts) {
    opts = opts || {};
    var level = opts.level || 1;
    var targets = opts.targets || targetItems(build, opts.itemSet);
    var mainSkill = opts.mainSkill || (build ? defaultMainSkill(build, opts.skillSet) : '');
    var P = deriveProfile(gd, build, targets, { mainSkill: mainSkill, skillSet: opts.skillSet, gemNames: opts.gemNames, archetype: opts.archetype, element: opts.element, elements: opts.elements, currentWeapon: gear['Weapon 1'] });
    var ctx = new Ctx(gd, P, opts);
    var attrs = attributeModel(gd, gear, opts.attributes, level, targets, P);
    ctx.attrNeed = attrs.need;
    var res = resTotals(gear, ctx.penalty);
    var resU = resUtility(res, level);

    var slots = SLOTS.map(function (slot) {
      var cur = gear[slot] || null, tgt = targets[slot] || (slot === 'Ring 2' ? targets['Ring 1'] : null);
      if (slot === 'Weapon 2' && !cur && !targets[slot]) {
        var w1 = gear['Weapon 1'] || targets['Weapon 1'];
        if (!(w1 && w1.type === 'Bow')) return null;
      }
      // base for this slot: build target type/subtype, else your item, else profile defaults
      var type = (tgt && tgt.type) || (cur && cur.type) || DEFAULT_TYPE[slot] || (slot === 'Weapon 2' ? 'Quiver' : null);
      if (!type) return null;
      var sub = tgt && tgt.baseData ? tgt.baseData.st : cur && cur.baseData ? cur.baseData.st : (ARMOUR_TYPES[type] ? profileSubType(P) : null);
      var bases = bestBases(ctx, slot, type, sub);
      var bestBase = bases[0] || (tgt && tgt.baseData) || (cur && cur.baseData) || null;
      // resistance need if this slot were empty
      var without = Object.assign({}, gear); delete without[slot];
      var resWithout = resTotals(without, ctx.penalty);
      var need = {}; ['fire', 'cold', 'lightning', 'chaos'].forEach(function (e) { need[e] = Math.max(0, RES_CAP - resWithout[e]); });
      if (level < 40) need.chaos = Math.min(need.chaos, 10);
      var ideal = idealRare(ctx, slot, bestBase, need);
      var curV = itemValue(ctx, cur, slot, ideal);
      var curRes = cur ? resU - resUtility(resWithout, level) : 0;
      var curTotal = curV.total + curRes;
      var tgtV = tgt ? itemValue(ctx, tgt, slot, ideal) : null;
      var potential = ideal ? ideal.total : 0;
      var efficiency = potential > 0 ? Math.min(1, curTotal / potential) : 1;
      var gap = Math.max(0, potential - curTotal);
      var priority = gap * (SLOT_IMPORTANCE[slot] || 1);
      var notes = [];
      if (!cur) notes.push('Empty slot.');
      if (cur && cur.reqLevel && level - cur.reqLevel >= 10) notes.push('Item requirement is level ' + cur.reqLevel + ' — ' + (level - cur.reqLevel) + ' levels behind you.');
      if (cur && slot === 'Boots' && !cur.stats['#% increased movement speed']) notes.push('No movement speed.');
      if (cur && cur.baseData && P.archetype === 'spell' && CASTER_TYPES[cur.baseData.ty]) {
        var blocked = P.elements.filter(function (e) { return cur.baseData.tagSet['no_' + e + '_spell_mods']; });
        if (blocked.length) notes.push(cur.baseData.n + ' can never roll +' + blocked.join('/') + ' spell skill levels — switch base.');
      }
      if (cur && bestBase && cur.baseData && cur.baseData !== bestBase && bestBase.req.l > cur.baseData.req.l + 8) notes.push('Better base available: ' + bestBase.n + ' (level ' + bestBase.req.l + ').');
      var runes = cur && (cur.sockets || 0) > (cur.runeCount || 0) ? runeOptions(ctx, cur, slot, need) : [];
      if (bestBase && attrs.known) {
        var shortBy = ['str', 'dex', 'int'].filter(function (a) { return (bestBase.req[a[0]] || 0) > attrs.total[a]; });
        if (shortBy.length) notes.push('Recommended base ' + bestBase.n + ' needs ' + shortBy.map(function (a) { return bestBase.req[a[0]] + ' ' + cap1(a); }).join(', ') + ' — you have ' + shortBy.map(function (a) { return attrs.total[a]; }).join('/') + '.');
      }
      if (cur && attrs.known) {
        var un = attrs.unmet.filter(function (u) { return u.slot === slot; });
        if (un.length) notes.unshift('Requirement not met: ' + un.map(function (u) { return u.need + ' ' + cap1(u.attr) + ' (have ' + u.have + ')'; }).join(', ') + '.');
      }
      if (runes.length) notes.push((cur.sockets - cur.runeCount) + ' empty socket(s) — best rune for you: ' + runes[0].name + ' (' + runes[0].text + ').');
      var missing = tgt ? Object.keys(tgt.stats).filter(function (k) { return !(cur && cur.stats[k]) && (ctx.w(k, slot) >= 2 || resVector(k, 1)); }) : [];
      var lookKeys = ideal ? ideal.affixes.reduce(function (a, x) { return a.concat(x.keys); }, []) : [];
      return {
        slot: slot, current: cur, target: tgt, ideal: ideal, bestBase: bestBase, altBases: bases.slice(1, 3),
        value: curTotal, valueParts: curV.parts, resPart: curRes, targetValue: tgtV ? tgtV.total : null, potential: potential,
        efficiency: efficiency, priority: priority, notes: notes, runes: runes, missing: missing,
        regex: vendorRegex(lookKeys, gd.allKeys, 250), weightOf: function (k) { return resVector(k, 1) ? (need.fire + need.cold + need.lightning > 0 ? 8 : 1) : ctx.w(k, slot); }
      };
    }).filter(Boolean);
    var ranked = slots.slice().sort(function (a, b) { return b.priority - a.priority; });
    return { profile: P, ctx: ctx, mainSkill: mainSkill, targets: targets, res: res, attrs: attrs, slots: slots, ranked: ranked, level: level };
  }

  // "Should I equip this?" — utility difference of the whole gear set.
  function compareItem(gd, analysis, gear, candidate, opts) {
    var ctx = analysis.ctx, level = ctx.level;
    var slot = candidate.slot;
    if (!slot) return { error: 'Could not determine which slot this item goes in.' };
    var options = slot === 'Ring' ? ['Ring 1', 'Ring 2'] : slot === 'Weapon 1' && candidate.type && !CASTER_TYPES[candidate.type] && opts && opts.offhandWeapon ? ['Weapon 1', 'Weapon 2'] : [slot];
    var results = options.map(function (sl) {
      var cur = gear[sl] || null;
      var sa = analysis.slots.filter(function (s) { return s.slot === sl; })[0];
      var ideal = sa ? sa.ideal : null;
      var before = itemValue(ctx, cur, sl, ideal).total + resUtility(resTotals(gear, ctx.penalty), level);
      var g2 = Object.assign({}, gear); g2[sl] = candidate;
      var after = itemValue(ctx, candidate, sl, ideal).total + resUtility(resTotals(g2, ctx.penalty), level);
      return { slot: sl, current: cur, before: before, after: after, delta: after - before, potential: sa ? sa.potential : null };
    }).sort(function (a, b) { return b.delta - a.delta; });
    var r = results[0];
    var base = Math.max(r.before, 1);
    var pct = r.delta / (r.potential || base) * 100;
    var verdict = !r.current ? 'EQUIP' : pct > 8 ? 'UPGRADE' : pct > -3 ? 'SIDEGRADE' : 'DOWNGRADE';
    var blockers = [], warnings = [];
    if (candidate.reqLevel && candidate.reqLevel > level) blockers.push('Requires level ' + candidate.reqLevel + ' (you are ' + level + ').');
    // weapon type the build can't use
    if (r.slot === 'Weapon 1' && candidate.type) {
      var P = analysis.profile, planned = analysis.targets['Weapon 1'] && analysis.targets['Weapon 1'].type;
      var candCaster = !!CASTER_TYPES[candidate.type] && !(candidate.baseData && candidate.baseData.st === 'Warstaff');
      var wrong = null;
      if (P.archetype === 'attack' && planned && planned !== candidate.type) wrong = 'Your build\'s attack skills use a ' + planned + ' — a ' + candidate.type + ' won\'t work with them.';
      else if (P.archetype === 'attack' && candCaster) wrong = 'Caster weapon on an attack build.';
      else if ((P.archetype === 'spell' || P.archetype === 'minion') && !candCaster && (!planned || CASTER_TYPES[planned])) wrong = 'Martial weapon on a ' + P.archetype + ' build — it lacks the caster stats your build scales with.';
      if (wrong) { warnings.push(wrong); if (verdict !== 'DOWNGRADE') verdict = 'DOWNGRADE'; }
    }
    // attributes after the swap
    var at = analysis.attrs;
    if (at && at.known) {
      var g3 = Object.assign({}, gear); g3[r.slot] = candidate;
      var tot = attrTotals(at.base, g3);
      Object.keys(g3).forEach(function (sl) {
        var it = g3[sl]; if (!it || !it.req) return;
        ['str', 'dex', 'int'].forEach(function (a) {
          var have = tot[a] - it.attrs[a];
          if (it.req[a] > have) (sl === r.slot ? blockers : warnings).push((sl === r.slot ? 'Needs ' : 'After the swap your ' + sl + ' needs ') + it.req[a] + ' ' + cap1(a) + ' — you would have ' + have + '.');
        });
      });
    }
    if (candidate.reqUnmet) blockers.push('The game marks some requirements as unmet.');
    // per-stat diff
    var curStats = r.current ? r.current.stats : {}, diff = [];
    var keys = {}; Object.keys(candidate.stats).concat(Object.keys(curStats)).forEach(function (k) { keys[k] = 1; });
    Object.keys(keys).forEach(function (k) {
      var a = curStats[k] || 0, b = candidate.stats[k] || 0;
      if (a === b) return;
      diff.push({ key: k, from: a, to: b, weight: resVector(k, 1) ? 8 : ctx.w(k, r.slot) });
    });
    diff.sort(function (x, y) { return y.weight * Math.abs(y.to - y.from) - x.weight * Math.abs(x.to - x.from); });
    var cw = candidate.weapon, ow = r.current && r.current.weapon;
    return { slot: r.slot, verdict: blockers.length && verdict !== 'DOWNGRADE' ? verdict + ' (later)' : verdict, deltaPct: pct, delta: r.delta, blockers: blockers, warnings: warnings, diff: diff.slice(0, 12), weapon: cw ? { new: cw, old: ow || null } : null, current: r.current, alternatives: results.slice(1) };
  }


  // PoB item text for the realistic rare of a slot (rolls at ~70% of the tier range), so PoB can evaluate it.
  function idealItemText(slotAnalysis, level) {
    var ideal = slotAnalysis && slotAnalysis.ideal;
    if (!ideal) return null;
    var lines = ['Rarity: RARE', 'Realistic Rare', ideal.base.n, 'Item Level: ' + Math.max(1, level)];
    if (ideal.base.imp) { lines.push('Implicits: 1'); lines.push('{range:0.5}' + ideal.base.imp); }
    ideal.affixes.forEach(function (x) { x.text.split(' / ').forEach(function (t) { lines.push('{range:0.7}' + t); }); });
    return lines.join('\n');
  }

  // Pick the stage (tree spec / item set) whose title best matches the character level.
  function guessStage(list, level, fallbackId) {
    var scored = (list || []).map(function (s) {
      var lv = null, t = s.title || '', m = /(?:lv?l|level)\s*\.?\s*(\d+)/i.exec(t), a = /act\s*(\d)/i.exec(t), n = /\b(\d{1,2})\b/.exec(t);
      if (m) lv = +m[1]; else if (a) lv = [0, 8, 20, 33, 45, 55, 62][+a[1]] || null; else if (n) lv = +n[1];
      if (lv == null && /endgame|end game|maps?|final|late/i.test(t)) lv = 80;
      if (lv == null && /early|leveling|levelling|campaign|start/i.test(t)) lv = 20;
      return { id: s.id, lv: lv };
    }).filter(function (x) { return x.lv != null; });
    if (!scored.length || !level) return fallbackId;
    var ok = scored.filter(function (x) { return x.lv <= level + 5; }).sort(function (a, b) { return b.lv - a.lv; });
    return ok.length ? ok[0].id : scored.sort(function (a, b) { return a.lv - b.lv; })[0].id;
  }

  // compact text for AI prompts
  function itemText(it) {
    if (!it) return '(empty)';
    var lines = [it.rarity + ' ' + it.displayName + (it.reqLevel ? ' [req lvl ' + it.reqLevel + ']' : '')];
    if (it.weapon) lines.push('Weapon DPS ' + it.weapon.dps + ' (phys ' + it.weapon.pdps + ', ele ' + it.weapon.edps + ', aps ' + it.weapon.aps + ')');
    it.mods.forEach(function (m) { lines.push((m.kind !== 'explicit' ? '(' + m.kind + ') ' : '') + m.text); });
    return lines.join('\n');
  }

  var API = {
    GameData: GameData, templ: templ, resVector: resVector, attrVector: attrVector, parseItem: parseItem, splitItems: splitItems,
    parseBuildCode: parseBuildCode, parseBuildXML: parseBuildXML, decodePobCode: decodePobCode, activeSkills: activeSkills,
    defaultMainSkill: defaultMainSkill, guessItemSet: guessItemSet, targetItems: targetItems, deriveProfile: deriveProfile,
    analyze: analyze, compareItem: compareItem, idealItemText: idealItemText, guessStage: guessStage, itemText: itemText, SLOTS: SLOTS, RES_CAP: RES_CAP
  };
  export default API;
