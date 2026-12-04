import { expect, test, type Page } from '@playwright/test';
import { enter, SURFACES } from './surfaces';

// Wording (design spec F, audit 7.4): one word per concept, sentence case, no state ids or config
// keys. Every surface in e2e/surfaces.ts is opened in light mode and its visible text is checked
// against the banned list. The internal words survive only where the spec keeps them: in a
// closed-by-default "Details" and under Settings > Advanced.

/** Words the default UI never says (e2e/wording.spec.ts is the only place this list lives). */
export const BANNED: [RegExp, string][] = [
  [/\bwork-?spaces?\b/i, 'workspace (say project)'],
  [/\b(?:vertical )?slices?\b/i, 'slice (say ticket)'],
  [/\bharness(?:es)?\b/i, 'harness (say AI coding tool)'],
  [/\bPRDs?\b/, 'PRD (say specification)'],
  [/\bwaves?\b/i, 'wave (say milestone or round)'],
  [/\bverified\b/i, 'verified (say done or checked)'],
  [/\bescalat\w*/i, 'escalate (say stuck or needs you)'],
  [/\bincrements?\b/i, 'increment (say add features)'],
  [/\bextend(?:s|ed|ing)?\b/i, 'extend (say add features)'],
  [/\bDAGs?\b/, 'DAG (say plan)'],
  [/\bwork-?trees?\b/i, 'worktree (say work folder)'],
  [/\bMCP\b/, 'MCP (say tools)'],
  [/\bkanban\b/i, 'Kanban (say Board)'],
  [/\bgantt\b/i, 'Gantt (say Timeline)'],
  [/\binspector\b/i, 'Inspector (say Details)'],
  [/\bclones?\b/i, 'clone (say copy)'],
  [/\bsparse\b/i, 'sparse (say what is needed, or each ticket\'s folder)'],
  [/\brepos?\b/i, 'repo (say repository)'],
  [/\bcredentials?\b/i, 'credentials'],
  [/\bmark-?(?:down|up)\b/i, 'markdown or markup'],
  [/\bmermaid\b/i, 'Mermaid (say diagram)'],
  [/\bWYSIWYG\b/i, 'WYSIWYG'],
  [/\bagent chat\b/i, 'Agent Chat (say Activity)'],
  [/\bquotas?\b/i, 'quota (say usage)'],
  // A raw state id or config key: snake_case, or a dotted config path such as planning.spec_path.
  [/\b[a-z][a-z0-9]*(?:_[a-z0-9]+)+\b/, 'a raw id or config key (snake_case)'],
  [/\b(?:planning|runner|harness|budget|workflow|pricing|models)\.[a-z_]+\b/, 'a config key'],
];

/** Proper names that keep their capitals inside a sentence. */
const PROPER = new Set([
  'Claude', 'Code', 'OpenCode', 'Codex', 'Pi', 'Windows', 'GitHub', 'File', 'Explorer', 'Opus', 'Sonnet', 'Haiku',
  'Fable', 'Inkling', 'Qwen', 'Ollama', 'PRISM', 'Folio', 'Toolshed', 'Anthropic', 'OpenAI', 'Kokoro', 'Rust', 'Tauri',
  'Monaco', 'Linux', 'Mac', 'MacOS', 'Python', 'Node', 'TOML', 'JSON', 'UTC', 'AI', 'CLI', 'MCP', 'URL', 'ID',
]);

/**
 * Subtrees whose words are allowed to be internal: the Advanced section of Settings, and any
 * element that is a "Details" disclosure (test id ending in -details), plus a document's own text.
 */
export const ALLOW = [
  '[data-testid="settings-page-advanced"]',
  '[data-testid$="-details"]',
  '[data-testid="inspector-sessions"]',
  // What a person or an agent wrote is theirs: rendered documents, editors and file differences.
  '.md',
  '[data-loading="true"]',
  // A line of the build's log is what the build said.
  '[data-log-text]',
  '.cm-content',
  '.monaco-editor',
  '[data-testid="git-side-by-side-diff"]',
];

interface Hit {
  kind: string;
  text: string;
}

async function visibleTexts(page: Page): Promise<string[]> {
  return page.evaluate((allow) => {
    const out: string[] = [];
    const skip = allow.join(',');
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      const el = n.parentElement;
      const text = (n.textContent ?? '').replace(/\s+/g, ' ').trim();
      if (!el || !text) continue;
      if (['SCRIPT', 'STYLE', 'NOSCRIPT'].includes(el.tagName)) continue;
      if (!el.checkVisibility()) continue;
      if (el.closest(skip)) continue;
      // Text that is a block of code or a file path the user typed is not wording.
      if (el.closest('code, pre, kbd')) continue;
      const interactive = el.closest('button, [role="tab"], [role="menuitem"], h1, h2, h3, h4, h5, h6, label, th, [role="radio"]');
      out.push(`${interactive ? 'ctl' : 'txt'}|${text}`);
    }
    for (const el of Array.from(document.querySelectorAll('[aria-label], [placeholder]'))) {
      if (!(el as HTMLElement).checkVisibility() || el.closest(skip)) continue;
      const a = el.getAttribute('aria-label');
      const p = el.getAttribute('placeholder');
      if (a) out.push(`ctl|${a}`);
      if (p) out.push(`txt|${p}`);
    }
    return out;
  }, ALLOW);
}

/** Paths, file names and a voice's id are names the user chose or a tool defines, not wording. */
function withoutNames(text: string): string {
  return text
    .split(' ')
    .filter((w) => !/[\\/]/.test(w) && !/\.(?:toml|md|json|rs|ts|tsx)\b/.test(w) && !/^af_[a-z]+$/.test(w))
    .join(' ');
}

export function findWording(texts: string[]): Hit[] {
  const hits: Hit[] = [];
  for (const entry of texts) {
    const [mode, text] = [entry.slice(0, 3), entry.slice(4)];
    const plain = withoutNames(text);
    for (const [re, why] of BANNED) {
      if (re.test(plain)) hits.push({ kind: why, text });
    }
    if (mode === 'ctl') {
      // Sentence case: after the first word, two or more capitalised words in a row is title case.
      const words = text.split(' ').slice(1);
      let run = 0;
      for (const w of words) {
        const bare = w.replace(/[^A-Za-z-]/g, '');
        const capital = /^[A-Z][a-z]/.test(bare) && !PROPER.has(bare) && !/^[A-Z][a-z]+-[A-Z]/.test(bare) ? true : /^[A-Z][a-z]+-[A-Z][a-z]/.test(bare);
        run = capital ? run + 1 : 0;
        if (run >= 2) {
          hits.push({ kind: 'title case (use sentence case)', text });
          break;
        }
      }
    }
  }
  return hits;
}

test.describe('wording', () => {
  for (const surface of SURFACES) {
    test(`${surface.name} uses the glossary`, async ({ page }) => {
      test.setTimeout(60_000);
      await enter(page, surface, 'light');
      await page.waitForTimeout(300);
      const hits = findWording(await visibleTexts(page));
      const lines = hits.map((h) => `${h.kind}: "${h.text.slice(0, 120)}"`);
      expect(lines, lines.join('\n')).toEqual([]);
    });
  }

  test('the checker itself catches the words it bans', () => {
    const hits = findWording(['txt|Open the workspace', 'ctl|Watch Stand Up Review', 'txt|state make_it_red', 'ctl|Start building', 'txt|Added by the planner']);
    expect(hits.map((h) => h.text)).toEqual(['Open the workspace', 'Watch Stand Up Review', 'state make_it_red']);
  });
});
