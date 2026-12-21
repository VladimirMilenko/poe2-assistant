import { useMemo } from 'react';
import { Alert, Badge, Button, Card, Group, Progress, SegmentedControl, SimpleGrid, Stack, Switch, Table, Text, Title, Tooltip } from '@mantine/core';
import { IconAlertTriangle } from '@tabler/icons-react';
import { delta, dpsOf } from '../lib/assess';
import { num } from '../lib/format';
import type { Analysis, Stats } from '../lib/types';

const COLORS: Record<string, string> = { Physical: 'gray', Fire: 'red', Cold: 'blue', Lightning: 'yellow', Chaos: 'grape' };
const MODE_LABEL = { clear: 'Clearing (normal monsters)', boss: 'Bosses', pinnacle: 'Pinnacle bosses' } as const;

/** "Tree:17340" → "passive tree", "Item:7:Behemoth Palm, Riveted Mitts" → "Behemoth Palm", "Skill:SupportIceBitePlayer" → "Ice Bite (support)" */
export function prettySource(s: string) {
  if (/^Tree/.test(s)) return 'passive tree';
  const it = /^Item:\d+:([^,]+)/.exec(s); if (it) return it[1];
  const sk = /^Skill:(Support)?(\w+?)(Player)?$/.exec(s);
  if (sk) return sk[2].replace(/(Two|Three)$/, '').replace(/([a-z])([A-Z])/g, '$1 $2') + (sk[1] ? ' (support)' : '');
  if (s === 'Config') return 'your configuration';
  return s;
}
const pct = (a: Stats, b: Stats) => (dpsOf(a) / Math.max(dpsOf(b), 0.01) - 1) * 100;

export function CombatTab({ a, mode, setMode, overrides, setOverride, resetOverrides }: {
  a: Analysis; mode: 'clear' | 'boss' | 'pinnacle'; setMode: (m: 'clear' | 'boss' | 'pinnacle') => void;
  overrides: Record<string, boolean>; setOverride: (v: string, on: boolean) => void; resetOverrides: () => void;
}) {
  const c = a.combat;
  const probes = useMemo(() => {
    if (!c) return { off: [], def: [] };
    const rows = c.probes.map((p) => ({ line: p.line, d: delta(p.stats, c.probeBase) }));
    return {
      off: rows.filter((r) => Math.abs(r.d.dpsPct) >= 0.3).sort((x, y) => y.d.dpsPct - x.d.dpsPct),
      def: rows.filter((r) => Math.abs(r.d.dpsPct) < 0.3 && (r.d.ehpPct > 0.3 || r.d.msPct > 0.3)).sort((x, y) => y.d.value - x.d.value),
    };
  }, [c]);
  if (!c) return <Alert color="gray">Combat details aren't available yet.</Alert>;

  const sh = c.capabilities.shares;
  const types = Object.entries(sh).filter(([, v]) => v > 0.005).sort((x, y) => y[1] - x[1]);
  const ail = c.profile.ailments;
  const s = c.base, hitChance = ail.HitChance;
  const main = types[0];
  const sentences: string[] = [];
  if (main) sentences.push(`${c.profile.skill || 'Your main skill'} deals mostly ${main[0].toLowerCase()} damage (${Math.round(main[1] * 100)}%)${types[1] ? `, plus ${types.slice(1).map(([t, v]) => `${t.toLowerCase()} ${Math.round(v * 100)}%`).join(', ')}` : ''}.`);
  if (c.capabilities.chill) sentences.push(`Your hits chill enemies${ail.CurrentChill ? ` (slowing them by up to ${Math.round(ail.CurrentChill)}%)` : ''}.`);
  if (ail.FreezeBuildupAvg) sentences.push(ail.FreezeBuildupAvg >= 50 ? `Each hit fills about ${Math.round(ail.FreezeBuildupAvg)}% of an enemy's freeze bar in this fight — they freeze almost immediately.` : `Each hit fills about ${Math.round(ail.FreezeBuildupAvg)}% of an enemy's freeze bar in this fight${ail.FreezeBuildupAvg < 10 ? ' — freezing is slow here' : ''}.`);
  if (c.capabilities.shock) sentences.push('Your hits can shock (enemies take more damage).');
  if (c.capabilities.armourBreak) sentences.push('Your hits break armour (enemies take more physical damage).');
  if (ail.CritChance != null) sentences.push(`${Math.round(ail.CritChance)}% of your hits are critical.`);

  return (
    <Stack gap="md">
      <Group justify="space-between" align="flex-end">
        <div>
          <Title order={4}>How you fight</Title>
          <Text size="sm" c="dimmed">Everything in the assistant — item verdicts, gear, passives — assumes the fight you pick here.</Text>
        </div>
        <SegmentedControl value={mode} onChange={(v) => setMode(v as typeof mode)} data={(['clear', 'boss', 'pinnacle'] as const).map((m) => ({ value: m, label: MODE_LABEL[m] }))} />
      </Group>

      <SimpleGrid cols={{ base: 1, md: 2 }} spacing="md">
        <Card withBorder>
          <Text size="xs" tt="uppercase" c="dimmed" fw={600}>Your damage</Text>
          <Group align="baseline" gap="xs" mt={4}>
            <Title order={2}>{num(dpsOf(s), 1)}</Title><Text c="dimmed">per second · {MODE_LABEL[mode].toLowerCase()}</Text>
          </Group>
          <Text size="sm" c="dimmed">{mode === 'clear' ? `Against bosses: ${num(dpsOf(c.boss), 1)}` : `While clearing: ${num(dpsOf(c.clear), 1)}`}</Text>
          <Text size="sm" mt="xs">Hit {num(s.AverageHit ?? s.AverageDamage)} × {num(s.Speed, 2)} per second{s.CritChance != null ? ` · crit ${s.CritChance.toFixed(1)}%` : ''}</Text>
          {hitChance != null && hitChance < 90 && <Alert mt="xs" color="orange" icon={<IconAlertTriangle size={16} />} p="xs">You miss {Math.round(100 - hitChance)}% of attacks — accuracy would help a lot.</Alert>}
          <Progress.Root size={18} mt="md">
            {types.map(([t, v]) => <Tooltip key={t} label={`${t} ${Math.round(v * 100)}%`}><Progress.Section value={v * 100} color={COLORS[t]}><Progress.Label>{v > 0.08 ? t : ''}</Progress.Label></Progress.Section></Tooltip>)}
          </Progress.Root>
          <Stack gap={4} mt="md">{sentences.map((t, i) => <Text key={i} size="sm">{t}</Text>)}</Stack>
        </Card>

        <Card withBorder>
          <Group justify="space-between" mb={4}>
            <Text size="xs" tt="uppercase" c="dimmed" fw={600}>Situations that change your damage</Text>
            {Object.keys(overrides).length > 0 && <Button size="compact-xs" variant="subtle" color="gray" onClick={resetOverrides}>Reset to automatic</Button>}
          </Group>
          <Text size="xs" c="dimmed" mb="xs">Switched on automatically when your build causes them in this kind of fight. Flip any of them to match how you play.</Text>
          <Table verticalSpacing={6}>
            <Table.Tbody>
              {c.situations.map((x) => {
                const value = x.flipped ? (x.on ? pct(c.base, x.flipped) : pct(x.flipped, c.base)) : 0;
                return (
                  <Table.Tr key={x.var}>
                    <Table.Td>
                      <Switch size="xs" checked={x.on} onChange={(e) => setOverride(x.var, e.currentTarget.checked)}
                        label={<Text size="sm">{x.label.replace(/\?$/, '')}</Text>} />
                      <Group gap={4} mt={2} ml={36}>
                        {x.yourBuild && <Badge size="xs" variant="light" color="teal">your build does this</Badge>}
                        {x.overridden && <Badge size="xs" variant="outline" color="gold">set by you</Badge>}
                        {x.sources.length > 0 && <Text size="xs" c="dimmed">used by {[...new Set(x.sources.map(prettySource))].slice(0, 3).join(', ')}</Text>}
                      </Group>
                    </Table.Td>
                    <Table.Td ta="right" w={170} style={{ whiteSpace: 'nowrap' }}>
                      {Math.abs(value) >= 0.5 ? <Badge color={x.on ? 'teal' : 'gray'} variant="light">{x.on ? 'worth' : 'would add'} {value >= 0 ? '+' : ''}{Math.round(value)}%</Badge> : <Text size="xs" c="dimmed">no effect</Text>}
                    </Table.Td>
                  </Table.Tr>
                );
              })}
            </Table.Tbody>
          </Table>
        </Card>
      </SimpleGrid>

      <Card withBorder>
        <Text size="xs" tt="uppercase" c="dimmed" fw={600}>What helps you most right now</Text>
        <Text size="xs" c="dimmed" mb="sm">Path of Building adds one typical roll of each stat to your character and measures the result. The gear suggestions use these numbers.</Text>
        <SimpleGrid cols={{ base: 1, md: 2 }} spacing="lg">
          <div>
            <Text fw={600} size="sm" mb={4}>Damage</Text>
            <Stack gap={6}>{probes.off.map((r) => (
              <div key={r.line}>
                <Group justify="space-between"><Text size="sm">{r.line}</Text><Text size="sm" fw={600} c={r.d.dpsPct > 0 ? 'teal.4' : 'dimmed'}>{r.d.dpsPct >= 0 ? '+' : ''}{r.d.dpsPct.toFixed(1)}%</Text></Group>
                <Progress size="xs" value={Math.max(0, r.d.dpsPct) / Math.max(1, probes.off[0]?.d.dpsPct || 1) * 100} color="teal" />
              </div>
            ))}</Stack>
          </div>
          <div>
            <Text fw={600} size="sm" mb={4}>Survival & speed</Text>
            <Stack gap={6}>{probes.def.map((r) => (
              <div key={r.line}>
                <Group justify="space-between"><Text size="sm">{r.line}</Text><Text size="sm" fw={600} c="blue.4">{r.d.ehpPct > 0.3 ? `+${r.d.ehpPct.toFixed(1)}% tankiness` : `+${r.d.msPct.toFixed(0)}% speed`}</Text></Group>
                <Progress size="xs" value={Math.min(100, r.d.value / Math.max(0.001, probes.def[0]?.d.value || 1) * 100)} color="blue" />
              </div>
            ))}</Stack>
          </div>
        </SimpleGrid>
      </Card>
    </Stack>
  );
}
