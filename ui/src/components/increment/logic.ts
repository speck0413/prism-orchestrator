// The pure rules of the "Add features" dialog: what the project state is, how planning events map
// to the four stages, what request is sent, and what the spending cap suggestion is. No React here,
// so the rules read in one place.
import type {
  BudgetView,
  IncrementPlan,
  IncrementRequest,
  LintFinding,
  PlanDecisions,
  PlanProgressEvent,
  QueuedFeedbackItem,
  RunPhase,
  TicketDag,
} from '../../types/prism';

export type AddProjectState = 'finished' | 'building' | 'paused' | 'notstarted';

/** Where the project stands, from the run phase the header also reads. */
export function addProjectState(phase: RunPhase | null | undefined): AddProjectState {
  switch (phase) {
    case 'completed':
      return 'finished';
    case 'running':
    case 'pausing':
      return 'building';
    case 'paused':
    case 'stopped':
    case 'blocked':
      return 'paused';
    default:
      return 'notstarted';
  }
}

/** The line at the top of step 1. */
export function stateBanner(
  state: AddProjectState,
  project: string,
  done: number,
  checkedVersion: string | null,
): { strong: string; rest: string } {
  switch (state) {
    case 'finished':
      return {
        strong: `${project} is finished`,
        rest: `: ${done} ${done === 1 ? 'ticket' : 'tickets'} done${
          checkedVersion ? `, checked version ${checkedVersion}` : ''
        }. Say what to add or change, and PRISM plans it against what is already built.`,
      };
    case 'building':
      return {
        strong: `${project} is building right now.`,
        rest: ' You can plan more work without stopping it. It joins the build at the next safe point.',
      };
    case 'paused':
      return {
        strong: `${project} is paused.`,
        rest: ' Say what to add or change, and PRISM plans it against the plan it already has.',
      };
    default:
      return {
        strong: `${project} is not started yet.`,
        rest: ' Say what to add or change, and PRISM plans it against the plan it already has.',
      };
  }
}

export interface AddFooter {
  primary: string;
  /** The "start later" button, absent while a build is running. */
  later: string | null;
  startRun: boolean;
}

export function reviewFooter(state: AddProjectState): AddFooter {
  if (state === 'building') return { primary: 'Add to the build', later: null, startRun: false };
  if (state === 'paused') {
    return { primary: 'Add and resume building', later: "Add, I'll resume later", startRun: true };
  }
  return { primary: 'Add and start building', later: "Add, I'll start later", startRun: true };
}

/** What the toast says once the work is in. */
export function addedToast(
  count: number,
  version: string,
  mode: 'written' | 'queued',
  runStarted: boolean,
): string {
  const head = `${count} ${count === 1 ? 'ticket was' : 'tickets were'} added as ${version}.`;
  if (mode === 'queued') {
    return `${head} They join the build at the next safe point.`;
  }
  return runStarted ? `${head} Building has started.` : `${head} Press Start building when you are ready.`;
}

/** The request sent to the planner: the text, then the included notes as a list. */
export function buildRequest(
  description: string,
  constraints: string,
  notes: QueuedFeedbackItem[],
  models: { planning: string; execution: string },
  scope: string | null = null,
): IncrementRequest {
  const text = description.trim();
  const body = notes.length
    ? `${text}\n\nAlso do these, from earlier notes:\n${notes.map((n) => `- ${n.message.trim()}`).join('\n')}`
    : text;
  return {
    description: body,
    constraints: constraints.trim(),
    planning_model: models.planning || null,
    execution_model: models.execution || null,
    ...(scope ? { scope } : {}),
  };
}

// ---- Planning stages ----

export type StageState = 'pending' | 'running' | 'done';

export interface PlanStageView {
  id: 'reading' | 'outlining' | 'breaking' | 'checking';
  title: string;
  detail: string;
  state: StageState;
  caption: string | null;
}

export interface PlanTrack {
  outlineStarted: boolean;
  epics: number | null;
  completed: number;
  currentTitle: string | null;
  slices: number;
  merged: boolean;
  warnings: number;
  caption: string | null;
}

export const EMPTY_TRACK: PlanTrack = {
  outlineStarted: false,
  epics: null,
  completed: 0,
  currentTitle: null,
  slices: 0,
  merged: false,
  warnings: 0,
  caption: null,
};

/** Fold one planning event into what the panel shows. Unknown events change nothing. */
export function trackEvent(track: PlanTrack, event: PlanProgressEvent): PlanTrack {
  const p = event.progress as Record<string, unknown>;
  switch (p.stage) {
    case 'outline_started':
      return { ...track, outlineStarted: true, caption: null };
    case 'outline_ready':
      return { ...track, outlineStarted: true, epics: Number(p.epics ?? 0), caption: null };
    case 'epic_started':
      return { ...track, currentTitle: String(p.title ?? ''), caption: null };
    case 'epic_done':
      return {
        ...track,
        completed: Number(p.completed ?? track.completed),
        slices: track.slices + Number(p.slices ?? 0),
        caption: null,
      };
    case 'retry':
      return { ...track, caption: 'Trying that area once more' };
    case 'repair':
      return { ...track, caption: 'Asking the planner to tidy up the outline' };
    case 'merged':
      return {
        ...track,
        merged: true,
        slices: Number(p.slices ?? track.slices),
        warnings: Number(p.warnings ?? 0),
        caption: null,
      };
    default:
      return track;
  }
}

export interface ProjectFacts {
  tickets: number;
  milestones: number;
  finished: number;
  nextVersion: string;
}

export function projectFacts(dag: TicketDag, nextVersion: string): ProjectFacts {
  const live = dag.tickets.filter((t) => t.status !== 'superseded');
  return {
    tickets: live.length,
    milestones: dag.milestones.length,
    finished: live.filter((t) => t.status === 'verified').length,
    nextVersion,
  };
}

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** The four stages of T4 with the state and detail each has right now. `finished` ends them all. */
export function planStages(track: PlanTrack, facts: ProjectFacts, finished: boolean): PlanStageView[] {
  const readingDone = track.outlineStarted || finished;
  const outlineDone = track.epics !== null || finished;
  const epicsTotal = track.epics ?? 0;
  const breakingDone = finished || (outlineDone && track.completed >= epicsTotal && epicsTotal > 0);
  const checkingDone = finished || track.merged;
  const stage = (done: boolean, started: boolean): StageState =>
    done ? 'done' : started ? 'running' : 'pending';
  const caption = (s: StageState) => (s === 'running' ? track.caption : null);
  const readingState = stage(readingDone, true);
  const outlineState = stage(outlineDone, readingDone);
  const breakingState = stage(breakingDone, outlineDone);
  const checkingState = stage(checkingDone, breakingDone);
  return [
    {
      id: 'reading',
      title: 'Reading the existing plan',
      state: readingState,
      detail:
        readingState === 'done'
          ? `${plural(facts.tickets, 'ticket', 'tickets')}, ${plural(facts.milestones, 'milestone', 'milestones')}, ${plural(facts.finished, 'finished feature', 'finished features')} to build on`
          : `${plural(facts.tickets, 'ticket', 'tickets')}, ${plural(facts.milestones, 'milestone', 'milestones')}, the specification and the decisions already made`,
      caption: caption(readingState),
    },
    {
      id: 'outlining',
      title: 'Outlining the new work',
      state: outlineState,
      detail:
        outlineState === 'done'
          ? `1 milestone (${facts.nextVersion}), ${plural(epicsTotal, 'area', 'areas')}`
          : 'One new milestone and its areas',
      caption: caption(outlineState),
    },
    {
      id: 'breaking',
      title: 'Breaking it into tickets',
      state: breakingState,
      detail:
        breakingState === 'done'
          ? plural(track.slices, 'ticket', 'tickets')
          : breakingState === 'running'
            ? `${track.completed} of ${epicsTotal} ${epicsTotal === 1 ? 'area' : 'areas'} done${
                track.currentTitle ? ` · working on: ${track.currentTitle}` : ''
              }`
            : 'Each area becomes a few small tickets',
      caption: caption(breakingState),
    },
    {
      id: 'checking',
      title: 'Checking it fits',
      state: checkingState,
      detail:
        checkingState === 'done'
          ? track.warnings > 0
            ? `${plural(track.warnings, 'thing', 'things')} to look at`
            : 'Nothing clashes with what is built'
          : 'Order, links to finished work, what your computer needs',
      caption: caption(checkingState),
    },
  ];
}

/** Bar units: reading + outline + one per area + checking. Null while the number is not known. */
export function planBar(track: PlanTrack, finished: boolean): { done: number; total: number | null } {
  if (track.epics === null && !finished) {
    return { done: track.outlineStarted ? 1 : 0, total: null };
  }
  const epics = track.epics ?? 0;
  const total = epics + 3;
  if (finished) return { done: total, total };
  return { done: 2 + Math.min(track.completed, epics) + (track.merged ? 1 : 0), total };
}

export function formatClock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}

// ---- Warnings ----

/** Findings that make the merged plan unusable (the core refuses them as well). */
const BLOCKING_CODES = new Set([
  'no_acceptance_criteria',
  'too_many_acceptance_criteria',
  'unknown_dependency',
  'dependency_cycle',
  'unknown_layer',
  'unknown_output_layer',
  'increment_merge_failed',
]);

export function splitWarnings(warnings: LintFinding[] | undefined): {
  blocking: LintFinding[];
  notes: LintFinding[];
} {
  const all = warnings ?? [];
  return {
    blocking: all.filter((w) => BLOCKING_CODES.has(w.code)),
    notes: all.filter((w) => !BLOCKING_CODES.has(w.code)),
  };
}

// ---- Cost and the spending cap ----

export function costRange(plan: IncrementPlan): { low: number; high: number } | null {
  const e = plan.budget_estimate;
  if (!e) return null;
  return { low: e.low_usd, high: e.high_usd };
}

export const usd = (v: number): string => (Number.isInteger(v) ? `$${v}` : `$${v.toFixed(2)}`);
export const usdRange = (r: { low: number; high: number }): string =>
  `${usd(Math.round(r.low))} to ${usd(Math.round(r.high))}`;

export type CapAdvice =
  | { kind: 'none'; spent: number }
  | { kind: 'unlimited'; spent: number }
  | { kind: 'enough'; spent: number; cap: number }
  | { kind: 'raise'; spent: number; cap: number; suggested: number };

/** Spent + the high estimate + 15%, rounded up to the next $5, against the cap. */
export function capAdvice(budget: BudgetView | null, high: number): CapAdvice {
  const spent = budget?.spent_usd ?? 0;
  if (!budget || budget.mode === 'unset' || !budget.cap_usd) {
    return budget?.mode === 'unlimited' ? { kind: 'unlimited', spent } : { kind: 'none', spent };
  }
  const need = spent + high * 1.15;
  if (need <= budget.cap_usd) return { kind: 'enough', spent, cap: budget.cap_usd };
  return { kind: 'raise', spent, cap: budget.cap_usd, suggested: Math.ceil(need / 5) * 5 };
}

// ---- Proposals ----

export interface ProposalAnswers {
  /** Proposed checks the person kept, by index. */
  checks: Set<number>;
  /** Chosen option per question, by index; missing means the planner's own pick. */
  answers: Record<number, string>;
  touched: boolean;
}

export const NO_ANSWERS: ProposalAnswers = { checks: new Set(), answers: {}, touched: false };

/** The decisions to send, or null when the person changed nothing (the planner's defaults apply). */
export function decisionsFrom(plan: IncrementPlan, a: ProposalAnswers): PlanDecisions | null {
  if (!a.touched) return null;
  const proposals = plan.proposals ?? { checks: [], questions: [] };
  return {
    checks: proposals.checks
      .filter((_, i) => a.checks.has(i))
      .map((c) => ({ text: c.text, source: 'user-confirmed' as const, user_will_verify: false })),
    decisions: proposals.questions.map((q, i) => ({
      question: q.question,
      choice: a.answers[i] ?? q.options[0] ?? '',
      user_decided: a.answers[i] !== undefined,
    })),
  };
}
