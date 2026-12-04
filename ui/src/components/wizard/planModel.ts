// What the new-project wizard shows while it plans and after: the three stages and the bar from the
// planner's progress events, what a failure means in plain words, and the numbers of a finished plan.
import type {
  BudgetProposal,
  GenerateProjectPlanRequest,
  GeneratedProjectPlan,
  PlanProgressEvent,
} from '../../types/prism';
import type { ProgressStage } from './PlanProgress';

export interface WizardTrack {
  outlineStarted: boolean;
  /** Areas and milestones the outline reported; null until it has. */
  epics: number | null;
  milestones: number | null;
  completed: number;
  /** The areas being worked on now, oldest first. */
  working: string[];
  slices: number;
  merged: boolean;
  warnings: number;
  caption: string | null;
  /** The outline was reused from an earlier attempt. */
  resumed: boolean;
}

export const EMPTY_WIZARD_TRACK: WizardTrack = {
  outlineStarted: false,
  epics: null,
  milestones: null,
  completed: 0,
  working: [],
  slices: 0,
  merged: false,
  warnings: 0,
  caption: null,
  resumed: false,
};

/** Fold one planning event into what the panel shows. Unknown events change nothing. */
export function trackWizardEvent(track: WizardTrack, event: PlanProgressEvent): WizardTrack {
  const p = event.progress as Record<string, unknown>;
  switch (p.stage) {
    case 'outline_started':
      return { ...track, outlineStarted: true, caption: null };
    case 'outline_ready':
      return {
        ...track,
        outlineStarted: true,
        epics: Number(p.epics ?? 0),
        milestones: Number(p.milestones ?? 0),
        caption: null,
      };
    case 'epic_started':
      return { ...track, working: [...track.working, String(p.title ?? '')].slice(-2), caption: null };
    case 'epic_done':
      return {
        ...track,
        completed: Number(p.completed ?? track.completed),
        slices: track.slices + Number(p.slices ?? 0),
        working: track.working.slice(1),
        caption: null,
      };
    case 'resumed': {
      const what = String(p.what ?? '');
      if (what === 'outline') return { ...track, outlineStarted: true, resumed: true };
      if (what.startsWith('area ')) return { ...track, completed: track.completed + 1 };
      return track;
    }
    case 'retry':
      return { ...track, caption: 'Trying that once more' };
    case 'repair':
      return { ...track, caption: 'Asking the planner to tidy up' };
    case 'waiting_for_usage':
      return { ...track, caption: 'Waiting for usage to come back. This continues by itself.' };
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

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** The three stages with the state and the line each has right now. `finished` ends them all. */
export function wizardStages(track: WizardTrack, finished: boolean): ProgressStage[] {
  const outlineDone = track.epics !== null || finished;
  const total = track.epics ?? 0;
  const areasDone = finished || (outlineDone && total > 0 && track.completed >= total);
  const checkDone = finished || track.merged;
  const state = (done: boolean, started: boolean): ProgressStage['state'] =>
    done ? 'done' : started ? 'running' : 'pending';
  const outline = state(outlineDone, true);
  const areas = state(areasDone, outlineDone);
  const check = state(checkDone, areasDone);
  const caption = (s: ProgressStage['state']) => (s === 'running' ? track.caption : null);
  return [
    {
      id: 'outline',
      title: 'Writing the outline',
      state: outline,
      detail:
        outline === 'done' && track.epics !== null
          ? `${plural(track.epics, 'area', 'areas')}, ${plural(track.milestones ?? 0, 'milestone', 'milestones')}${track.resumed ? ' (kept from before)' : ''}`
          : 'The specification, the areas of work and the milestones',
      caption: caption(outline),
    },
    {
      id: 'areas',
      title: 'Breaking each area into tickets',
      state: areas,
      detail:
        areas === 'done'
          ? plural(track.slices, 'ticket', 'tickets')
          : areas === 'running'
            ? `${track.completed} of ${plural(total, 'area', 'areas')} done${
                track.working.length > 0 ? ` · working on: ${track.working.join(', ')}` : ''
              }`
            : 'Each area becomes a few small tickets',
      caption: caption(areas),
    },
    {
      id: 'checking',
      title: 'Checking the plan fits together',
      state: check,
      detail:
        check === 'done'
          ? track.warnings > 0
            ? `${plural(track.slices, 'ticket', 'tickets')}, ${plural(track.warnings, 'thing', 'things')} to look at`
            : `${plural(track.slices, 'ticket', 'tickets')}, nothing missing`
          : 'Order, missing pieces, what your computer needs',
      caption: caption(check),
    },
  ];
}

/** Bar units: 1 for the outline, 1 per area, 1 for the check. Null total until the outline says how many areas. */
export function wizardBar(track: WizardTrack, finished: boolean): { done: number; total: number | null } {
  if (track.epics === null && !finished) return { done: 0, total: null };
  const epics = track.epics ?? 0;
  const total = epics + 2;
  if (finished) return { done: total, total };
  return { done: 1 + Math.min(track.completed, epics) + (track.merged ? 1 : 0), total };
}

// ---- What went wrong ----

export type FailureKind = 'usage' | 'network' | 'output' | 'other';

export interface FailureView {
  kind: FailureKind;
  /** One sentence: what stopped, and what was kept. */
  sentence: string;
}

/** Which kind of failure a planner error is, from the words of the error. */
export function failureKind(message: string): FailureKind {
  const m = message.toLowerCase();
  if (/usage|quota|rate.?limit|limit (reached|exceeded)|out of (credit|usage)|too many requests|\b429\b|overloaded|resets? at/.test(m)) {
    return 'usage';
  }
  if (/network|connect|offline|timed? ?out|timeout|dns|resolve|unreachable|econn|socket|tls|certificate|could not reach/.test(m)) {
    return 'network';
  }
  if (/json|invalid|parse|unusable|returned no|empty|no slices|missing signal|signal|unexpected|malformed/.test(m)) {
    return 'output';
  }
  return 'other';
}

/** The plain-words panel text for a failed plan: the cause, then what was saved. */
export function describeFailure(message: string, track: WizardTrack, tool: string): FailureView {
  const kind = failureKind(message);
  const where =
    track.epics === null
      ? 'while writing the outline'
      : track.completed >= track.epics
        ? 'while checking that the plan fits together'
        : `while breaking down the areas (${track.completed} of ${track.epics} were done)`;
  const cause: Record<FailureKind, string> = {
    usage: `${tool} ran out of usage ${where}.`,
    network: `PRISM lost the connection to ${tool} ${where}.`,
    output: `${tool} gave an answer PRISM could not use ${where}.`,
    other: `Planning hit a problem ${where}.`,
  };
  const saved =
    track.epics === null
      ? ' Nothing is saved yet, so this starts the outline again.'
      : track.completed === 0
        ? ' The outline is saved.'
        : ` The outline and the ${track.completed === 1 ? 'finished area' : `${track.completed} finished areas`} are saved.`;
  return { kind, sentence: `${cause[kind]}${saved}` };
}

// ---- A finished plan ----

export interface PlanNumbers {
  tickets: number;
  milestones: number;
  cost: { low: number; high: number } | null;
}

export function planNumbers(plan: GeneratedProjectPlan): PlanNumbers {
  const live = plan.dag.tickets.filter((t) => t.status !== 'superseded');
  return {
    tickets: live.length,
    milestones: plan.dag.milestones.length,
    cost: plan.budget ? { low: plan.budget.low_usd, high: plan.budget.high_usd } : null,
  };
}

const usd = (v: number): string => (Number.isInteger(v) ? `$${v}` : `$${v.toFixed(2)}`);
export const costText = (range: { low: number; high: number }): string =>
  `${usd(Math.round(range.low))} to ${usd(Math.round(range.high))}`;

/** The cap the wizard suggests: the proposal, a little above the estimate. */
export function suggestedCap(budget: BudgetProposal | null | undefined): number | null {
  return budget ? budget.proposed_usd : null;
}
export const capText = usd;

export type CapChoice = 'suggested' | 'other' | 'none';

/** What the cap choice comes to: the amount (-1 unlimited), null when none is set, undefined when it cannot be read. */
export function capValue(choice: CapChoice, budget: BudgetProposal | null | undefined, amount: string): number | null | undefined {
  if (!budget) return null;
  if (choice === 'none') return -1;
  if (choice === 'suggested') return budget.proposed_usd;
  const n = Number(amount.trim().replace(/^\$/, ''));
  return Number.isFinite(n) && n > 0 ? n : undefined;
}

/** What identifies one planning request: a plan is reused only for the same one. */
export function requestKey(request: GenerateProjectPlanRequest): string {
  return JSON.stringify(request);
}

/** The tool's name as a person knows it. */
export function harnessLabel(harness: string): string {
  const names: Record<string, string> = {
    claude: 'Claude Code',
    opencode: 'OpenCode',
    pi: 'Pi',
    codex: 'Codex',
    antigravity: 'Antigravity',
    custom: 'The AI tool',
  };
  return names[harness.trim().toLowerCase()] ?? (harness.trim() || 'The AI tool');
}
