#!/usr/bin/env node
// Style lint for ui/src: no hex colour literals and no font size under 12 px outside ui/src/theme/.
// scripts/ui-style-allowlist.json must stay empty: the migration is finished, so any file listed there
// fails the check, and so does a listed file that is clean or missing.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(fileURLToPath(new URL('.', import.meta.url)), '..');
const srcDir = join(root, 'ui', 'src');
const allow = new Set(JSON.parse(readFileSync(join(root, 'scripts', 'ui-style-allowlist.json'), 'utf8')).files);
const FLOOR = 12;

function walk(dir) {
  const out = [];
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) out.push(...walk(p));
    else if (/\.(tsx?|css)$/.test(name)) out.push(p);
  }
  return out;
}

const HEX = /#[0-9a-fA-F]{3,8}\b/g;
// fontSize: 11 | fontSize: '11px' | font-size: 11px | 0.7rem / em (x16)
// innerHTML is only allowed in ui/src/markdown/, where every string passes the sanitiser first.
const INNER_HTML = /\b(?:innerHTML|outerHTML|dangerouslySetInnerHTML|insertAdjacentHTML)\b/;
const SIZE = /(?:fontSize|font-size)\s*:\s*['"`]?(\d+(?:\.\d+)?)(px|rem|em)?['"`]?/g;

export function scan(text, allowHtml = false) {
  const hits = [];
  text.split('\n').forEach((line, i) => {
    const code = line.replace(/\/\/.*$/, '');
    if (!allowHtml && INNER_HTML.test(code)) hits.push({ line: i + 1, what: 'raw HTML insertion outside ui/src/markdown/' });
    for (const m of code.matchAll(HEX)) hits.push({ line: i + 1, what: `hex colour ${m[0]}` });
    for (const m of code.matchAll(SIZE)) {
      const px = m[2] === 'rem' || m[2] === 'em' ? Number(m[1]) * 16 : Number(m[1]);
      if (px < FLOOR) hits.push({ line: i + 1, what: `font size ${m[1]}${m[2] ?? ''} is under ${FLOOR}px` });
    }
  });
  return hits;
}

let failed = false;
if (allow.size > 0) {
  failed = true;
  console.error(`scripts/ui-style-allowlist.json must stay empty (it lists ${allow.size} file(s)); fix the files instead`);
}
for (const file of walk(srcDir)) {
  const rel = relative(root, file).split(sep).join('/');
  if (rel.startsWith('ui/src/theme/')) continue;
  const hits = scan(readFileSync(file, 'utf8'), rel.startsWith('ui/src/markdown/'));
  if (hits.length && !allow.has(rel)) {
    failed = true;
    for (const h of hits) console.error(`${rel}:${h.line}: ${h.what}`);
  } else if (!hits.length && allow.has(rel)) {
    failed = true;
    console.error(`${rel}: is clean; remove it from scripts/ui-style-allowlist.json`);
  }
}
for (const rel of allow) {
  try {
    statSync(join(root, rel));
  } catch {
    failed = true;
    console.error(`${rel}: is in the allow-list but does not exist`);
  }
}
if (failed) process.exit(1);
console.log('ui style check passed (the allow-list is empty)');
