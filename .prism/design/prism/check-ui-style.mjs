#!/usr/bin/env node
// UI style check for apps built with the PRISM UI guide (docs/ui-guide.md). No dependencies.
// Fails (exit 1) on what a machine can decide, and names the rule of the guide for each finding:
//
//   UI-10  a colour literal (hex, rgb(), hsl(), a colour name) outside the theme folder
//   UI-11  a font size under 12 px (anywhere, the theme folder included)
//   UI-15  a colour set in an inline style (style="...", style={{...}}, el.style.color = ...)
//   UI-17  a font, stylesheet or script loaded from another site
//   UI-36  a page without the phone viewport, or one that switches zooming off
//   UI-72  a focus outline that is switched off
//   UI-81  text forced to upper case
//
// Usage: node scripts/check-ui-style.mjs [--src ui/src] [--theme ui/src/theme] [--html index.html,harness.html]
//                                        [--allow scripts/ui-style-allowlist.json] [--floor 12]
// Defaults: --src is ui/src (or src), --theme is <src>/theme, --html is every *.html in the project
// root. The allow-list is optional: {"files": ["ui/src/old/thing.ts"]} names files that are not
// checked yet; a listed file that is clean, or missing, fails the check, so the list only shrinks.
// Everything else is fixed, not excused: colours belong in the theme folder (UI-16 for the colours
// of the content itself).
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative, resolve, sep } from 'node:path';
import { pathToFileURL } from 'node:url';

const SOURCE = /\.(tsx?|jsx?|mjs|css|scss|html|vue|svelte)$/;
const SKIP_DIRS = new Set(['node_modules', 'dist', 'build', 'target', '.git']);

const HEX = /(?<![\w&.])#(?:[0-9a-fA-F]{8}|[0-9a-fA-F]{6}|[0-9a-fA-F]{3,4})(?![\w-])/g;
const COLOR_FN = /(?<![\w.-])(rgba?|hsla?|hwb|lab|lch|oklab|oklch|color-mix)\(/g;
const COLOR_PROP =
  '(?:color|background(?:-color|Color)?|border(?:-(?:top|right|bottom|left|block|inline))?(?:-color)?|border(?:Top|Right|Bottom|Left)?(?:Color)?' +
  '|outline(?:-color|Color)?|fill|stroke|box-shadow|boxShadow|text-shadow|textShadow|caret-color|caretColor' +
  '|accent-color|accentColor|text-decoration-color|textDecorationColor|column-rule(?:-color)?)';
const NAMED =
  'white|black|red|green|blue|yellow|orange|purple|gr[ae]y|silver|pink|brown|cyan|magenta|navy|teal|maroon|olive|lime|aqua|fuchsia' +
  '|gold|tomato|crimson|coral|salmon|indigo|violet|light(?:gr[ae]y|blue|green|yellow)|dark(?:gr[ae]y|blue|green|red)|dimgr[ae]y' +
  '|whitesmoke|gainsboro|slategr[ae]y|steelblue|royalblue|dodgerblue|skyblue|firebrick|orangered|limegreen|seagreen|forestgreen|khaki|beige|ivory|snow';
const NAMED_DECL = new RegExp(`(?<![\\w-])${COLOR_PROP}\\s*:\\s*['"\`]?[^;{}'"\`]*?(?<![\\w-])(${NAMED})(?![\\w-(])`, 'g');
// fontSize: 11 | fontSize: '11px' | font-size: 11px | 0.7rem | 70% | font-size="10" (SVG)
const SIZE = /(?:fontSize|font-size)\s*[:=]\s*['"`]?(\d*\.?\d+)(px|rem|em|pt|%)?(?![\w.])/g;
const SIZE_WORD = /(?:fontSize|font-size)\s*:\s*['"`]?(xx-small|x-small|small|smaller)\b/g;
// font: 600 11px/16px family | ctx.font = '10px sans-serif'
const FONT_SHORTHAND = /(?<![\w-])font\s*[:=]\s*['"`]?[^;'"`{}]*?(?<![\w.-])(\d*\.?\d+)(px|rem|em|pt)(?=[\s/;'"`]|$)/g;
const INLINE_ATTR = new RegExp(`\\bstyle\\s*=\\s*(["'])(?:(?!\\1).)*?(?<![\\w-])${COLOR_PROP}\\s*:`, 'g');
const INLINE_DOM = new RegExp(
  `\\.style\\.(?:${COLOR_PROP}|cssText)\\s*=|\\.style\\.setProperty\\(\\s*['"\`]${COLOR_PROP}['"\`]|setAttribute\\(\\s*['"\`]style['"\`]`,
  'g',
);
const INLINE_OBJECT_KEY = new RegExp(`(?<![\\w-])['"]?${COLOR_PROP}['"]?\\s*:`);
const EXTERNAL =
  /@import\s+(?:url\()?\s*['"]?(?:https?:)?\/\/|<link\b[^>]*\bhref\s*=\s*['"](?:https?:)?\/\/|<script\b[^>]*\bsrc\s*=\s*['"](?:https?:)?\/\/|url\(\s*['"]?(?:https?:)?\/\//g;
const OUTLINE_OFF = /(?<![\w-])outline\s*:\s*['"`]?(?:none|0)(?![\w.])/g;
const UPPERCASE = /(?:text-transform|textTransform)\s*:\s*['"`]?uppercase/g;

/** Blank out comments, keeping every line break so line numbers stay right. */
export function stripComments(text) {
  const blank = (m) => m.replace(/[^\n]/g, ' ');
  return text
    .replace(/\/\*[\s\S]*?\*\//g, blank)
    .replace(/<!--[\s\S]*?-->/g, blank)
    .replace(/(^|[^:'"`(\\])\/\/[^\n]*/g, (m, lead) => lead + blank(m.slice(lead.length)));
}

function toPx(value, unit) {
  const n = Number(value);
  if (unit === 'rem' || unit === 'em') return n * 16;
  if (unit === 'pt') return (n * 4) / 3;
  if (unit === '%') return (n * 16) / 100;
  return n;
}

/** A `#abc` that is a CSS id selector, an anchor, an SVG reference or a DOM query, not a colour. */
function hexIsNotAColour(line, index, length, file) {
  const before = line.slice(0, index);
  const after = line.slice(index + length);
  if (/(?:href|xlink:href|to|for|aria-\w+)\s*=\s*["'{`]*$/.test(before)) return true;
  if (/url\(\s*["']?$/.test(before)) return true;
  // In a script a colour is always inside a string; `#count` outside one is a private field or text.
  if (/\.(tsx?|jsx?|mjs)$/.test(file) && !/["'`]/.test(before)) return true;
  if (/(?:querySelector(?:All)?|closest|matches|\$)\(\s*["'`][^"'`]*$/.test(before)) return true;
  if (/\.(css|scss)$/.test(file) || /<style/.test(before)) {
    if (/^[^;}]*\{/.test(after) || /^[^;:{}]*,\s*$/.test(after)) return true;
  }
  return false;
}

/** The bodies of `style={{ ... }}` (JSX), each with the line it starts on. */
function inlineStyleObjects(code) {
  const out = [];
  const start = /\bstyle\s*=\s*\{\{/g;
  for (let m = start.exec(code); m; m = start.exec(code)) {
    let depth = 2;
    let i = m.index + m[0].length;
    while (i < code.length && depth > 0) {
      if (code[i] === '{') depth += 1;
      else if (code[i] === '}') depth -= 1;
      i += 1;
    }
    out.push({ body: code.slice(m.index + m[0].length, i), line: code.slice(0, m.index).split('\n').length });
  }
  return out;
}

/**
 * Findings of one file: `{ line, rule, what }`.
 * `inTheme` is true for files of the theme folder: colours are allowed there, the font floor is not lifted.
 */
export function scan(text, { file = 'file.ts', inTheme = false, floor = 12 } = {}) {
  const hits = [];
  const code = stripComments(text);
  const add = (line, rule, what) => hits.push({ line, rule, what });
  code.split('\n').forEach((line, i) => {
    const n = i + 1;
    if (!inTheme) {
      for (const m of line.matchAll(HEX)) {
        if (!hexIsNotAColour(line, m.index, m[0].length, file)) add(n, 'UI-10', `colour literal ${m[0]}: use a --prism-* token`);
      }
      for (const m of line.matchAll(COLOR_FN)) add(n, 'UI-10', `colour literal ${m[1]}(...): use a --prism-* token`);
      for (const m of line.matchAll(NAMED_DECL)) add(n, 'UI-10', `colour name "${m[1]}": use a --prism-* token`);
      for (const _ of line.matchAll(INLINE_ATTR)) add(n, 'UI-15', 'colour in an inline style: use a class or a data-status attribute');
      for (const _ of line.matchAll(INLINE_DOM)) add(n, 'UI-15', 'colour set through element.style: use a class, a data-status attribute or a custom property');
    }
    for (const m of line.matchAll(SIZE)) {
      const px = toPx(m[1], m[2]);
      if (px < floor) add(n, 'UI-11', `font size ${m[1]}${m[2] ?? ''} is under ${floor}px`);
    }
    for (const m of line.matchAll(SIZE_WORD)) add(n, 'UI-11', `font size "${m[1]}": use a --prism-type-* token`);
    for (const m of line.matchAll(FONT_SHORTHAND)) {
      const px = toPx(m[1], m[2]);
      if (px < floor) add(n, 'UI-11', `font size ${m[1]}${m[2]} is under ${floor}px`);
    }
    for (const _ of line.matchAll(EXTERNAL)) add(n, 'UI-17', 'a font, stylesheet, script or image from another site: bundle it with the app');
    for (const _ of line.matchAll(OUTLINE_OFF)) add(n, 'UI-72', 'focus outline switched off: keep the focus ring');
    for (const _ of line.matchAll(UPPERCASE)) add(n, 'UI-81', 'upper-case text: labels are sentence case');
  });
  if (!inTheme) {
    for (const { body, line } of inlineStyleObjects(code)) {
      body.split('\n').forEach((part, i) => {
        if (INLINE_OBJECT_KEY.test(part)) add(line + i, 'UI-15', 'colour in an inline style object: use a class, sx with theme tokens, or a data-status attribute');
      });
    }
  }
  if (/\.html$/.test(file) && /<head[\s>]/i.test(code)) {
    const viewport = code.match(/<meta\b[^>]*\bname\s*=\s*["']viewport["'][^>]*>/i)?.[0];
    const at = viewport ? code.slice(0, code.indexOf(viewport)).split('\n').length : 1;
    if (!viewport) add(1, 'UI-36', 'no <meta name="viewport">: add width=device-width, initial-scale=1, viewport-fit=cover');
    else {
      if (!/width\s*=\s*device-width/.test(viewport)) add(at, 'UI-36', 'viewport without width=device-width');
      if (!/viewport-fit\s*=\s*cover/.test(viewport)) add(at, 'UI-36', 'viewport without viewport-fit=cover (safe areas need it)');
      if (/user-scalable\s*=\s*(?:no|0)/.test(viewport) || /maximum-scale\s*=\s*(?:1|[0-4])(?:\.0*)?(?![\d.])/.test(viewport)) {
        add(at, 'UI-36', 'viewport switches zooming off: remove user-scalable and maximum-scale');
      }
    }
  }
  return hits.sort((a, b) => a.line - b.line);
}

function walk(dir) {
  const out = [];
  for (const name of readdirSync(dir).sort()) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) {
      if (!SKIP_DIRS.has(name)) out.push(...walk(p));
    } else if (SOURCE.test(name)) out.push(p);
  }
  return out;
}

function option(args, name, fallback) {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] ? args[i + 1] : fallback;
}

export function run(args, root = process.cwd()) {
  const rel = (p) => relative(root, p).split(sep).join('/');
  const src = resolve(root, option(args, 'src', existsSync(join(root, 'ui', 'src')) ? 'ui/src' : 'src'));
  const theme = rel(resolve(root, option(args, 'theme', join(rel(src), 'theme')))) + '/';
  const floor = Number(option(args, 'floor', '12'));
  const htmlArg = option(args, 'html', '');
  const html = htmlArg
    ? htmlArg.split(',').map((f) => resolve(root, f.trim()))
    : readdirSync(root).filter((f) => f.endsWith('.html')).sort().map((f) => join(root, f));
  const allowPath = resolve(root, option(args, 'allow', 'scripts/ui-style-allowlist.json'));
  const allow = new Set(existsSync(allowPath) ? JSON.parse(readFileSync(allowPath, 'utf8')).files ?? [] : []);
  const lines = [];
  if (!existsSync(src)) return { ok: false, lines: [`${rel(src)}: the source folder does not exist (pass --src)`], files: 0 };
  const files = [...walk(src), ...html.filter((f) => existsSync(f))];
  for (const file of files) {
    const name = rel(file);
    const hits = scan(readFileSync(file, 'utf8'), { file: name, inTheme: name.startsWith(theme), floor });
    if (allow.has(name)) {
      if (!hits.length) lines.push(`${name}: is clean; remove it from ${rel(allowPath)}`);
    } else {
      for (const h of hits) lines.push(`${name}:${h.line}: [${h.rule}] ${h.what}`);
    }
  }
  for (const name of allow) {
    if (!existsSync(join(root, name))) lines.push(`${name}: is in the allow-list but does not exist`);
  }
  return { ok: lines.length === 0, lines, files: files.length };
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  const result = run(process.argv.slice(2));
  for (const line of result.lines) console.error(line);
  if (!result.ok) {
    console.error(`ui style check failed: ${result.lines.length} finding(s). The rule ids are explained in docs/ui-guide.md.`);
    process.exit(1);
  }
  console.log(`ui style check passed (${result.files} files)`);
}
