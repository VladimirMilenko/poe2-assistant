export const pct = (x: number) => Math.round(x * 100) + '%';
export const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
export const num = (x: number | undefined | null, d = 0) => (x == null || !isFinite(x) ? '–' : x.toLocaleString(undefined, { maximumFractionDigits: d }));
export const slotId = (s: string) => 'slot-' + s.replace(/\s+/g, '-').toLowerCase();

export function jumpTo(id: string) {
  const el = document.getElementById(id);
  if (!el) return;
  el.scrollIntoView({ behavior: 'smooth', block: 'start' });
  el.classList.add('flash');
  setTimeout(() => el.classList.remove('flash'), 1200);
}

export const ACTS = [
  { v: '1', label: 'Act 1 (0%)' }, { v: '2', label: 'Act 2 (−10%)' }, { v: '3', label: 'Act 3 (−20%)' }, { v: '4', label: 'Act 4 (−30%)' },
  { v: '5', label: 'Act 5 (−40%)' }, { v: '6', label: 'Act 6 (−50%)' }, { v: 'endgame', label: 'Endgame (−60%)' },
] as const;
