import { expect, test } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

// The style lint (no hex colours, nothing under 12 px, no raw HTML outside ui/src/markdown) has no
// exceptions any more: its allow-list stays empty, and the lint itself fails on any entry.
const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');

test('the style lint allow-list is empty and the lint passes', () => {
  const list = JSON.parse(readFileSync(join(ROOT, 'scripts', 'ui-style-allowlist.json'), 'utf8')) as { files: string[] };
  expect(list.files).toEqual([]);
  const out = execFileSync(process.execPath, [join(ROOT, 'scripts', 'check-ui-style.mjs')], { encoding: 'utf8' });
  expect(out).toContain('allow-list is empty');
});
