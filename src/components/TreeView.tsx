// Passive tree drawn from Path of Building's tree data, with your allocation, the build's path and the next wins.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Button, Card, Group, Loader, Paper, ScrollArea, Stack, Text, UnstyledButton } from '@mantine/core';
import { delta, refundPlan, type Delta } from '../lib/assess';
import { phrases } from '../lib/plain';
import { api } from '../lib/api';
import type { Analysis, TreeLayout } from '../lib/types';

let treeCache: TreeLayout | null = null;
const C = {
  edge: '#2c2620', edgeYou: '#c8a464', edgePlan: '#3d5a80', edgeWin: '#b794f4', edgeNear: '#38b2ac',
  node: '#3a332b', nodeStroke: '#5a5045', you: '#e0b860', offPlan: '#e07a3c', refund: '#e5534b', plan: '#4f7cac', win: '#b794f4', near: '#4fd1c5',
};

export interface Win { id: number; name: string; pathLen: number; pathIds: number[]; d: Delta; perPoint: number; source: 'build' | 'nearby'; stats: string[] }

export function useWins(a: Analysis): Win[] {
  return useMemo(() => {
    const wins = new Map<number, Win>();
    const dv = a.divergence;
    for (const n of dv?.missingNodes || []) {
      if (!n.pathStats || !n.pathLen || !n.pathIds || n.ascendancy) continue;
      const d = delta(n.pathStats, dv!.base);
      if (d.value > 0.003) wins.set(Number(n.id), { id: Number(n.id), name: n.name, pathLen: n.pathLen, pathIds: n.pathIds.map(Number), d, perPoint: d.value / n.pathLen, source: 'build', stats: n.stats });
    }
    const planIds = new Set((a.plan?.details.nodeIds || []).map(Number));
    // with a target build, only its notables are suggested; nearby notables are used only when there is no build
    for (const n of a.plan ? [] : a.nearby?.notables || []) {
      if (wins.has(n.id)) continue;
      const d = delta(n.pathStats, a.nearby!.base);
      if (d.value > 0.003) wins.set(n.id, { id: n.id, name: n.name, pathLen: n.pathLen, pathIds: n.pathIds, d, perPoint: d.value / n.pathLen, source: planIds.has(n.id) ? 'build' : 'nearby', stats: n.stats });
    }
    return [...wins.values()].sort((x, y) => y.perPoint - x.perPoint).slice(0, 8);
  }, [a]);
}

type View = { x: number; y: number; k: number };

export function TreeView({ a }: { a: Analysis }) {
  const [tree, setTree] = useState<TreeLayout | null>(treeCache);
  const [err, setErr] = useState<string | null>(null);
  const [hover, setHover] = useState<{ id: number; px: number; py: number } | null>(null);
  const [view, setView] = useState<View | null>(null);
  const svgRef = useRef<SVGSVGElement>(null);
  const drag = useRef<{ x: number; y: number; vx: number; vy: number } | null>(null);
  const wins = useWins(a);
  const rp = useMemo(() => refundPlan(a), [a]);
  const refundIds = useMemo(() => new Set(rp.branches.flatMap((b) => b.ids)), [rp]);
  const ascendancy = a.you!.state.ascendancy;

  useEffect(() => { if (!tree) api<TreeLayout>('/api/pob/tree').then((t) => { treeCache = t; setTree(t); }).catch((e) => setErr(e.message)); }, [tree]);

  const sets = useMemo(() => {
    const you = new Set(a.you!.details.nodeIds.map(Number));
    const plan = new Set((a.plan?.details.nodeIds || []).map(Number));
    const winPath = new Map<number, Win>(); // node id → the win whose path it belongs to
    const winRank = new Map<number, number>();
    wins.forEach((w, i) => { winRank.set(w.id, i + 1); for (const id of w.pathIds) if (!winPath.has(id)) winPath.set(id, w); });
    return { you, plan, winPath, winRank };
  }, [a, wins]);

  const data = useMemo(() => {
    if (!tree) return null;
    const show = (n: TreeLayout['nodes'][number]) => n.t !== 'A' && (!n.a || n.a === ascendancy) && n.t !== 'M';
    const nodes = tree.nodes.filter(show);
    const byId = new Map(nodes.map((n) => [n.id, n]));
    const edges = tree.edges.filter(([p, q]) => byId.has(p) && byId.has(q));
    // scale: node size relative to typical edge length
    const lens = edges.slice(0, 400).map(([p, q]) => Math.hypot(byId.get(p)!.x - byId.get(q)!.x, byId.get(p)!.y - byId.get(q)!.y)).sort((x, y) => x - y);
    const unit = lens[Math.floor(lens.length / 2)] || 100;
    const xs = nodes.map((n) => n.x), ys = nodes.map((n) => n.y);
    return { nodes, byId, edges, unit, bounds: { x0: Math.min(...xs), x1: Math.max(...xs), y0: Math.min(...ys), y1: Math.max(...ys) } };
  }, [tree, ascendancy]);

  const fit = useCallback((ids: number[] | null) => {
    if (!data || !svgRef.current) return;
    const pts = ids ? ids.map((id) => data.byId.get(id)).filter(Boolean) as { x: number; y: number }[] : null;
    const b = pts && pts.length ? { x0: Math.min(...pts.map((p) => p.x)), x1: Math.max(...pts.map((p) => p.x)), y0: Math.min(...pts.map((p) => p.y)), y1: Math.max(...pts.map((p) => p.y)) } : data.bounds;
    const pad = data.unit * 3;
    const w = svgRef.current.clientWidth, h = svgRef.current.clientHeight;
    const k = Math.min(w / (b.x1 - b.x0 + pad * 2), h / (b.y1 - b.y0 + pad * 2));
    setView({ k, x: w / 2 - ((b.x0 + b.x1) / 2) * k, y: h / 2 - ((b.y0 + b.y1) / 2) * k });
  }, [data]);
  // start zoomed on your tree + the next wins
  useEffect(() => { if (data && !view) fit([...sets.you, ...wins.flatMap((w) => w.pathIds)]); }, [data, view, fit, sets, wins]);

  const onWheel = (e: React.WheelEvent) => {
    if (!view || !svgRef.current) return;
    const r = svgRef.current.getBoundingClientRect(), mx = e.clientX - r.left, my = e.clientY - r.top;
    const f = Math.exp(-e.deltaY * 0.0015), k = Math.min(Math.max(view.k * f, 0.005), 2);
    setView({ k, x: mx - ((mx - view.x) * k) / view.k, y: my - ((my - view.y) * k) / view.k });
  };
  // keep the page from scrolling while zooming the tree
  useEffect(() => {
    const el = svgRef.current; if (!el) return;
    const stop = (e: WheelEvent) => e.preventDefault();
    el.addEventListener('wheel', stop, { passive: false });
    return () => el.removeEventListener('wheel', stop);
  }, [data]);

  if (err) return <Text c="red" size="sm">Couldn't load the tree: {err}</Text>;
  if (!data) return <Group gap="xs"><Loader size="xs" /><Text size="sm">Loading the passive tree…</Text></Group>;

  const { you, plan, winPath, winRank } = sets;
  const r = data.unit * 0.16;
  const nodeStyle = (id: number, t: string) => {
    const w = winPath.get(id);
    const allocated = you.has(id);
    const fill = allocated ? (refundIds.has(id) ? C.refund : plan.size && !plan.has(id) ? C.offPlan : C.you) : w ? (w.source === 'build' ? C.win : C.near) : C.node;
    const stroke = allocated ? fill : plan.has(id) ? C.plan : C.nodeStroke;
    const size = t === 'K' ? r * 2.4 : t === 'N' ? r * 1.7 : t === 'C' ? r * 2.2 : t === 'S' ? r * 1.5 : r;
    return { fill, stroke, size, dim: !allocated && !w && !plan.has(id) };
  };
  const edgeColor = (p: number, q: number) => {
    if (you.has(p) && you.has(q)) return C.edgeYou;
    const wp = winPath.get(p) || winPath.get(q);
    if (wp && (winPath.has(p) || you.has(p)) && (winPath.has(q) || you.has(q))) return wp.source === 'build' ? C.edgeWin : C.edgeNear;
    if (plan.has(p) && plan.has(q)) return C.edgePlan;
    return C.edge;
  };
  const hovered = hover ? data.byId.get(hover.id) : null;
  const hoverWin = hover ? wins.find((w) => w.id === hover.id) : null;

  return (
    <Group align="stretch" gap="md" wrap="wrap">
      <Paper withBorder style={{ flex: '1 1 520px', minWidth: 0, position: 'relative', overflow: 'hidden', background: '#0c0a08' }}>
        <svg ref={svgRef} width="100%" height={560} style={{ display: 'block', cursor: drag.current ? 'grabbing' : 'grab', touchAction: 'none' }}
          onWheel={onWheel}
          onPointerDown={(e) => { if (!view) return; (e.currentTarget as SVGSVGElement).setPointerCapture(e.pointerId); drag.current = { x: e.clientX, y: e.clientY, vx: view.x, vy: view.y }; }}
          onPointerMove={(e) => { if (drag.current && view) setView({ ...view, x: drag.current.vx + e.clientX - drag.current.x, y: drag.current.vy + e.clientY - drag.current.y }); }}
          onPointerUp={() => { drag.current = null; }} onPointerLeave={() => setHover(null)}>
          {view && (
            <g transform={`translate(${view.x},${view.y}) scale(${view.k})`}>
              {data.edges.map(([p, q]) => {
                const A = data.byId.get(p)!, B = data.byId.get(q)!, col = edgeColor(p, q);
                return <line key={p + '-' + q} x1={A.x} y1={A.y} x2={B.x} y2={B.y} stroke={col} strokeWidth={col === C.edge ? r * 0.35 : r * 0.7} strokeOpacity={col === C.edge ? 0.7 : 1} />;
              })}
              {data.nodes.map((n) => {
                const s = nodeStyle(n.id, n.t);
                return (
                  <circle key={n.id} cx={n.x} cy={n.y} r={s.size} fill={s.fill} stroke={s.stroke} strokeWidth={r * 0.35} opacity={s.dim ? 0.55 : 1}
                    onPointerEnter={(e) => { const rect = svgRef.current!.getBoundingClientRect(); setHover({ id: n.id, px: e.clientX - rect.left, py: e.clientY - rect.top }); }}
                    onPointerLeave={() => setHover(null)} />
                );
              })}
              {wins.map((w) => {
                const n = data.byId.get(w.id); if (!n) return null;
                return (
                  <g key={'w' + w.id} pointerEvents="none">
                    <circle cx={n.x} cy={n.y} r={r * 3.4} fill="none" stroke={w.source === 'build' ? C.win : C.near} strokeWidth={r * 0.5} />
                    <text x={n.x} y={n.y - r * 4.2} textAnchor="middle" fontSize={r * 3.2} fontWeight={700} fill={w.source === 'build' ? C.win : C.near} stroke="#0c0a08" strokeWidth={r * 0.6} paintOrder="stroke">{winRank.get(w.id)}</text>
                  </g>
                );
              })}
            </g>
          )}
        </svg>
        {hovered && hover && (
          <Paper p="xs" withBorder shadow="md" style={{ position: 'absolute', left: Math.min(hover.px + 14, (svgRef.current?.clientWidth || 600) - 280), top: Math.min(hover.py + 14, 560 - 140), width: 270, pointerEvents: 'none', background: 'rgba(18,15,12,0.96)' }}>
            <Text size="sm" fw={650}>{hovered.name}{you.has(hovered.id) ? ' · allocated' : plan.has(hovered.id) ? ' · in the build' : ''}</Text>
            {hovered.sd.slice(0, 6).map((l, i) => <Text key={i} size="xs" c="dimmed">{l}</Text>)}
            {hoverWin && <Text size="xs" mt={4} c="violet.3">{hoverWin.pathLen} points from your tree · {[...phrases(hoverWin.d, { withRes: false }).good].join(', ') || 'utility'}</Text>}
          </Paper>
        )}
        <Group gap={6} style={{ position: 'absolute', top: 8, right: 8 }}>
          <Button size="compact-xs" variant="default" onClick={() => fit([...you, ...wins.flatMap((w) => w.pathIds)])}>My tree</Button>
          <Button size="compact-xs" variant="default" onClick={() => fit(null)}>Whole tree</Button>
        </Group>
        <Group gap="md" p="xs" style={{ position: 'absolute', bottom: 0, left: 0, right: 0, background: 'rgba(12,10,8,0.8)' }}>
          <Legend color={C.you} label="your passives" />
          {refundIds.size > 0 && <Legend color={C.refund} label="refund (off-build)" />}
          {rp.connectors.length > 0 && <Legend color={C.offPlan} label="off-build, but connects" />}
          {plan.size > 0 && <Legend color={C.plan} label="build's path" ring />}
          {plan.size > 0 && <Legend color={C.win} label="next wins" />}
          {plan.size === 0 && <Legend color={C.near} label="nearby wins" />}
          <Text size="xs" c="dimmed" ml="auto">scroll to zoom · drag to move</Text>
        </Group>
      </Paper>

      <Card withBorder style={{ flex: '0 1 300px', minWidth: 260 }} padding="sm">
        <Text fw={650} size="sm" mb={2}>Next wins</Text>
        <Text size="xs" c="dimmed" mb="xs">Best value per point from where your tree is now, measured by Path of Building (whole path counted).</Text>
        <ScrollArea.Autosize mah={480}>
          <Stack gap={6}>
            {wins.length === 0 && <Text size="sm" c="dimmed">Nothing measurable nearby right now.</Text>}
            {wins.map((w, i) => (
              <UnstyledButton key={w.id} onClick={() => fit([...w.pathIds, w.id])}>
                <Paper p="xs" withBorder className="clickable">
                  <Group justify="space-between" wrap="nowrap" gap={6}>
                    <Text size="sm" fw={600}><Text span c={w.source === 'build' ? 'violet.4' : 'teal.4'}>{i + 1}.</Text> {w.name}</Text>
                  </Group>
                  <Text size="xs" c="dimmed">{w.pathLen} point{w.pathLen > 1 ? 's' : ''} · {[...phrases(w.d, { withRes: false }).good, ...phrases(w.d, { withRes: false }).bad].join(', ') || 'utility'}</Text>
                </Paper>
              </UnstyledButton>
            ))}
          </Stack>
          {(rp.branches.length > 0 || rp.connectors.length > 0) && <>
            <Text fw={650} size="sm" mt="md" mb={2}>Refund (not in the build)</Text>
            <Text size="xs" c="dimmed" mb="xs">Least useful first. A branch includes the passives that only hang off it.</Text>
            <Stack gap={6}>
              {rp.branches.map((b) => {
                const ph = phrases(b.loss, { withRes: false });
                return (
                  <UnstyledButton key={'r' + b.id} onClick={() => fit(b.ids)}>
                    <Paper p="xs" withBorder className="clickable" style={{ borderColor: 'rgba(229,83,75,0.5)' }}>
                      <Text size="sm" fw={600}>{b.name}{b.points > 1 ? <Text span size="xs" c="dimmed"> + {b.points - 1} more</Text> : null}</Text>
                      <Text size="xs" c="dimmed">{b.points} point{b.points > 1 ? 's' : ''} back · {b.loss.value < 0.01 ? 'you lose almost nothing' : 'you lose ' + ph.good.map((x) => x.replace('+', '')).join(', ')}</Text>
                    </Paper>
                  </UnstyledButton>
                );
              })}
              {rp.connectors.map((c) => (
                <UnstyledButton key={'c' + c.id} onClick={() => fit([c.id])}>
                  <Paper p="xs" withBorder className="clickable"><Text size="sm">{c.name}</Text><Text size="xs" c="dimmed">keep for now — connects to {c.keeps.join(', ')}</Text></Paper>
                </UnstyledButton>
              ))}
            </Stack>
          </>}
        </ScrollArea.Autosize>
      </Card>
    </Group>
  );
}

function Legend({ color, label, ring }: { color: string; label: string; ring?: boolean }) {
  return <Group gap={4}><span style={{ width: 10, height: 10, borderRadius: 10, background: ring ? 'transparent' : color, border: `2px solid ${color}`, display: 'inline-block' }} /><Text size="xs">{label}</Text></Group>;
}
