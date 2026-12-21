import { useMemo, useState } from 'react';
import { Accordion, Alert, Anchor, Badge, Button, Card, Group, Paper, Progress, SimpleGrid, Stack, Text, ThemeIcon, Title, Tooltip } from '@mantine/core';
import { IconAlertTriangle, IconArrowRight, IconCheck, IconClipboardCheck, IconSparkles } from '@tabler/icons-react';
import { buildAdvice, slotValues, type Advice } from '../lib/assess';
import { gearRating, GLOSSARY, healthChecks, planProgress, type Tab } from '../lib/plain';
import { api, type AiCoach } from '../lib/api';
import { analysisContext } from '../lib/context';
import type { Analysis } from '../lib/types';
import { ImpactBadge } from './common';

const TAB_LABEL: Record<string, string> = { gear: 'Gear', skills: 'Skills', passives: 'Passive tree', stats: 'Stats', setup: 'Setup' };

function AdviceCard({ x, go, big }: { x: Advice; go: (t: Tab) => void; big?: boolean }) {
  return (
    <Paper p={big ? 'md' : 'sm'} withBorder radius="md" bg={big ? 'dark.6' : undefined}>
      <Group justify="space-between" align="flex-start" wrap="nowrap" gap="sm">
        <Text fw={650} size={big ? 'md' : 'sm'}>{x.title}</Text>
        <ImpactBadge d={x.impact} note={x.impactNote} />
      </Group>
      {x.why && <Text size="sm" c="dimmed" mt={4}>{x.why}</Text>}
      {x.how && <Text size="sm" mt={4}><Text span fw={600} c="gold.4">How: </Text>{x.how}</Text>}
      {x.detail && <Text size="xs" c="dimmed" mt={4}>{x.detail}</Text>}
      <Anchor size="xs" mt={6} component="button" onClick={() => go(x.tab)}>Details in {TAB_LABEL[x.tab]} <IconArrowRight size={12} style={{ verticalAlign: -2 }} /></Anchor>
    </Paper>
  );
}

export function Home({ a, aiOn, go, watching }: { a: Analysis; aiOn: boolean; go: (t: Tab) => void; watching: boolean }) {
  const advice = useMemo(() => buildAdvice(a), [a]);
  const health = useMemo(() => healthChecks(a), [a]);
  const ratings = useMemo(() => slotValues(a).filter((v) => a.you!.details.items[v.slot] || v.realistic).map((v) => gearRating(v.upgrade ? v.upgrade.value : null, !!a.you!.details.items[v.slot])), [a]);
  const prog = planProgress(a, ratings);
  const you = a.you!.state;
  const [coach, setCoach] = useState<AiCoach | null>(null);
  const [coachBusy, setCoachBusy] = useState(false);
  const [coachErr, setCoachErr] = useState<string | null>(null);
  const askCoach = async () => {
    setCoachBusy(true); setCoachErr(null);
    try { setCoach((await api<{ data: AiCoach }>('/api/ai/coach', { context: analysisContext(a) })).data); }
    catch (e) { setCoachErr((e as Error).message); } finally { setCoachBusy(false); }
  };
  const top = advice.slice(0, 3), rest = advice.slice(3);

  return (
    <Stack gap="lg">
      <Card withBorder padding="lg">
        <Group justify="space-between" align="flex-start">
          <div>
            <Title order={3}>{you.ascendancy || you.className}, level {you.level}</Title>
            <Text c="dimmed" size="sm">Main skill: {you.mainSkill || 'unknown'}{a.plan ? ` · following “${a.plan.name}”` : ' · no target build (add one in Setup for build tips)'}</Text>
          </div>
          {!watching && <Button variant="light" leftSection={<IconClipboardCheck size={16} />} onClick={() => go('item')}>Check items while playing</Button>}
        </Group>
      </Card>

      <div>
        <Title order={5} mb="xs">Health check</Title>
        <SimpleGrid cols={{ base: 1, xs: 2, md: 5 }} spacing="sm">
          {health.map((h) => (
            <Tooltip key={h.key} label={GLOSSARY[h.key === 'res' ? 'resistance' : h.key === 'attr' ? 'attributes' : h.key] || h.text} multiline w={260}>
              <Paper p="sm" withBorder className="clickable" onClick={() => go(h.tab)}>
                <Group gap={8} wrap="nowrap" align="flex-start">
                  <ThemeIcon size="sm" radius="xl" color={h.ok ? 'teal' : 'orange'} variant="light">{h.ok ? <IconCheck size={14} /> : <IconAlertTriangle size={14} />}</ThemeIcon>
                  <div><Text size="sm" fw={600}>{h.label}</Text><Text size="xs" c="dimmed">{h.text}</Text></div>
                </Group>
              </Paper>
            </Tooltip>
          ))}
        </SimpleGrid>
      </div>

      <div>
        <Title order={5} mb="xs">Do this next</Title>
        {top.length === 0 ? <Alert color="teal" icon={<IconCheck />}>Nothing important to fix right now. Keep playing — check items as you find them.</Alert> :
          <Stack gap="sm">{top.map((x) => <AdviceCard key={x.id} x={x} go={go} big />)}</Stack>}
        {rest.length > 0 && (
          <Accordion variant="contained" mt="sm">
            <Accordion.Item value="more">
              <Accordion.Control>More suggestions ({rest.length})</Accordion.Control>
              <Accordion.Panel><Stack gap="xs">{rest.map((x) => <AdviceCard key={x.id} x={x} go={go} />)}</Stack></Accordion.Panel>
            </Accordion.Item>
          </Accordion>
        )}
      </div>

      <SimpleGrid cols={{ base: 1, md: a.plan ? 2 : 1 }} spacing="lg">
        {a.plan && (
          <Card withBorder>
            <Title order={5} mb="sm">Following the build</Title>
            <Stack gap="sm">
              {prog.passives && <div>
                <Group justify="space-between"><Text size="sm">Passive points on the build's path</Text><Text size="sm" c="dimmed">{prog.passives.shared} of your {a.you!.details.nodeIds.length}</Text></Group>
                <Progress value={(prog.passives.shared / Math.max(1, a.you!.details.nodeIds.length)) * 100} />
              </div>}
              {prog.supports && <div>
                <Group justify="space-between"><Text size="sm">{prog.supports.skill} supports like the build</Text><Text size="sm" c="dimmed">{prog.supports.have} of {prog.supports.plan}</Text></Group>
                <Progress value={(prog.supports.have / prog.supports.plan) * 100} />
              </div>}
              <div>
                <Group justify="space-between"><Text size="sm">Gear slots in good shape for level {you.level}</Text><Text size="sm" c="dimmed">{prog.slots - prog.weakSlots} of {prog.slots}</Text></Group>
                <Progress value={((prog.slots - prog.weakSlots) / Math.max(1, prog.slots)) * 100} />
              </div>
            </Stack>
          </Card>
        )}
        <Card withBorder>
          <Group justify="space-between" mb="xs">
            <Title order={5}><IconSparkles size={16} style={{ verticalAlign: -2 }} /> AI coach</Title>
            {aiOn ? <Button size="xs" variant="light" loading={coachBusy} onClick={askCoach}>{coach ? 'Ask again' : 'Coach me'}</Button> : <Badge variant="outline" color="gray">off — add a key in Setup</Badge>}
          </Group>
          {!coach && !coachErr && <Text size="sm" c="dimmed">Explains, in plain words, what to focus on next — based on everything above.</Text>}
          {coachErr && <Text size="sm" c="red">{coachErr}</Text>}
          {coach && <Stack gap={6}>
            <Text fw={600}>{coach.headline}</Text>
            {coach.priorities.map((p, i) => <Text key={i} size="sm"><Badge size="xs" mr={6} color={p.urgency === 'now' ? 'red' : p.urgency === 'soon' ? 'orange' : 'gray'}>{p.urgency}</Badge>{p.action} <Text span c="dimmed">— {p.why}</Text></Text>)}
          </Stack>}
        </Card>
      </SimpleGrid>
    </Stack>
  );
}
