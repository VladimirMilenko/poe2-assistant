// PoE2 in-game build planner files (.build JSON): convert items to PoB item text and keep the guide's notes.
// Tree + skills are imported by PoB itself (Modules/BuildExportPoE2.lua) via Bridge.importBuildFile.

const SLOT_MAP = {
  Weapon1: 'Weapon 1', Offhand1: 'Weapon 2', Helm1: 'Helmet', BodyArmour1: 'Body Armour', Gloves1: 'Gloves', Boots1: 'Boots',
  Amulet1: 'Amulet', Ring1: 'Ring 1', Ring2: 'Ring 2', Belt1: 'Belt',
};
const RARITY_BY_COLOUR = { '255, 255, 119': 'RARE', '175, 96, 37': 'UNIQUE', '136, 136, 255': 'MAGIC', '200, 200, 200': 'NORMAL' };
const IMPLICIT_COLOUR = '184, 218, 241';

export function isBuildFile(text) {
  const t = String(text || '').trim();
  if (!t.startsWith('{')) return false;
  try { const j = JSON.parse(t); return Array.isArray(j.passives) || Array.isArray(j.skills) || Array.isArray(j.inventory_slots); } catch { return false; }
}

/** Parse one in-game markup item: header (rarity colour, name/note + base), implicit and explicit lines. */
export function convertMarkupItem(markup) {
  const text = String(markup).replace(/\r/g, '');
  const head = /^<rgb\(([\d, ]+)\)>\{<b>\{([\s\S]*?)\}\}/.exec(text);
  if (!head) return null;
  const rarity = RARITY_BY_COLOUR[head[1]] || 'RARE';
  const headLines = head[2].split('\n').map((s) => s.trim()).filter(Boolean);
  const implicits = [], explicits = [];
  const re = /<rgb\(([\d, ]+)\)>\{([^{}]*)\}/g;
  let m;
  const body = text.slice(head[0].length);
  while ((m = re.exec(body))) {
    const line = m[2].trim();
    if (!line) continue;
    (m[1] === IMPLICIT_COLOUR ? implicits : explicits).push(line);
  }
  let name, base, note = null;
  if (headLines.length >= 2) {
    base = headLines[headLines.length - 1];
    if (rarity === 'UNIQUE') name = headLines[0];
    else { note = headLines.slice(0, -1).join(' '); name = 'Plan ' + base; }
  } else { name = headLines[0] || 'Item'; base = headLines[0] || ''; }
  const lines = [`Rarity: ${rarity}`, name];
  if (rarity === 'RARE' || rarity === 'UNIQUE') lines.push(base);
  if (implicits.length) { lines.push(`Implicits: ${implicits.length}`); lines.push(...implicits); }
  lines.push(...explicits);
  return { raw: lines.join('\n'), rarity, name, base, note, implicits, explicits };
}

export function parseBuildFile(text) {
  const json = JSON.parse(text);
  const items = {}, notes = {}, extra = [];
  for (const slot of json.inventory_slots || []) {
    const conv = slot.additional_text ? convertMarkupItem(slot.additional_text) : null;
    if (!conv) continue;
    const pobSlot = SLOT_MAP[slot.inventory_id];
    if (pobSlot && !items[pobSlot]) { items[pobSlot] = conv.raw; if (conv.note) notes[pobSlot] = conv.note; }
    else extra.push({ id: slot.inventory_id, x: slot.slot_x, name: conv.rarity === 'UNIQUE' ? conv.name : conv.base || conv.name, rarity: conv.rarity, note: conv.note });
  }
  const skills = (json.skills || []).map((s) => ({ id: s.id, text: s.additional_text || '', supports: s.support_skills || [] }));
  return { name: json.name || 'Imported build', ascendancy: json.ascendancy || '', passiveCount: (json.passives || []).length, items, notes, extra, skills, json: text };
}
