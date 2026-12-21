import { Alert, Badge, Card, Group, Paper, Stack, Text, Title } from '@mantine/core';
import { IconAlertTriangle } from '@tabler/icons-react';
import { delta } from '../lib/assess';
import type { Analysis, Group as SkillGroup } from '../lib/types';
import { ImpactBadge } from './common';

function GemChip({ name, level, max, support }: { name: string; level: number; max?: number; support: boolean }) {
  const low = !support && max && max > level;
  return (
    <Badge tt="none" size="lg" variant={support ? 'outline' : 'light'} color={low ? 'orange' : support ? 'blue' : 'teal'} title={low ? `Can be level ${max} at your level` : ''}>
      {name} {support ? '' : level}{low ? ` → ${max}` : ''}
    </Badge>
  );
}

export function SkillsTab({ a }: { a: Analysis }) {
  const dv = a.divergence;
  const s = a.you!.state.stats;
  const groups: SkillGroup[] = a.you!.details.groups.filter((g) => g.gems.some((x) => x.name));
  const lvl = a.gemLevelImpact && !a.gemLevelImpact.error ? delta(a.gemLevelImpact.after, a.gemLevelImpact.before) : undefined;
  const sup = dv?.supportImpact && !dv.supportImpact.error ? delta(dv.supportImpact.after, dv.supportImpact.before) : undefined;
  const cmp = (name: string) => dv?.skills.find((x) => x.skill === name);

  return (
    <Stack gap="md">
      <div>
        <Title order={4}>Your skills</Title>
        <Text size="sm" c="dimmed">Orange gems can be levelled up right now. Blue outlines are support gems.</Text>
      </div>
      {s.SpiritUnreserved != null && s.SpiritUnreserved < 0 && (
        <Alert color="orange" icon={<IconAlertTriangle />} title="Not enough spirit">
          Your persistent skills need {Math.round(-s.SpiritUnreserved)} more spirit than you have, so at least one isn't running. Drop one, or find +Spirit gear.
        </Alert>
      )}
      {(lvl || sup) && <Group grow align="stretch">
        {lvl && <Paper withBorder p="sm"><Group justify="space-between"><Text size="sm" fw={600}>Level up your main skill's gems</Text><ImpactBadge d={lvl} /></Group><Text size="xs" c="dimmed">Use Uncut Skill Gems of a higher level.</Text></Paper>}
        {sup && sup.value > 0.005 && dv?.supportPlan && dv.supportPlan.add.length > 0 && <Paper withBorder p="sm"><Group justify="space-between"><Text size="sm" fw={600}>Best supports for your {dv.supportPlan.slots} sockets on {dv.supportPlan.skill}</Text><ImpactBadge d={sup} /></Group><Text size="xs" c="dimmed">{dv.supportPlan.recommended.join(' + ')}</Text></Paper>}
      </Group>}

      <Stack gap="sm">
        {groups.map((g) => {
          const active = g.gems.find((x) => !x.support && x.name);
          const c = active ? cmp(active.name) : undefined;
          return (
            <Card key={g.index} withBorder padding="sm" style={g.main ? { borderColor: 'var(--mantine-color-gold-7)' } : undefined}>
              <Group gap={6} mb={c || g.main || g.fromItem ? 6 : 0}>
                {g.main && <Badge color="gold">Main skill</Badge>}
                {c?.slots != null && <Badge variant="outline" color={c.used >= c.slots ? 'gray' : 'teal'}>{c.used} of {c.slots} support sockets used{c.socketsKnown ? '' : ' (estimated)'}</Badge>}
                {g.fromItem && <Badge color="gray" variant="outline">from an item</Badge>}
                {dv && active && !c && !g.fromItem && <Badge color="gray" variant="light">not in the build</Badge>}
              </Group>
              <Group gap={6}>{g.gems.filter((x) => x.name).map((x, i) => <GemChip key={i} name={x.name} level={x.level} max={x.maxLevel} support={x.support} />)}</Group>
              {g.main && dv?.supportPlan && c && dv.supportPlan.skill === c.skill && (
                dv.supportPlan.add.length > 0 ? (
                  <Text size="sm" mt={6}>
                    <Text span c="gold.4" fw={600}>Best for your {dv.supportPlan.slots} sockets: </Text>
                    {dv.supportPlan.add.map((x, i) => (dv.supportPlan!.remove[i] ? `${dv.supportPlan!.remove[i]} → ${x}` : `add ${x}`)).join(' · ')}
                  </Text>
                ) : <Text size="sm" c="teal" mt={6}>Your supports are already the best fit for your {dv.supportPlan.slots} sockets at this level.</Text>
              )}
              {c && !(g.main && dv?.supportPlan?.skill === c.skill) && (c.missingSupports.length > 0 || c.tierUpgrades.length > 0) && (
                <Text size="sm" mt={6}>
                  <Text span c="gold.4" fw={600}>Build uses (available now): </Text>
                  {[...c.tierUpgrades.map((t) => `${t.from} → ${t.to}`), ...c.missingSupports].join(' · ')}
                  {c.slots != null && c.used >= c.slots && <Text span c="dimmed"> — sockets full, swap if you want one</Text>}
                  {c.extraSupports.length > 0 && <Text span c="dimmed"> · not in build: {c.extraSupports.join(', ')}</Text>}
                </Text>
              )}
              {c && c.laterSupports.length > 0 && <Text size="xs" c="dimmed" mt={4}>Unlocks later: {c.laterSupports.map((x) => `${x.name} (level ${x.level})`).join(', ')}</Text>}
              {c && !c.missingSupports.length && !c.tierUpgrades.length && !c.laterSupports.length && !(g.main && dv?.supportPlan?.add.length) && <Text size="sm" c="teal" mt={6}>Matches the build.</Text>}
            </Card>
          );
        })}
      </Stack>

      {dv && dv.skills.some((x) => !x.have) && (
        <Card withBorder padding="sm">
          <Text fw={600} size="sm">Skills the build uses that you don't have yet</Text>
          <Text size="sm" c="dimmed">Add them when you find the gems and have spirit/sockets for them — some are meant for later.</Text>
          <Group gap={6} mt={6}>{dv.skills.filter((x) => !x.have).map((x) => <Badge key={x.skill} tt="none" variant="outline" color="gray">{x.skill}</Badge>)}</Group>
        </Card>
      )}
    </Stack>
  );
}
