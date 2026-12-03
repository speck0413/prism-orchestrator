// URL policy for formatted text (design spec I8). Pure functions, no DOM, so tests import them directly.
// Documents and agent output are untrusted: only http, https and mailto leave the app, a relative path
// stays inside the project, and every other scheme (javascript:, data:, file:, vbscript:, ...) is blocked.

export type LinkAction =
  | { kind: 'external'; url: string }
  | { kind: 'project'; path: string; fragment: string }
  | { kind: 'anchor'; id: string }
  | { kind: 'blocked'; reason: string };

const EXTERNAL_SCHEMES = new Set(['http', 'https', 'mailto']);

/** Folder part of a project-relative file path ("docs/PRD.md" gives "docs"). */
export function dirOf(path: string): string {
  const i = path.lastIndexOf('/');
  return i < 0 ? '' : path.slice(0, i);
}

/**
 * Decide what a link may do. `baseDir` is the project-relative folder of the document that holds the
 * link ("" for the project root). Never throws.
 */
export function classifyLink(href: string, baseDir = ''): LinkAction {
  const raw = (href ?? '').trim();
  if (!raw) return { kind: 'blocked', reason: 'empty address' };
  // Browsers ignore tabs, newlines and other control characters inside a scheme ("java\nscript:").
  const compact = stripInvisible(raw);
  const scheme = /^([a-zA-Z][a-zA-Z0-9+.-]*):/.exec(compact);
  if (scheme) {
    const name = scheme[1].toLowerCase();
    if (!EXTERNAL_SCHEMES.has(name)) return { kind: 'blocked', reason: `${name}: addresses are not opened` };
    try {
      const url = new URL(compact);
      if (name !== 'mailto' && !url.hostname) return { kind: 'blocked', reason: 'no host' };
      return { kind: 'external', url: url.href };
    } catch {
      return { kind: 'blocked', reason: 'not a valid address' };
    }
  }
  if (compact.startsWith('//') || compact.startsWith('\\\\')) return { kind: 'blocked', reason: 'network path' };
  if (compact.startsWith('#')) return { kind: 'anchor', id: safeDecode(compact.slice(1)) };

  const hashAt = raw.indexOf('#');
  const fragment = hashAt >= 0 ? safeDecode(raw.slice(hashAt + 1)) : '';
  let pathPart = hashAt >= 0 ? raw.slice(0, hashAt) : raw;
  const queryAt = pathPart.indexOf('?');
  if (queryAt >= 0) pathPart = pathPart.slice(0, queryAt);
  pathPart = safeDecode(pathPart.trim()).replace(/\\/g, '/');
  if (!pathPart) return { kind: 'blocked', reason: 'empty path' };
  if (hasControl(pathPart)) return { kind: 'blocked', reason: 'control characters in path' };

  const out: string[] = pathPart.startsWith('/') ? [] : baseDir.split('/').filter(Boolean);
  for (const seg of pathPart.split('/')) {
    if (seg === '' || seg === '.') continue;
    if (seg === '..') {
      if (out.length === 0) return { kind: 'blocked', reason: 'outside the project' };
      out.pop();
    } else {
      out.push(seg);
    }
  }
  if (out.length === 0) return { kind: 'blocked', reason: 'empty path' };
  return { kind: 'project', path: out.join('/'), fragment };
}

/** Remove characters browsers ignore inside a scheme: controls, spaces and zero-width marks. */
function stripInvisible(s: string): string {
  let out = '';
  for (const ch of s) {
    const c = ch.codePointAt(0)!;
    const invisible = c <= 0x20 || (c >= 0x7f && c <= 0x9f) || (c >= 0x200b && c <= 0x200f) || c === 0x2028 || c === 0x2029 || c === 0xfeff;
    if (!invisible) out += ch;
  }
  return out;
}

function hasControl(s: string): boolean {
  for (const ch of s) if (ch.codePointAt(0)! < 0x20) return true;
  return false;
}

function safeDecode(s: string): string {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
}

/** Open an address in the system browser: the opener plugin in the desktop app, a new tab in the preview. */
export async function openExternal(url: string): Promise<void> {
  const action = classifyLink(url);
  if (action.kind !== 'external') return;
  const { isDesktopRuntime } = await import('../api/prismClient');
  if (isDesktopRuntime()) {
    const { openUrl } = await import('@tauri-apps/plugin-opener');
    await openUrl(action.url);
  } else {
    window.open(action.url, '_blank', 'noopener,noreferrer');
  }
}
