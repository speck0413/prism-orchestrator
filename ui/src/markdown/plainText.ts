// Formatted text to one plain line, for places that cannot draw formatting: card titles, toasts, window titles,
// notifications, aria labels. Nothing here loads the renderer, so it is safe in first paint. No `**`, `#`,
// backticks or link syntax survive; a diagram becomes the word "Diagram" and a table its cells.

const FENCE = /^[ \t]*(```|~~~)[ \t]*([A-Za-z0-9_+#.-]*)[^\n]*\n([\s\S]*?)(?:\n[ \t]*\1[ \t]*(?=\n|$)|(?![\s\S]))/gm;

export function plainText(source: string | null | undefined, maxLength?: number): string {
  let s = String(source ?? '').replace(/\r\n?/g, '\n');
  s = s.replace(FENCE, (_m, _f: string, lang: string, body: string) =>
    lang.toLowerCase() === 'mermaid' ? '\nDiagram\n' : `\n${body}\n`,
  );
  s = s
    .split('\n')
    .map((line) => {
      let l = line.trim();
      if (/^[|:\- ]+$/.test(l) && l.includes('-')) return ''; // table rule
      if (/^(-{3,}|\*{3,}|_{3,})$/.test(l)) return '';
      l = l.replace(/^#{1,6}\s+/, '');
      l = l.replace(/^(?:>\s*)+/, '');
      l = l.replace(/^\[![A-Za-z-]+\][+-]?\s*/, '');
      l = l.replace(/^(?:[-*+]|\d+[.)])\s+/, '');
      l = l.replace(/^\[[ xX]\]\s+/, '');
      if (l.startsWith('|')) l = l.replace(/^\||\|$/g, '').split('|').map((c) => c.trim()).join(' ');
      return l;
    })
    .join(' ');
  s = s
    .replace(/!\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
    .replace(/<[^>\n]*>/g, '')
    .replace(/`+([^`]*)`+/g, '$1')
    .replace(/(\*\*|__)(?=\S)([\s\S]*?\S)\1/g, '$2')
    .replace(/(^|[^\w*])\*(?=\S)([^*]*?\S)\*(?![\w*])/g, '$1$2')
    .replace(/(^|[^\w_])_(?=\S)([^_]*?\S)_(?![\w_])/g, '$1$2')
    .replace(/~~(?=\S)([\s\S]*?\S)~~/g, '$1')
    .replace(/\\([\\`*_{}[\]()#+\-.!|>~])/g, '$1')
    .replace(/\s+/g, ' ')
    .trim();
  if (maxLength !== undefined && s.length > maxLength) s = `${s.slice(0, Math.max(0, maxLength - 1)).trimEnd()}…`;
  return s;
}

/** True when the text holds a drawn diagram (a ```mermaid block). */
export function hasDiagram(source: string | null | undefined): boolean {
  return /^[ \t]*(```|~~~)[ \t]*mermaid\b/im.test(String(source ?? ''));
}
