// What a person typed into "Add features" is kept per project, so closing the dialog and coming
// back finds it again (storage key `prism.addDraft.v1`, a map from project folder to its draft).
import { useCallback } from 'react';

const KEY = 'prism.addDraft.v1';

export interface AddDraft {
  description: string;
  constraints: string;
  included: string[];
  planningModel: string;
  executionModel: string;
}

export const EMPTY_DRAFT: AddDraft = {
  description: '',
  constraints: '',
  included: [],
  planningModel: '',
  executionModel: '',
};

function readAll(): Record<string, AddDraft> {
  try {
    const raw = window.localStorage.getItem(KEY);
    return raw ? (JSON.parse(raw) as Record<string, AddDraft>) : {};
  } catch {
    return {};
  }
}

function writeAll(all: Record<string, AddDraft>): void {
  try {
    window.localStorage.setItem(KEY, JSON.stringify(all));
  } catch {
    // Storage can be blocked; the dialog works without it.
  }
}

export function loadDraft(root: string): AddDraft {
  return { ...EMPTY_DRAFT, ...(readAll()[root] ?? {}) };
}

export function saveDraft(root: string, draft: AddDraft): void {
  const all = readAll();
  all[root] = draft;
  writeAll(all);
}

export function clearDraft(root: string): void {
  const all = readAll();
  delete all[root];
  writeAll(all);
}

/** The three draft calls bound together, for components that want them as one value. */
export function useAddDraft() {
  return {
    load: useCallback(loadDraft, []),
    save: useCallback(saveDraft, []),
    clear: useCallback(clearDraft, []),
  };
}
