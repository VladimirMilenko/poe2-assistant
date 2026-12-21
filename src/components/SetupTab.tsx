import { useCallback, useEffect, useState } from 'react';
import { Accordion, Alert, Badge, Button, Card, FileButton, Group, NumberInput, PasswordInput, Select, Stack, Switch, Text, TextInput, Textarea, ThemeIcon, Title } from '@mantine/core';
import { IconCheck, IconPlugConnected, IconRefresh, IconUpload } from '@tabler/icons-react';
import { api, type ServerStatus } from '../lib/api';
import { ACTS } from '../lib/format';
import type { AppState } from '../lib/state';
import type { Analysis } from '../lib/types';

type Update = (p: Partial<AppState> | ((s: AppState) => Partial<AppState>)) => void;
interface AccountStatus {
  connected: boolean; character: string | null; autoSync: boolean; intervalMin: number; lastSync: number | null; lastError: string | null;
  loginPending: boolean; blockedUntil: number | null; stored: { name: string; at: number } | null;
  log: { file: string | null; watching: boolean; level: number | null; character: string | null; area: string | null };
}
interface Char { name: string; class: string; level: number; league: string; current: boolean }
const ago = (t: number | null) => { if (!t) return 'never'; const s = Math.round((Date.now() - t) / 1000); return s < 60 ? 'just now' : s < 3600 ? `${Math.round(s / 60)} min ago` : new Date(t).toLocaleString(); };

function Step({ n, done, title, children, hint }: { n: number; done: boolean; title: string; hint?: string; children: React.ReactNode }) {
  return (
    <Card withBorder padding="lg">
      <Group gap="sm" mb="sm" wrap="nowrap">
        <ThemeIcon radius="xl" size="lg" color={done ? 'teal' : 'gold'} variant={done ? 'filled' : 'light'}>{done ? <IconCheck size={18} /> : n}</ThemeIcon>
        <div><Title order={4}>{title}</Title>{hint && <Text size="sm" c="dimmed">{hint}</Text>}</div>
      </Group>
      {children}
    </Card>
  );
}

function AccountBox({ s, update, rev }: { s: AppState; update: Update; rev: number }) {
  const [st, setSt] = useState<AccountStatus | null>(null);
  const [chars, setChars] = useState<Char[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [logPath, setLogPath] = useState('');
  const refresh = useCallback(() => api<AccountStatus>('/api/account/status').then(setSt).catch(() => {}), []);
  useEffect(() => { refresh(); }, [refresh, rev]);
  useEffect(() => { if (!st?.loginPending) return; const t = setInterval(refresh, 2000); return () => clearInterval(t); }, [st?.loginPending, refresh]);
  useEffect(() => { if (st?.connected && !chars) api<Char[]>('/api/account/characters').then(setChars).catch((e) => setErr(e.message)); }, [st?.connected, chars]);
  const act = async (what: string, fn: () => Promise<unknown>) => { setBusy(what); setErr(null); try { await fn(); } catch (e) { setErr((e as Error).message); } finally { setBusy(null); refresh(); } };
  const settings = (patch: Record<string, unknown>) => act('settings', () => api('/api/account/settings', patch));
  if (!st) return null;

  if (!st.connected) return (
    <Stack gap="xs">
      <Group>
        <Button leftSection={<IconPlugConnected size={16} />} loading={st.loginPending || busy === 'login'} onClick={() => act('login', async () => { const { url } = await api<{ url: string }>('/api/account/login', {}); window.open(url, '_blank'); })}>
          Connect my Path of Exile account
        </Button>
      </Group>
      <Text size="xs" c="dimmed">Opens pathofexile.com — the same sign-in Path of Building uses. After that your character updates by itself.</Text>
      {err && <Alert color="red">{err}</Alert>}
    </Stack>
  );
  return (
    <Stack gap="sm">
      <Group align="flex-end" grow>
        <Select label="Character" placeholder="Pick your character" value={st.character} data={(chars || []).map((c) => ({ value: c.name, label: `${c.name} — ${c.class} ${c.level} (${c.league})` }))}
          onChange={(v) => { if (v) { settings({ character: v }); update({ useAccount: true }); } }} />
        <Select label="Update automatically" value={st.autoSync ? String(st.intervalMin) : 'off'} allowDeselect={false}
          data={[{ value: 'off', label: 'Only when I click' }, { value: '5', label: 'Every 5 minutes' }, { value: '10', label: 'Every 10 minutes' }, { value: '20', label: 'Every 20 minutes' }, { value: '30', label: 'Every 30 minutes' }]}
          onChange={(v) => settings(v === 'off' ? { autoSync: false } : { autoSync: true, intervalMin: Number(v) })} />
      </Group>
      <Group gap="sm">
        <Button variant="light" leftSection={<IconRefresh size={16} />} loading={busy === 'sync'} disabled={!st.character} onClick={() => act('sync', () => api('/api/account/sync', {}))}>Update now</Button>
        <Text size="sm" c="dimmed">Last update: {ago(st.lastSync)}</Text>
        <Switch ml="auto" checked={s.useAccount} disabled={!st.stored} onChange={(e) => update({ useAccount: e.currentTarget.checked })} label="Use this character" />
      </Group>
      {st.blockedUntil && <Text size="sm" c="orange">Path of Exile asked us to slow down — next update after {new Date(st.blockedUntil).toLocaleTimeString()}.</Text>}
      {(err || st.lastError) && <Alert color="red">{err || st.lastError}</Alert>}
      <Card withBorder padding="sm" bg="dark.7">
        {st.log.watching
          ? <Text size="sm" c="teal">Following the game log{st.log.character ? ` — ${st.log.character} is level ${st.log.level}` : ''}{st.log.area ? `, in ${st.log.area}` : ''}. Your character updates after level-ups and zone changes (when you usually swap gear).</Text>
          : <Stack gap={6}>
              <Text size="sm">Looking for the game's log file… it's found automatically as soon as Path of Exile 2 is running. Then your character updates after every level-up and zone change.</Text>
              <Text size="xs" c="dimmed">Only if it's never found: paste the path to <i>Path of Exile 2\logs\Client.txt</i> here.</Text>
              <Group gap="xs"><TextInput style={{ flex: 1 }} placeholder="…\Path of Exile 2\logs\Client.txt" value={logPath} onChange={(e) => setLogPath(e.currentTarget.value)} /><Button variant="light" disabled={!logPath.trim()} onClick={() => settings({ logPath: logPath.trim().replace(/^"|"$/g, '') })}>Use</Button></Group>
            </Stack>}
      </Card>
      <Group justify="flex-end"><Button size="xs" variant="subtle" color="gray" onClick={() => act('logout', () => api('/api/account/logout', {}).then(() => { setChars(null); update({ useAccount: false }); }))}>Disconnect account</Button></Group>
    </Stack>
  );
}

export function SetupTab({ s, update, analysis, busy, status, refreshStatus, rev, onDone }: {
  s: AppState; update: Update; analysis: Analysis | null; busy: boolean; status: ServerStatus; refreshStatus: () => void; rev: number; onDone: () => void;
}) {
  const [apiKey, setApiKey] = useState('');
  const [keyMsg, setKeyMsg] = useState<string | null>(null);
  const [paste, setPaste] = useState('');
  const hasChar = s.useAccount || !!s.charText.trim();
  const planName = analysis?.plan?.name || (s.planLabel ? s.planLabel.replace(/\.build$/, '') : s.planText ? 'loaded' : '');
  const addItems = () => {
    const parts = paste.replace(/\r/g, '').split(/\n(?=Item Class:)/).map((x) => x.trim()).filter(Boolean);
    const guess = (raw: string, g: Record<string, string>) => {
      const m = /Item Class:\s*([^\n]+)/i.exec(raw)?.[1] || '';
      if (/Body Armours/i.test(m)) return 'Body Armour'; if (/Helmets/i.test(m)) return 'Helmet'; if (/Gloves/i.test(m)) return 'Gloves'; if (/Boots/i.test(m)) return 'Boots';
      if (/Amulets/i.test(m)) return 'Amulet'; if (/Belts/i.test(m)) return 'Belt'; if (/Rings/i.test(m)) return !g['Ring 1'] ? 'Ring 1' : 'Ring 2';
      if (/Shields|Foci|Quivers|Bucklers/i.test(m)) return 'Weapon 2'; return m ? 'Weapon 1' : null;
    };
    const gear = { ...s.gear }; for (const p of parts) { const slot = guess(p, gear); if (slot) gear[slot] = p; }
    update({ gear }); setPaste('');
  };

  return (
    <Stack gap="md">
      {status.pob && !status.pob.installed && <Alert color="red" title="Path of Building engine missing">Run <b>npm run setup</b> in the project folder, then restart the assistant.</Alert>}

      <Step n={1} done={hasChar && !!analysis?.you} title="Your character" hint="Connect your account so the assistant always knows your current gear, tree and gems.">
        <AccountBox s={s} update={update} rev={rev} />
        <Accordion mt="sm" variant="filled">
          <Accordion.Item value="code"><Accordion.Control><Text size="sm">Other option: paste a Path of Building code of your character</Text></Accordion.Control>
            <Accordion.Panel>
              <Textarea autosize minRows={2} maxRows={5} value={s.charText} disabled={s.useAccount} placeholder={s.useAccount ? 'Using your synced character' : 'Paste PoB code…'} onChange={(e) => update({ charText: e.currentTarget.value })} />
            </Accordion.Panel>
          </Accordion.Item>
        </Accordion>
      </Step>

      <Step n={2} done={!!analysis?.plan} title="Target build (optional)" hint="The build you're following. Without one you still get gear, gem and resistance advice.">
        <Group>
          <FileButton accept=".build,.json,.xml,.txt" onChange={(f) => f && f.text().then((t) => update({ planText: t, planLabel: f.name }))}>
            {(props) => <Button {...props} leftSection={<IconUpload size={16} />} variant="light">Load .build file (in-game planner)</Button>}
          </FileButton>
          {planName && <Badge size="lg" color="teal" variant="light">{planName}</Badge>}
          {s.planText && <Button variant="subtle" color="gray" size="xs" onClick={() => update({ planText: '', planLabel: '' })}>Remove</Button>}
        </Group>
        <Textarea mt="sm" autosize minRows={1} maxRows={4} label="…or paste a PoB code / pobb.in / poe.ninja link" value={s.planText.startsWith('{') ? '' : s.planText} placeholder={s.planText.startsWith('{') ? '(using the .build file)' : 'Paste here'} onChange={(e) => update({ planText: e.currentTarget.value, planLabel: '' })} />
      </Step>

      <Step n={3} done={!!analysis?.you} title="Where you are in the game" hint="Later acts lower your resistances — this keeps the numbers honest.">
        <Group grow>
          <Select label="Campaign progress" value={s.act} allowDeselect={false} data={ACTS.map((a) => ({ value: a.v, label: a.label }))} onChange={(v) => v && update({ act: v as AppState['act'] })} />
          <NumberInput label="Character level" description={hasChar ? 'Taken from your character' : undefined} min={1} max={100} value={hasChar ? analysis?.you?.state.level || s.level : s.level} disabled={hasChar} onChange={(v) => update({ level: Math.max(1, Math.min(100, Number(v) || 1)) })} />
        </Group>
      </Step>

      <Group justify="flex-end">
        <Button size="md" disabled={!analysis?.you || busy} loading={busy} onClick={onDone}>Show me what to do</Button>
      </Group>

      <Accordion variant="separated">
        <Accordion.Item value="gear">
          <Accordion.Control>Paste equipped items from the game {Object.keys(s.gear).length ? `(${Object.keys(s.gear).length} pasted)` : ''}</Accordion.Control>
          <Accordion.Panel>
            <Text size="sm" c="dimmed" mb="xs">Only needed if you don't connect your account, or for items you just equipped. Hover each item, Ctrl+C, paste — several at once is fine.</Text>
            <Textarea autosize minRows={3} maxRows={8} value={paste} onChange={(e) => setPaste(e.currentTarget.value)} />
            <Group mt="xs"><Button variant="light" disabled={!paste.trim()} onClick={addItems}>Add items</Button>{Object.keys(s.gear).length > 0 && <Button variant="subtle" color="gray" onClick={() => update({ gear: {} })}>Clear pasted items ({Object.keys(s.gear).join(', ')})</Button>}</Group>
          </Accordion.Panel>
        </Accordion.Item>
        <Accordion.Item value="ai">
          <Accordion.Control>AI coach {status.ai ? <Badge ml="xs" color="teal" size="sm">on</Badge> : <Badge ml="xs" color="gray" size="sm">off</Badge>}</Accordion.Control>
          <Accordion.Panel>
            <Text size="sm" c="dimmed" mb="xs">Optional. Add an Anthropic API key to get plain-language coaching and second opinions on items. Stored only on this computer.</Text>
            <Group align="flex-end"><PasswordInput style={{ flex: 1 }} placeholder="sk-ant-…" value={apiKey} onChange={(e) => setApiKey(e.currentTarget.value)} />
              <Button onClick={async () => { setKeyMsg(null); try { await api('/api/key', { apiKey: apiKey.trim() }); setApiKey(''); setKeyMsg('Saved.'); } catch (e) { setKeyMsg((e as Error).message); } refreshStatus(); }}>Save</Button></Group>
            {keyMsg && <Text size="sm" mt={4}>{keyMsg}</Text>}
          </Accordion.Panel>
        </Accordion.Item>
        <Accordion.Item value="data">
          <Accordion.Control>Game data</Accordion.Control>
          <Accordion.Panel>
            <Text size="sm">Path of Building engine: {status.pob?.installed ? `installed (${status.pob.version || '?'})` : 'missing'}. Update after a game patch with <b>npm run update-pob</b>.</Text>
            <Text size="sm">Item data: {status.data ? `${status.data.source}, ${new Date(status.data.built).toLocaleDateString()}` : 'missing'}.</Text>
            <Button mt="xs" size="xs" variant="light" onClick={async () => { await api('/api/rebuild-data', {}); refreshStatus(); }}>Update item data</Button>
          </Accordion.Panel>
        </Accordion.Item>
      </Accordion>
    </Stack>
  );
}
