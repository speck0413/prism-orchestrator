// The one place that decides what the run header says (design spec C2, audit 2.7). A pure
// function of what the app knows, so it can be tested without a browser. Priority, first match
// wins: lost contact, needs you, waiting for usage, starting, building, pausing, paused,
// finished, not started. "Blocked" is never a word the person sees.
import type { AcceptanceSummary, ActiveStep, RunControlStatus } from '../../types/prism';
import { activeStepWords, formatElapsed, stepSubject, stepWords } from '../../utils/words';

export type RunHeaderState =
  | 'lost'
  | 'needs'
  | 'usage'
  | 'starting'
  | 'building'
  | 'pausing'
  | 'paused'
  | 'finished'
  | 'notstarted';

export type RunHeaderTone = 'error' | 'needsYou' | 'usage' | 'running' | 'waiting' | 'ok';

export type PrimaryId =
  | 'retry'
  | 'review'
  | 'pause'
  | 'busy'
  | 'resume'
  | 'open-app'
  | 'start'
  | 'add-features';
export type SecondaryId = 'pause' | 'models' | 'open-app';
export type MenuId = 'pause' | 'stop' | 'usage' | 'cap' | 'add-features';

/** A piece of a Now line; `strong` is the ticket id, `muted` the supporting text. */
export interface NowSegment {
  text: string;
  strong?: boolean;
  muted?: boolean;
}

export interface RunHeadline {
  state: RunHeaderState;
  tone: RunHeaderTone;
  word: string;
  sub: string;
  nowLabel: string;
  now: NowSegment[][];
  primary: { id: PrimaryId; label: string; busyLabel?: string };
  secondary?: { id: SecondaryId; label: string };
  menu: { id: MenuId; label: string; disabled: boolean }[];
  /** Progress words: "5 of 12". */
  done: number;
  total: number;
  /** Today's acceptance line when release acceptance is under way. */
  acceptance: string | null;
}

export interface ParkedStep {
  ticket_id: string;
  state_id: string;
}

export interface HeadlineInput {
  status: RunControlStatus | null;
  /** Distinct requests for a person (see `countRequests`). */
  requests: number;
  /** The first of them, in one sentence. */
  firstRequest?: string | null;
  /** Agent pairs out of usage: who, and when they come back. */
  usageWaiting?: { who: string; resumeText: string } | null;
  /** The person pressed Start/Resume and the runner does not hold the run yet. */
  starting?: boolean;
  /** Polls in a row that failed to read the project. */
  failedPolls?: number;
  done: number;
  total: number;
  /** Seconds since the epoch, for elapsed times. */
  nowSecs: number;
  /** Tickets that were mid-step when the run stopped (shown while paused). */
  parked?: ParkedStep[];
  /** The checked version that "Open the app" starts, if there is one. */
  checkedVersion?: string | null;
  /** Names for the agent steps' models, by ticket id ("Haiku 5.5"). */
  modelNames?: Record<string, string>;
  /** The last thing seen before contact was lost, for the Now line. */
  lastKnown?: string | null;
  /** New work was added and has not started: how many tickets, which version, how many were done. */
  newWork?: { count: number; version: string; earlier: number } | null;
}

/** Polls in a row that must fail before the header says "Lost contact". */
export const LOST_AFTER_FAILED_POLLS = 3;

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/**
 * How many distinct requests wait for a person. The bell, the window title and the header all
 * use this one number. `subjects` are the ids of every request (tickets, milestones, the spending
 * cap, budget requests); the run status adds the ones the backend reports.
 */
export function countRequests(subjects: string[], status: RunControlStatus | null): number {
  const all = new Set(subjects);
  for (const id of [
    ...(status?.awaiting_human ?? []),
    ...(status?.awaiting_approval ?? []),
    ...(status?.waiting_subjects ?? []),
  ]) {
    all.add(id);
  }
  return all.size;
}

export function acceptanceCaption(summary: AcceptanceSummary): string {
  const percent =
    summary.percent === null || summary.percent === undefined
      ? 'not measured yet'
      : `${summary.percent}% works`;
  const serious = summary.critical + summary.major;
  const problems =
    serious === 0 ? 'no serious problems' : plural(serious, 'serious problem', 'serious problems');
  const end = summary.outcome ? ` · ${summary.outcome.replace(/_/g, ' ')}` : '';
  return `Final try-out, round ${summary.round} · ${percent} · ${problems}${end}`;
}

function stepLine(step: ActiveStep, nowSecs: number, models: Record<string, string>): NowSegment[] {
  const parts: NowSegment[] = [
    { text: stepSubject(step), strong: true },
    { text: ` ${activeStepWords(step)}` },
  ];
  const model = models[step.ticket_id];
  if (model) parts.push({ text: ` · ${model}` });
  if (step.since_epoch_secs > 0) {
    parts.push({ text: ` · ${formatElapsed(nowSecs - step.since_epoch_secs)}` });
  }
  return parts;
}

export function runHeadline(input: HeadlineInput): RunHeadline {
  const { status, requests, done, total, nowSecs } = input;
  const phase = status?.phase ?? 'not_started';
  const working = status?.working ?? [];
  const agents = working.filter((w) => w.kind !== 'command');
  const models = input.modelNames ?? {};
  const active = phase === 'running' || phase === 'pausing';
  const menu = (canPause: boolean): RunHeadline['menu'] => [
    { id: 'pause', label: 'Pause after the current steps', disabled: !canPause },
    { id: 'stop', label: 'Stop now…', disabled: !active },
    { id: 'usage', label: 'Usage and cost', disabled: false },
    { id: 'cap', label: 'Spending cap…', disabled: false },
    { id: 'add-features', label: 'Add features…', disabled: false },
  ];
  const base = {
    done,
    total,
    acceptance: status?.acceptance ? acceptanceCaption(status.acceptance) : null,
  };

  // 1. Lost contact.
  if ((input.failedPolls ?? 0) >= LOST_AFTER_FAILED_POLLS) {
    return {
      ...base,
      state: 'lost',
      tone: 'error',
      word: 'Lost contact',
      sub: 'PRISM cannot read the project folder',
      nowLabel: 'Last known',
      now: [[{ text: input.lastKnown ?? 'Nothing was running.', muted: true }]],
      primary: { id: 'retry', label: 'Try again', busyLabel: 'Trying…' },
      menu: menu(false),
    };
  }

  // 2. Needs you.
  if (requests > 0) {
    const lines: NowSegment[][] = [
      [{ text: input.firstRequest ?? `${plural(requests, 'request waits', 'requests wait')} for your answer.` }],
    ];
    if (agents.length > 0) {
      lines.push([
        {
          text: `Still building meanwhile: ${agents.map((w) => w.ticket_id).join(', ')}`,
          muted: true,
        },
      ]);
    }
    return {
      ...base,
      state: 'needs',
      tone: 'needsYou',
      word: 'Waiting for you',
      sub: requests === 1 ? '1 thing needs your answer' : `${requests} things need your answer`,
      nowLabel: 'First up',
      now: lines,
      primary: { id: 'review', label: `Review ${plural(requests, 'request', 'requests')}` },
      secondary: phase === 'running' ? { id: 'pause', label: 'Pause' } : undefined,
      menu: menu(phase === 'running'),
    };
  }

  // 3. Waiting for usage: nothing is working and the only thing left waits for usage.
  if (input.usageWaiting && working.length === 0 && active) {
    return {
      ...base,
      state: 'usage',
      tone: 'usage',
      word: 'Waiting for usage',
      sub: `${input.usageWaiting.who} is out of usage`,
      nowLabel: 'Now',
      now: [
        [
          { text: 'Nothing to do on your side. Building picks up again by itself at ' },
          { text: input.usageWaiting.resumeText, strong: true },
          { text: '.' },
        ],
      ],
      primary: { id: 'pause', label: 'Pause', busyLabel: 'Pausing…' },
      secondary: { id: 'models', label: 'Use another model…' },
      menu: menu(true),
    };
  }

  // 4. Starting: asked for, the runner does not hold the run yet.
  if (input.starting && phase !== 'running' && phase !== 'pausing') {
    return {
      ...base,
      state: 'starting',
      tone: 'running',
      word: 'Starting',
      sub: 'Getting ready',
      nowLabel: 'Now',
      now: [[{ text: 'Checking the project and tools' }]],
      primary: { id: 'busy', label: 'Starting…', busyLabel: 'Starting…' },
      menu: menu(false),
    };
  }

  // 5. Building.
  if (phase === 'running') {
    const shown = working.slice(0, 2).map((w) => stepLine(w, nowSecs, models));
    if (working.length > 2) shown.push([{ text: `+${working.length - 2} more`, muted: true }]);
    const waitingBase = status?.waiting_for_base ?? [];
    if (waitingBase.length > 0) {
      shown.push([
        {
          text: `${waitingBase.join(', ')} ${waitingBase.length === 1 ? 'is' : 'are'} waiting for the shared code to be fixed`,
          muted: true,
        },
      ]);
    }
    if (shown.length === 0) shown.push([{ text: 'Choosing the next ticket', muted: true }]);
    return {
      ...base,
      state: 'building',
      tone: 'running',
      word: 'Building',
      sub:
        agents.length > 0
          ? plural(agents.length, 'agent working', 'agents working')
          : working.length > 0
            ? 'Running checks'
            : 'Getting the next step ready',
      nowLabel: 'Now',
      now: shown,
      primary: { id: 'pause', label: 'Pause', busyLabel: 'Pausing…' },
      menu: menu(true),
    };
  }

  // 6. Pausing.
  if (phase === 'pausing') {
    return {
      ...base,
      state: 'pausing',
      tone: 'waiting',
      word: 'Pausing',
      sub:
        working.length > 0
          ? `Letting ${plural(working.length, 'step', 'steps')} finish`
          : 'Almost there',
      nowLabel: 'Finishing',
      now:
        working.length > 0
          ? working.map((w) => stepLine(w, nowSecs, models))
          : [[{ text: 'No step is in flight.', muted: true }]],
      primary: { id: 'busy', label: 'Pausing…', busyLabel: 'Pausing…' },
      menu: menu(false),
    };
  }

  // 8. Finished.
  if (phase === 'completed') {
    return {
      ...base,
      state: 'finished',
      tone: 'ok',
      word: 'Finished',
      sub: 'Everything passed its checks',
      nowLabel: 'Result',
      now: [
        [
          { text: `All ${total} tickets are done.` },
          ...(input.checkedVersion
            ? [
                { text: ' Checked version ' },
                { text: input.checkedVersion, strong: true },
                { text: ' is ready to try.' },
              ]
            : []),
        ],
      ],
      primary: { id: 'add-features', label: 'Add features' },
      secondary: { id: 'open-app', label: 'Open the app' },
      menu: menu(false),
    };
  }

  // 9b. New work was added after a finished run (or to a paused one) and nothing has started.
  if (input.newWork && (phase === 'not_started' || phase === 'paused')) {
    const { count, version, earlier } = input.newWork;
    return {
      ...base,
      state: 'notstarted',
      tone: 'waiting',
      word: 'Not started',
      sub: 'New work is ready',
      nowLabel: 'Now',
      now: [
        [
          { text: `${plural(count, 'new ticket', 'new tickets')} in ` },
          { text: version, strong: true },
          {
            text: ` ${count === 1 ? 'is' : 'are'} waiting. The ${plural(earlier, 'earlier ticket', 'earlier tickets')} stay${earlier === 1 ? 's' : ''} done.`,
          },
        ],
      ],
      primary: { id: 'start', label: 'Start building', busyLabel: 'Starting…' },
      menu: menu(false),
    };
  }

  // 9. Not started.
  if (phase === 'not_started') {
    return {
      ...base,
      state: 'notstarted',
      tone: 'waiting',
      word: 'Not started',
      sub: 'The plan is ready',
      nowLabel: 'Now',
      now: [[{ text: 'Press Start building and PRISM works through the plan by itself.' }]],
      primary: { id: 'start', label: 'Start building', busyLabel: 'Starting…' },
      menu: menu(false),
    };
  }

  // 7. Paused: paused, stopped, or stuck with nothing for the person to answer.
  const parked = input.parked ?? [];
  return {
    ...base,
    state: 'paused',
    tone: 'waiting',
    word: 'Paused',
    sub: phase === 'stopped' ? 'Stopped by you' : 'Nothing is running',
    nowLabel: parked.length > 0 ? 'Stopped at' : 'Now',
    now:
      parked.length > 0
        ? [
            parked.flatMap((p, i) => [
              ...(i > 0 ? [{ text: ' · ' }] : []),
              { text: p.ticket_id, strong: true },
              { text: ` ${stepWords(p.state_id)}` },
            ]),
          ]
        : [[{ text: 'Press Resume and PRISM carries on where it stopped.' }]],
    primary: { id: 'resume', label: 'Resume', busyLabel: 'Resuming…' },
    menu: menu(false),
  };
}
