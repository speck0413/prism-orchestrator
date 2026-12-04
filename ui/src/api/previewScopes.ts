// The browser preview's stand-in for the scope backend: a kernel-like repository tree of 92,318
// files, scopes kept per project folder, and a "Check this scope" that runs the scope's own
// commands (a command containing "fail" fails). Only the browser preview uses this file; in the
// app the same calls reach Rust.
import type {
  Scope,
  ScopeCheckEvent,
  ScopeCheckReport,
  ScopeCheckStep,
  ScopeList,
  ScopeNeed,
  ScopeSuggestion,
  ScopeTreeNode,
  ScopeView,
  Ticket,
} from '../types/prism';

type Dir = { files: number; dirs?: Record<string, Dir>; leaf?: string[] };

/** A small kernel: folder name to its file count and children. Counts add up to the total. */
const REPO: Record<string, Dir> = {
  arch: { files: 17450, dirs: { x86: { files: 9100 }, arm64: { files: 4200 }, riscv: { files: 4150 } } },
  block: { files: 190 },
  crypto: { files: 340 },
  Documentation: { files: 9870 },
  drivers: {
    files: 35120,
    dirs: {
      gpu: { files: 7480 },
      net: { files: 6920, dirs: { ethernet: { files: 4100 }, wireless: { files: 2820 } } },
      pci: { files: 310 },
      scsi: { files: 1820 },
      tty: { files: 420, dirs: { serial: { files: 190 }, vt: { files: 230 } } },
      usb: {
        files: 1980,
        dirs: {
          class: { files: 14 },
          core: { files: 52 },
          dwc3: { files: 64 },
          serial: { files: 128, leaf: ['ftdi_sio.c', 'option.c', 'usb-serial.c', 'Kconfig', 'Makefile'] },
        },
      },
      other: { files: 16190 },
    },
  },
  fs: { files: 4400, dirs: { ext4: { files: 120, leaf: ['fast_commit.c', 'inode.c', 'Kconfig'] }, btrfs: { files: 150 }, other: { files: 4130 } } },
  include: { files: 9200, dirs: { linux: { files: 6100, dirs: { usb: { files: 90 } } }, other: { files: 3100 } } },
  kernel: { files: 1600 },
  mm: { files: 520 },
  net: { files: 2400 },
  scripts: { files: 1200 },
  tools: { files: 4300 },
  other: { files: 5724 },
};
const TOP_FILES = ['Kconfig', 'MAINTAINERS', 'Makefile', 'README'];

export const PREVIEW_REPO_FILES = Object.values(REPO).reduce((n, d) => n + d.files, 0) + TOP_FILES.length;

function dirAt(path: string): Dir | null {
  if (!path) return { files: PREVIEW_REPO_FILES, dirs: REPO };
  let cur: Dir | undefined = { files: 0, dirs: REPO };
  for (const part of path.split('/')) {
    cur = cur?.dirs?.[part];
    if (!cur) return null;
  }
  return cur;
}

export function previewTree(dir: string): ScopeTreeNode[] {
  const clean = dir.replace(/^\/+|\/+$/g, '');
  const here = dirAt(clean);
  if (!here) throw new Error(`\`${clean}\` is not in the repository.`);
  const prefix = clean ? `${clean}/` : '';
  const out: ScopeTreeNode[] = [];
  for (const [name, d] of Object.entries(here.dirs ?? {})) {
    out.push({ path: `${prefix}${name}`, name, is_dir: true, files: d.files });
  }
  const files = clean ? (here.leaf ?? []) : TOP_FILES;
  for (const name of files) out.push({ path: `${prefix}${name}`, name, is_dir: false, files: 1 });
  return out.sort((a, b) => Number(b.is_dir) - Number(a.is_dir) || a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
}

function allDirs(): { path: string; files: number }[] {
  const out: { path: string; files: number }[] = [];
  const walk = (dirs: Record<string, Dir>, prefix: string) => {
    for (const [name, d] of Object.entries(dirs)) {
      out.push({ path: `${prefix}${name}`, files: d.files });
      if (d.dirs) walk(d.dirs, `${prefix}${name}/`);
    }
  };
  walk(REPO, '');
  return out;
}

const STOP = new Set(['the', 'and', 'for', 'with', 'that', 'this', 'from', 'into', 'code', 'all', 'any', 'are', 'its', 'our', 'can', 'add', 'fix', 'new', 'use', 'work', 'part', 'make', 'files', 'file', 'folder', 'folders']);

/** The same idea as the backend: folder names that contain the words, best first. */
export function previewSuggest(text: string): ScopeSuggestion[] {
  const words = [
    ...new Set(
      text
        .toLowerCase()
        .split(/[^a-z0-9]+/)
        .filter((w) => w.length >= 3 && !STOP.has(w))
        .map((w) => (w.endsWith('s') && !w.endsWith('ss') && w.length > 3 ? w.slice(0, -1) : w)),
    ),
  ];
  const scored = allDirs()
    .map((d) => {
      const parts = d.path.toLowerCase().split('/');
      const last = parts.pop()!;
      const matched = words.filter((w) => last.includes(w));
      // A word that names a folder above counts too, as in the backend.
      const score = matched.reduce((n, w) => n + (last === w ? 3 : 2), 0) + words.filter((w) => parts.includes(w)).length;
      return { ...d, matched, score };
    })
    .filter((d) => d.score > 0)
    .sort((a, b) => b.score - a.score || a.path.split('/').length - b.path.split('/').length || a.path.localeCompare(b.path));
  const chosen: typeof scored = [];
  for (const c of scored) {
    if (chosen.some((k) => c.path.startsWith(`${k.path}/`) || k.path.startsWith(`${c.path}/`))) continue;
    chosen.push(c);
    if (chosen.length >= 8) break;
  }
  return chosen.map((c, i) => ({
    path: c.path,
    files: c.files,
    reason: `The folder name matches '${c.matched.join("', '")}' · ${c.files.toLocaleString()} file${c.files === 1 ? '' : 's'}`,
    tier: i < 3 ? 'change' : 'read',
  }));
}

export function previewNeed(path: string): ScopeNeed {
  const huge = /huge|kernel|linux/i.test(path);
  return huge
    ? { tracked_files: PREVIEW_REPO_FILES, required_above: 30000, needs_scope: true }
    : { tracked_files: 1200, required_above: 30000, needs_scope: false };
}

// ---- The scopes of each project folder -------------------------------------------------------

const store = new Map<string, Scope[]>();
let ticketsOf: (root: string) => Ticket[] = () => [];

export function bindPreviewTickets(getter: (root: string) => Ticket[]): void {
  ticketsOf = getter;
}

export function seedPreviewScopes(root: string, scopes: Scope[]): void {
  store.set(root, scopes.map((s) => structuredClone(s)));
}

function viewOf(root: string, s: Scope): ScopeView {
  const mine = ticketsOf(root).filter((t) => t.scope === s.id);
  const open = mine.filter((t) => t.status !== 'verified' && t.status !== 'superseded');
  const BUSY: Record<string, string> = { in_progress: 'Building', in_qa: 'Final checks', queued: 'Waiting', awaiting_human: 'Needs you', blocked: 'Stuck' };
  return {
    ...structuredClone(s),
    display_name: s.name.trim() || s.id,
    milestones: new Set(mine.map((t) => t.milestone_id)).size,
    tickets: mine.length,
    done: mine.length - open.length,
    unfinished: open.length,
    busy: open[0] ? (BUSY[open[0].status] ?? '') : '',
  };
}

export function previewScopeList(root: string): ScopeList {
  const scopes = (store.get(root) ?? []).map((s) => viewOf(root, s));
  const waiting: Record<string, string> = {};
  for (const sc of scopes) {
    if (sc.enabled !== false) continue;
    for (const t of ticketsOf(root)) {
      if (t.scope === sc.id && t.status === 'queued') {
        waiting[t.id] = `Its scope is switched off: ${t.id} waits until scope ${sc.display_name} is switched on again.`;
      }
    }
  }
  return { scopes, problems: [], waiting };
}

export function previewScopeGet(root: string, id: string): ScopeView {
  const s = (store.get(root) ?? []).find((x) => x.id === id);
  if (!s) throw new Error(`There is no scope \`${id}\`.`);
  return viewOf(root, s);
}

/** The refusals the backend gives, in the same words. */
export function previewSave(root: string, scope: Scope, isNew: boolean): { notes: string[] } {
  const list = store.get(root) ?? [];
  if (!/^[a-z0-9]+(-[a-z0-9]+)*$/.test(scope.id) || scope.id.length > 40) {
    throw new Error('That name cannot be turned into a scope id; use letters, numbers and dashes.');
  }
  if (isNew && list.some((s) => s.id === scope.id)) {
    throw new Error(`A scope \`${scope.id}\` already exists. Choose another name.`);
  }
  if (scope.change.length === 0) {
    throw new Error('A scope needs at least one folder PRISM may change; an empty scope would let nothing be built.');
  }
  const clash = scope.change.filter((p) => (scope.read ?? []).includes(p));
  if (clash.length > 0) throw new Error(`\`${clash[0]}\` is in both the folders PRISM may change and the folders it can read; a path is in exactly one.`);
  for (const p of [...scope.change, ...(scope.read ?? [])]) {
    if (!dirAt(p) && !TOP_FILES.includes(p)) throw new Error(`\`${p}\` is not in the repository's current tree.`);
  }
  const saved: Scope = { ...structuredClone(scope), name: scope.name.trim() || scope.id };
  store.set(root, [...list.filter((s) => s.id !== scope.id), saved].sort((a, b) => a.id.localeCompare(b.id)));
  const notes = list
    .filter((s) => s.id !== scope.id && s.change.some((c) => scope.change.includes(c)))
    .map((s) => `Some folders overlap with the scope \`${s.id}\`. That is safe, but usually a mistake.`);
  return { notes };
}

export function previewSetEnabled(root: string, id: string, on: boolean): void {
  const s = (store.get(root) ?? []).find((x) => x.id === id);
  if (!s) throw new Error(`There is no scope \`${id}\`.`);
  s.enabled = on;
}

export function previewRemove(root: string, id: string): void {
  const open = ticketsOf(root).filter((t) => t.scope === id && t.status !== 'verified' && t.status !== 'superseded');
  if (open.length > 0) {
    throw new Error(
      `Scope \`${id}\` still has ${open.length} unfinished ticket${open.length === 1 ? '' : 's'} (${open.slice(0, 5).map((t) => t.id).join(', ')}). Finish or remove them first, or switch the scope off instead.`,
    );
  }
  store.set(root, (store.get(root) ?? []).filter((s) => s.id !== id));
}

export async function previewCheck(
  root: string,
  id: string,
  onStep: (event: ScopeCheckEvent) => void,
): Promise<ScopeCheckReport> {
  const s = (store.get(root) ?? []).find((x) => x.id === id);
  if (!s) throw new Error(`There is no scope \`${id}\`.`);
  const steps: ScopeCheckStep[] = [];
  const plan: [ScopeCheckStep['phase'], string[]][] = [
    ['setup', s.checks?.setup ?? []],
    ['ticket', s.checks?.ticket ?? []],
    ['milestone', s.checks?.milestone ?? []],
  ];
  outer: for (const [phase, commands] of plan) {
    for (const command of commands) {
      onStep({ scope: id, command, state: 'running' });
      await new Promise((r) => setTimeout(r, 40));
      const passed = !/fail/i.test(command);
      onStep({ scope: id, command, state: passed ? 'passed' : 'failed' });
      steps.push({
        phase,
        command,
        exit_code: passed ? 0 : 2,
        passed,
        seconds: passed ? 1.4 : 0.6,
        output_tail: passed ? '' : 'make: *** No rule to make target \'scripts/Kbuild.include\'.  Stop.',
      });
      if (!passed) break outer;
    }
  }
  return { scope: id, checkout: s.checkout === 'full' ? 'full' : 'sparse', files_on_disk: 2140 + s.change.length * 120, steps };
}
