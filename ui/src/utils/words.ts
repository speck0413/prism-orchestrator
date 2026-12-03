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
