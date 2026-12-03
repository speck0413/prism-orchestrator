// The three ways to show a document (design spec I1) and which one a file opens in.
export type DocMode = 'source' | 'live' | 'read';

export const MODE_LABEL: Record<DocMode, string> = { source: 'Source', live: 'Live preview', read: 'Reading' };
export const MODE_HINT: Record<DocMode, string> = {
  source: 'Every character as typed',
  live: 'Formatted as you type. The marks show where you are editing',
  read: 'Formatted. Cannot be changed by accident',
};

const STORE_KEY = 'prism.documentMode.v1';
/** The mode each file was last shown in during this session. */
const perFile = new Map<string, DocMode>();

const isMode = (v: unknown): v is DocMode => v === 'source' || v === 'live' || v === 'read';

/** The file's own mode this session, else the last mode the person used (Reading is never inherited), else Live preview. */
export function initialMode(path: string): DocMode {
  const own = perFile.get(path);
  if (own) return own;
  try {
    const stored = window.localStorage.getItem(STORE_KEY);
    if (isMode(stored) && stored !== 'read') return stored;
  } catch {
    /* storage can be unavailable */
  }
  return 'live';
}

export function rememberMode(path: string, mode: DocMode): void {
  perFile.set(path, mode);
  if (mode === 'read') return;
  try {
    window.localStorage.setItem(STORE_KEY, mode);
  } catch {
    /* storage can be unavailable */
  }
}

/** Ctrl+E: Live preview or Source becomes Reading; Reading goes back to the mode before it. */
export function toggleRead(mode: DocMode, lastEditing: DocMode): DocMode {
  return mode === 'read' ? lastEditing : 'read';
}
