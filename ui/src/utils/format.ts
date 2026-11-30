import type { BoardKind, TokenUsage } from '../types/prism';

export function totalTokens(usage: TokenUsage | null | undefined): number {
  if (!usage) return 0;
  return (
    usage.input_tokens +
    usage.output_tokens +
    usage.cache_creation_input_tokens +
    usage.cache_read_input_tokens
  );
}

/** 1234 -> "1.2k", 1234567 -> "1.23M". */
export function formatTokens(count: number): string {
  if (count >= 1_000_000) return `${(count / 1_000_000).toFixed(2)}M`;
  if (count >= 10_000) return `${Math.round(count / 1000)}k`;
  if (count >= 1000) return `${(count / 1000).toFixed(1)}k`;
  return String(count);
}

/** "Tue 06:50" in the viewer's own time zone for an epoch time. */
export function formatResumeTime(epochSecs: number | null | undefined): string {
  if (!epochSecs) return 'when it is available again';
  const date = new Date(epochSecs * 1000);
  const sameDay = new Date().toDateString() === date.toDateString();
  const time = date.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  return sameDay
    ? time
    : `${date.toLocaleDateString([], { weekday: 'short' })} ${time}`;
}

export function costUsd(usage: TokenUsage | null | undefined): number {
  return (usage?.cost_micro_usd ?? 0) / 1_000_000;
}

export function formatCost(usd: number): string {
  if (usd <= 0) return '$0.00';
  if (usd < 0.01) return `$${usd.toFixed(4)}`;
  return `$${usd.toFixed(2)}`;
}

export function formatUsage(usage: TokenUsage | null | undefined): string {
  if (!usage) return 'not reported';
  const cost = usage.cost_micro_usd > 0 ? ` · ${formatCost(costUsd(usage))}` : '';
  return `${formatTokens(totalTokens(usage))} tokens${usage.estimated ? ' (estimated)' : ''}${cost}`;
}

export function sumUsage(rows: Record<string, TokenUsage> | undefined): TokenUsage {
  const out: TokenUsage = {
    input_tokens: 0,
    output_tokens: 0,
    cache_creation_input_tokens: 0,
    cache_read_input_tokens: 0,
    cost_micro_usd: 0,
    dispatches: 0,
    estimated: false,
    turns: 0,
  };
  for (const usage of Object.values(rows ?? {})) {
    out.input_tokens += usage.input_tokens;
    out.output_tokens += usage.output_tokens;
    out.cache_creation_input_tokens += usage.cache_creation_input_tokens;
    out.cache_read_input_tokens += usage.cache_read_input_tokens;
    out.cost_micro_usd += usage.cost_micro_usd;
    out.dispatches += usage.dispatches;
    out.estimated = out.estimated || usage.estimated;
    out.turns += usage.turns;
  }
  return out;
}

/** The six author groups the Agent Chat filters by. */
export type AuthorGroup = 'planner' | 'implementer' | 'qa' | 'e2e' | 'orchestrator' | 'human';

export const AUTHOR_GROUPS: { id: AuthorGroup; label: string }[] = [
  { id: 'planner', label: 'Planner' },
  { id: 'implementer', label: 'Implementer' },
  { id: 'qa', label: 'QA' },
  { id: 'e2e', label: 'E2E' },
  { id: 'orchestrator', label: 'Orchestrator' },
  { id: 'human', label: 'Human' },
];

export function authorGroup(role: string): AuthorGroup {
  switch (role) {
    case 'planner':
      return 'planner';
    case 'qa':
      return 'qa';
    case 'milestone_e2e':
      return 'e2e';
    case 'orchestrator':
      return 'orchestrator';
    case 'human':
      return 'human';
    default:
      // implement, test_author and any custom state role write code.
      return 'implementer';
  }
}

export function authorLabel(role: string): string {
  if (role === 'human') return 'You';
  if (role === 'test_author') return 'Test author';
  return AUTHOR_GROUPS.find((g) => g.id === authorGroup(role))?.label ?? role;
}

export const BOARD_KINDS: { id: BoardKind; label: string }[] = [
  { id: 'attempt', label: 'Attempt' },
  { id: 'review', label: 'Review' },
  { id: 'gate', label: 'Gate' },
  { id: 'handoff', label: 'Handoff' },
  { id: 'comment', label: 'Comment' },
  { id: 'decision', label: 'Decision' },
  { id: 'plan_change', label: 'Plan change' },
];

export function kindLabel(kind: string): string {
  return BOARD_KINDS.find((k) => k.id === kind)?.label ?? kind;
}

export function formatClock(epochSecs: number): string {
  if (!epochSecs) return '';
  const date = new Date(epochSecs * 1000);
  const sameDay = new Date().toDateString() === date.toDateString();
  const time = date.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });
  return sameDay ? time : `${date.toLocaleDateString([], { month: 'short', day: 'numeric' })} ${time}`;
}

/** Plain words for a ticket status. */
export function statusLabel(status: string): string {
  switch (status) {
    case 'queued':
      return 'Queued';
    case 'in_progress':
      return 'In progress';
    case 'in_qa':
      return 'In QA';
    case 'verified':
      return 'Verified';
    case 'blocked':
      return 'Blocked';
    case 'awaiting_human':
      return 'Waiting for you';
    case 'superseded':
      return 'Replaced';
    default:
      return status;
  }
}
