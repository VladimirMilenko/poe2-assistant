import { useCallback, useEffect, useRef, useState } from 'react';
import { Alert, Badge, Button, Card, Group, Paper, SimpleGrid, Stack, Switch, Table, Text, Textarea, ThemeIcon, Title } from '@mantine/core';
import { IconArrowDown, IconArrowUp, IconClock, IconEqual, IconSparkles } from '@tabler/icons-react';
import { dropVerdict, type DropVerdict } from '../lib/assess';
import { api, compareItem, type AiItemVerdict } from '../lib/api';
import { dropContext } from '../lib/context';
import { summary, verdictText } from '../lib/plain';
import type { AppState, HistoryEntry } from '../lib/state';
import type { Analysis, CompareResult } from '../lib/types';
import { DeltaLine, ItemView } from './common';

type Update = (p: Partial<AppState> | ((s: AppState) => Partial<AppState>)) => void;
export interface ItemCtl {
  busy: boolean; err: string | null; result: { c: CompareResult; v: DropVerdict | null; raw: string } | null;
  verdict: { title: string; color: string; icon: string } | null; watchMsg: string | null; check: (raw: string, fromClip?: boolean) => void; clear: () => void;
}

/** Item checking + clipboard watching; lives in App so it keeps working while you browse other tabs. */
export function useItemCheck({ s, update, analysis, reanalyze, onVerdict }: { s: AppState; update: Update; analysis: Analysis | null; reanalyze: () => Promise<Analysis | null>; onVerdict: (msg: string) => void }): ItemCtl {
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [result, setResult] = useState<ItemCtl['result']>(null);
  const [watchMsg, setWatchMsg] = useState<string | null>(null);
  const aRef = useRef(analysis); aRef.current = analysis;
  const notifyRef = useRef(s.notify); notifyRef.current = s.notify;
  const accountRef = useRef(s.useAccount); accountRef.current = s.useAccount;

  const check = useCallback(async (raw: string, fromClip = false) => {
    let a = aRef.current;
    if (!raw.trim()) return;
    if (!a?.key) { setErr('Finish the setup first.'); return; }
    setBusy(true); setErr(null);
    try {
      let c: CompareResult;
      try { c = await compareItem(a.key, raw); }
      catch (e) {
        if ((e as { status?: number }).status !== 409) throw e;
        a = await reanalyze(); if (!a?.key) throw new Error('Could not refresh your character.');
        c = await compareItem(a.key, raw);
      }
      if (c.error) throw new Error(c.error);
      const v = dropVerdict(c, a);
      setResult({ c, v, raw });
      if (v) {
        const vt = verdictText(v.kind, v.slot, v.reqLevel);
        const entry: HistoryEntry = { at: Date.now(), name: c.item.title || c.item.name, rarity: c.item.rarity, slot: v.slot, verdict: v.kind, impact: summary(v.delta), raw };
        update((st) => ({ history: [entry, ...st.history.filter((h) => h.raw !== raw)].slice(0, 30) }));
        // if it's an upgrade you'll probably equip it — refresh your character from the account shortly
        if (accountRef.current && (v.kind === 'UPGRADE' || v.kind === 'BIG UPGRADE')) api('/api/account/sync-soon', {}).catch(() => {});
        if (fromClip) {
          onVerdict(`${vt.title}: ${entry.name} (${v.slot}) — ${entry.impact}`);
          if (notifyRef.current && document.hidden && 'Notification' in window && Notification.permission === 'granted') new Notification(vt.title, { body: `${entry.name} · ${entry.impact}` });
        }
      }
    } catch (e) { setErr((e as Error).message); setResult(null); }
    finally { setBusy(false); }
  }, [reanalyze, update, onVerdict]);

  useEffect(() => {
    if (!s.watch) { setWatchMsg(null); return; }
    const es = new EventSource('/api/clipboard');
    es.onopen = () => setWatchMsg('On — hover an item in the game and press Ctrl+C.');
    es.onerror = () => setWatchMsg('Lost connection to the assistant — is it still running?');
    es.onmessage = (ev) => { const { text } = JSON.parse(ev.data); update({ candidate: text }); check(text, true); };
    return () => es.close();
  }, [s.watch, check, update]);

  const v = result?.v;
  return { busy, err, result, verdict: v ? verdictText(v.kind, v.slot, v.reqLevel) : null, watchMsg, check, clear: () => setResult(null) };
}

const ICON = { up: IconArrowUp, down: IconArrowDown, side: IconEqual, later: IconClock } as const;

export function ItemCheck({ s, update, analysis, aiOn, ctl }: { s: AppState; update: Update; analysis: Analysis; aiOn: boolean; ctl: ItemCtl }) {
  const [ai, setAi] = useState<AiItemVerdict | null>(null);
  const [aiBusy, setAiBusy] = useState(false);
  const v = ctl.result?.v, c = ctl.result?.c, vt = ctl.verdict;
  const level = analysis.you!.state.level;
  const cur = v && c ? c.results.find((r) => r.slot === v.slot)?.current : null;
  const planIt = v ? analysis.divergence?.planItems[v.slot] : null;
  const showPlan = planIt && planIt.item.req.level <= level + 5;
  useEffect(() => setAi(null), [ctl.result]);

  const toggleNotify = async (on: boolean) => {
    if (on && 'Notification' in window && Notification.permission !== 'granted' && (await Notification.requestPermission()) !== 'granted') return;
    update({ notify: on });
  };
  const askAi = async () => {
    if (!v || !c) return;
    setAiBusy(true);
    try { setAi((await api<{ data: AiItemVerdict }>('/api/ai/item', { context: dropContext(analysis, c, v.slot) })).data); } finally { setAiBusy(false); }
  };

  return (
    <Stack gap="lg">
      <Card withBorder>
        <Title order={4} mb={4}>Found something? Check it here.</Title>
        <Text size="sm" c="dimmed" mb="sm">The assistant puts the item on your character in Path of Building and tells you if it's better — including resistances or attributes you'd lose.</Text>
        <Group gap="xl">
          <Switch size="md" checked={s.watch} onChange={(e) => update({ watch: e.currentTarget.checked })} label={<Text fw={600}>Watch the clipboard</Text>} description="Then just press Ctrl+C on items in the game" />
          <Switch checked={s.notify} onChange={(e) => toggleNotify(e.currentTarget.checked)} label="Pop-up notification" description="Shows the verdict over the game" />
        </Group>
        {ctl.watchMsg && <Text size="sm" mt="xs" c={s.watch ? 'teal' : 'dimmed'}>{ctl.watchMsg}</Text>}
      </Card>

      <SimpleGrid cols={{ base: 1, md: 2 }} spacing="lg">
        <Stack gap="xs">
          <Textarea autosize minRows={6} maxRows={14} value={s.candidate} onChange={(e) => update({ candidate: e.currentTarget.value })} placeholder="…or paste an item here (Ctrl+C in the game, Ctrl+V here)" styles={{ input: { fontFamily: 'ui-monospace, Consolas, monospace', fontSize: 12 } }} />
          <Group><Button onClick={() => ctl.check(s.candidate)} loading={ctl.busy} disabled={!s.candidate.trim()}>Check this item</Button></Group>
          {ctl.err && <Alert color="red">{ctl.err}</Alert>}
        </Stack>

        <div>
          {!v && !ctl.err && <Paper withBorder p="lg"><Text c="dimmed" size="sm">Your verdict will appear here.</Text></Paper>}
          {v && vt && c && (
            <Card withBorder style={{ borderColor: `var(--mantine-color-${vt.color}-7)` }}>
              <Group gap="sm" mb="xs" wrap="nowrap">
                <ThemeIcon size="xl" radius="xl" color={vt.color}>{(() => { const I = ICON[vt.icon as keyof typeof ICON]; return <I size={22} />; })()}</ThemeIcon>
                <div>
                  <Title order={3} c={`${vt.color}.4`}>{vt.title}</Title>
                  <Text size="sm"><Text span fw={600} className={'r-' + c.item.rarity}>{c.item.title || c.item.name}</Text> for your {v.slot.toLowerCase()}{cur ? <> (instead of {cur.title || cur.name})</> : ' (empty slot)'}</Text>
                </div>
              </Group>
              <DeltaLine d={v.delta} />
              {v.reasons.length > 0 && <Stack gap={2} mt="xs">{v.reasons.map((r, i) => <Text key={i} size="sm" c="orange.4">{r}</Text>)}</Stack>}
              {v.vsRealistic != null && v.kind !== "CAN'T USE" && <Text size="sm" c="dimmed" mt="xs">
                {v.vsRealistic >= 1 ? `That's a great item for level ${level}.`
                  : v.vsRealistic >= 0.7 ? `About what you'd expect to find at level ${level}.`
                  : (v.kind === 'UPGRADE' || v.kind === 'BIG UPGRADE') ? `Better than what you wear, but a typical level-${level} item would be better still — keep looking.`
                  : `A typical level-${level} item would be better.`}
              </Text>}
              {showPlan && v.vsPlan != null && <Text size="sm" c="dimmed">The build's {v.slot.toLowerCase()} would still be better — it's wearable at your level.</Text>}
              {v.alternatives[0] && v.alternatives[0].delta.value > 0.02 && <Text size="sm" c="dimmed" mt={4}>In {v.alternatives[0].slot} instead: {summary(v.alternatives[0].delta)}</Text>}
              <Group mt="md">
                {v.kind !== "CAN'T USE" && v.kind !== 'DOWNGRADE' && <Button variant="light" onClick={() => {
                  update((st) => ({ gear: { ...st.gear, [v.slot]: ctl.result!.raw }, candidate: '' }));
                  if (s.useAccount) api('/api/account/sync', {}).catch(() => {});
                  ctl.clear();
                }}>I equipped it</Button>}
                {aiOn && <Button variant="subtle" leftSection={<IconSparkles size={16} />} loading={aiBusy} onClick={askAi}>Second opinion</Button>}
              </Group>
              {ai && <Paper p="sm" mt="sm" bg="dark.6"><Text size="sm" fw={600}>AI: {ai.verdict.replace(/_/g, ' ')}</Text><Text size="sm">{ai.summary}</Text></Paper>}
              <SimpleGrid cols={2} mt="md" spacing="xs">
                <ItemView it={cur} title="Wearing now" />
                <ItemView it={c.item} title="New item" />
              </SimpleGrid>
            </Card>
          )}
        </div>
      </SimpleGrid>

      {s.history.length > 0 && (
        <Card withBorder>
          <Group justify="space-between" mb="xs"><Title order={5}>Recently checked</Title><Button size="xs" variant="subtle" color="gray" onClick={() => update({ history: [] })}>Clear</Button></Group>
          <Table highlightOnHover>
            <Table.Tbody>
              {s.history.map((h) => {
                const t = verdictText(h.verdict, h.slot, 0);
                return (
                  <Table.Tr key={h.at} style={{ cursor: 'pointer' }} onClick={() => { update({ candidate: h.raw }); ctl.check(h.raw); }}>
                    <Table.Td w={150}><Badge color={t?.color} variant="light">{t?.title.split(' — ')[0]}</Badge></Table.Td>
                    <Table.Td><Text size="sm" className={'r-' + h.rarity} fw={600}>{h.name}</Text></Table.Td>
                    <Table.Td><Text size="sm" c="dimmed">{h.slot} · {h.impact}</Text></Table.Td>
                  </Table.Tr>
                );
              })}
            </Table.Tbody>
          </Table>
        </Card>
      )}
    </Stack>
  );
}
