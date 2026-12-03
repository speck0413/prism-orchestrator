// A small, safe renderer for the specification section shown in "Add features". It builds React
// elements from the text, so nothing in the text is ever treated as HTML, and it knows only what a
// specification section uses: headings, paragraphs, bullet, numbered and check lists, code blocks,
// **bold**, *italic* and `code`. Links show their words. The full markdown pipeline comes later.
import React from 'react';
import { Box, Typography } from '@mui/material';

type Inline = string | React.ReactElement;

/** `**bold**`, `*italic*`, `` `code` `` and `[words](address)` in one line of text. */
function inline(text: string, keyBase: string): Inline[] {
  const out: Inline[] = [];
  const pattern = /(\*\*([^*]+)\*\*|\*([^*\s][^*]*)\*|`([^`]+)`|\[([^\]]+)\]\([^)]*\))/g;
  let last = 0;
  let n = 0;
  for (const m of text.matchAll(pattern)) {
    const at = m.index ?? 0;
    if (at > last) out.push(text.slice(last, at));
    const key = `${keyBase}-${n++}`;
    if (m[2] !== undefined) out.push(<strong key={key}>{m[2]}</strong>);
    else if (m[3] !== undefined) out.push(<em key={key}>{m[3]}</em>);
    else if (m[4] !== undefined) {
      out.push(
        <Box component="code" key={key} sx={{ fontFamily: 'monospace', fontSize: '12px', px: 0.5, bgcolor: 'action.hover', borderRadius: 0.5 }}>
          {m[4]}
        </Box>,
      );
    } else out.push(m[5] ?? '');
    last = at + m[0].length;
  }
  if (last < text.length) out.push(text.slice(last));
  return out;
}

type Block =
  | { kind: 'heading'; level: number; text: string }
  | { kind: 'para'; text: string }
  | { kind: 'list'; ordered: boolean; items: { text: string; task: boolean | null }[] }
  | { kind: 'code'; text: string };

export function parseBlocks(source: string): Block[] {
  const lines = source.replace(/\r\n?/g, '\n').split('\n');
  const blocks: Block[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (line.trim() === '') {
      i++;
      continue;
    }
    if (line.trim().startsWith('```')) {
      const body: string[] = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith('```')) body.push(lines[i++]);
      i++;
      blocks.push({ kind: 'code', text: body.join('\n') });
      continue;
    }
    const heading = /^(#{1,6})\s+(.*)$/.exec(line);
    if (heading) {
      blocks.push({ kind: 'heading', level: heading[1].length, text: heading[2].trim() });
      i++;
      continue;
    }
    const bullet = /^\s*([-*+]|\d+[.)])\s+(.*)$/;
    if (bullet.test(line)) {
      const ordered = /^\s*\d/.test(line);
      const items: { text: string; task: boolean | null }[] = [];
      while (i < lines.length && bullet.test(lines[i])) {
        const raw = (bullet.exec(lines[i]) as RegExpExecArray)[2];
        const task = /^\[( |x|X)\]\s+(.*)$/.exec(raw);
        items.push(task ? { text: task[2], task: task[1] !== ' ' } : { text: raw, task: null });
        i++;
      }
      blocks.push({ kind: 'list', ordered, items });
      continue;
    }
    const para: string[] = [];
    while (
      i < lines.length &&
      lines[i].trim() !== '' &&
      !/^(#{1,6})\s/.test(lines[i]) &&
      !bullet.test(lines[i]) &&
      !lines[i].trim().startsWith('```')
    ) {
      para.push(lines[i++].trim());
    }
    blocks.push({ kind: 'para', text: para.join(' ') });
  }
  return blocks;
}

export const SafeMarkdown: React.FC<{ source: string }> = ({ source }) => (
  <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1, fontSize: '14px', lineHeight: 1.5 }}>
    {parseBlocks(source).map((b, idx) => {
      const key = `b${idx}`;
      if (b.kind === 'heading') {
        const size = b.level <= 2 ? '16px' : b.level === 3 ? '14px' : '13px';
        return (
          <Typography key={key} component={`h${Math.min(6, b.level + 1)}` as React.ElementType} sx={{ fontSize: size, fontWeight: 600, m: 0, mt: 0.5 }}>
            {inline(b.text, key)}
          </Typography>
        );
      }
      if (b.kind === 'code') {
        return (
          <Box key={key} component="pre" sx={{ m: 0, p: 1, borderRadius: 1, bgcolor: 'action.hover', fontFamily: 'monospace', fontSize: '12px', overflowX: 'auto' }}>
            {b.text}
          </Box>
        );
      }
      if (b.kind === 'list') {
        return (
          <Box key={key} component={b.ordered ? 'ol' : 'ul'} sx={{ m: 0, pl: 3, display: 'flex', flexDirection: 'column', gap: 0.25 }}>
            {b.items.map((it, j) => (
              <li key={`${key}-${j}`} style={it.task !== null ? { listStyle: 'none', marginLeft: -16 } : undefined}>
                {it.task !== null && (
                  <input type="checkbox" checked={it.task} disabled aria-label={it.task ? 'Done' : 'Not done yet'} style={{ marginRight: 8 }} readOnly />
                )}
                {inline(it.text, `${key}-${j}`)}
              </li>
            ))}
          </Box>
        );
      }
      return (
        <Typography key={key} sx={{ fontSize: '14px', m: 0 }}>
          {inline(b.text, key)}
        </Typography>
      );
    })}
  </Box>
);
