import { useCallback, useEffect, useRef, useState } from 'react';
import { listScopes, setScopeEnabled } from '../../api/prismClient';
import type { ScopeList, ScopeView } from '../../types/prism';

const EMPTY: ScopeList = { scopes: [], problems: [], waiting: {} };

function storageKey(root: string): string {
  return `prism-scope-shown:${root}`;
}

function readShown(root: string | null): string | null {
  if (!root) return null;
  try {
    return window.localStorage.getItem(storageKey(root));
  } catch {
    return null;
  }
}

/** The open project's scopes, which one the board shows (kept on this computer, per project) and
 *  the On/Off switch of each. `refreshKey` changes when the plan moves, so counts stay current. */
export function useScopes(root: string | null, refreshKey: string) {
  const [data, setData] = useState<ScopeList>(EMPTY);
  const [loaded, setLoaded] = useState(false);
  const [shown, setShownState] = useState<string | null>(() => readShown(root));
  const [toggleError, setToggleError] = useState<string | null>(null);
  const live = useRef(true);
  const rootRef = useRef(root);
  rootRef.current = root;

  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);

  const reload = useCallback(async (): Promise<void> => {
    const at = rootRef.current;
    if (!at) {
      setData(EMPTY);
      return;
    }
    try {
      const next = await listScopes(at);
      if (live.current && rootRef.current === at) {
        setData(next);
        setLoaded(true);
      }
    } catch {
      // A project with no readable scope files has none to show.
    }
  }, []);

  useEffect(() => {
    setShownState(readShown(root));
    setLoaded(false);
    setData(EMPTY);
  }, [root]);

  useEffect(() => {
    void reload();
  }, [root, refreshKey, reload]);

  const setShown = useCallback((id: string | null) => {
    setShownState(id);
    const at = rootRef.current;
    if (!at) return;
    try {
      if (id) window.localStorage.setItem(storageKey(at), id);
      else window.localStorage.removeItem(storageKey(at));
    } catch {
      // The choice then lasts until the window closes.
    }
  }, []);

  // A scope that no longer exists cannot be the one shown.
  const shownScope: ScopeView | null = data.scopes.find((s) => s.id === shown) ?? null;
  const effectiveShown = loaded && shown && !shownScope ? null : shown;

  const toggle = useCallback(
    async (id: string, on: boolean): Promise<void> => {
      const at = rootRef.current;
      if (!at) return;
      setToggleError(null);
      setData((prev) => ({ ...prev, scopes: prev.scopes.map((s) => (s.id === id ? { ...s, enabled: on } : s)) }));
      try {
        await setScopeEnabled(id, on, at);
      } catch (err) {
        setToggleError(err instanceof Error ? err.message : String(err));
      }
      await reload();
    },
    [reload],
  );

  return {
    scopes: data.scopes,
    problems: data.problems,
    waiting: data.waiting,
    loaded,
    shown: effectiveShown,
    shownScope: effectiveShown ? shownScope : null,
    setShown,
    toggle,
    toggleError,
    reload,
  };
}

export type ScopesController = ReturnType<typeof useScopes>;
