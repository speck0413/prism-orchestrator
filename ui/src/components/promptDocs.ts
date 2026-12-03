// What the Prompts editor knows about a prompt file: the placeholders its documentation lists (the table in
// `.prism/prompts/README.md`), the ones the built-in text uses, and a line diff against the built-in version.
import type { GitDiffLine } from '../types/prism';
import { isKnownTag, tagVariable } from '../editor/extensions/templateTags';

const NAME = /^[A-Za-z_][\w.]*(?:\.\*)?$/;

/** Every `{{tag}}` in a text, in order (a tag may repeat). */
export function tagsIn(text: string): string[] {
  return [...text.matchAll(/\{\{[^{}\n]*\}\}/g)].map((m) => m[0]);
}

/** The values a text reads, each once, in order of first use. */
export function placeholdersIn(text: string): string[] {
  const seen: string[] = [];
  for (const tag of tagsIn(text)) {
    const name = tagVariable(tag);
    if (name && !seen.includes(name)) seen.push(name);
  }
  return seen;
}

/** The placeholders the README table documents for `relPath` (`.prism/prompts/slice/frame.md` matches the row for `slice/frame.md`). */
export function documentedPlaceholders(readme: string | null, relPath: string): string[] {
  if (!readme) return [];
  const file = relPath.replace(/^\.prism\/prompts\//, '');
  const out: string[] = [];
  for (const line of readme.split('\n')) {
    if (!line.startsWith('|')) continue;
    const cells = line.split('|').map((c) => c.trim());
    // ['', files, used for, placeholders, '']
    if (cells.length < 5) continue;
    const files = [...cells[1].matchAll(/`([^`]+)`/g)].map((m) => m[1]);
    if (!files.includes(file)) continue;
    for (const m of cells[3].matchAll(/`([^`]+)`/g)) {
      const name = m[1].trim();
      if (NAME.test(name) && !out.includes(name)) out.push(name);
    }
  }
  return out;
}

/** What a file may use: its documented placeholders plus whatever the built-in text of the file reads. */
export function knownPlaceholders(readme: string | null, relPath: string, builtIn: string | null): string[] {
  const out = documentedPlaceholders(readme, relPath);
  for (const name of builtIn ? placeholdersIn(builtIn) : []) if (!out.includes(name)) out.push(name);
  return out;
}

/** The names `text` reads that `known` does not allow. */
export function unknownPlaceholders(text: string, known: string[]): string[] {
  const set = new Set(known);
  return placeholdersIn(text).filter((name) => !isKnownTag(name, set));
}

/** A line diff (`old` -> `new`) in the shape the Changes drawer's side-by-side view takes. */
export function diffLines(oldText: string, newText: string): GitDiffLine[] {
  const a = oldText.split('\n');
  const b = newText.split('\n');
  if (a[a.length - 1] === '') a.pop();
  if (b[b.length - 1] === '') b.pop();
  const lcs: number[][] = Array.from({ length: a.length + 1 }, () => new Array<number>(b.length + 1).fill(0));
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      lcs[i][j] = a[i] === b[j] ? lcs[i + 1][j + 1] + 1 : Math.max(lcs[i + 1][j], lcs[i][j + 1]);
    }
  }
  const out: GitDiffLine[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      out.push({ kind: 'context', old_line: i + 1, new_line: j + 1, content: a[i] });
      i++;
      j++;
    } else if (i < a.length && (j === b.length || lcs[i + 1][j] >= lcs[i][j + 1])) {
      out.push({ kind: 'removed', old_line: i + 1, new_line: null, content: a[i] });
      i++;
    } else {
      out.push({ kind: 'added', old_line: null, new_line: j + 1, content: b[j] });
      j++;
    }
  }
  return out;
}
