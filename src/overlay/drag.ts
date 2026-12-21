// Draggable overlay cards. Positions are remembered per card; "Reset overlay positions" in the tray menu restores defaults.
import { useCallback, useEffect, useRef, useState } from 'react';

type Pos = { x: number; y: number };
const KEY = (k: string) => `ov.pos.${k}`;
let dragging = false;
/** True while a card is being dragged — the overlay must stay clickable even if the cursor leaves the card. */
export const isDragging = () => dragging;
export const RESET_EVENT = 'overlay-reset-positions';

const clamp = (p: Pos): Pos => ({
  x: Math.round(Math.min(Math.max(0, p.x), Math.max(0, window.innerWidth - 80))),
  y: Math.round(Math.min(Math.max(0, p.y), Math.max(0, window.innerHeight - 40))),
});
function load(k: string): Pos | null {
  try { const v = JSON.parse(localStorage.getItem(KEY(k)) || 'null'); return v && typeof v.x === 'number' ? clamp(v) : null; } catch { return null; }
}
function save(k: string, p: Pos | null) {
  try { if (p) localStorage.setItem(KEY(k), JSON.stringify(p)); else localStorage.removeItem(KEY(k)); } catch { /* ignore */ }
}

export function useDraggable(key: string, defaultPos: () => Pos, setInteractive?: (on: boolean) => void) {
  const def = useRef(defaultPos); def.current = defaultPos;
  const [pos, setPos] = useState<Pos>(() => load(key) ?? clamp(defaultPos()));
  const start = useRef<{ dx: number; dy: number } | null>(null);
  const moved = useRef(false);

  useEffect(() => {
    const onReset = () => { save(key, null); setPos(clamp(def.current())); };
    const onResize = () => setPos((p) => clamp(p));
    window.addEventListener(RESET_EVENT, onReset);
    window.addEventListener('resize', onResize);
    return () => { window.removeEventListener(RESET_EVENT, onReset); window.removeEventListener('resize', onResize); };
  }, [key]);

  const onPointerDown = useCallback((e: React.PointerEvent<HTMLElement>) => {
    if (e.button !== 0 || (e.target as HTMLElement).closest('button, a')) return; // let buttons/links work
    e.currentTarget.setPointerCapture(e.pointerId);
    dragging = true; moved.current = false;
    start.current = { dx: e.clientX - pos.x, dy: e.clientY - pos.y };
    setInteractive?.(true);
    e.preventDefault();
  }, [pos, setInteractive]);
  const onPointerMove = useCallback((e: React.PointerEvent<HTMLElement>) => {
    if (!start.current) return;
    moved.current = true;
    setPos(clamp({ x: e.clientX - start.current.dx, y: e.clientY - start.current.dy }));
  }, []);
  const onPointerUp = useCallback((e: React.PointerEvent<HTMLElement>) => {
    if (!start.current) return;
    const final = clamp({ x: e.clientX - start.current.dx, y: e.clientY - start.current.dy }); // exact drop point
    start.current = null; dragging = false;
    try { e.currentTarget.releasePointerCapture(e.pointerId); } catch { /* ignore */ }
    if (moved.current) { setPos(final); save(key, final); }
    // if the pointer ended outside the card, go back to click-through
    const el = document.elementFromPoint(e.clientX, e.clientY);
    if (!el || !el.closest('.ov-card')) setInteractive?.(false);
  }, [key, setInteractive]);

  return {
    pos,
    style: { left: pos.x, top: pos.y } as React.CSSProperties,
    handle: { onPointerDown, onPointerMove, onPointerUp, onPointerCancel: onPointerUp, style: { cursor: 'grab', touchAction: 'none' } as React.CSSProperties },
  };
}
