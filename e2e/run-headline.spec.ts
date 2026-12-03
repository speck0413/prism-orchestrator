import { expect, test } from '@playwright/test';
import {
  acceptanceCaption,
  countRequests,
  runHeadline,
  type HeadlineInput,
} from '../ui/src/components/shell/runHeadline';
import { formatElapsed, stepNoun, stepWords } from '../ui/src/utils/words';
import type { ActiveStep, RunControlStatus } from '../ui/src/types/prism';

// The one headline function, tested without a browser: priority, words and buttons per state.

function status(partial: Partial<RunControlStatus> = {}): RunControlStatus {
  return {
    phase: 'not_started',
    pid: null,
    pause_pending: false,
    working: [],
    awaiting_human: [],
    awaiting_approval: [],
    blocked: [],
    waiting_for_usage: [],
    ...partial,
  };
}

const step = (ticket: string, state: string, since = 1_000): ActiveStep => ({
  ticket_id: ticket,
  state_id: state,
  agent: 'a',
  since_epoch_secs: since,
});

function input(partial: Partial<HeadlineInput> = {}): HeadlineInput {
  return { status: status(), requests: 0, done: 5, total: 12, nowSecs: 1_000 + 3 * 60, ...partial };
}

const text = (h: ReturnType<typeof runHeadline>) =>
  h.now.map((line) => line.map((s) => s.text).join('')).join(' | ');

test.describe('runHeadline', () => {
  test('not started offers Start building', () => {
    const h = runHeadline(input());
    expect(h).toMatchObject({ state: 'notstarted', word: 'Not started', sub: 'The plan is ready' });
    expect(h.primary).toMatchObject({ id: 'start', label: 'Start building' });
  });

  test('building shows agents, step words, elapsed time and Pause', () => {
    const h = runHeadline(
      input({
        status: status({
          phase: 'running',
          working: [step('T07', 'make_it_green'), step('T08', 'review'), step('T09', 'qa')],
        }),
        modelNames: { T07: 'Haiku 5.5' },
      }),
    );
    expect(h).toMatchObject({ state: 'building', word: 'Building', sub: '3 agents working' });
    expect(h.primary).toMatchObject({ id: 'pause', label: 'Pause' });
    expect(text(h)).toBe('T07 writing code · Haiku 5.5 · 3 min | T08 being reviewed · 3 min | +1 more');
    expect(h.menu.find((m) => m.id === 'stop')?.disabled).toBe(false);
  });

  test('a waiting-for-base ticket is a Now line, not a request', () => {
    const h = runHeadline(
      input({ status: status({ phase: 'running', working: [step('T07', 'qa')], waiting_for_base: ['T05'] }) }),
    );
    expect(h.state).toBe('building');
    expect(text(h)).toContain('T05 is waiting for the shared code to be fixed');
  });

  test('needs you beats usage, building and paused, and counts requests', () => {
    const h = runHeadline(
      input({
        requests: 3,
        firstRequest: 'T06 wants to run a command',
        usageWaiting: { who: 'Claude Code', resumeText: '4:33 PM' },
        status: status({ phase: 'running', working: [step('T07', 'qa'), step('T08', 'qa')] }),
      }),
    );
    expect(h).toMatchObject({
      state: 'needs',
      word: 'Waiting for you',
      sub: '3 things need your answer',
      tone: 'needsYou',
    });
    expect(h.primary.label).toBe('Review 3 requests');
    expect(h.secondary).toMatchObject({ id: 'pause', label: 'Pause' });
    expect(text(h)).toBe('T06 wants to run a command | Still building meanwhile: T07, T08');
    expect(runHeadline(input({ requests: 1 })).primary.label).toBe('Review 1 request');
    expect(runHeadline(input({ requests: 1 })).sub).toBe('1 thing needs your answer');
  });

  test('needs you also beats a finished or paused run', () => {
    expect(runHeadline(input({ requests: 1, status: status({ phase: 'completed' }) })).state).toBe('needs');
    expect(runHeadline(input({ requests: 1, status: status({ phase: 'paused' }) })).state).toBe('needs');
  });

  test('waiting for usage needs nothing working; otherwise the run is building', () => {
    const usage = { who: 'Claude Code', resumeText: '4:33 PM' };
    const h = runHeadline(input({ usageWaiting: usage, status: status({ phase: 'running' }) }));
    expect(h).toMatchObject({ state: 'usage', word: 'Waiting for usage', sub: 'Claude Code is out of usage' });
    expect(text(h)).toContain('picks up again by itself at 4:33 PM');
    expect(h.secondary).toMatchObject({ id: 'models', label: 'Use another model…' });
    const working = runHeadline(
      input({ usageWaiting: usage, status: status({ phase: 'running', working: [step('T01', 'qa')] }) }),
    );
    expect(working.state).toBe('building');
  });

  test('starting, pausing, paused, stopped and finished', () => {
    const starting = runHeadline(input({ starting: true }));
    expect(starting).toMatchObject({ state: 'starting', word: 'Starting' });
    expect(starting.primary).toMatchObject({ id: 'busy', label: 'Starting…' });

    const pausing = runHeadline(
      input({ status: status({ phase: 'pausing', working: [step('T07', 'qa'), step('T08', 'qa')] }) }),
    );
    expect(pausing).toMatchObject({ state: 'pausing', word: 'Pausing', sub: 'Letting 2 steps finish' });
    expect(pausing.primary.id).toBe('busy');
    expect(pausing.menu.find((m) => m.id === 'stop')?.disabled).toBe(false);

    const paused = runHeadline(
      input({ status: status({ phase: 'paused' }), parked: [{ ticket_id: 'T07', state_id: 'make_it_green' }] }),
    );
    expect(paused).toMatchObject({ state: 'paused', word: 'Paused', sub: 'Nothing is running' });
    expect(paused.primary).toMatchObject({ id: 'resume', label: 'Resume' });
    expect(text(paused)).toBe('T07 writing code');
    expect(runHeadline(input({ status: status({ phase: 'stopped' }) })).sub).toBe('Stopped by you');

    const finished = runHeadline(
      input({ done: 12, status: status({ phase: 'completed' }), checkedVersion: 'v0.3.0' }),
    );
    expect(finished).toMatchObject({ state: 'finished', word: 'Finished', tone: 'ok' });
    expect(finished.primary).toMatchObject({ id: 'add-features', label: 'Add features' });
    expect(finished.secondary).toMatchObject({ id: 'open-app', label: 'Open the app' });
    expect(text(finished)).toBe('All 12 tickets are done. Checked version v0.3.0 is ready to try.');
  });

  test('new work that has not started reads Not started with "New work is ready"', () => {
    const newWork = { count: 5, version: 'v0.4.0', earlier: 12 };
    for (const phase of ['paused', 'not_started'] as const) {
      const h = runHeadline(input({ done: 12, status: status({ phase }), newWork }));
      expect(h).toMatchObject({ state: 'notstarted', word: 'Not started', sub: 'New work is ready' });
      expect(h.primary).toMatchObject({ id: 'start', label: 'Start building' });
      expect(text(h)).toBe('5 new tickets in v0.4.0 are waiting. The 12 earlier tickets stay done.');
    }
    // Once the build is running again, the plain headline wins.
    expect(runHeadline(input({ status: status({ phase: 'running' }), newWork })).state).toBe('building');
  });

  test('blocked with nothing for a person is Paused, never "Blocked"', () => {
    const h = runHeadline(input({ status: status({ phase: 'blocked' }) }));
    expect(h.state).toBe('paused');
    for (const s of ['not_started', 'running', 'pausing', 'paused', 'stopped', 'blocked', 'completed'] as const) {
      const all = runHeadline(input({ status: status({ phase: s }) }));
      expect(`${all.word} ${all.sub} ${text(all)}`).not.toMatch(/blocked/i);
    }
  });

  test('three failed polls in a row is Lost contact and wins over everything', () => {
    const base = input({ requests: 2, status: status({ phase: 'running' }) });
    expect(runHeadline({ ...base, failedPolls: 2 }).state).toBe('needs');
    const lost = runHeadline({ ...base, failedPolls: 3, lastKnown: 'T07 writing code' });
    expect(lost).toMatchObject({ state: 'lost', word: 'Lost contact', tone: 'error' });
    expect(lost.sub).toBe('PRISM cannot read the project folder');
    expect(lost.primary).toMatchObject({ id: 'retry', label: 'Try again' });
    expect(text(lost)).toBe('T07 writing code');
  });

  test('more menu: pause, stop, usage, cap, add features; pause and stop follow the phase', () => {
    const idle = runHeadline(input());
    expect(idle.menu.map((m) => m.label)).toEqual([
      'Pause after the current steps',
      'Stop now…',
      'Usage and cost',
      'Spending cap…',
      'Add features…',
    ]);
    expect(idle.menu.filter((m) => m.disabled).map((m) => m.id)).toEqual(['pause', 'stop']);
    const running = runHeadline(input({ status: status({ phase: 'running' }) }));
    expect(running.menu.filter((m) => m.disabled)).toEqual([]);
  });

  test('the acceptance line is plain words', () => {
    const base = { round: 2, phase: 'fixing', percent: 70, critical: 1, major: 0, minor: 4 };
    expect(acceptanceCaption(base)).toBe('Final try-out, round 2 · 70% works · 1 serious problem');
    expect(acceptanceCaption({ ...base, critical: 0, major: 0 })).toContain('no serious problems');
    expect(acceptanceCaption({ ...base, percent: null })).toContain('not measured yet');
  });

  test('countRequests counts each subject once, including what the status reports', () => {
    expect(countRequests(['T06', 'T06', 'spend-cap'], null)).toBe(2);
    expect(
      countRequests(['T06'], status({ awaiting_human: ['T06', 'T09'], waiting_subjects: ['acceptance:round-1'] })),
    ).toBe(3);
  });
});

test.describe('words', () => {
  test('step words follow the glossary', () => {
    expect(stepWords('make_it_red')).toBe('writing tests');
    expect(stepWords('make_it_green')).toBe('writing code');
    expect(stepWords('perform_qa')).toBe('running checks');
    expect(stepWords('merge_gate_failed')).toBe('sorting out a merge problem');
    expect(stepWords('custom_step_name')).toBe('custom step name');
    expect(stepWords('review', 'Peer review')).toBe('peer review');
    expect(stepNoun('make_it_green')).toBe('Write code');
    expect(stepNoun('some_step')).toBe('Some step');
  });

  test('elapsed time', () => {
    expect(formatElapsed(20)).toBe('under 1 min');
    expect(formatElapsed(3 * 60 + 5)).toBe('3 min');
    expect(formatElapsed(72 * 60)).toBe('1 h 12 min');
    expect(formatElapsed(2 * 3600)).toBe('2 h');
  });
});
