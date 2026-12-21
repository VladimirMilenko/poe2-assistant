import { useCallback, useEffect, useRef, useState } from 'react';

export interface HistoryEntry { at: number; name: string; rarity: string; slot: string; verdict: string; impact: string; raw: string }
export type Act = '1' | '2' | '3' | '4' | '5' | '6' | 'endgame';

export interface AppState {
  planText: string; planLabel: string;          // PoB code / link / .build JSON of the target build
  charText: string;                              // PoB code of your current character (optional)
  useAccount: boolean;                           // use the character synced from the PoE account
  level: number; act: Act;
  gear: Record<string, string>;                  // pasted in-game items overriding a slot
  candidate: string; watch: boolean; notify: boolean; history: HistoryEntry[];
  combatMode: 'clear' | 'boss' | 'pinnacle';    // what kind of fight all numbers assume
  combatOverrides: Record<string, boolean>;      // situations you switched on/off yourself
}

export const initialState: AppState = {
  planText: '', planLabel: '', charText: '', useAccount: false, level: 1, act: '1', gear: {},
  candidate: '', watch: false, notify: false, history: [], combatMode: 'clear', combatOverrides: {},
};

const KEY = 'poe2-assistant.v1';
function loadLocal(): AppState {
  try { const s = JSON.parse(localStorage.getItem(KEY) || 'null'); return s ? { ...initialState, ...s } : initialState; }
  catch { return initialState; }
}

/**
 * App state. Saved in the project folder through the server (shared with the overlay and across browsers),
 * with this browser's localStorage as a fast first paint / offline fallback.
 */
export function useAppState() {
  const [state, setState] = useState<AppState>(loadLocal);
  const loaded = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout>>();

  // load the server copy once; it wins over the browser copy
  useEffect(() => {
    fetch('/api/state').then((r) => r.json()).then((srv) => {
      if (srv && typeof srv === 'object') { const { savedAt: _ignored, ...rest } = srv; void _ignored; setState((s) => ({ ...s, ...rest })); }
    }).catch(() => {}).finally(() => { loaded.current = true; });
  }, []);

  useEffect(() => {
    try { localStorage.setItem(KEY, JSON.stringify(state)); } catch { /* storage unavailable */ }
    if (!loaded.current) return;
    clearTimeout(timer.current);
    timer.current = setTimeout(() => {
      fetch('/api/state', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(state) }).catch(() => {});
    }, 400);
  }, [state]);

  const update = useCallback((patch: Partial<AppState> | ((s: AppState) => Partial<AppState>)) => {
    setState((s) => ({ ...s, ...(typeof patch === 'function' ? patch(s) : patch) }));
  }, []);
  return [state, update] as const;
}

export function hash(s: string) { let h = 5381; for (let i = 0; i < s.length; i++) h = ((h << 5) + h + s.charCodeAt(i)) | 0; return (h >>> 0).toString(36); }
