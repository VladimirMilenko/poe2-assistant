import { ActionIcon, Badge, Code, CopyButton, Group, Paper, Stack, Text, Tooltip } from '@mantine/core';
import { IconCheck, IconCopy } from '@tabler/icons-react';
import type { Delta } from '../lib/assess';
import { impactColor, impactLevel, phrases } from '../lib/plain';
import type { ItemSummary } from '../lib/types';

/** "Big" badge; hover shows the exact numbers. */
export function ImpactBadge({ d, note, prefix }: { d?: Delta; note?: string; prefix?: string }) {
  if (!d) return null;
  const lvl = impactLevel(d.value);
  const { good, bad } = phrases(d);
  return (
    <Tooltip multiline w={260} label={<>{[...good, ...bad].join(', ') || 'no real change'}{note ? ` (${note})` : ''}<br /><Text span size="xs" c="dimmed">Calculated by Path of Building</Text></>}>
      <Badge color={impactColor[lvl]} variant="light" style={{ cursor: 'help', flexShrink: 0 }}>{prefix ? `${prefix} ${lvl.toLowerCase()}` : `${lvl} impact`}</Badge>
    </Tooltip>
  );
}

/** Green/red short phrases, e.g. "+12% damage · −25% cold resistance". */
export function DeltaLine({ d, size = 'sm' }: { d: Delta; size?: string }) {
  const { good, bad } = phrases(d);
  if (!good.length && !bad.length) return <Text size={size} c="dimmed">No real change</Text>;
  return (
    <Group gap={6}>
      {good.map((g) => <Badge key={g} color="teal" variant="light" size="md" tt="none">{g}</Badge>)}
      {bad.map((b) => <Badge key={b} color="red" variant="light" size="md" tt="none">{b}</Badge>)}
    </Group>
  );
}

export function ItemView({ it, title, note, dim }: { it?: ItemSummary | null; title?: string; note?: string; dim?: boolean }) {
  return (
    <Paper p="sm" withBorder bg="dark.7" style={{ opacity: dim ? 0.75 : 1 }}>
      {title && <Text size="xs" tt="uppercase" c="dimmed" fw={600} mb={4}>{title}</Text>}
      {!it ? <Text size="sm" c="dimmed" fs="italic">Nothing here</Text> : (
        <Stack gap={2}>
          <Text fw={600} className={'r-' + it.rarity} size="sm">{it.rarity === 'UNIQUE' ? it.title || it.name : it.title && !it.title.startsWith('Plan ') ? it.title : it.baseName}</Text>
          {it.rarity !== 'UNIQUE' && it.title && !it.title.startsWith('Plan ') && <Text size="xs" c="dimmed">{it.baseName}</Text>}
          {it.req?.level ? <Text size="xs" c="dimmed">Needs level {it.req.level}{it.req.str ? `, ${it.req.str} Str` : ''}{it.req.dex ? `, ${it.req.dex} Dex` : ''}{it.req.int ? `, ${it.req.int} Int` : ''}</Text> : null}
          {note && <Text size="xs" c="gold.4" fs="italic">“{note}”</Text>}
          <ul className="mods">{it.lines.map((l, i) => <li key={i} className={l.kind !== 'explicit' ? 'imp' : ''}>{l.text}</li>)}</ul>
        </Stack>
      )}
    </Paper>
  );
}

export function CopyField({ value, label }: { value: string; label?: string }) {
  if (!value) return null;
  return (
    <Stack gap={4}>
      {label && <Text size="xs" c="dimmed">{label}</Text>}
      <Group gap={6} wrap="nowrap">
        <Code style={{ flex: 1, overflowX: 'auto', whiteSpace: 'nowrap' }}>{value}</Code>
        <CopyButton value={value}>{({ copied, copy }) => (
          <Tooltip label={copied ? 'Copied' : 'Copy'}><ActionIcon variant="light" onClick={copy}>{copied ? <IconCheck size={16} /> : <IconCopy size={16} />}</ActionIcon></Tooltip>
        )}</CopyButton>
      </Group>
    </Stack>
  );
}

/** Remove PoB/GGG range syntax for display: "+(40-59) to maximum Life" → "+40–59 to maximum Life". */
export const tidy = (t: string) => t.replace(/\(([\d.]+)-([\d.]+)\)/g, '$1–$2');
