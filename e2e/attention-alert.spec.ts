import { expect, test } from '@playwright/test';
import { AttentionGate, QUIET_MS, type AttentionSample } from '../ui/src/utils/attentionAlert';

// When PRISM asks for attention outside its window: never while it is focused, only when the
// build starts needing the person or finishes, and a burst of requests is one alert.

const sample = (partial: Partial<AttentionSample>): AttentionSample => ({
  state: 'building',
  requests: 0,
  focused: false,
  enabled: true,
  now: 0,
  ...partial,
});

test.describe('AttentionGate', () => {
  test('the first reading is only a baseline: opening a project that already waits does not alert', () => {
    const gate = new AttentionGate();
    expect(gate.observe(sample({ state: 'needs', requests: 2 }))).toBeNull();
  });

  test('a build that starts needing you alerts once, with the first request in the body', () => {
    const gate = new AttentionGate();
    gate.observe(sample({ now: 0 }));
    const alert = gate.observe(sample({ state: 'needs', requests: 1, now: 1000 }), 'T05 wants to run a command');
    expect(alert).toEqual({ kind: 'needs', title: 'PRISM needs you', body: 'T05 wants to run a command' });
    // The same state on the next poll is not news.
    expect(gate.observe(sample({ state: 'needs', requests: 1, now: 3000 }))).toBeNull();
  });

  test('never while the window is focused, and a focused request does not alert later', () => {
    const gate = new AttentionGate();
    gate.observe(sample({ focused: true, now: 0 }));
    expect(gate.observe(sample({ state: 'needs', requests: 1, focused: true, now: 1000 }))).toBeNull();
    // Focus leaves with nothing new: still silent.
    expect(gate.observe(sample({ state: 'needs', requests: 1, focused: false, now: 3000 }))).toBeNull();
  });

  test('the Settings switch turns it off', () => {
    const gate = new AttentionGate();
    gate.observe(sample({ now: 0 }));
    expect(gate.observe(sample({ state: 'needs', requests: 1, enabled: false, now: 1000 }))).toBeNull();
  });

  test('a burst of requests gives one alert; a quiet gap allows the next', () => {
    const gate = new AttentionGate();
    gate.observe(sample({ now: 0 }));
    expect(gate.observe(sample({ state: 'needs', requests: 1, now: 1000 }))).not.toBeNull();
    // More requests keep arriving every few seconds: no further alert, and each one extends the quiet.
    for (let i = 2; i <= 6; i += 1) {
      expect(gate.observe(sample({ state: 'needs', requests: i, now: 1000 + i * 5000 }))).toBeNull();
    }
    // After a quiet gap of QUIET_MS a further request alerts again.
    const later = 1000 + 6 * 5000 + QUIET_MS + 1;
    const alert = gate.observe(sample({ state: 'needs', requests: 7, now: later }));
    expect(alert?.title).toBe('PRISM needs you (7)');
  });

  test('finishing alerts once, and not on the first reading', () => {
    const gate = new AttentionGate();
    expect(gate.observe(sample({ state: 'finished', now: 0 }))).toBeNull();
    const fresh = new AttentionGate();
    fresh.observe(sample({ state: 'building', now: 0 }));
    expect(fresh.observe(sample({ state: 'finished', now: 1000 }))?.title).toBe('PRISM finished building');
    expect(fresh.observe(sample({ state: 'finished', now: 3000 }))).toBeNull();
  });
});
