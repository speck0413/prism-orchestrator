// The headings of the document showing, for the Specification view's "On this page" list. The editor publishes
// what it has (and which heading is at the top of the screen) and answers a request to jump to one.
import { useSyncExternalStore } from 'react';

export interface OutlineItem {
  /** 1 to 6. */
  level: number;
  text: string;
  /** Character offset of the start of the heading line. */
  from: number;
}

export interface OutlineState {
  path: string;
  items: OutlineItem[];
  /** Index into `items` of the heading at the top of the screen; -1 before the first heading. */
  current: number;
}

interface Handle {
  path: string;
  jump: (index: number) => void;
}

const EMPTY: OutlineState = { path: '', items: [], current: -1 };
let state: OutlineState = EMPTY;
let handle: Handle | null = null;
const listeners = new Set<() => void>();
const emit = () => listeners.forEach((l) => l());

/** Headings of a Markdown text: ATX lines (`# Title`) outside fenced code. */
export function parseOutline(text: string): OutlineItem[] {
  const out: OutlineItem[] = [];
  let fence: string | null = null;
  let offset = 0;
  for (const line of text.split('\n')) {
    const f = /^ {0,3}(`{3,}|~{3,})/.exec(line);
    if (f) {
      if (fence === null) fence = f[1][0];
      else if (f[1][0] === fence) fence = null;
    } else if (fence === null) {
      const m = /^ {0,3}(#{1,6})[ \t]+(.*?)[ \t]*#*[ \t]*$/.exec(line);
      if (m && m[2]) out.push({ level: m[1].length, text: m[2].replace(/[*_`]/g, ''), from: offset });
    }
    offset += line.length + 1;
  }
  return out;
}

export function publishOutline(next: OutlineState): void {
  const a = state;
  if (
    a.path === next.path &&
    a.current === next.current &&
    a.items.length === next.items.length &&
    a.items.every((x, i) => x.text === next.items[i].text && x.level === next.items[i].level && x.from === next.items[i].from)
  )
    return;
  state = next;
  emit();
}

export function registerOutlineNav(next: Handle): () => void {
  handle = next;
  return () => {
    if (handle === next) {
      handle = null;
      state = EMPTY;
      emit();
    }
  };
}

export function jumpToHeading(index: number): void {
  handle?.jump(index);
}

const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => listeners.delete(l);
};

export function useOutline(): OutlineState {
  return useSyncExternalStore(subscribe, () => state);
}
