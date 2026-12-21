import { useMemo } from 'react';
import { Accordion, Badge, Button, Group, List, Paper, SimpleGrid, Stack, Text, Title } from '@mantine/core';
import { delta, slotValues } from '../lib/assess';
import { gearRating } from '../lib/plain';
import type { Analysis, ItemSummary } from '../lib/types';
import { CopyField, ImpactBadge, ItemView, tidy } from './common';

const ORDER = ['Weapon 1', 'Weapon 2', 'Helmet', 'Body Armour', 'Gloves', 'Boots', 'Amulet', 'Ring 1', 'Ring 2', 'Belt'];
const NICE: Record<string, string> = { 'Weapon 1': 'Weapon', 'Weapon 2': 'Off-hand' };

/** "What the build wants on this slot", from the build item's mods, without the numbers. */
function wants(it: ItemSummary) {
  const seen = new Set<string>();
  return it.lines.filter((l) => l.kind === 'explicit').map((l) => l.text.replace(/^Bonded:\s*/, '').replace(/[+-]?\d+(\.\d+)?%?/g, '').replace(/\s+/g, ' ').replace(/^(to|increased) /, '').trim())
    .filter((t) => t && !seen.has(t.toLowerCase()) && seen.add(t.toLowerCase())).slice(0, 5);
}

export function GearTab({ a, pasted, onRemovePasted }: { a: Analysis; pasted: Record<string, string>; onRemovePasted: (slot: string) => void }) {
  const level = a.you!.state.level;
  const rows = useMemo(() => {
    const vals = Object.fromEntries(slotValues(a).map((v) => [v.slot, v]));
    return ORDER.filter((s) => a.you!.details.items[s] || a.items?.slots[s]?.ideal && s !== 'Weapon 2').map((slot) => {
      const v = vals[slot];
      const mine = a.you!.details.items[slot]?.summary;
      return { slot, v, mine, rating: gearRating(v?.upgrade ? v.upgrade.value : null, !!mine), up: v?.upgrade && v.upgrade.value > 0.03 ? v.upgrade : undefined };
    }).sort((x, y) => (y.up?.value || 0) - (x.up?.value || 0));
  }, [a]);

  return (
    <Stack gap="md">
      <div>
        <Title order={4}>Your gear</Title>
        <Text size="sm" c="dimmed">Sorted by how much an upgrade would help at level {level}. “Look for” shows what a normal, findable rare at your level looks like.</Text>
      </div>
      <Accordion variant="separated" multiple defaultValue={rows.slice(0, 1).map((r) => r.slot)}>
        {rows.map(({ slot, v, mine, rating, up }) => {
          const es = a.items?.slots[slot];
          const planRaw = a.divergence?.planItems[slot];
          const planIt = a.plan?.details.items[slot]?.summary;
          const soon = planIt && planIt.req.level <= level + 5;
          const planD = planRaw ? delta(planRaw.stats, planRaw.base) : undefined;
          return (
            <Accordion.Item key={slot} value={slot}>
              <Accordion.Control>
                <Group justify="space-between" wrap="nowrap" pr="sm">
                  <Group gap="sm" wrap="nowrap" style={{ minWidth: 0 }}>
                    <Text fw={650} w={90}>{NICE[slot] || slot}</Text>
                    <Text size="sm" truncate className={mine ? 'r-' + mine.rarity : ''} c={mine ? undefined : 'dimmed'}>{mine ? (mine.rarity === 'UNIQUE' ? mine.title || mine.name : mine.baseName) : 'empty'}</Text>
                  </Group>
                  <Group gap={6} wrap="nowrap">
                    <Badge color={rating.color} variant="light">{rating.label}</Badge>
                    {up && <ImpactBadge d={up} prefix="Upgrade:" note="from a typical rare for your level" />}
                  </Group>
                </Group>
              </Accordion.Control>
              <Accordion.Panel>
                <SimpleGrid cols={{ base: 1, sm: 2 }} spacing="md">
                  <Stack gap="xs">
                    <ItemView it={mine} title="Wearing now" />
                    {pasted[slot] && <Button size="xs" variant="subtle" color="gray" onClick={() => onRemovePasted(slot)}>Forget the item I pasted for this slot</Button>}
                  </Stack>
                  <Stack gap="xs">
                    {es?.ideal ? (
                      <Paper p="sm" withBorder bg="dark.7">
                        <Text size="xs" tt="uppercase" c="dimmed" fw={600} mb={4}>Look for (level {level})</Text>
                        <Text fw={600} size="sm">{es.ideal.base.n} <Text span size="xs" c="dimmed">(needs level {es.ideal.base.req.l})</Text></Text>
                        <List size="sm" spacing={2} mt={4}>{es.ideal.affixes.map((x, i) => <List.Item key={i}>{tidy(x.text)}</List.Item>)}</List>
                        {up && <Text size="xs" c="dimmed" mt={6}>An item like this would give: {[up.dpsPct >= 1 ? `+${Math.round(up.dpsPct)}% damage` : '', up.ehpPct >= 1 ? `+${Math.round(up.ehpPct)}% tankiness` : '', up.msPct >= 1 ? `+${Math.round(up.msPct)}% movement` : ''].filter(Boolean).join(', ') || 'about the same'}</Text>}
                        <div style={{ marginTop: 8 }}><CopyField value={es.regex} label="Paste into a vendor's search box to highlight matching items" /></div>
                      </Paper>
                    ) : <Text size="sm" c="dimmed">No suggestion for this slot.</Text>}
                    {es && es.notes.filter((n) => !/^Empty slot/.test(n)).length > 0 && <List size="xs" c="dimmed">{es.notes.filter((n) => !/^Empty slot/.test(n)).map((n, i) => <List.Item key={i}>{n}</List.Item>)}</List>}
                  </Stack>
                </SimpleGrid>
                {planIt && (soon ? (
                  <Paper p="sm" mt="md" withBorder style={{ borderColor: 'var(--mantine-color-gold-7)' }}>
                    <Group justify="space-between" mb={6}><Text fw={600} size="sm">The build's {(NICE[slot] || slot).toLowerCase()} — you can wear it{planIt.req.level > level ? ` at level ${planIt.req.level}` : ' now'}</Text>{planD && <ImpactBadge d={planD} />}</Group>
                    <ItemView it={planIt} note={a.plan?.notes[slot]} />
                  </Paper>
                ) : (
                  <Text size="xs" c="dimmed" mt="md">
                    Build's endgame {(NICE[slot] || slot).toLowerCase()} needs level {planIt.req.level} — for now, the build wants: {wants(planIt).join(', ') || '—'}.
                    {a.plan?.notes[slot] ? ` Guide: “${a.plan.notes[slot]}”` : ''}
                  </Text>
                ))}
              </Accordion.Panel>
            </Accordion.Item>
          );
        })}
      </Accordion>
    </Stack>
  );
}
