import { useCallback, useState } from 'react';
import { errorWords, type ErrorWords } from '../utils/errorWords';

/**
 * The errors of actions that have no place of their own, kept by scope so each surface owns what
 * it shows (design spec C9). `report` puts an error into words once, when it happens; a later
 * success of the same action calls `clear`. The same scope replaces its old message.
 */
export function useActionError() {
  const [errors, setErrors] = useState<Record<string, ErrorWords>>({});
  const report = useCallback((scope: string, err: unknown, doing: string) => {
    setErrors((prev) => ({ ...prev, [scope]: errorWords(err, doing) }));
  }, []);
  const clear = useCallback((scope: string) => {
    setErrors((prev) => {
      if (!(scope in prev)) return prev;
      const next = { ...prev };
      delete next[scope];
      return next;
    });
  }, []);
  const clearAll = useCallback(() => setErrors({}), []);
  return { errors, report, clear, clearAll };
}
