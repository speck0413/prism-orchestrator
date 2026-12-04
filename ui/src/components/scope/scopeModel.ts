// The plain rules of the scope picker, kept apart from the screen so they can be read at once:
// which tier a folder has (itself, through a folder above it, or through one below it), what
// ticking a box does, and the words and numbers shown around a scope.
import type { Scope, ScopeView, Ticket } from '../../types/prism';

export type Tier = 'change' | 'read';
export type TierState = 'on' | 'inherited' | 'partial' | 'off';

export interface Selection {
  change: string[];
  read: string[];
}

export function parentOf(path: string): string {
  const i = path.lastIndexOf('/');
  return i < 0 ? '' : path.slice(0, i);
}

/** Every folder above `path`, from the top: `a/b/c` gives `a` and `a/b`. */
export function ancestorsOf(path: string): string[] {
  const parts = path.split('/');
  return parts.slice(0, -1).map((_, i) => parts.slice(0, i + 1).join('/'));
}

export function tierState(path: string, list: string[]): TierState {
  if (list.includes(path)) return 'on';
  if (list.some((p) => path.startsWith(`${p}/`))) return 'inherited';
  if (list.some((p) => p.startsWith(`${path}/`))) return 'partial';
  return 'off';
}

/** Ticking a box. A ticked folder covers what is inside it, so what is inside is dropped from
 *  the same tier; a folder is in exactly one tier, so ticking it takes it out of the other. */
export function toggleTier(sel: Selection, path: string, tier: Tier): Selection {
  const other: Tier = tier === 'change' ? 'read' : 'change';
  const state = tierState(path, sel[tier]);
  if (state === 'inherited') return sel;
  if (state === 'on') return { ...sel, [tier]: sel[tier].filter((p) => p !== path) };
  return {
    ...sel,
    [tier]: [...sel[tier].filter((p) => !p.startsWith(`${path}/`)), path],
    [other]: sel[other].filter((p) => p !== path),
  } as Selection;
}

/** A scope id from the name: letters, numbers and single dashes, at most 40 characters. */
export function scopeIdFrom(name: string): string {
  return name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 40)
    .replace(/-+$/g, '');
}

export function formatFiles(n: number): string {
  return n.toLocaleString('en-US');
}

/** "1 of 5 tickets done · Building" */
export function scopeProgressLine(s: ScopeView): string {
  if (s.tickets === 0) return 'No tickets yet';
  const base = `${s.done} of ${s.tickets} ticket${s.tickets === 1 ? '' : 's'} done`;
  return s.busy ? `${base} · ${s.busy}` : base;
}

/** The scope that owns a ticket, when there is one. */
export function scopeOfTicket(t: Ticket, scopes: ScopeView[]): ScopeView | undefined {
  return t.scope ? scopes.find((s) => s.id === t.scope) : undefined;
}

/** A queued ticket does not start while its scope is switched off. */
export function waitsForScope(t: Ticket, scopes: ScopeView[]): ScopeView | undefined {
  const s = scopeOfTicket(t, scopes);
  return s && s.enabled === false && t.status === 'queued' ? s : undefined;
}

export const SCOPE_OFF_WORDS = 'Waiting: its scope is switched off';

/** Lines of a text box, trimmed, without empty ones. */
export function lines(text: string): string[] {
  return text
    .split('\n')
    .map((l) => l.trim())
    .filter(Boolean);
}

/** A scope as the picker holds it while it is being made. */
export interface Draft {
  id: string;
  name: string;
  description: string;
  change: string[];
  read: string[];
  build: string[];
  checks: string;
  setup: string;
  milestone: string;
  full: boolean;
  enabled: boolean;
}

export function emptyDraft(): Draft {
  return { id: '', name: '', description: '', change: [], read: [], build: [], checks: '', setup: '', milestone: '', full: false, enabled: true };
}

export function draftOf(s: Scope): Draft {
  return {
    id: s.id,
    name: s.name,
    description: s.description ?? '',
    change: [...s.change],
    read: [...(s.read ?? [])],
    build: [...(s.build ?? [])],
    checks: (s.checks?.ticket ?? []).join('\n'),
    setup: (s.checks?.setup ?? []).join('\n'),
    milestone: (s.checks?.milestone ?? []).join('\n'),
    full: s.checkout === 'full',
    enabled: s.enabled !== false,
  };
}

export function scopeOfDraft(d: Draft, base?: Scope): Scope {
  const checks = { setup: lines(d.setup), ticket: lines(d.checks), milestone: lines(d.milestone) };
  return {
    ...(base ?? {}),
    id: d.id,
    name: d.name.trim(),
    description: d.description.trim() || undefined,
    enabled: d.enabled,
    change: d.change,
    read: d.read,
    build: d.build,
    checkout: d.full ? 'full' : base?.checkout === 'full' ? null : (base?.checkout ?? null),
    checks,
  };
}
