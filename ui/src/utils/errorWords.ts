// Plain words for failures (design spec C9, audit 7.6). The backend reports errors as text; this
// turns the ones it is known to send into one sentence that says what did not happen and one
// suggestion for what to do next. The raw text always travels along as `details`, for the
// collapsed "Details" part of an inline error. Nothing here throws away what the backend said.

export type ErrorKind =
  | 'auth'
  | 'not_found'
  | 'usage_limit'
  | 'network'
  | 'permission'
  | 'git_lock'
  | 'dag_invalid'
  | 'workspace_damaged'
  | 'timeout'
  | 'unknown';

export interface ErrorWords {
  kind: ErrorKind;
  /** One plain sentence saying what did not happen. */
  sentence: string;
  /** One suggested action, as a short sentence. */
  suggestion: string;
  /** The raw text the backend gave, for the closed "Details". */
  details: string;
}

/** The text of whatever was thrown. */
export function rawErrorText(err: unknown): string {
  if (err instanceof Error) return err.message;
  if (typeof err === 'string') return err;
  if (err && typeof err === 'object') {
    const message = (err as { message?: unknown }).message;
    if (typeof message === 'string') return message;
    try {
      return JSON.stringify(err);
    } catch {
      return String(err);
    }
  }
  return String(err);
}

/** "starting the build" -> "Something went wrong while starting the build." */
function fallbackSentence(doing: string): string {
  const what = doing.trim().replace(/[.\s]+$/, '');
  return what ? `Something went wrong while ${what}.` : 'Something went wrong.';
}

/** The ticket a "lives entirely in one layer" style message is about, when it names one. */
function ticketIn(text: string): string | null {
  const m = text.match(/ticket '([^']+)'/);
  return m ? m[1] : null;
}

interface Rule {
  kind: ErrorKind;
  test: RegExp;
  words: (raw: string, doing: string) => { sentence: string; suggestion: string };
}

// Order matters: the first rule that matches wins, so the specific ones come first.
const RULES: Rule[] = [
  {
    kind: 'dag_invalid',
    test: /lives entirely in one layer|cycle detected in ticket DAG|depends on unknown ticket|duplicate ticket id|unknown architectural layer|uses disallowed or unavailable model/i,
    words: (raw) => {
      const id = ticketIn(raw);
      const which = id ? `Ticket ${id}` : 'One ticket';
      if (/lives entirely in one layer/i.test(raw)) {
        return {
          sentence: `${which} only touches one part of the product, and every ticket has to touch at least two.`,
          suggestion: 'Ask the planner to widen or merge that ticket, then check the plan again.',
        };
      }
      if (/cycle detected/i.test(raw)) {
        return {
          sentence: 'Two or more tickets wait on each other, so none of them could ever start.',
          suggestion: 'Ask the planner to break the loop, then check the plan again.',
        };
      }
      if (/disallowed or unavailable model/i.test(raw)) {
        return {
          sentence: `${which} names an AI model this project is not allowed to use.`,
          suggestion: 'Pick another model for it in Settings, then try again.',
        };
      }
      return {
        sentence: 'The plan does not fit together.',
        suggestion: 'Ask the planner to fix it, then check the plan again.',
      };
    },
  },
  {
    kind: 'workspace_damaged',
    test: /failed to (parse|read) ticket DAG|tickets-dag\.json|prism\.config\.toml|failed to parse (config|configuration)|invalid (config|configuration)/i,
    words: () => ({
      sentence: 'Something in the project’s files looks damaged or unreadable.',
      suggestion: 'Nothing was changed. Open another folder, or share the details with whoever set the project up.',
    }),
  },
  {
    kind: 'git_lock',
    test: /index\.lock|unable to create '[^']*\.lock'|another git process|\.git\/[^ ]*\.lock/i,
    words: () => ({
      sentence: 'Another program is using this project’s git history right now.',
      suggestion: 'Wait a moment and try again. If it keeps happening, close other git tools that have this folder open.',
    }),
  },
  {
    kind: 'usage_limit',
    test: /usage limit|rate[ _-]?limit|quota|too many requests|\b429\b|overloaded/i,
    words: () => ({
      sentence: 'The AI service says its usage limit has been reached.',
      suggestion: 'Wait for the limit to reset, or choose another AI tool in Settings.',
    }),
  },
  {
    kind: 'auth',
    test: /not logged in|please (log|sign) in|authentication[_ ]?error|invalid api key|unauthorized|token has expired|credentials|not authenticated|\b401\b|\b403\b.*forbidden|publickey/i,
    words: () => ({
      sentence: 'PRISM could not sign in to the AI tool.',
      suggestion: 'Sign in to the tool in a terminal, then try again.',
    }),
  },
  {
    kind: 'permission',
    test: /permission denied|access is denied|operation not permitted|read-only file system|\(os error 13\)|\(os error 5\)|not writable|cannot write to/i,
    words: () => ({
      sentence: 'PRISM is not allowed to change that file or folder.',
      suggestion: 'Choose a folder you own, or fix its permissions, then try again.',
    }),
  },
  {
    kind: 'not_found',
    test: /no such file or directory|os error 2\b|\(os error 3\)|cannot find the (file|path)|not found|does not exist|no longer exists|enoent/i,
    words: () => ({
      sentence: 'PRISM could not find what it was looking for. It may have been moved or deleted.',
      suggestion: 'Check that the folder or file is still there, or choose it again.',
    }),
  },
  {
    kind: 'timeout',
    test: /timed out|timeout/i,
    words: () => ({
      sentence: 'It took too long, so PRISM stopped waiting.',
      suggestion: 'Try again in a moment.',
    }),
  },
  {
    kind: 'network',
    test: /network|connection (refused|reset|closed)|could not resolve|\bdns\b|unreachable|offline|failed to fetch|econn|tcp connect|\bssl\b|certificate/i,
    words: () => ({
      sentence: 'PRISM could not reach the service over the network.',
      suggestion: 'Check your internet connection, then try again.',
    }),
  },
];

/**
 * One plain sentence and one suggestion for a failure. `doing` finishes the sentence "Something
 * went wrong while ...", for example "starting the build"; it is used when the error is not one
 * the mapper knows.
 */
export function errorWords(err: unknown, doing: string): ErrorWords {
  const details = rawErrorText(err).trim();
  for (const rule of RULES) {
    if (rule.test.test(details)) {
      const { sentence, suggestion } = rule.words(details, doing);
      return { kind: rule.kind, sentence, suggestion, details };
    }
  }
  return {
    kind: 'unknown',
    sentence: fallbackSentence(doing),
    suggestion: 'Try again. If it keeps happening, open Details and share them with whoever supports you.',
    details,
  };
}
