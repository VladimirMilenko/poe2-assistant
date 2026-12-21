import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { AppShell, Badge, Box, Container, Group, Loader, Notification, Tabs, Text, Title, Tooltip } from '@mantine/core';
import { IconBinaryTree, IconChartBar, IconClipboardCheck, IconHome, IconSettings, IconShirt, IconSwords, IconWand } from '@tabler/icons-react';
import { api, analyze, isLink, resolveCode, type ServerStatus } from './lib/api';
import { useAppState } from './lib/state';
import type { Analysis } from './lib/types';
import type { Tab } from './lib/plain';
import { Home } from './components/Home';
import { ItemCheck, useItemCheck } from './components/ItemCheck';
import { GearTab } from './components/GearTab';
import { SkillsTab } from './components/SkillsTab';
import { PassivesTab } from './components/PassivesTab';
import { StatsTab } from './components/StatsTab';
import { SetupTab } from './components/SetupTab';
import { CombatTab } from './components/CombatTab';

export default function App() {
  const [s, update] = useAppState();
  const [status, setStatus] = useState<ServerStatus>({ ai: false });
  const [analysis, setAnalysis] = useState<Analysis | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [rev, setRev] = useState(0);
  const [toast, setToast] = useState<string | null>(null);
  const configured = !!(s.planText.trim() || s.charText.trim() || s.useAccount);
  const [tab, setTab] = useState<Tab>(configured ? 'home' : 'setup');
  const seq = useRef(0);

  const refreshStatus = useCallback(() => {
    api<ServerStatus>('/api/status').then(setStatus, () => setStatus({ ai: false, offline: true }));
  }, []);
  useEffect(() => { refreshStatus(); const t = setInterval(refreshStatus, 15000); return () => clearInterval(t); }, [refreshStatus]);

  // live events: synced character changed, level-up / zone from the game log
  useEffect(() => {
    const es = new EventSource('/api/events');
    es.onmessage = (m) => {
      const ev = JSON.parse(m.data);
      if (ev.type === 'character') {
        // fresh account data is the truth — drop items pasted as stand-ins
        if (ev.changed && s.useAccount) update({ gear: {} });
        setRev((r) => r + 1);
        if (ev.changed) setToast(`Character updated — ${ev.name}, level ${ev.level}`);
      }
      else if (ev.type === 'level') setToast(`Level ${ev.level}! ${s.useAccount ? 'Updating your character shortly…' : ''}`);
      else if (ev.type === 'account' && ev.error) setToast('Account sync problem: ' + ev.error);
    };
    return () => es.close();
  }, [s.useAccount, update]);
  useEffect(() => { if (!toast) return; const t = setTimeout(() => setToast(null), 7000); return () => clearTimeout(t); }, [toast]);

  const run = useCallback(async (): Promise<Analysis | null> => {
    const character = s.useAccount ? '@account' : s.charText;
    if (!s.planText.trim() && !character.trim()) { setAnalysis(null); return null; }
    const my = ++seq.current;
    setBusy(true); setError(null);
    try {
      if (isLink(s.planText)) { update({ planText: await resolveCode(s.planText), planLabel: '' }); return null; }
      if (isLink(s.charText)) { update({ charText: await resolveCode(s.charText) }); return null; }
      const a = await analyze({ plan: s.planText || undefined, character: character || undefined, gear: s.gear, level: s.level, act: s.act, combat: { mode: s.combatMode, overrides: s.combatOverrides } });
      if (my === seq.current) setAnalysis(a);
      return a;
    } catch (e) {
      if (my === seq.current) setError((e as Error).message);
      return null;
    } finally {
      if (my === seq.current) { setBusy(false); refreshStatus(); }
    }
    // rev re-runs the analysis when the synced character changes
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [s.planText, s.charText, s.useAccount, s.gear, s.level, s.act, s.combatMode, s.combatOverrides, rev, update, refreshStatus]);
  useEffect(() => { const t = setTimeout(run, 500); return () => clearTimeout(t); }, [run]);

  const item = useItemCheck({ s, update, analysis, reanalyze: run, onVerdict: (msg) => { setToast(msg); } });
  const ready = !!analysis?.you;
  // we may have opened on Setup only because the saved setup hadn't arrived yet — go Home once there's something to show
  const userNavigated = useRef(false);
  useEffect(() => { if (ready && tab === 'setup' && !userNavigated.current) setTab('home'); }, [ready]); // eslint-disable-line react-hooks/exhaustive-deps
  const you = analysis?.you?.state;

  const tabs = useMemo(() => [
    { v: 'home', label: 'Home', icon: IconHome, need: true },
    { v: 'item', label: 'Check an item', icon: IconClipboardCheck, need: true },
    { v: 'combat', label: 'Combat', icon: IconSwords, need: true },
    { v: 'gear', label: 'Gear', icon: IconShirt, need: true },
    { v: 'skills', label: 'Skills', icon: IconWand, need: true },
    { v: 'passives', label: 'Passive tree', icon: IconBinaryTree, need: true },
    { v: 'stats', label: 'Stats', icon: IconChartBar, need: true },
    { v: 'setup', label: 'Setup', icon: IconSettings, need: false },
  ] as const, []);

  return (
    <AppShell header={{ height: 64 }} padding="md">
      <AppShell.Header px="md">
        <Group h="100%" justify="space-between" wrap="nowrap">
          <Group gap="xs" wrap="nowrap">
            <Title order={4} c="gold.4">PoE2 Assistant</Title>
            {busy && <Loader size="xs" />}
          </Group>
          <Group gap="xs" wrap="nowrap">
            {you && <Tooltip label={analysis?.plan ? `Target build: ${analysis.plan.name}` : 'No target build loaded'}>
              <Badge size="lg" variant="light" color="gold">{you.ascendancy || you.className} · level {you.level}</Badge>
            </Tooltip>}
            <Tooltip label={status.pob?.running ? 'Path of Building engine is running' : status.pob?.installed ? 'Starting Path of Building…' : 'Path of Building engine not installed — run `npm run setup`'}>
              <Badge variant="dot" color={status.pob?.running ? 'teal' : 'red'} visibleFrom="sm">PoB</Badge>
            </Tooltip>
          </Group>
        </Group>
      </AppShell.Header>

      <AppShell.Main>
        <Container size="lg" px={0}>
          <Tabs value={tab} onChange={(v) => { userNavigated.current = true; setTab((v as Tab) || 'home'); }} keepMounted={false}>
            <Tabs.List mb="md" style={{ flexWrap: 'nowrap', overflowX: 'auto' }}>
              {tabs.map((t) => (
                <Tabs.Tab key={t.v} value={t.v} leftSection={<t.icon size={16} />} disabled={t.need && !ready}>
                  {t.label}
                  {t.v === 'item' && item.verdict && <Badge ml={6} size="xs" color={item.verdict.color}>new</Badge>}
                </Tabs.Tab>
              ))}
            </Tabs.List>

            {error && <Notification color="red" withCloseButton={false} mb="md" title="Something went wrong">{error}</Notification>}
            {!ready && tab !== 'setup' && (
              <Box py="xl"><Text c="dimmed" ta="center">{busy ? 'Working it out with Path of Building…' : 'Finish the setup first.'}</Text></Box>
            )}

            <Tabs.Panel value="home">{ready && <Home a={analysis!} aiOn={status.ai} go={setTab} watching={s.watch} />}</Tabs.Panel>
            <Tabs.Panel value="item">{ready && <ItemCheck s={s} update={update} analysis={analysis!} aiOn={status.ai} ctl={item} />}</Tabs.Panel>
            <Tabs.Panel value="combat">{ready && <CombatTab a={analysis!} mode={s.combatMode} setMode={(m) => update({ combatMode: m })} overrides={s.combatOverrides}
              setOverride={(v, on) => update((st) => ({ combatOverrides: { ...st.combatOverrides, [v]: on } }))} resetOverrides={() => update({ combatOverrides: {} })} />}</Tabs.Panel>
            <Tabs.Panel value="gear">{ready && <GearTab a={analysis!} pasted={s.gear} onRemovePasted={(slot) => update((st) => { const g = { ...st.gear }; delete g[slot]; return { gear: g }; })} />}</Tabs.Panel>
            <Tabs.Panel value="skills">{ready && <SkillsTab a={analysis!} />}</Tabs.Panel>
            <Tabs.Panel value="passives">{ready && <PassivesTab a={analysis!} />}</Tabs.Panel>
            <Tabs.Panel value="stats">{ready && <StatsTab a={analysis!} />}</Tabs.Panel>
            <Tabs.Panel value="setup">
              <SetupTab s={s} update={update} analysis={analysis} busy={busy} status={status} refreshStatus={refreshStatus} rev={rev} onDone={() => setTab('home')} />
            </Tabs.Panel>
          </Tabs>
          <Text size="xs" c="dimmed" ta="center" mt="xl">
            Numbers from Path of Building Community (PoE2){status.pob?.version ? ` ${status.pob.version}` : ''} · runs on your computer
          </Text>
        </Container>
      </AppShell.Main>

      {toast && (
        <Notification onClose={() => setToast(null)} style={{ position: 'fixed', right: 16, bottom: 16, zIndex: 300, maxWidth: 420 }} color="gold">
          {toast}
        </Notification>
      )}
    </AppShell>
  );
}
