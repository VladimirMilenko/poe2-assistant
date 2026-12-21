import type { Analysis, CompareResult } from './types';

export interface ServerStatus {
  ai: boolean; model?: string; offline?: boolean;
  data?: { source: string; built: string } | null;
  pob?: { installed: boolean; running: boolean; bootMs: number | null; version: string | null; lastError: string | null };
}

export async function api<T>(path: string, body?: unknown): Promise<T> {
  const r = await fetch(path, body === undefined ? {} : { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
  const j = await r.json().catch(() => ({ error: 'Bad response from server' }));
  if (!r.ok) throw Object.assign(new Error((j as { error?: string }).error || `HTTP ${r.status}`), { status: r.status });
  return j as T;
}

export const isLink = (s: string) => /^https?:\/\//i.test(s.trim());
export async function resolveCode(input: string): Promise<string> {
  const t = input.trim();
  if (!isLink(t)) return t;
  return (await api<{ code: string }>('/api/fetch-build?url=' + encodeURIComponent(t))).code;
}

export interface AnalyzeInput { plan?: string; character?: string; gear?: Record<string, string>; level?: number; act?: string; levelOverride?: boolean; combat?: { mode: string; overrides: Record<string, boolean> } }
export const analyze = (p: AnalyzeInput) => api<Analysis>('/api/assistant/analyze', p);
export const compareItem = (key: string, raw: string, slot?: string) => api<CompareResult>('/api/assistant/compare', { key, raw, slot });

export interface AiCoach {
  headline: string;
  priorities: { area: string; urgency: 'now' | 'soon' | 'later'; action: string; why: string }[];
  where_you_diverge: string[]; warnings: string[];
}
export interface AiItemVerdict {
  verdict: 'equip_now' | 'equip_when_requirements_met' | 'keep_for_later' | 'sidegrade' | 'skip';
  confidence: string; summary: string; pros: string[]; cons: string[];
}
