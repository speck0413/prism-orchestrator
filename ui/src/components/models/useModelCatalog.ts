// One model list per project, shared by every picker and chip: the tools found on this computer
// and each tool's models. It loads from the cache first, then refreshes in the background.
import { useCallback, useEffect, useState } from 'react';
import { detectHarnesses, listModelEntries } from '../../api/prismClient';
import { rawErrorText } from '../../utils/errorWords';
import type { HarnessInfo, ModelEntry } from '../../types/prism';

export interface ModelCatalogState {
  entries: ModelEntry[];
  harnesses: HarnessInfo[];
  /** Nothing is known yet (the first cache read has not finished). */
  loading: boolean;
  /** A refresh is running. */
  refreshing: boolean;
  /** Looking for the tools failed: the raw text, for the plain-words message. Null when it worked. */
  error?: string | null;
}

const EMPTY: ModelCatalogState = { entries: [], harnesses: [], loading: true, refreshing: false };
const STALE_MS = 5000;

interface Store {
  state: ModelCatalogState;
  listeners: Set<() => void>;
  fetchedAt: number;
  inflight: Promise<void> | null;
  /** Ids a person typed by hand, remembered for this session. */
  typed: Set<string>;
}

const stores = new Map<string, Store>();

function storeFor(root: string | undefined): Store {
  const key = root ?? '';
  let s = stores.get(key);
  if (!s) {
    s = { state: EMPTY, listeners: new Set(), fetchedAt: 0, inflight: null, typed: new Set() };
    stores.set(key, s);
  }
  return s;
}

function publish(s: Store, patch: Partial<ModelCatalogState>) {
  s.state = { ...s.state, ...patch };
  s.listeners.forEach((l) => l());
}

async function load(root: string | undefined, refresh: boolean): Promise<void> {
  const s = storeFor(root);
  if (s.inflight) return s.inflight;
  const run = async () => {
    let detectError: string | null = null;
    const harnesses = await detectHarnesses(refresh, root).catch((err: unknown) => {
      detectError = rawErrorText(err);
      return [] as HarnessInfo[];
    });
    const found = harnesses.filter((h) => h.found).map((h) => h.name);
    const typed = [...s.typed];
    const fetchAll = (cacheOnly: boolean, force: boolean) =>
      Promise.all(
        found.map((name) =>
          listModelEntries(force, root, name, cacheOnly, typed).catch(() => [] as ModelEntry[]),
        ),
      ).then((lists) => lists.flat());
    if (s.state.loading) {
      // Cache first: nothing is started.
      const cached = await fetchAll(true, false);
      publish(s, { harnesses, entries: cached, loading: false, refreshing: true, error: detectError });
    } else {
      publish(s, { harnesses, refreshing: true, error: detectError });
    }
    const fresh = await fetchAll(false, refresh);
    s.fetchedAt = Date.now();
    publish(s, { entries: fresh, refreshing: false });
  };
  s.inflight = run()
    .catch((err: unknown) => publish(s, { loading: false, refreshing: false, error: rawErrorText(err) }))
    .finally(() => {
      s.inflight = null;
    });
  return s.inflight;
}

export function rememberTypedModel(root: string | undefined, id: string) {
  storeFor(root).typed.add(id);
}

export function isTypedModel(root: string | undefined, id: string): boolean {
  return storeFor(root).typed.has(id);
}

/** The list may have changed (a refresh, a saved policy): pickers on screen read it again, the rest on mount. */
export function invalidateModelCatalog() {
  stores.forEach((s, key) => {
    s.fetchedAt = 0;
    if (s.listeners.size > 0) void load(key === '' ? undefined : key, false);
  });
}

export function useModelCatalog(root?: string): ModelCatalogState & {
  refresh: () => Promise<void>;
  revalidate: () => void;
} {
  const store = storeFor(root);
  const [state, setState] = useState(store.state);
  useEffect(() => {
    const s = storeFor(root);
    const sync = () => setState(s.state);
    s.listeners.add(sync);
    sync();
    if (Date.now() - s.fetchedAt > STALE_MS) void load(root, false);
    return () => {
      s.listeners.delete(sync);
    };
  }, [root]);
  const refresh = useCallback(() => load(root, true), [root]);
  // Opening a picker always looks again (the cache answers at once; the tool is asked behind it).
  const revalidate = useCallback(() => {
    void load(root, false);
  }, [root]);
  return { ...state, refresh, revalidate };
}
