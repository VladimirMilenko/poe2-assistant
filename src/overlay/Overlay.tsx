// The in-game overlay: an item verdict card when you Ctrl+C an item, and a small "what I'm lagging" panel.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ActionIcon, Anchor, Badge, Group, Loader, Stack, Text, ThemeIcon } from '@mantine/core';
import { IconAlertTriangle, IconArrowDown, IconArrowUp, IconClock, IconEqual, IconGripVertical, IconX } from '@tabler/icons-react';
import { isDragging, RESET_EVENT, useDraggable } from './drag';
import { buildAdvice, dropVerdict, slotValues, type DropVerdict } from '../lib/assess';
import { analyze, api, compareItem } from '../lib/api';
import { gearRating, healthChecks, verdictText } from '../lib/plain';
import type { AppState } from '../lib/state';
import type { Analysis, CompareResult } from '../lib/types';
import { DeltaLine, ImpactBadge } from '../components/common';

interface Bridge {
  setInteractive(on: boolean): void; cursor(): Promise<{ x: number; y: number; w: number; h: number }>; openApp(): void;
  onToggleHud(cb: () => void): () => void; onDismiss(cb: () => void): () => void; onResetPositions?(cb: () => void): () => void;
}
declare global { interface Window { overlay?: Bridge } }
const ov = window.overlay;
const setInteractive = (on: boolean) => ov?.setInteractive(on);
// clickable while the mouse is over a card; click-through otherwise (but never in the middle of a drag)
const hover = { onMouseEnter: () => setInteractive(true), onMouseLeave: () => { if (!isDragging()) setInteractive(false); } };
const ICON = { up: IconArrowUp, down: IconArrowDown, side: IconEqual, later: IconClock } as const;
const ago = (t?: number) => { if (!t) return ''; const m = Math.round((Date.now() - t) / 60000); return m < 1 ? 'just now' : m < 60 ? `${m} min ago` : `${Math.round(m / 60)} h ago`; };

async function analyzeFromSavedState(): Promise<Analysis | null> {
  const st = await api<(AppState & { savedAt?: number }) | null>('/api/state');
  if (!st) return null;
  const character = st.useAccount ? '@account' : st.charText;
  if (!st.planText && !character) return null;
  return analyze({ plan: st.planText || undefined, character: character || undefined, gear: st.gear, level: st.level, act: st.act, combat: { mode: st.combatMode || 'clear', overrides: st.combatOverrides || {} } });
}

export function Overlay() {
  const [a, setA] = useState<Analysis | null>(null);
  const [loading, setLoading] = useState(true);
  const [hud, setHud] = useState(() => { try { return localStorage.getItem('ov.hud') !== '0'; } catch { return true; } });
  const [card, setCard] = useState<{ v: DropVerdict; c: CompareResult; key: number } | null>(null);
  const [checking, setChecking] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const aRef = useRef(a); aRef.current = a;
  const hideTimer = useRef<ReturnType<typeof setTimeout>>();
  const hovering = useRef(false);

  const refresh = useCallback(async () => {
    try { const r = await analyzeFromSavedState(); if (r) setA(r); } catch (e) { setErr((e as Error).message); } finally { setLoading(false); }
  }, []);
  // start from the server's latest analysis (instant), else compute it
  useEffect(() => {
    api<Analysis | null>('/api/assistant/last').then((last) => { if (last?.you) { setA(last); setLoading(false); } else refresh(); }).catch(refresh);
  }, [refresh]);
  useEffect(() => { try { localStorage.setItem('ov.hud', hud ? '1' : '0'); } catch { /* ignore */ } }, [hud]);

  const scheduleHide = useCallback((ms: number) => {
    clearTimeout(hideTimer.current);
    hideTimer.current = setTimeout(() => { if (!hovering.current) setCard(null); else scheduleHide(2000); }, ms);
  }, []);

  const checkItem = useCallback(async (raw: string) => {
    let cur = aRef.current;
    if (!cur?.key) return;
    setChecking(true); setErr(null);
    try {
      let c: CompareResult;
      try { c = await compareItem(cur.key, raw); }
      catch (e) {
        if ((e as { status?: number }).status !== 409) throw e;
        cur = await analyzeFromSavedState(); if (!cur?.key) throw new Error('Could not load your character.');
        setA(cur); c = await compareItem(cur.key, raw);
      }
      if (c.error) throw new Error(c.error);
      const v = dropVerdict(c, cur);
      if (v) { setCard({ v, c, key: Date.now() }); scheduleHide(v.kind === 'DOWNGRADE' ? 7000 : 12000); }
    } catch (e) { setErr((e as Error).message); setTimeout(() => setErr(null), 6000); }
    finally { setChecking(false); }
  }, [scheduleHide]);

  // test hook: check an item without the clipboard
  useEffect(() => { (window as unknown as { __checkItem?: (t: string) => void }).__checkItem = checkItem; }, [checkItem]);
  // clipboard: you press Ctrl+C on an item in the game
  useEffect(() => {
    const es = new EventSource('/api/clipboard');
    es.onmessage = (m) => checkItem(JSON.parse(m.data).text);
    return () => es.close();
  }, [checkItem]);
  // character synced / setup changed → refresh the panel
  useEffect(() => {
    const es = new EventSource('/api/events');
    es.onmessage = (m) => {
      const ev = JSON.parse(m.data);
      if (ev.type === 'character' || ev.type === 'state') {
        const at = Date.now();
        setTimeout(async () => {
          const last = await api<Analysis | null>('/api/assistant/last').catch(() => null);
          if (last?.you && (last as Analysis & { at?: number }).at! >= at) setA(last); else refresh();
        }, 3000);
      }
    };
    return () => es.close();
  }, [refresh]);
  useEffect(() => ov?.onToggleHud(() => setHud((h) => !h)), []);
  useEffect(() => ov?.onDismiss(() => setCard(null)), []);

  const advice = useMemo(() => (a?.you ? buildAdvice(a).slice(0, 3) : []), [a]);
  const failing = useMemo(() => (a?.you ? healthChecks(a).filter((h) => !h.ok) : []), [a]);
  const weakest = useMemo(() => {
    if (!a?.you) return null;
    const v = slotValues(a).filter((x) => x.upgrade && x.upgrade.value > 0.03).sort((x, y) => y.upgrade!.value - x.upgrade!.value)[0];
    return v ? { slot: v.slot, d: v.upgrade!, r: gearRating(v.upgrade!.value, !!a.you.details.items[v.slot]) } : null;
  }, [a]);
  const you = a?.you?.state;
  const verdictDrag = useDraggable('verdict', () => ({ x: window.innerWidth / 2 - 200, y: 70 }), setInteractive);
  const hudDrag = useDraggable('hud', () => ({ x: 12, y: Math.round(window.innerHeight * 0.28) }), setInteractive);
  useEffect(() => ov?.onResetPositions?.(() => window.dispatchEvent(new Event(RESET_EVENT))), []);

  return (
    <>
      {/* item verdict */}
      {card && (() => {
        const vt = verdictText(card.v.kind, card.v.slot, card.v.reqLevel);
        const I = ICON[vt.icon as keyof typeof ICON];
        const cur = card.c.results.find((r) => r.slot === card.v.slot)?.current;
        return (
          <div key={card.key} className="ov-card ov-verdict ov-fade" style={{ ...verdictDrag.style, borderColor: `var(--mantine-color-${vt.color}-7)`, padding: 14 }}
            onMouseEnter={() => { hovering.current = true; hover.onMouseEnter(); }} onMouseLeave={() => { hovering.current = false; hover.onMouseLeave(); }}>
            <Group justify="space-between" wrap="nowrap" align="flex-start" {...verdictDrag.handle} title="Drag to move">
              <Group gap="sm" wrap="nowrap">
                <ThemeIcon size="lg" radius="xl" color={vt.color}><I size={18} /></ThemeIcon>
                <div>
                  <Text fw={700} size="lg" c={`${vt.color}.4`} lh={1.2}>{vt.title}</Text>
                  <Text size="xs" c="dimmed"><Text span className={'r-' + card.c.item.rarity} fw={600}>{card.c.item.title || card.c.item.name}</Text> → {card.v.slot.toLowerCase()}{cur ? ` (vs ${cur.title || cur.name})` : ''}</Text>
                </div>
              </Group>
              <Group gap={2} wrap="nowrap"><IconGripVertical size={14} color="var(--mantine-color-dark-2)" /><ActionIcon variant="subtle" color="gray" size="sm" onClick={() => setCard(null)}><IconX size={14} /></ActionIcon></Group>
            </Group>
            <div style={{ marginTop: 8 }}><DeltaLine d={card.v.delta} /></div>
            {card.v.reasons.map((r, i) => <Text key={i} size="sm" c="orange.4" mt={4}>{r}</Text>)}
            {card.v.vsRealistic != null && card.v.kind !== "CAN'T USE" && (
              <Text size="xs" c="dimmed" mt={6}>{card.v.vsRealistic >= 1 ? 'Great item for your level.' : card.v.vsRealistic >= 0.7 ? 'About what you\'d expect at your level.' : 'A typical item for your level would be better.'}</Text>
            )}
            <Text size="10px" c="dimmed" mt={6}>Ctrl+Shift+X to dismiss</Text>
          </div>
        );
      })()}
      {checking && !card && <div className="ov-card ov-fade" style={{ ...verdictDrag.style, padding: '8px 14px' }}><Group gap={8}><Loader size="xs" /><Text size="sm">Checking item…</Text></Group></div>}
      {err && <div className="ov-card" style={{ ...verdictDrag.style, width: 400, padding: 10 }}><Text size="sm" c="red.4">{err}</Text></div>}

      {/* what I'm lagging */}
      {hud ? (
        <div className="ov-card ov-hud ov-fade" style={{ ...hudDrag.style, padding: 12 }} {...hover}>
          <Group justify="space-between" wrap="nowrap" mb={6} {...hudDrag.handle} title="Drag to move">
            <Text size="sm" fw={700} c="gold.4">{you ? `${you.ascendancy || you.className} · level ${you.level}` : 'PoE2 Assistant'}</Text>
            <Group gap={2} wrap="nowrap"><IconGripVertical size={14} color="var(--mantine-color-dark-2)" /><ActionIcon variant="subtle" color="gray" size="sm" onClick={() => setHud(false)} title="Hide (Ctrl+Shift+Space)"><IconX size={14} /></ActionIcon></Group>
          </Group>
          {loading && <Group gap={6}><Loader size="xs" /><Text size="xs">Loading your character…</Text></Group>}
          {!loading && !a?.you && <Text size="xs" c="dimmed">Set up your character in the assistant first. <Anchor size="xs" onClick={() => ov?.openApp()}>Open it</Anchor></Text>}
          {a?.you && (
            <Stack gap={8}>
              {failing.length > 0 ? (
                <Stack gap={3}>
                  {failing.map((h) => (
                    <Group key={h.key} gap={6} wrap="nowrap" align="flex-start">
                      <IconAlertTriangle size={14} color="var(--mantine-color-orange-5)" style={{ flexShrink: 0, marginTop: 2 }} />
                      <Text size="xs"><b>{h.label}:</b> {h.text}</Text>
                    </Group>
                  ))}
                </Stack>
              ) : <Text size="xs" c="teal.4">Resistances, spirit, attributes and gems look fine.</Text>}
              {advice.length > 0 && (
                <div>
                  <Text size="xs" tt="uppercase" c="dimmed" fw={600} mb={2}>Next up</Text>
                  <Stack gap={4}>
                    {advice.map((x, i) => (
                      <Group key={x.id} gap={6} wrap="nowrap" justify="space-between">
                        <Text size="xs">{i + 1}. {x.title}</Text>
                        {x.impact && <ImpactBadge d={x.impact} />}
                      </Group>
                    ))}
                  </Stack>
                </div>
              )}
              {weakest && <Text size="xs" c="dimmed">Weakest slot: <b>{weakest.slot.replace('Weapon 1', 'weapon').replace('Weapon 2', 'off-hand').toLowerCase()}</b> <Badge size="xs" color={weakest.r.color} variant="light">{weakest.r.label}</Badge></Text>}
              <Group justify="space-between">
                <Text size="10px" c="dimmed">Updated {ago((a as Analysis & { at?: number }).at)} · Ctrl+C items to check them</Text>
                <Anchor size="10px" onClick={() => ov?.openApp()}>Open assistant</Anchor>
              </Group>
            </Stack>
          )}
        </div>
      ) : (
        failing.length > 0 && <div className="ov-card ov-pill" style={hudDrag.style} {...hover} onClick={() => setHud(true)}><Text size="xs" c="orange.4">⚠ {failing.length} to fix</Text></div>
      )}
    </>
  );
}
