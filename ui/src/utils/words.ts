// Plain words for state ids (design spec F2). One module so the run header, cards, details and
// the palette say the same thing. Lookup order for a step: (1) the label the workflow gives the
// step, when it is more than the id; (2) this table; (3) the id with underscores as spaces.
import type { ActiveStep, RunPhase } from '../types/prism';

const STEP_ING: Record<string, string> = {
  plan: 'planning',
  planning: 'planning',
  make_it_red: 'writing tests',
  make_it_green: 'writing code',
  implement: 'writing code',
  implementation: 'writing code',
  refactor: 'tidying up',
  review: 'being reviewed',
  code_review: 'being reviewed',
  perform_qa: 'running checks',
  qa: 'running checks',
  e2e: 'trying it in the real app',
  e2e_vision: 'trying it in the real app',
  merge: 'merging',
  merge_gate: 'merging',
  merge_gate_failed: 'sorting out a merge problem',
  merge_conflict: 'sorting out a merge problem',
  user_approval: 'waiting for your approval',
};

const STEP_NOUN: Record<string, string> = {
  plan: 'Plan',
  planning: 'Plan',
  make_it_red: 'Write tests',
  make_it_green: 'Write code',
  implement: 'Write code',
  implementation: 'Write code',
  refactor: 'Tidy up',
  review: 'Review',
  code_review: 'Review',
  perform_qa: 'Checks',
  qa: 'Checks',
  e2e: 'Real-app check',
  e2e_vision: 'Real-app check',
  merge: 'Merge',
  merge_gate: 'Merge',
  user_approval: 'Your approval',
};

function spaced(id: string): string {
  return id.replace(/[_-]+/g, ' ').trim().toLowerCase();
}

/** The step in its "-ing" form, lower case: "writing code". */
export function stepWords(stateId: string, label?: string | null): string {
  if (label && label !== stateId) return label.toLowerCase();
  return STEP_ING[stateId] ?? spaced(stateId);
}

/** The step as a noun, sentence case: "Write code". */
export function stepNoun(stateId: string): string {
  if (STEP_NOUN[stateId]) return STEP_NOUN[stateId];
  const text = spaced(stateId);
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** What one running step is doing, in words: a command step names its command. */
export function activeStepWords(step: ActiveStep): string {
  if (step.kind === 'command') {
    return step.command ? `running a check: ${step.command}` : 'running a check';
  }
  return stepWords(step.state_id);
}

/** The ticket id of an active step, or a plain name for a planner or milestone step. */
export function stepSubject(step: ActiveStep): string {
  if (step.ticket_id === 'planner' || step.ticket_id.startsWith('planner:')) return 'Planner';
  if (step.ticket_id.startsWith('milestone:')) return 'Milestone check';
  return step.ticket_id;
}

/** "under 1 min", "3 min", "1 h 12 min". */
export function formatElapsed(seconds: number): string {
  const mins = Math.floor(Math.max(0, seconds) / 60);
  if (mins < 1) return 'under 1 min';
  if (mins < 60) return `${mins} min`;
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  return m === 0 ? `${h} h` : `${h} h ${m} min`;
}

/** The run phase as the header word (the derived states are decided in `runHeadline`). */
export const RUN_PHASE_WORD: Record<RunPhase, string> = {
  not_started: 'Not started',
  running: 'Building',
  pausing: 'Pausing',
  paused: 'Paused',
  stopped: 'Paused',
  blocked: 'Waiting for you',
  completed: 'Finished',
};

const HARNESS_WORDS: Record<string, string> = {
  claude: 'Claude Code',
  'claude-agent': 'Claude Code',
  opencode: 'OpenCode',
  pi: 'Pi',
  codex: 'Codex',
  antigravity: 'Antigravity',
  custom: 'Custom tool',
};

/** "claude" -> "Claude Code"; unknown tools keep their own name. The one name for an AI coding tool everywhere. */
/** "Just now", "5 minutes ago", "3 hours ago", "2 days ago" for a time in epoch seconds. */
export function formatRelativeTime(epochSecs: number, nowMs: number = Date.now()): string {
  if (!epochSecs) return 'Just now';
  const secs = Math.max(0, Math.floor(nowMs / 1000) - epochSecs);
  const plural = (n: number, unit: string) => `${n} ${unit}${n === 1 ? '' : 's'} ago`;
  if (secs < 60) return 'Just now';
  if (secs < 3600) return plural(Math.floor(secs / 60), 'minute');
  if (secs < 86400) return plural(Math.floor(secs / 3600), 'hour');
  return plural(Math.floor(secs / 86400), 'day');
}

export function harnessWords(harness: string): string {
  return HARNESS_WORDS[harness] ?? harness;
}

/** A tool's version as a person reads it: "2.1.4 (Claude Code)" and "opencode 0.3.1" are "2.1.4" and "0.3.1" (the tool's own name is not repeated). */
export function toolVersionWords(version: string | null | undefined, tool: { name: string; display_name?: string }): string {
  if (!version) return '';
  const names = [tool.display_name, harnessWords(tool.name), tool.name].filter(Boolean) as string[];
  let text = version;
  for (const n of names) {
    const escaped = n.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    text = text.replace(new RegExp(`\\(\\s*${escaped}\\s*\\)|\\b${escaped}\\b`, 'gi'), ' ');
  }
  return text.replace(/\s+/g, ' ').trim() || version.trim();
}

/** "claude-haiku-5-5" -> "Haiku 5.5", "claude-sonnet" or "sonnet" -> "Sonnet"; null when the id is not a Claude name. */
function parseClaudeName(id: string): string | null {
  const m = /(?:^|\/)(?:claude-)?(haiku|sonnet|opus|fable)(?:-(\d+)(?:-(\d+))?)?(?:-\d{8})?$/.exec(id);
  if (!m) return null;
  if (!id.includes('claude-') && m[2]) return null;
  const family = m[1].charAt(0).toUpperCase() + m[1].slice(1);
  if (!m[2]) return family;
  return m[3] ? `${family} ${m[2]}.${m[3]}` : `${family} ${m[2]}`;
}

export interface ModelNameSource {
  id: string;
  display_name: string;
  harness: string;
}

/** The name a person reads for a model id: the structured list's display name when it has one,
 *  else a name worked out from a Claude id, else the id itself. A family alias ("claude-sonnet")
 *  shows the version of the newest model of that family in the list, so a chip never reads
 *  "Sonnet" in one place and "Sonnet 5.5" in another. */
export function modelDisplayName(id: string, entries: ModelNameSource[] = []): string {
  const entry = entries.find((e) => e.id === id);
  const named = entry && entry.display_name && entry.display_name !== entry.id ? entry.display_name : null;
  const parsed = parseClaudeName(id);
  const name = named ?? parsed ?? id;
  if (parsed && !/\d/.test(name)) {
    const family = parsed.toLowerCase();
    const version = (n: string) => n.slice(family.length + 1).split('.').map(Number);
    const newer = (a: number[], b: number[]) => (a[0] ?? 0) - (b[0] ?? 0) || (a[1] ?? 0) - (b[1] ?? 0);
    let newest: string | null = null;
    for (const e of entries) {
      const n = parseClaudeName(e.id);
      if (n === null || !n.toLowerCase().startsWith(`${family} `) || !/\d/.test(n)) continue;
      if (newest === null || newer(version(n), version(newest)) > 0) newest = n;
    }
    if (newest) return newest;
  }
  return name;
}

/** The tooltip line under a model name: "claude-haiku-5-5 · via Claude Code". */
export function modelVia(id: string, entries: ModelNameSource[] = []): string {
  const entry = entries.find((e) => e.id === id);
  const harness = entry?.harness ?? (id.startsWith('claude') ? 'claude' : null);
  return harness ? `${id} · via ${harnessWords(harness)}` : id;
}

/** The first letter capitalised: "writing code" -> "Writing code". */
export function sentence(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** A ticket's status as a person says it (the Project panel's rows and their icons). */
export const TICKET_STATUS_WORD: Record<string, string> = {
  queued: 'To do',
  in_progress: 'In progress',
  in_qa: 'Final checks',
  verified: 'Done',
  blocked: 'Stuck',
  awaiting_human: 'Waiting for you',
  superseded: 'Replaced',
};

export function ticketStatusWord(status: string): string {
  return TICKET_STATUS_WORD[status] ?? sentence(spaced(status));
}

/** What named a permitted command, in words: "required command of state perform_qa" -> "needed by the step Checks". */
export function originWords(origin: string): string {
  const m = /^required command of state (\S+)$/.exec(origin);
  return m ? `needed by the step "${stepNoun(m[1])}"` : origin;
}

/**
 * One word per concept (design spec F1). `say` is the word the default UI uses; `never` are the words
 * it does not use, except in a closed "Details", a tooltip or Settings > Advanced. e2e/wording.spec.ts
 * holds the banned list as patterns and walks every surface for them; keep the two in step.
 */
export const GLOSSARY: { say: string; never: string[]; note?: string }[] = [
  { say: 'project', never: ['workspace'], note: '"folder" only for the place on disk' },
  { say: 'ticket', never: ['slice', 'vertical slice'] },
  { say: 'step', never: ['state', 'phase', 'gate'], note: 'the stage a ticket is in' },
  { say: 'milestone', never: ['wave', 'release'], note: 'Timeline columns say "Round"' },
  { say: 'build / building', never: ['run', 'execution'] },
  { say: 'AI coding tool', never: ['harness'] },
  { say: 'model', never: ['tier', 'alias'] },
  { say: 'specification', never: ['PRD', 'spec'] },
  { say: 'plan', never: ['DAG', 'tickets-dag'] },
  { say: 'Board', never: ['Kanban'] },
  { say: 'Activity', never: ['Agent Chat'] },
  { say: 'Timeline', never: ['Gantt'] },
  { say: 'Coverage', never: ['Vertical Slices Matrix'] },
  { say: 'Details', never: ['Inspector'] },
  { say: 'Changes and logs', never: ['Engineering Drawer', 'audit'] },
  { say: 'Needs you / Waiting for you', never: ['Blocked', 'escalation', 'human gate'] },
  { say: 'stuck', never: ['blocked', 'failed (for a ticket)'] },
  { say: 'checked version', never: ['stable'] },
  { say: 'spending cap', never: ['budget', 'max_run_usd'] },
  { say: 'usage', never: ['quota', 'rate limit'] },
  { say: 'checks', never: ['QA', 'gates', 'e2e'] },
  { say: 'note for the planner', never: ['feedback', 'planning chat'] },
  { say: 'Add features', never: ['increment', 'extend', 'addendum'] },
  { say: 'copy (a repository)', never: ['clone', 'fetch', 'pull'] },
  { say: 'repository', never: ['repo', 'remote', 'origin'] },
  { say: 'scope (the part of a very large repository PRISM works in)', never: ['sparse', 'partial', 'worktree', 'index', 'area'], note: '"each ticket\'s folder", never "worktree"; "copy only what is needed", never "partial clone"' },
  { say: 'GitHub sign-in', never: ['credentials', 'token', 'PAT'] },
];

/** The words for who wrote an Activity entry or does a role. */
export const ROLE_WORD: Record<string, string> = {
  planner: 'Planning',
  implement: 'Building',
  reviewer: 'Reviewing',
  qa: 'Milestone check',
};

/** A prompt file's state (`default`, `modified`...) in words. */
export function promptStatusWords(status: string): string {
  switch (status) {
    case 'default':
    case 'factory':
      return 'Built-in';
    case 'modified':
    case 'custom':
    case 'user':
      return 'Changed by you';
    case 'outdated':
      return 'Newer built-in available';
    case 'missing':
      return 'Missing';
    default:
      return sentence(spaced(status));
  }
}

/** A permission mode (`project_commands`, ...) in words. */
export function permissionModeWords(mode: string): string {
  switch (mode) {
    case 'project_commands':
      return "The project's own commands";
    case 'allow_everything':
      return 'Everything, without asking';
    case 'ask':
      return 'Ask me every time';
    default:
      return sentence(spaced(mode));
  }
}

/** A run event's kind (`command_exit`, `milestone_e2e`...) in words, for the Logs and checks tab. */
export function eventWords(eventType: string): string {
  const known: Record<string, string> = {
    command_exit: 'check finished',
    milestone_e2e: 'milestone check',
    escalation: 'stuck',
    merge: 'merge',
    error: 'error',
    usage: 'usage',
    planner: 'planner',
  };
  return known[eventType] ?? spaced(eventType);
}
