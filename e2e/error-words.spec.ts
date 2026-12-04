import { expect, test } from '@playwright/test';
import { errorWords, rawErrorText } from '../ui/src/utils/errorWords';

// The plain-words mapper (design spec C9, audit 7.6): known backend errors become one sentence and
// one suggestion; anything else falls back to "Something went wrong while ..."; the raw text is always kept.
const known: [string, string, RegExp][] = [
  ['not logged in · Please run /login', 'auth', /sign in/],
  ['authentication_error: invalid api key', 'auth', /sign in/],
  ['Claude AI usage limit reached|1764000000', 'usage_limit', /usage limit/],
  ['rate_limit_error: Rate Limit reached for requests', 'usage_limit', /usage limit/],
  ["No such file or directory (os error 2)", 'not_found', /could not find/],
  ['D:\\Old\\Sketchpad: path not found (os error 3)', 'not_found', /could not find/],
  ['Permission denied (os error 13)', 'permission', /not allowed/],
  ["fatal: Unable to create '/p/.git/index.lock': File exists.", 'git_lock', /git history/],
  ['connection refused (os error 111)', 'network', /network/],
  ['operation timed out', 'timeout', /too long/],
  ["ticket 'T07' lives entirely in one layer: every slice (except a skeleton) must impact at least two architectural layers", 'dag_invalid', /Ticket T07 only touches one part/],
  ["cycle detected in ticket DAG involving 'T02'", 'dag_invalid', /wait on each other/],
  ["failed to parse ticket DAG file '/p/.prism/tickets-dag.json': expected value at line 1 column 1", 'workspace_damaged', /damaged or unreadable/],
];

test.describe('errorWords', () => {
  for (const [raw, kind, sentence] of known) {
    test(`${kind}: ${raw.slice(0, 40)}`, () => {
      const w = errorWords(new Error(raw), 'doing a thing');
      expect(w.kind).toBe(kind);
      expect(w.sentence).toMatch(sentence);
      expect(w.suggestion.length).toBeGreaterThan(10);
      // The raw text is kept for the closed Details, and is never part of the plain sentence.
      expect(w.details).toBe(raw);
      expect(w.sentence).not.toContain(raw);
    });
  }

  test('an unknown error says what was being done and keeps the raw text', () => {
    const w = errorWords(new Error('E_WEIRD 0x8007'), 'starting the build');
    expect(w.kind).toBe('unknown');
    expect(w.sentence).toBe('Something went wrong while starting the build.');
    expect(w.details).toBe('E_WEIRD 0x8007');
  });

  test('strings, objects and empty values are handled', () => {
    expect(rawErrorText('plain text')).toBe('plain text');
    expect(rawErrorText({ message: 'from an object' })).toBe('from an object');
    expect(rawErrorText({ code: 7 })).toBe('{"code":7}');
    expect(errorWords('permission denied', 'x').kind).toBe('permission');
    expect(errorWords(new Error(''), '').sentence).toBe('Something went wrong.');
  });

  test('a specific rule wins over a general one', () => {
    // Mentions both a missing file and the DAG: the project is damaged, which says more.
    const w = errorWords("failed to read ticket DAG file '/p/.prism/tickets-dag.json': No such file or directory (os error 2)", 'opening');
    expect(w.kind).toBe('workspace_damaged');
  });
});
