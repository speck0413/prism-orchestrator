// When PRISM asks for attention outside its own window (taskbar flash and a system
// notification). Pure rules, so they are tested without a browser: never while the window is
// focused, only when the build starts needing the person or finishes, and a burst of requests
// gives one alert (a quiet gap is needed before the next one).

export type AlertKind = 'needs' | 'finished';

export interface AttentionSample {
  /** The run header's state word id ('needs', 'finished', ...). */
  state: string;
  /** Distinct requests for a person. */
  requests: number;
  /** The window has focus. */
  focused: boolean;
  /** The Settings switch. */
  enabled: boolean;
  /** Milliseconds, any monotonic-enough clock. */
  now: number;
}

export interface AlertMessage {
  kind: AlertKind;
  title: string;
  body: string;
}

/** A burst of requests counts as one: the next alert waits for this much quiet. */
export const QUIET_MS = 15_000;

export class AttentionGate {
  private prevState: string | null = null;
  private prevRequests = 0;
  private lastEvent: Partial<Record<AlertKind, number>> = {};

  constructor(private readonly quietMs: number = QUIET_MS) {}

  /**
   * Feed one reading of the run. Returns the alert to raise now, or null. The first reading
   * only sets the baseline, so opening a project that already waits does not alert.
   */
  observe(sample: AttentionSample, firstRequest?: string | null): AlertMessage | null {
    const first = this.prevState === null;
    let kind: AlertKind | null = null;
    if (!first) {
      if (sample.state === 'needs' && (this.prevState !== 'needs' || sample.requests > this.prevRequests)) {
        kind = 'needs';
      } else if (sample.state === 'finished' && this.prevState !== 'finished') {
        kind = 'finished';
      }
    }
    this.prevState = sample.state;
    this.prevRequests = sample.requests;
    if (!kind) return null;

    // Every event, alerted or not, restarts the quiet period of its kind.
    const last = this.lastEvent[kind];
    this.lastEvent[kind] = sample.now;
    if (sample.focused || !sample.enabled) return null;
    if (last !== undefined && sample.now - last < this.quietMs) return null;

    if (kind === 'needs') {
      const n = sample.requests;
      return {
        kind,
        title: n === 1 ? 'PRISM needs you' : `PRISM needs you (${n})`,
        body: firstRequest || (n === 1 ? 'One request is waiting for your answer.' : `${n} requests are waiting for your answer.`),
      };
    }
    return { kind, title: 'PRISM finished building', body: 'Everything passed its checks.' };
  }
}
