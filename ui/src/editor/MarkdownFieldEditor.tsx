// The compact editor behind MarkdownField (design spec I9): the document editor's engine in Live preview only,
// with no line numbers, growing with its text up to a limit, a mini toolbar on focus and Ctrl+Enter to send.
// This module holds CodeMirror, so MarkdownField loads it on demand (React.lazy) and shows a textarea until then.
import { flushSync } from 'react-dom';
import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Box, IconButton, Menu, MenuItem } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import { useTheme } from '@mui/material/styles';
import FormatBoldIcon from '@mui/icons-material/FormatBold';
import FormatItalicIcon from '@mui/icons-material/FormatItalic';
import CodeIcon from '@mui/icons-material/Code';
import LinkIcon from '@mui/icons-material/Link';
import FormatListBulletedIcon from '@mui/icons-material/FormatListBulleted';
import ChecklistIcon from '@mui/icons-material/Checklist';
import MoreHorizIcon from '@mui/icons-material/MoreHoriz';
import { Compartment, EditorState, Prec, type Extension } from '@codemirror/state';
import { EditorView, drawSelection, keymap, placeholder as cmPlaceholder } from '@codemirror/view';
import { defaultKeymap, history, historyKeymap } from '@codemirror/commands';
import { markdown, markdownLanguage } from '@codemirror/lang-markdown';
import { findLanguage } from '../markdown/highlight';
import { applyLink, insertCodeBlock, insertDiagram, linkInfo, removeLink, setList, toggleInline, toggleQuote, toggleTask, type LinkInfo } from './formatCommands';
import { LinkPopover, type Anchor } from './FormatPopovers';
import { focusTracker } from './extensions/blockState';
import { docContext } from './extensions/docContext';
import { livePreview } from './extensions/livePreview';
import { EDITOR_ATTR } from './scope';
import { editorHighlighting, editorTheme } from './theme';

export interface FieldEditorProps {
  value: string;
  onChange: (value: string) => void;
  /** Ctrl+Enter (or Cmd+Enter): the form's primary action. */
  onSubmit?: () => void;
  placeholder?: string;
  testId: string;
  ariaLabel?: string;
  disabled?: boolean;
  autoFocus?: boolean;
  minLines: number;
  maxLines: number;
  error?: boolean;
  /** Where the caret was in the textarea this editor replaces (and whether it had the focus). */
  handoff?: { caret: number; focus: boolean } | null;
}

const LINE = 20;
const PAD = 12;
const themeCompartment = new Compartment();
const editableCompartment = new Compartment();

type Registry = Record<string, { value: () => string; set: (text: string) => void; focus: () => void }>;

function fieldTheme(t: Theme, minLines: number, maxLines: number): Extension {
  const base = editorTheme(t.prism, t.palette.mode === 'dark');
  return [
    base,
    Prec.high(
      EditorView.theme({
        '&': { height: 'auto', maxHeight: `${maxLines * LINE + PAD}px`, backgroundColor: 'transparent', fontSize: '13px' },
        '&.cm-focused': { outline: 'none' },
        '.cm-scroller': { fontFamily: t.prism.font.family, lineHeight: `${LINE}px`, overflow: 'auto' },
        '.cm-content': { padding: `${PAD / 2}px 0`, minHeight: `${minLines * LINE + PAD}px` },
        '.cm-line': { padding: '0 8px' },
        '.cm-placeholder': { color: t.prism.text.secondary },
      }),
    ),
  ];
}

export const MarkdownFieldEditor: React.FC<FieldEditorProps> = ({
  value,
  onChange,
  onSubmit,
  placeholder,
  testId,
  ariaLabel,
  disabled = false,
  autoFocus = false,
  minLines,
  maxLines,
  error = false,
  handoff = null,
}) => {
  const theme = useTheme();
  const hostRef = useRef<HTMLDivElement | null>(null);
  const viewRef = useRef<EditorView | null>(null);
  const cb = useRef({ onChange, onSubmit });
  cb.current = { onChange, onSubmit };
  const [focused, setFocused] = useState(false);
  const [menu, setMenu] = useState<HTMLElement | null>(null);
  const [linkCard, setLinkCard] = useState<{ anchor: Anchor; info: LinkInfo } | null>(null);
  const holdRef = useRef(false);
  holdRef.current = menu !== null || linkCard !== null;

  const openLink = useCallback((view: EditorView) => {
    const box = view.coordsAtPos(view.state.selection.main.head);
    const r = view.dom.getBoundingClientRect();
    setLinkCard({ anchor: box ? { x: box.left, y: box.bottom + 4 } : { x: r.left + 16, y: r.top + 32 }, info: linkInfo(view.state) });
  }, []);
  const openLinkRef = useRef(openLink);
  openLinkRef.current = openLink;

  useLayoutEffect(() => {
    const host = hostRef.current;
    if (!host) return undefined;
    const op = (run: (v: EditorView) => unknown) => (v: EditorView) => {
      run(v);
      return true;
    };
    const keys: [string, (v: EditorView) => unknown][] = [
      ['Mod-b', (v) => toggleInline(v, 'bold')],
      ['Mod-i', (v) => toggleInline(v, 'italic')],
      ['Mod-Shift-x', (v) => toggleInline(v, 'strike')],
      ['Mod-`', (v) => toggleInline(v, 'code')],
      ['Mod-k', (v) => openLinkRef.current(v)],
      ['Mod-Shift-8', (v) => setList(v, 'bullets')],
      ['Mod-Shift-7', (v) => setList(v, 'numbers')],
      ['Mod-Shift-9', (v) => setList(v, 'tasks')],
      ['Mod-Shift-.', (v) => toggleQuote(v)],
      ['Mod-l', (v) => toggleTask(v)],
    ];
    const view = new EditorView({
      parent: host,
      state: EditorState.create({
        doc: value,
        extensions: [
          focusTracker,
          docContext.of({ path: '', readImage: () => Promise.reject(new Error('pictures are not available here')) }),
          livePreview(),
          drawSelection(),
          history(),
          EditorView.lineWrapping,
          markdown({ base: markdownLanguage, codeLanguages: (info) => findLanguage(info) }),
          editorHighlighting(),
          cmPlaceholder(placeholder ?? ''),
          keymap.of([
            {
              key: 'Mod-Enter',
              preventDefault: true,
              run: () => {
                cb.current.onSubmit?.();
                return true;
              },
            },
            ...keys.map(([key, run]) => ({ key, preventDefault: true, run: op(run) })),
            ...defaultKeymap,
            ...historyKeymap,
          ]),
          EditorView.contentAttributes.of({
            'data-testid': testId,
            'aria-label': ariaLabel ?? placeholder ?? 'Note',
            'aria-multiline': 'true',
            spellcheck: 'true',
          }),
          themeCompartment.of(fieldTheme(theme, minLines, maxLines)),
          editableCompartment.of([]),
          EditorView.updateListener.of((u) => {
            if (u.docChanged) cb.current.onChange(u.state.doc.toString());
          }),
        ],
      }),
    });
    viewRef.current = view;
    if (handoff) view.dispatch({ selection: { anchor: Math.min(handoff.caret, view.state.doc.length) } });
    if (autoFocus || handoff?.focus) view.focus();
    const w = window as unknown as { __prismFields?: Registry };
    w.__prismFields = w.__prismFields ?? {};
    w.__prismFields[testId] = {
      value: () => view.state.doc.toString(),
      // The page's state has the text when this returns, so a click that follows acts on it (the seam UATs use).
      set: (text) => flushSync(() => view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text } })),
      focus: () => view.focus(),
    };
    return () => {
      if (w.__prismFields) delete w.__prismFields[testId];
      view.destroy();
      viewRef.current = null;
    };
    // One editor per mounted field; later changes arrive through the effects below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // The text came from outside (a clear after sending, a draft restored): put it in the editor.
  useEffect(() => {
    const view = viewRef.current;
    if (view && view.state.doc.toString() !== value) {
      view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: value }, selection: { anchor: value.length } });
    }
  }, [value]);

  useEffect(() => {
    viewRef.current?.dispatch({ effects: themeCompartment.reconfigure(fieldTheme(theme, minLines, maxLines)) });
  }, [theme, minLines, maxLines]);

  useEffect(() => {
    viewRef.current?.dispatch({
      effects: editableCompartment.reconfigure(disabled ? [EditorView.editable.of(false), EditorState.readOnly.of(true)] : []),
    });
    const content = viewRef.current?.contentDOM;
    if (content) {
      if (disabled) content.setAttribute('aria-disabled', 'true');
      else content.removeAttribute('aria-disabled');
    }
  }, [disabled]);

  const run = (fn: (v: EditorView) => unknown) => () => {
    const view = viewRef.current;
    if (!view) return;
    fn(view);
    view.focus();
  };
  const closeCard = () => {
    setLinkCard(null);
    viewRef.current?.focus();
  };
  const tool = (id: string, label: string, icon: React.ReactNode, fn: (v: EditorView) => unknown) => (
    <IconButton
      key={id}
      size="small"
      aria-label={label}
      title={label}
      data-testid={`${testId}-tool-${id}`}
      disabled={disabled}
      // The editor keeps the focus when a tool is pressed.
      onMouseDown={(e) => e.preventDefault()}
      onClick={run(fn)}
      sx={{ borderRadius: 1, p: 0.5 }}
    >
      {icon}
    </IconButton>
  );
  const showTools = focused || menu !== null || linkCard !== null;

  return (
    <Box
      {...{ [EDITOR_ATTR]: 'true' }}
      data-testid={`${testId}-field`}
      onFocus={() => setFocused(true)}
      onBlur={(e: React.FocusEvent) => {
        if (e.currentTarget.contains(e.relatedTarget as Node | null) || holdRef.current) return;
        setFocused(false);
      }}
      sx={(t: Theme) => ({
        border: `1px solid ${error ? t.prism.status.error.border : t.prism.border.strong}`,
        borderRadius: `${t.prism.radius.control}px`,
        backgroundColor: t.prism.surface.paper,
        '&:focus-within': { borderColor: error ? t.prism.status.error.border : t.prism.accent.fg, boxShadow: `0 0 0 1px ${error ? t.prism.status.error.border : t.prism.accent.fg}` },
        opacity: disabled ? 0.6 : 1,
      })}
    >
      <Box ref={hostRef} sx={{ minWidth: 0 }} />
      <Box
        role="toolbar"
        aria-label="Format the note"
        data-testid={`${testId}-tools`}
        sx={(t: Theme) => ({
          display: 'flex',
          alignItems: 'center',
          gap: 0.5,
          px: 1,
          height: 28,
          borderTop: `1px solid ${t.prism.border.hairline}`,
          // Always there, so the field does not move when it gains the focus.
          visibility: showTools ? 'visible' : 'hidden',
          color: t.prism.text.secondary,
          '& .MuiSvgIcon-root': { fontSize: 16 },
        })}
      >
        {tool('bold', 'Bold (Ctrl+B)', <FormatBoldIcon />, (v) => toggleInline(v, 'bold'))}
        {tool('italic', 'Italic (Ctrl+I)', <FormatItalicIcon />, (v) => toggleInline(v, 'italic'))}
        {tool('code', 'Code (Ctrl+`)', <CodeIcon />, (v) => toggleInline(v, 'code'))}
        {tool('link', 'Link (Ctrl+K)', <LinkIcon />, (v) => openLinkRef.current(v))}
        {tool('bullets', 'Bullets (Ctrl+Shift+8)', <FormatListBulletedIcon />, (v) => setList(v, 'bullets'))}
        {tool('tasks', 'Tasks (Ctrl+Shift+9)', <ChecklistIcon />, (v) => setList(v, 'tasks'))}
        <IconButton
          size="small"
          aria-label="More formatting"
          title="More formatting"
          data-testid={`${testId}-tool-more`}
          disabled={disabled}
          onMouseDown={(e) => e.preventDefault()}
          onClick={(e) => setMenu(e.currentTarget)}
          sx={{ borderRadius: 1, p: 0.5 }}
        >
          <MoreHorizIcon />
        </IconButton>
        <Menu
          anchorEl={menu}
          open={menu !== null}
          onClose={() => {
            setMenu(null);
            viewRef.current?.focus();
          }}
          transitionDuration={0}
          disableRestoreFocus
        >
          {[
            ['quote', 'Quote', (v: EditorView) => toggleQuote(v)],
            ['code-block', 'Code block', (v: EditorView) => insertCodeBlock(v)],
            ['diagram', 'Diagram', (v: EditorView) => insertDiagram(v, 'flowchart')],
          ].map(([id, label, fn]) => (
            <MenuItem
              key={id as string}
              data-testid={`${testId}-tool-${id as string}`}
              onClick={() => {
                setMenu(null);
                const view = viewRef.current;
                if (view) {
                  (fn as (v: EditorView) => unknown)(view);
                  view.focus();
                }
              }}
            >
              {label as string}
            </MenuItem>
          ))}
        </Menu>
      </Box>
      {linkCard && (
        <LinkPopover
          anchor={linkCard.anchor}
          info={linkCard.info}
          onClose={closeCard}
          onApply={(text, url) => {
            const view = viewRef.current;
            if (view) applyLink(view, linkCard.info, text, url);
            closeCard();
          }}
          onRemove={() => {
            const view = viewRef.current;
            if (view) removeLink(view, linkCard.info);
            closeCard();
          }}
        />
      )}
    </Box>
  );
};

export default MarkdownFieldEditor;
