// <Markdown source=… />: the read-only renderer. Text becomes sanitised HTML (render.ts); code blocks are then
// highlighted and given a Copy button, and diagram blocks are drawn by <MermaidDiagram>, both mounted into the
// placeholders the renderer left. Loaded lazily (see MarkdownLazy.tsx) so none of it is in first paint.
import React from 'react';
import { createPortal } from 'react-dom';
import { styled } from '@mui/material/styles';
import { renderMarkdown, type MarkdownVariant } from './render';
import { markdownStyles } from './markdownStyles';
import { MermaidDiagram } from './MermaidDiagram';
import { highlightInto } from './highlight';
import { classifyLink, openExternal } from './urlPolicy';
import { copyText } from './copy';

export interface MarkdownProps {
  source: string;
  variant?: MarkdownVariant;
  /** Project-relative folder of the document ("" for the root), so relative links resolve inside the project. */
  baseDir?: string;
  /** Called for a link to a file in the project (a project-relative path). */
  onOpenFile?: (path: string, fragment: string) => void;
  /** Smaller text for cards and side panels. */
  compact?: boolean;
  testId?: string;
}

const Root = styled('div')(({ theme }) => markdownStyles(theme));

const CopyButton: React.FC<{ text: string }> = ({ text }) => {
  const [done, setDone] = React.useState(false);
  return (
    <button
      type="button"
      className="md-code-copy"
      aria-label="Copy the code"
      onClick={() => {
        void copyText(text).then((ok) => {
          setDone(ok);
          window.setTimeout(() => setDone(false), 1500);
        });
      }}
    >
      {done ? 'Copied' : 'Copy'}
    </button>
  );
};

interface Slot {
  el: HTMLElement;
  text: string;
  lang: string;
}

export const Markdown: React.FC<MarkdownProps> = ({ source, variant = 'document', baseDir = '', onOpenFile, compact, testId }) => {
  const html = React.useMemo(() => renderMarkdown(source, { variant, baseDir }), [source, variant, baseDir]);
  const rootRef = React.useRef<HTMLDivElement>(null);
  const [diagrams, setDiagrams] = React.useState<Slot[]>([]);
  const [codes, setCodes] = React.useState<Slot[]>([]);

  React.useLayoutEffect(() => {
    const root = rootRef.current;
    if (!root) return undefined;
    const d: Slot[] = [];
    root.querySelectorAll<HTMLElement>('.md-diagram').forEach((el) => {
      // Effects run twice in development; keep the text on the element so the second pass still has it.
      if (el.dataset.src === undefined) el.dataset.src = el.textContent ?? '';
      d.push({ el, text: el.dataset.src, lang: 'mermaid' });
      el.replaceChildren();
    });
    const c: Slot[] = [];
    root.querySelectorAll<HTMLElement>('.md-code').forEach((el) => {
      const head = el.querySelector<HTMLElement>('.md-code-head');
      const code = el.querySelector<HTMLElement>('pre code');
      if (head && code) c.push({ el: head, text: code.textContent ?? '', lang: el.dataset.lang ?? '' });
    });
    setDiagrams(d);
    setCodes(c);

    root.querySelectorAll<HTMLElement>('.md-code[data-lang] pre code').forEach((code) => {
      const lang = code.closest<HTMLElement>('.md-code')?.dataset.lang ?? '';
      const text = code.textContent ?? '';
      void highlightInto(code, text, lang);
    });
    return undefined;
  }, [html]);

  const activate = (target: EventTarget | null): boolean => {
    const a = (target as HTMLElement | null)?.closest?.('a');
    if (!a) return false;
    const kind = a.getAttribute('data-md-kind');
    if (kind === 'external') {
      const action = classifyLink(a.getAttribute('href') ?? '');
      if (action.kind === 'external') void openExternal(action.url);
    } else if (kind === 'project') {
      onOpenFile?.(a.getAttribute('data-md-path') ?? '', a.getAttribute('data-md-fragment') ?? '');
    }
    return true;
  };

  return (
    <Root
      as={variant === 'inline' ? 'span' : 'div'}
      ref={rootRef}
      className={variant === 'inline' ? 'md md-inline' : compact ? 'md md-compact' : 'md'}
      data-testid={testId ?? 'markdown'}
      onClick={(e) => {
        if (activate(e.target)) e.preventDefault();
      }}
      onKeyDown={(e) => {
        if ((e.key === 'Enter' || e.key === ' ') && (e.target as HTMLElement).closest?.('a[data-md-kind="project"]')) {
          e.preventDefault();
          activate(e.target);
        }
      }}
    >
      {variant === 'inline' ? (
        <span className="md-html" dangerouslySetInnerHTML={{ __html: html }} />
      ) : (
        <div className="md-html" dangerouslySetInnerHTML={{ __html: html }} />
      )}
      {diagrams.map((d, i) => createPortal(<MermaidDiagram source={d.text} />, d.el, `d${i}`))}
      {codes.map((c, i) => createPortal(<CopyButton text={c.text} />, c.el, `c${i}`))}
    </Root>
  );
};

export default Markdown;
