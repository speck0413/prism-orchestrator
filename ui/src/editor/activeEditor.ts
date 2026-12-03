// The document editor the Format and File ribbon commands act on: the one whose tab is showing (it keeps being the
// one when focus moves to the ribbon, because ribbon buttons do not take focus). The editor publishes what the
// ribbon needs to draw itself (mode, unsaved changes, the marks at the caret) and the shell asks it to run a command.
import { NO_MARKS, type DocMarks } from './docMarks';
import type { DocMode } from './extensions/modes';

export type DocOp =
  | 'bold'
  | 'italic'
  | 'strike'
  | 'code'
  | 'link'
  | 'heading-0'
  | 'heading-1'
  | 'heading-2'
  | 'heading-3'
  | 'bullets'
  | 'numbers'
  | 'tasks'
  | 'quote'
  | 'table'
  | 'diagram-flowchart'
  | 'diagram-sequence'
  | 'diagram-timeline'
  | 'diagram-empty'
  | 'callout-note'
  | 'callout-tip'
  | 'callout-warning'
  | 'code-block'
  | 'picture'
  | 'rule'
  | 'task-toggle'
  | 'clear'
  | 'table-tidy'
  | 'mode-source'
  | 'mode-live'
  | 'mode-read'
  | 'find'
  | 'replace'
  | 'copy-path'
  | 'reload'
  | 'open-as-code'
  /** Put the caret back in the text (after a ribbon menu closed and handed the focus elsewhere). */
  | 'focus';

export interface ActiveDoc {
  path: string;
  mode: DocMode;
  dirty: boolean;
  /** The text itself has keyboard focus (false while focus is on the ribbon or in a popover). */
  focused: boolean;
  marks: DocMarks;
}

interface Handle {
  path: string;
  run: (op: DocOp) => void;
}

let handle: Handle | null = null;
let snapshot: ActiveDoc | null = null;
const listeners = new Set<() => void>();

function emit() {
  for (const l of listeners) l();
}

export function subscribeActiveDoc(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function getActiveDoc(): ActiveDoc | null {
  return snapshot;
}

/** The editor whose tab is showing becomes the one the ribbon acts on. Returns the way to stop. */
export function activateEditor(next: Handle, state: ActiveDoc): () => void {
  handle = next;
  snapshot = state;
  emit();
  return () => {
    if (handle === next) {
      handle = null;
      snapshot = null;
      emit();
    }
  };
}

const sameMarks = (a: DocMarks, b: DocMarks) => (Object.keys(NO_MARKS) as (keyof DocMarks)[]).every((k) => a[k] === b[k]);

/** The active editor tells the ribbon what changed. Ignored from an editor that is not the active one. */
export function publishDoc(path: string, state: ActiveDoc): void {
  if (!handle || handle.path !== path) return;
  const cur = snapshot;
  if (cur && cur.mode === state.mode && cur.dirty === state.dirty && cur.focused === state.focused && sameMarks(cur.marks, state.marks)) return;
  snapshot = state;
  emit();
}

/** Run a Format or File command on the active editor. False when there is none. */
export function runDocOp(op: DocOp): boolean {
  if (!handle) return false;
  handle.run(op);
  return true;
}
