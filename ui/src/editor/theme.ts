// The editor's look, built from the theme tokens (no colour literals). Code colours match the renderer's
// (markdownStyles.ts), and both read the class names the shared highlighter (`classHighlighter`) emits.
import { EditorView } from '@codemirror/view';
import { HighlightStyle, syntaxHighlighting } from '@codemirror/language';
import { tags } from '@lezer/highlight';
import { classHighlighter } from '@lezer/highlight';
import type { Extension } from '@codemirror/state';
import type { PrismTokens } from '../theme/tokens';

/** Marks and quotes get their own class names; every other tag uses the shared class highlighter. */
const markdownMarks = HighlightStyle.define([
  { tag: tags.monospace, class: 'tok-monospace' },
  { tag: tags.processingInstruction, class: 'tok-mark' },
  { tag: tags.quote, class: 'tok-quote' },
  { tag: tags.contentSeparator, class: 'tok-mark' },
]);

export function editorHighlighting(): Extension {
  return [syntaxHighlighting(classHighlighter), syntaxHighlighting(markdownMarks)];
}

export function editorTheme(t: PrismTokens, dark: boolean): Extension {
  const s = t.status;
  return EditorView.theme(
    {
      '&': {
        height: '100%',
        color: t.text.primary,
        backgroundColor: t.surface.paper,
        fontSize: '12px',
      },
      '&.cm-focused': { outline: `2px solid ${t.accent.fg}`, outlineOffset: '-2px' },
      '.cm-scroller': { fontFamily: t.font.mono, lineHeight: '20px', overflow: 'auto' },
      '.cm-content': { caretColor: t.text.primary, padding: '8px 0' },
      '.cm-line': { padding: '0 16px 0 8px' },
      '.cm-cursor, .cm-dropCursor': { borderLeftColor: t.text.primary },
      '.cm-gutters': {
        backgroundColor: t.surface.paper,
        color: t.text.secondary,
        border: 'none',
        borderRight: `1px solid ${t.border.hairline}`,
      },
      '.cm-lineNumbers .cm-gutterElement': { padding: '0 8px 0 16px', minWidth: '32px' },
      '.cm-activeLine': { backgroundColor: t.surface.sunken },
      '.cm-activeLineGutter': { backgroundColor: t.surface.sunken, color: t.text.primary },
      '.cm-selectionBackground, &.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground': {
        backgroundColor: t.action.selected,
      },
      '.cm-searchMatch': { backgroundColor: s.needsYou.bg, outline: `1px solid ${s.needsYou.border}` },
      '.cm-searchMatch.cm-searchMatch-selected': { backgroundColor: s.needsYou.border, color: t.text.primary },
      '.cm-panels': { backgroundColor: 'transparent', color: t.text.primary, border: 'none' },
      '.cm-panels.cm-panels-top': { position: 'absolute', top: 0, right: '16px', left: 'auto', zIndex: 5 },
      // The find bar.
      '.doc-find': {
        fontFamily: t.font.family,
        fontSize: '13px',
        display: 'flex',
        flexDirection: 'column',
        gap: '6px',
        padding: '8px',
        marginTop: '4px',
        backgroundColor: t.surface.raised,
        border: `1px solid ${t.border.hairline}`,
        borderRadius: `${t.radius.card}px`,
        boxShadow: t.elevation[1],
      },
      '.doc-find-row': { display: 'flex', alignItems: 'center', gap: '4px' },
      '.doc-find input[type="text"]': {
        fontFamily: t.font.family,
        fontSize: '13px',
        width: '200px',
        height: '28px',
        padding: '0 8px',
        color: t.text.primary,
        backgroundColor: t.surface.paper,
        border: `1px solid ${t.border.strong}`,
        borderRadius: `${t.radius.control}px`,
        outline: 'none',
      },
      '.doc-find input[type="text"]:focus': { borderColor: t.accent.fg, boxShadow: `0 0 0 1px ${t.accent.fg}` },
      '.doc-find button': {
        fontFamily: t.font.family,
        fontSize: '13px',
        minWidth: '28px',
        height: '28px',
        padding: '0 8px',
        color: t.text.primary,
        backgroundColor: 'transparent',
        border: `1px solid ${t.border.hairline}`,
        borderRadius: `${t.radius.control}px`,
        cursor: 'pointer',
      },
      '.doc-find button:hover': { backgroundColor: t.action.hover },
      '.doc-find button[aria-pressed="true"]': { backgroundColor: t.action.selected, borderColor: t.border.strong },
      '.doc-find-count': { color: t.text.secondary, minWidth: '64px', textAlign: 'center' },
      // Live preview (extensions/livePreview.ts): body text, formatted constructs, revealed marks.
      '&.cm-live .cm-scroller': { fontFamily: t.font.family, lineHeight: '22px', overflowX: 'hidden' },
      '&.cm-live .cm-content': { fontSize: '14px', maxWidth: '760px', margin: '0 auto', padding: '16px 0 48px' },
      '&.cm-live .cm-line': { padding: '0 16px' },
      '.cm-lp-h': { fontWeight: 600 },
      '.cm-lp-h1': { fontSize: '24px', lineHeight: '32px' },
      '.cm-lp-h2': { fontSize: '20px', lineHeight: '28px' },
      '.cm-lp-h3': { fontSize: '16px', lineHeight: '22px' },
      '.cm-lp-h4': { fontSize: '14px', lineHeight: '20px' },
      '.cm-lp-h5, .cm-lp-h6': { fontSize: '13px', lineHeight: '18px', color: t.text.secondary },
      '.cm-lp-strong': { fontWeight: 700 },
      '.cm-lp-em': { fontStyle: 'italic' },
      '.cm-lp-strike': { textDecoration: 'line-through' },
      '.cm-lp-code': {
        fontFamily: t.font.mono,
        fontSize: '13px',
        backgroundColor: t.surface.sunken,
        borderRadius: `${t.radius.control}px`,
      },
      '.cm-lp-link': { color: t.accent.fg, textDecoration: 'underline', textUnderlineOffset: '2px' },
      '.cm-lp-mark': {
        color: t.text.secondary,
        fontFamily: t.font.mono,
        fontSize: '12px',
        lineHeight: 0,
        fontWeight: 400,
        fontStyle: 'normal',
        textDecoration: 'none',
        backgroundColor: 'transparent',
      },
      '.cm-lp-quote': { borderLeft: `3px solid ${t.border.strong}`, color: t.text.secondary },
      '&.cm-live .cm-line.cm-lp-quote': { paddingLeft: '12px' },
      '.cm-lp-bullet': { display: 'inline-block', width: '1.2em', textAlign: 'center', color: t.text.secondary },
      '.cm-lp-task': { display: 'inline-block', width: '22px', verticalAlign: 'text-bottom' },
      '.cm-lp-checkbox': { width: '16px', height: '16px', margin: '3px 2px 0 0', accentColor: t.primary.main, cursor: 'pointer' },
      '.cm-lp-done': { color: t.text.secondary, textDecoration: 'line-through' },
      '.cm-lp-rule': {
        display: 'inline-block',
        width: '100%',
        height: '1px',
        verticalAlign: 'middle',
        borderTop: `1px solid ${t.border.strong}`,
      },
      '.cm-lp-src': { fontFamily: t.font.mono, fontSize: '12px', lineHeight: '20px', backgroundColor: t.surface.sunken },
      // Code colours (the same mapping as the renderer).
      '.tok-keyword, .tok-operator': { color: s.usage.fg },
      '.tok-typeName, .tok-className, .tok-namespace, .tok-number, .tok-atom, .tok-bool': { color: s.needsYou.fg },
      '.tok-variableName, .tok-propertyName, .tok-labelName, .tok-macroName': { color: s.running.fg },
      '.tok-string, .tok-literal, .tok-inserted': { color: s.ok.fg },
      '.tok-deleted, .tok-invalid': { color: s.error.fg },
      '.tok-comment': { color: t.text.secondary, fontStyle: 'italic' },
      '.tok-punctuation': { color: t.text.secondary },
      // Markdown in Source mode.
      '.tok-heading': { color: t.text.primary, fontWeight: 600 },
      '.tok-strong': { fontWeight: 700 },
      '.tok-emphasis': { fontStyle: 'italic' },
      '.tok-link, .tok-url': { color: t.accent.fg },
      '.tok-monospace': { color: s.ok.fg },
      '.tok-quote': { color: t.text.secondary },
      '.tok-mark, .tok-meta': { color: t.text.secondary },
    },
    { dark },
  );
}
