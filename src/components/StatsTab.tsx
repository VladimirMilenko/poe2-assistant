import { useState } from 'react';
import { Card, Group, SimpleGrid, Switch, Table, Text, Title, Tooltip } from '@mantine/core';
import { dpsOf } from '../lib/assess';
import { num } from '../lib/format';
import type { Analysis, Stats } from '../lib/types';

type Row = { label: string; tip?: string; v: (s: Stats) => string; bad?: (s: Stats) => boolean };
const pctOf = (v?: number) => (v == null ? '–' : `${Math.round(v)}%`);
const SECTIONS: { title: string; rows: Row[] }[] = [
  { title: 'Damage', rows: [
    { label: 'Main skill damage per second', tip: 'As Path of Building calculates it for your main skill, with its supports.', v: (s) => num(dpsOf(s), 1) },
    { label: 'Hit × speed', v: (s) => `${num(s.AverageHit)} × ${num(s.Speed, 2)}/s` },
    { label: 'Critical hit chance', v: (s) => (s.CritChance == null ? '–' : `${s.CritChance.toFixed(1)}%`) },
  ] },
  { title: 'Staying alive', rows: [
    { label: 'Life', v: (s) => num(s.Life) }, { label: 'Energy shield', v: (s) => num(s.EnergyShield) }, { label: 'Mana', v: (s) => num(s.Mana) },
    { label: 'Tankiness (effective HP)', tip: 'How much damage you can take before dying, counting life, ES, armour, evasion and resistances.', v: (s) => num(s.TotalEHP) },
    { label: 'Armour', v: (s) => num(s.Armour) }, { label: 'Evasion', v: (s) => num(s.Evasion) },
    { label: 'Movement speed', v: (s) => (s.EffectiveMovementSpeedMod == null ? '–' : `${s.EffectiveMovementSpeedMod >= 1 ? '+' : ''}${Math.round((s.EffectiveMovementSpeedMod - 1) * 100)}%`) },
  ] },
  { title: 'Resistances (aim for 75%)', rows: (['Fire', 'Cold', 'Lightning', 'Chaos'] as const).map((e) => ({
    label: e, v: (s: Stats) => pctOf(s[`${e}Resist`]), bad: (s: Stats) => e !== 'Chaos' && (s[`${e}Resist`] || 0) < 75,
  })) },
  { title: 'Attributes (you have / gear & gems need)', rows: (['Str', 'Dex', 'Int'] as const).map((k) => ({
    label: { Str: 'Strength', Dex: 'Dexterity', Int: 'Intelligence' }[k], v: (s: Stats) => `${num(s[k])} / ${num(s[`Req${k}`])}`, bad: (s: Stats) => (s[`Req${k}`] || 0) > (s[k] || 0),
  })) },
  { title: 'Spirit', rows: [{ label: 'Spirit left over', tip: 'Below zero means one of your persistent skills is switched off.', v: (s) => num(s.SpiritUnreserved), bad: (s) => (s.SpiritUnreserved || 0) < 0 }] },
];

export function StatsTab({ a }: { a: Analysis }) {
  const [vsPlan, setVsPlan] = useState(false);
  const you = a.you!.state.stats, plan = a.plan?.state.stats;
  return (
    <>
      <Group justify="space-between" mb="sm">
        <div><Title order={4}>Character sheet</Title><Text size="sm" c="dimmed">Calculated by Path of Building from your tree, gear and gems. Red = needs attention.</Text></div>
        {plan && <Switch checked={vsPlan} onChange={(e) => setVsPlan(e.currentTarget.checked)} label="Compare with the build's endgame" />}
      </Group>
      <SimpleGrid cols={{ base: 1, md: 2 }} spacing="md">
        {SECTIONS.map((sec) => (
          <Card key={sec.title} withBorder padding="sm">
            <Text fw={650} size="sm" mb={4}>{sec.title}</Text>
            <Table verticalSpacing={4}>
              <Table.Tbody>
                {sec.rows.map((r) => (
                  <Table.Tr key={r.label}>
                    <Table.Td>{r.tip ? <Tooltip label={r.tip} multiline w={260}><Text size="sm" style={{ cursor: 'help', textDecoration: 'underline dotted' }}>{r.label}</Text></Tooltip> : <Text size="sm">{r.label}</Text>}</Table.Td>
                    <Table.Td ta="right"><Text size="sm" fw={600} c={r.bad && r.bad(you) ? 'red.4' : undefined}>{r.v(you)}</Text></Table.Td>
                    {vsPlan && plan && <Table.Td ta="right"><Text size="sm" c="dimmed">{r.v(plan)}</Text></Table.Td>}
                  </Table.Tr>
                ))}
              </Table.Tbody>
            </Table>
          </Card>
        ))}
      </SimpleGrid>
      {vsPlan && <Text size="xs" c="dimmed" mt="xs">Grey column: the build's endgame setup (level 90+, full gear) — a far-off reference, not a target for now.</Text>}
    </>
  );
}
