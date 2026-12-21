import { useMemo } from 'react';
import { Alert, Badge, Card, Group, Stack, Table, Text, Title, Tooltip } from '@mantine/core';
import { delta } from '../lib/assess';
import { phrases } from '../lib/plain';
import type { Analysis } from '../lib/types';
import { ImpactBadge } from './common';
import { TreeView } from './TreeView';

export function PassivesTab({ a }: { a: Analysis }) {
  const dv = a.divergence;
  const rows = useMemo(() => {
    if (!dv) return [];
    return dv.missingNodes.filter((n) => n.pathStats && n.pathLen).map((n) => ({ n, d: delta(n.pathStats!, dv.base) })).filter((x) => x.d.value > 0.003)
      .sort((x, y) => y.d.value / y.n.pathLen! - x.d.value / x.n.pathLen!);
  }, [dv]);
  const c = a.you!.details.counts;

  if (!dv) return (
    <Stack gap="md">
      <TreeView a={a} />
      <Alert color="gray" title="No target build">Load a target build in Setup to also see the build's path and how far you are from it.</Alert>
    </Stack>
  );
  return (
    <Stack gap="md">
      <TreeView a={a} />
      <div>
        <Title order={4}>Where to spend your next points</Title>
        <Text size="sm" c="dimmed">Notables from your target build, ranked by value per point — including the points needed to reach them from your current tree. Hover a name for what it does.</Text>
      </div>
      <Card withBorder padding={0}>
        <Table highlightOnHover verticalSpacing="xs">
          <Table.Thead><Table.Tr><Table.Th>Notable</Table.Th><Table.Th>Points</Table.Th><Table.Th>Gives you</Table.Th><Table.Th /></Table.Tr></Table.Thead>
          <Table.Tbody>
            {rows.slice(0, 10).map(({ n, d }, i) => {
              const p = phrases(d, { withRes: false });
              return (
                <Table.Tr key={String(n.id)}>
                  <Table.Td><Tooltip multiline w={320} label={n.stats.join('\n') || n.name}><Text size="sm" fw={i < 3 ? 650 : 400} style={{ cursor: 'help' }}>{i < 3 && <Badge size="xs" mr={6}>#{i + 1}</Badge>}{n.name}{n.ascendancy && <Badge size="xs" ml={6} variant="outline">ascendancy</Badge>}</Text></Tooltip></Table.Td>
                  <Table.Td><Text size="sm">{n.pathLen}</Text></Table.Td>
                  <Table.Td><Text size="sm" c="dimmed">{[...p.good, ...p.bad].join(', ') || 'utility / conditional'}</Text></Table.Td>
                  <Table.Td><ImpactBadge d={d} /></Table.Td>
                </Table.Tr>
              );
            })}
          </Table.Tbody>
        </Table>
      </Card>
      <Group gap="xs">
        <Badge variant="outline" color="gray">You: {a.you!.details.nodeIds.length} points</Badge>
        <Badge variant="outline" color="gray">{c.notable} notables · {c.ascendancy} ascendancy</Badge>
        <Badge variant="outline" color="teal">{dv.sharedNodes} on the build's path</Badge>
        {dv.offPlanSmall + dv.offPlanNodes.length > 0 && <Badge variant="outline" color="orange">{dv.offPlanSmall + dv.offPlanNodes.length} off the path</Badge>}
      </Group>
    </Stack>
  );
}
