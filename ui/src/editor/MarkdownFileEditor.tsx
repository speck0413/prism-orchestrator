// The document editor for .md files (design spec I1, batches M3 and M4): CodeMirror 6, one editor per open file,
// shown as Source, Live preview or Reading. The editor holds the buffer; the file on disk is only touched by Save, which writes exactly the buffer.
// This module is loaded on demand (React.lazy in App), so CodeMirror is its own chunk.
import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Box, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import { useTheme } from '@mui/material/styles';
import DescriptionOutlinedIcon from '@mui/icons-material/DescriptionOutlined';
import CodeOutlinedIcon from '@mui/icons-material/CodeOutlined';
import NotesOutlinedIcon from '@mui/icons-material/NotesOutlined';
import VisibilityOutlinedIcon from '@mui/icons-material/VisibilityOutlined';
import { Compartment, EditorState, type Extension } from '@codemirror/state';
import {
  EditorView,
  drawSelection,
  highlightActiveLine,
  highlightActiveLineGutter,
  keymap,
  lineNumbers,
} from '@codemirror/view';
import { defaultKeymap, history, historyKeymap } from '@codemirror/commands';
import { findNext, findPrevious, openSearchPanel, search, searchKeymap } from '@codemirror/search';
import { markdown, markdownLanguage } from '@codemirror/lang-markdown';
import type { WorkspaceFileContent } from '../types/prism';
import { activateEditor, publishDoc, type DocOp } from './activeEditor';
import { AskCard, LinkPopover, PicturePopover, type Anchor } from './FormatPopovers';
import {
  applyLink,
  clearFormatting,
  computeMarks,
  insertCallout,
  insertCodeBlock,
  insertDiagram,
  insertPicture,
  insertRule,
  insertTable,
  linkInfo,
  removeLink,
  setHeading,
  setList,
  toggleInline,
  toggleQuote,
  toggleTask,
  type LinkInfo,
} from './formatCommands';
import { runTableAction } from './extensions/tableActions';
import { MarkdownView } from '../markdown/MarkdownView';
import { OpenFileContext } from '../markdown/openFileContext';
import { dirOf } from '../markdown/urlPolicy';
import { findLanguage } from '../markdown/highlight';
import { countWords, parseDocText } from './bytes';
import { DiskNotice } from './DiskNotice';
import { DOC_MODE_EVENT, FILE_SAVE_EVENT, FOCUS_EDITOR_EVENT } from './events';
import { focusTracker } from './extensions/blockState';
import { docContext } from './extensions/docContext';
import { livePreview } from './extensions/livePreview';
import { isTemplatePath, knownTagsChanged, templateTags } from './extensions/templateTags';
import { linkOpener } from './extensions/links';
import { initialMode, isLargeFile, MODE_HINT, MODE_LABEL, rememberMode, toggleRead, type DocMode } from './extensions/modes';
import { registerFileEditor } from './fileEditors';
import { parseOutline, publishOutline, registerOutlineNav, type OutlineItem } from './outline';
import { EDITOR_ATTR } from './scope';
import { createFindPanel, openReplace } from './findPanel';
import { editorHighlighting, editorTheme } from './theme';

export interface DocStatus {
  mode: DocMode;
  words: number;
  /** The caret's line; null in Reading, which has no caret. */
  line: number | null;
}

interface MarkdownFileEditorProps {
  file: WorkspaceFileContent;
  /** The tab is showing. Hidden editors stay mounted so their edits survive a switch of tab. */
  active: boolean;
  /** Writes the text; true when it was written. */
  onSave: (relativePath: string, content: string) => Promise<boolean>;
  /** Reads the file from disk now (null when it cannot be read). */
  readDisk: (relativePath: string) => Promise<WorkspaceFileContent | null>;
  onDirtyChange: (relativePath: string, dirty: boolean) => void;
  onStatus: (status: DocStatus | null) => void;
  /** Reads a project picture as a data: URL (size-capped, inside the project, picture types only). */
  readImage?: (relativePath: string) => Promise<string>;
  /** Project-relative paths of every project file, for the Picture… chooser. */
  projectFiles?: string[];
  /** The full path on this computer, for "Copy the file path". */
  absolutePath?: string;
  /** Show this file in the code editor instead (the file is saved first). */
  onOpenAsCode?: (relativePath: string) => void;
  /** The Specification view shows this document's headings beside it: publish them and answer jumps. */
  outline?: boolean;
  /** Show the file in this mode now (each request has its own `n`; one is applied once, while the editor is showing). */
  modeRequest?: { mode: DocMode; n: number } | null;
  /** Template files: the placeholders PRISM knows for this file; any other `{{tag}}` gets a warning underline. Null: no check. */
  knownTags?: string[] | null;
  /** Told the whole text after every edit (the Prompts editor lists the placeholders the text uses). */
  onText?: (text: string) => void;
}

/** Tests can shorten the check for a changed file: `window.__PRISM_FILE_POLL_MS = 200`. */
function pollMs(): number {
  const ms = (window as unknown as { __PRISM_FILE_POLL_MS?: number }).__PRISM_FILE_POLL_MS;
  return typeof ms === 'number' && ms > 0 ? ms : 2000;
}

const themeCompartment = new Compartment();
const modeCompartment = new Compartment();

/** What each mode adds to the one editor: line numbers for Source; the decorations for Live preview and Reading. */
function modeExtensions(mode: DocMode): Extension {
  if (mode === 'source') return [lineNumbers(), highlightActiveLineGutter(), highlightActiveLine()];
  if (mode === 'live') return [livePreview(), highlightActiveLine()];
  return [livePreview(), EditorState.readOnly.of(true)];
}

const FORMAT_KEYS: [string, DocOp][] = [
  ['Mod-b', 'bold'],
  ['Mod-i', 'italic'],
  ['Mod-k', 'link'],
  ['Mod-Shift-x', 'strike'],
  ['Mod-`', 'code'],
  ['Mod-Alt-0', 'heading-0'],
  ['Mod-Alt-1', 'heading-1'],
  ['Mod-Alt-2', 'heading-2'],
  ['Mod-Alt-3', 'heading-3'],
  ['Mod-Shift-8', 'bullets'],
  ['Mod-Shift-7', 'numbers'],
  ['Mod-Shift-9', 'tasks'],
  ['Mod-Shift-.', 'quote'],
  ['Mod-l', 'task-toggle'],
];

/** Put text on the clipboard; true when it worked. */
async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const area = document.createElement('textarea');
    area.value = text;
    area.setAttribute('readonly', '');
    area.style.position = 'fixed';
    area.style.opacity = '0';
    document.body.appendChild(area);
    area.select();
    let ok = false;
    try {
      ok = document.execCommand('copy');
    } catch {
      ok = false;
    }
    area.remove();
    return ok;
  }
}

const MODE_ORDER = [
  ['source', CodeOutlinedIcon, 'doc-mode-source'],
  ['live', NotesOutlinedIcon, 'doc-mode-live'],
  ['read', VisibilityOutlinedIcon, 'doc-mode-read'],
] as const;

const segment = (on: boolean, disabled: boolean) => (t: Theme) => ({
  display: 'inline-flex',
  alignItems: 'center',
  gap: 1,
  height: 26,
  px: 2,
  fontFamily: 'inherit',
  fontSize: '12px',
  border: 'none',
  borderLeft: `1px solid ${t.prism.border.strong}`,
  '&:first-of-type': { borderLeft: 'none' },
  backgroundColor: on ? t.prism.action.selected : 'transparent',
  color: disabled ? t.prism.text.disabled : t.prism.text.primary,
  cursor: disabled ? 'default' : 'pointer',
});

const MarkdownFileEditor: React.FC<MarkdownFileEditorProps> = ({
  file,
  active,
  onSave,
  readDisk,
  onDirtyChange,
  onStatus,
  readImage,
  projectFiles,
  absolutePath,
  onOpenAsCode,
  outline = false,
  modeRequest = null,
  knownTags = null,
  onText,
}) => {
  const onTextRef = useRef(onText);
  onTextRef.current = onText;
  const knownRef = useRef<Set<string> | null>(knownTags ? new Set(knownTags) : null);
  const openProjectFile = React.useContext(OpenFileContext);
  const openFileRef = useRef(openProjectFile);
  openFileRef.current = openProjectFile;
  const [large] = useState(() => isLargeFile(file.content));
  const [mode, setModeState] = useState<DocMode>(() => initialMode(file.relative_path, isLargeFile(file.content)));
  const readImageRef = useRef(readImage);
  readImageRef.current = readImage;
  const modeRef = useRef(mode);
  modeRef.current = mode;
  const lastEditing = useRef<DocMode>(mode === 'read' ? 'live' : mode);
  const [readText, setReadText] = useState('');
  const readRef = useRef<HTMLDivElement | null>(null);
  const scrollRef = useRef(0);
  const theme = useTheme();
  const themeRef = useRef(theme);
  themeRef.current = theme;
  const path = file.relative_path;
  const hostRef = useRef<HTMLDivElement | null>(null);
  const viewRef = useRef<EditorView | null>(null);
  const metaRef = useRef({ bom: false, eol: '\n' as '\n' | '\r\n' });
  /** What the file held the last time we loaded or wrote it: "dirty" means the buffer differs from this. */
  const baselineRef = useRef(file.content);
  const savingRef = useRef(false);
  const activeRef = useRef(active);
  activeRef.current = active;
  const [dirty, setDirty] = useState(false);
  const [conflict, setConflict] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [linkCard, setLinkCard] = useState<{ anchor: Anchor; info: LinkInfo } | null>(null);
  const [pictureCard, setPictureCard] = useState<{ anchor: Anchor; range: { from: number; to: number }; alt: string } | null>(null);
  const dirtyRef = useRef(false);
  const cardOpenRef = useRef(false);
  dirtyRef.current = dirty;
  const [ask, setAsk] = useState<'reload' | 'code' | null>(null);
  cardOpenRef.current = ask !== null || linkCard !== null || pictureCard !== null;
  const propsRef = useRef({ onSave, readDisk, onDirtyChange, onStatus });
  propsRef.current = { onSave, readDisk, onDirtyChange, onStatus };
  const statusTimer = useRef<number | undefined>(undefined);
  const noteTimer = useRef<number | undefined>(undefined);

  const serialize = useCallback((state?: EditorState): string => {
    const s = state ?? viewRef.current?.state;
    if (!s) return baselineRef.current;
    return (metaRef.current.bom ? '﻿' : '') + s.sliceDoc();
  }, []);

  const refreshDirty = useCallback(() => {
    dirtyRef.current = serialize() !== baselineRef.current;
    setDirty(dirtyRef.current);
  }, [serialize]);

  const publishStatus = useCallback(() => {
    const view = viewRef.current;
    if (!view || !activeRef.current) return;
    propsRef.current.onStatus({
      mode: modeRef.current,
      words: countWords(view.state.doc.toString()),
      line: modeRef.current === 'read' ? null : view.state.doc.lineAt(view.state.selection.main.head).number,
    });
    publishOutlineRef.current(true);
  }, []);

  const outlineItems = useRef<OutlineItem[]>([]);
  const outlineOn = useRef(outline);
  outlineOn.current = outline;
  /** Until this time, scrolling does not change the current heading (a jump has just chosen it). */
  const jumpUntil = useRef(0);
  const currentHeading = useRef(-1);

  /** The heading at the top of the screen, from the text's scroll position (or the reading view's). */
  const findCurrent = useCallback((): number => {
    const items = outlineItems.current;
    if (items.length === 0) return -1;
    const view = viewRef.current;
    if (modeRef.current === 'read') {
      const box = readRef.current;
      if (!box) return currentHeading.current;
      const heads = box.querySelectorAll('h1,h2,h3,h4,h5,h6');
      const top = box.getBoundingClientRect().top + 24;
      let cur = -1;
      heads.forEach((h, i) => {
        if (i < items.length && h.getBoundingClientRect().top <= top) cur = i;
      });
      return cur;
    }
    if (!view) return -1;
    const sc = view.scrollDOM;
    if (sc.scrollTop + sc.clientHeight >= sc.scrollHeight - 2 && sc.scrollTop > 0) return items.length - 1;
    const pos = view.lineBlockAtHeight(sc.scrollTop + 4).from;
    let cur = -1;
    items.forEach((it, i) => {
      if (it.from <= pos) cur = i;
    });
    return cur;
  }, []);

  const publishOutlineNow = useCallback(
    (recount: boolean) => {
      const view = viewRef.current;
      if (!view || !outlineOn.current || !activeRef.current) return;
      if (recount) outlineItems.current = parseOutline(view.state.doc.toString());
      if (Date.now() >= jumpUntil.current) currentHeading.current = findCurrent();
      publishOutline({ path, items: outlineItems.current, current: Math.min(currentHeading.current, outlineItems.current.length - 1) });
    },
    [path, findCurrent],
  );
  const publishOutlineRef = useRef(publishOutlineNow);
  publishOutlineRef.current = publishOutlineNow;

  const schedulePublish = useCallback(() => {
    window.clearTimeout(statusTimer.current);
    statusTimer.current = window.setTimeout(publishStatus, 100);
  }, [publishStatus]);

  const makeState = useCallback((content: string): EditorState => {
    const parsed = parseDocText(content);
    metaRef.current = { bom: parsed.bom, eol: parsed.eol };
    const current = themeRef.current;
    return EditorState.create({
      doc: parsed.text,
      extensions: [
        EditorState.lineSeparator.of(parsed.eol),
        modeCompartment.of(modeExtensions(modeRef.current)),
        focusTracker,
        docContext.of({
          path,
          readImage: (p) => (readImageRef.current ? readImageRef.current(p) : Promise.reject(new Error('pictures are not available'))),
        }),
        isTemplatePath(path) ? templateTags(() => knownRef.current) : [],
        linkOpener({ path: () => path, openFile: () => openFileRef.current }),
        drawSelection(),
        history(),
        EditorView.lineWrapping,
        markdown({ base: markdownLanguage, codeLanguages: (info) => findLanguage(info) }),
        editorHighlighting(),
        // Ctrl+E flips Reading and the last editing mode; Ctrl+Shift+E flips Live preview and Source.
        EditorView.domEventHandlers({
          keydown(e) {
            if (!(e.ctrlKey || e.metaKey) || e.altKey || e.key.toLowerCase() !== 'e') return false;
            e.preventDefault();
            switchRef.current(e.shiftKey ? 'swap' : 'toggle');
            return true;
          },
        }),
        search({ top: true, createPanel: createFindPanel }),
        keymap.of([
          {
            key: 'Mod-s',
            preventDefault: true,
            run: () => {
              void saveRef.current();
              return true;
            },
          },
          // The Format shortcuts (design spec I7): the editor takes these keys before the shell sees them.
          ...FORMAT_KEYS.map(([key, op]) => ({
            key,
            preventDefault: true,
            run: () => {
              runOpRef.current(op);
              return true;
            },
          })),
          { key: 'Mod-h', run: openReplace, preventDefault: true },
          { key: 'F3', run: (v) => findNext(v), preventDefault: true },
          { key: 'Shift-F3', run: (v) => findPrevious(v), preventDefault: true },
          ...searchKeymap,
          ...defaultKeymap,
          ...historyKeymap,
        ]),
        EditorView.contentAttributes.of({ 'aria-label': `Editing ${path}`, spellcheck: 'true' }),
        themeCompartment.of(editorTheme(current.prism, current.palette.mode === 'dark')),
        EditorView.updateListener.of((u) => {
          if (u.docChanged) refreshDirtyRef.current();
          if (u.docChanged && onTextRef.current) onTextRef.current(u.state.sliceDoc());
          if (u.docChanged || u.selectionSet) schedulePublishRef.current();
          if (u.docChanged || u.selectionSet || u.focusChanged) publishRibbonRef.current();
        }),
      ],
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [path]);

  const refreshDirtyRef = useRef(refreshDirty);
  refreshDirtyRef.current = refreshDirty;
  const schedulePublishRef = useRef(schedulePublish);
  schedulePublishRef.current = schedulePublish;

  const flash = useCallback((text: string) => {
    setNote(text);
    window.clearTimeout(noteTimer.current);
    noteTimer.current = window.setTimeout(() => setNote(null), 3000);
  }, []);

  /** Put new text from disk into the editor. Undo history starts again, as the spec says. */
  const load = useCallback(
    (content: string) => {
      const view = viewRef.current;
      if (!view) return;
      baselineRef.current = content;
      view.setState(makeState(content));
      if (modeRef.current === 'read') setReadText(view.state.doc.toString());
      setConflict(null);
      setDirty(false);
      schedulePublish();
    },
    [makeState, schedulePublish],
  );

  /** The file on disk holds `diskContent`; decide what that means for the buffer. */
  const adoptDisk = useCallback(
    (diskContent: string) => {
      if (savingRef.current || diskContent === baselineRef.current) return;
      if (serialize() === diskContent) {
        baselineRef.current = diskContent;
        refreshDirty();
        return;
      }
      if (serialize() === baselineRef.current) {
        load(diskContent);
        flash('Updated from disk');
        return;
      }
      setConflict((prev) => (prev === diskContent ? prev : diskContent));
    },
    [serialize, refreshDirty, load, flash],
  );

  const save = useCallback(async (): Promise<boolean> => {
    if (!viewRef.current || savingRef.current) return false;
    const text = serialize();
    savingRef.current = true;
    try {
      // Before every save the file is read again: if it changed underneath, ask instead of overwriting it.
      const disk = await propsRef.current.readDisk(path).catch(() => null);
      if (disk && disk.content !== baselineRef.current && disk.content !== text) {
        setConflict(disk.content);
        return false;
      }
      const previous = baselineRef.current;
      baselineRef.current = text;
      const ok = await propsRef.current.onSave(path, text);
      if (!ok) baselineRef.current = previous;
      refreshDirty();
      return ok;
    } finally {
      savingRef.current = false;
    }
  }, [path, serialize, refreshDirty]);
  const saveRef = useRef(save);
  saveRef.current = save;

  /** Show the file in another mode. It is a reconfiguration of the same editor, so the caret, the undo history and
   *  the scroll position survive (the editor is only hidden in Reading). */
  const changeMode = useCallback(
    (next: DocMode) => {
      const view = viewRef.current;
      if (!view || next === modeRef.current) return;
      if (modeRef.current !== 'read') scrollRef.current = view.scrollDOM.scrollTop;
      if (next !== 'read') lastEditing.current = next;
      rememberMode(path, next);
      modeRef.current = next;
      setModeState(next);
      if (next === 'read') setReadText(view.state.doc.toString());
      view.dispatch({ effects: modeCompartment.reconfigure(modeExtensions(next)) });
      publishRibbonRef.current();
      schedulePublish();
    },
    [path, schedulePublish],
  );
  /** Ctrl+E ('toggle') flips Reading and the last editing mode; Ctrl+Shift+E ('swap') flips Live preview and Source. */
  const switchMode = useCallback(
    (how: 'toggle' | 'swap') => {
      const cur = modeRef.current;
      if (how === 'toggle') changeMode(toggleRead(cur, lastEditing.current));
      else changeMode(cur === 'live' ? 'source' : 'live');
    },
    [changeMode],
  );
  const switchRef = useRef(switchMode);
  switchRef.current = switchMode;

  /** Tell the ribbon what it needs to draw itself: the mode, unsaved changes, focus and the marks at the caret. */
  const publishRibbon = useCallback(() => {
    const view = viewRef.current;
    if (!view || !activeRef.current) return;
    publishDoc(path, { path, mode: modeRef.current, dirty: dirtyRef.current, focused: view.hasFocus, marks: computeMarks(view.state) });
  }, [path]);
  const publishRibbonRef = useRef(publishRibbon);
  publishRibbonRef.current = publishRibbon;

  const anchorAtCaret = useCallback((view: EditorView): Anchor => {
    const box = view.coordsAtPos(view.state.selection.main.head);
    if (box) return { x: box.left, y: box.bottom + 4 };
    const r = view.dom.getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + 80 };
  }, []);

  const doReload = useCallback(async () => {
    const disk = await propsRef.current.readDisk(path).catch(() => null);
    if (disk) {
      load(disk.content);
      flash('Loaded again from disk');
    } else {
      flash('The file could not be read');
    }
    if (modeRef.current !== 'read') viewRef.current?.focus();
  }, [path, load, flash]);

  /** Every command of the Format and File tabs, from the ribbon, the palette or a key. */
  const runOp = useCallback(
    (op: DocOp) => {
      const view = viewRef.current;
      if (!view) return;
      const editing = modeRef.current !== 'read';
      if (op === 'mode-source' || op === 'mode-live' || op === 'mode-read') {
        changeMode(op.slice(5) as DocMode);
        return;
      }
      if (op === 'copy-path') {
        void copyText(absolutePath ?? path).then((ok) => flash(ok ? 'Path copied' : 'The path could not be copied'));
        return;
      }
      if (op === 'reload') {
        if (dirtyRef.current) setAsk('reload');
        else void doReload();
        return;
      }
      if (op === 'open-as-code') {
        if (dirtyRef.current) setAsk('code');
        else onOpenAsCodeRef.current?.(path);
        return;
      }
      if (!editing) return;
      switch (op) {
        case 'focus':
          // Not while a card or a question has just been opened: they hold the focus.
          if (!cardOpenRef.current) view.focus();
          return;
        case 'find':
          openSearchPanel(view);
          return;
        case 'replace':
          openReplace(view);
          return;
        case 'link': {
          const info = linkInfo(view.state);
          setLinkCard({ anchor: anchorAtCaret(view), info });
          return;
        }
        case 'picture': {
          const { from, to } = view.state.selection.main;
          setPictureCard({ anchor: anchorAtCaret(view), range: { from, to }, alt: view.state.sliceDoc(from, to) });
          return;
        }
        case 'bold':
        case 'italic':
        case 'strike':
        case 'code':
          toggleInline(view, op);
          break;
        case 'heading-0':
        case 'heading-1':
        case 'heading-2':
        case 'heading-3':
          setHeading(view, Number(op.slice(8)));
          break;
        case 'bullets':
        case 'numbers':
        case 'tasks':
          setList(view, op);
          break;
        case 'quote':
          toggleQuote(view);
          break;
        case 'table':
          insertTable(view);
          break;
        case 'diagram-flowchart':
        case 'diagram-sequence':
        case 'diagram-timeline':
        case 'diagram-empty':
          insertDiagram(view, op.slice(8) as 'flowchart' | 'sequence' | 'timeline' | 'empty');
          break;
        case 'callout-note':
        case 'callout-tip':
        case 'callout-warning':
          insertCallout(view, op.slice(8) as 'note' | 'tip' | 'warning');
          break;
        case 'code-block':
          insertCodeBlock(view);
          break;
        case 'rule':
          insertRule(view);
          break;
        case 'task-toggle':
          toggleTask(view);
          break;
        case 'clear':
          clearFormatting(view);
          break;
        case 'table-tidy':
          runTableAction(view, 'tidy');
          break;
        default:
          return;
      }
      view.focus();
    },
    [absolutePath, path, changeMode, flash, doReload, anchorAtCaret],
  );
  const runOpRef = useRef(runOp);
  runOpRef.current = runOp;
  const onOpenAsCodeRef = useRef(onOpenAsCode);
  onOpenAsCodeRef.current = onOpenAsCode;

  const closeCards = useCallback(() => {
    setLinkCard(null);
    setPictureCard(null);
    // After the card has left the page, so nothing takes the focus back from the text.
    viewRef.current?.focus();
    window.setTimeout(() => viewRef.current?.focus(), 0);
  }, []);

  // Create the editor once for this file.
  useLayoutEffect(() => {
    const host = hostRef.current;
    if (!host) return undefined;
    const view = new EditorView({ state: makeState(file.content), parent: host });
    viewRef.current = view;
    const w = window as unknown as { __prismDocs?: Record<string, unknown> };
    w.__prismDocs = w.__prismDocs ?? {};
    w.__prismDocs[path] = {
      value: () => serialize(),
      cursor: () => {
        const head = view.state.selection.main.head;
        const line = view.state.doc.lineAt(head);
        return { line: line.number, column: head - line.from + 1 };
      },
      // Test seam: put the caret at a line and column (both counted from 1) and focus the editor.
      goto: (lineNumber: number, column = 1) => {
        const line = view.state.doc.line(Math.min(Math.max(1, lineNumber), view.state.doc.lines));
        view.dispatch({ selection: { anchor: Math.min(line.from + column - 1, line.to) }, scrollIntoView: true });
        view.focus();
      },
      // Test seam: select from one line and column to another (all counted from 1) and focus the editor.
      select: (fromLine: number, fromColumn: number, toLine: number, toColumn: number) => {
        const at = (n: number, c: number) => {
          const line = view.state.doc.line(Math.min(Math.max(1, n), view.state.doc.lines));
          return Math.min(line.from + c - 1, line.to);
        };
        view.dispatch({ selection: { anchor: at(fromLine, fromColumn), head: at(toLine, toColumn) } });
        view.focus();
      },
    };
    const unregister = registerFileEditor(path, { save: () => saveRef.current() });
    return () => {
      unregister();
      if (w.__prismDocs) delete w.__prismDocs[path];
      window.clearTimeout(statusTimer.current);
      window.clearTimeout(noteTimer.current);
      view.destroy();
      viewRef.current = null;
    };
    // The editor is created once per mounted file; later changes come through the effects below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    knownRef.current = knownTags ? new Set(knownTags) : null;
    viewRef.current?.dispatch({ effects: knownTagsChanged.of(null) });
  }, [knownTags]);

  useEffect(() => {
    viewRef.current?.dispatch({
      effects: themeCompartment.reconfigure(editorTheme(theme.prism, theme.palette.mode === 'dark')),
    });
  }, [theme]);

  // The app re-read the file (it was opened again, or saved): treat it like any other news from disk.
  useEffect(() => {
    adoptDisk(file.content);
  }, [file.content, adoptDisk]);

  useEffect(() => {
    onDirtyChange(path, dirty);
  }, [path, dirty, onDirtyChange]);
  useEffect(() => () => onDirtyChange(path, false), [path, onDirtyChange]);

  // Showing the tab: measure, focus, publish the status bar. Hiding it: take the status bar item away.
  useEffect(() => {
    if (!active) return undefined;
    const view = viewRef.current;
    view?.requestMeasure();
    if (modeRef.current === 'read') readRef.current?.focus();
    else view?.focus();
    publishStatus();
    return () => propsRef.current.onStatus(null);
  }, [active, publishStatus]);

  // The tab is showing: this editor is the one the Format and File tabs act on.
  useEffect(() => {
    if (!active) return undefined;
    const view = viewRef.current;
    if (!view) return undefined;
    return activateEditor(
      { path, run: (op) => runOpRef.current(op) },
      { path, mode: modeRef.current, dirty: dirtyRef.current, focused: view.hasFocus, marks: computeMarks(view.state) },
    );
  }, [active, path]);
  useEffect(() => {
    publishRibbon();
  }, [dirty, mode, publishRibbon]);

  // After a mode change: put the caret back (or focus the reading view), restore the scroll, refresh the status bar.
  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    if (mode === 'read') {
      readRef.current?.focus();
    } else {
      view.requestMeasure();
      view.scrollDOM.scrollTop = scrollRef.current;
      if (activeRef.current) view.focus();
    }
    publishStatus();
  }, [mode, publishStatus]);

  // The Specification view: headings beside the text, and a jump to one of them.
  useEffect(() => {
    if (!active || !outline) return undefined;
    const view = viewRef.current;
    if (!view) return undefined;
    const unregister = registerOutlineNav({
      path,
      jump: (index) => {
        const item = outlineItems.current[index];
        if (!item) return;
        jumpUntil.current = Date.now() + 500;
        currentHeading.current = index;
        if (modeRef.current === 'read') {
          const heads = readRef.current?.querySelectorAll('h1,h2,h3,h4,h5,h6');
          heads?.[index]?.scrollIntoView({ block: 'start' });
        } else {
          view.dispatch({ selection: { anchor: item.from }, effects: EditorView.scrollIntoView(item.from, { y: 'start', yMargin: 8 }) });
          view.focus();
        }
        publishOutlineRef.current(false);
      },
    });
    const onScroll = () => publishOutlineRef.current(false);
    view.scrollDOM.addEventListener('scroll', onScroll, { passive: true });
    publishOutlineRef.current(true);
    return () => {
      view.scrollDOM.removeEventListener('scroll', onScroll);
      unregister();
    };
  }, [active, outline, path]);
  useEffect(() => {
    if (mode === 'read') publishOutlineRef.current(true);
  }, [mode, readText]);

  // A request from the shell to show the file in one mode (Plan › Read, Plan › Edit…).
  const handledRequest = useRef(0);
  useEffect(() => {
    if (!active || !modeRequest || modeRequest.n === handledRequest.current) return;
    handledRequest.current = modeRequest.n;
    changeMode(modeRequest.mode);
    if (modeRequest.mode !== 'read') viewRef.current?.focus();
  }, [active, modeRequest, changeMode]);

  // The status bar's mode menu.
  useEffect(() => {
    const onMode = (e: Event) => {
      const next = (e as CustomEvent<DocMode>).detail;
      if (activeRef.current && (next === 'source' || next === 'live' || next === 'read')) changeMode(next);
    };
    window.addEventListener(DOC_MODE_EVENT, onMode);
    return () => window.removeEventListener(DOC_MODE_EVENT, onMode);
  }, [changeMode]);

  // A double-click in the Project panel: the caret goes into the document once the click is over.
  useEffect(() => {
    const onFocus = () => {
      if (!activeRef.current) return;
      if (modeRef.current === 'read') readRef.current?.focus();
      else viewRef.current?.focus();
    };
    window.addEventListener(FOCUS_EDITOR_EVENT, onFocus);
    return () => window.removeEventListener(FOCUS_EDITOR_EVENT, onFocus);
  }, []);

  // File › Save in the ribbon.
  useEffect(() => {
    const onSaveEvent = () => {
      if (activeRef.current) void saveRef.current();
    };
    window.addEventListener(FILE_SAVE_EVENT, onSaveEvent);
    return () => window.removeEventListener(FILE_SAVE_EVENT, onSaveEvent);
  }, []);

  // Look for a change on disk while the tab is showing, and when the window comes back to the front.
  useEffect(() => {
    if (!active) return undefined;
    let stopped = false;
    const check = async () => {
      if (stopped || savingRef.current) return;
      const disk = await propsRef.current.readDisk(path).catch(() => null);
      if (!stopped && disk) adoptDisk(disk.content);
    };
    const timer = window.setInterval(() => void check(), pollMs());
    window.addEventListener('focus', check);
    return () => {
      stopped = true;
      window.clearInterval(timer);
      window.removeEventListener('focus', check);
    };
  }, [active, path, adoptDisk]);

  return (
    <Box
      data-testid="doc-editor"
      data-path={path}
      data-mode={mode}
      {...{ [EDITOR_ATTR]: 'true' }}
      onKeyDown={(e: React.KeyboardEvent) => {
        // Ctrl+E and Ctrl+Shift+E also work from the header and the reading view; inside the text the keymap did it.
        if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === 'e' && !e.defaultPrevented) {
          e.preventDefault();
          switchRef.current(e.shiftKey ? 'swap' : 'toggle');
          return;
        }
        // Ctrl+S anywhere in the editor's own area (header, notice) saves; inside the text the keymap already did.
        if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's' && !e.defaultPrevented) {
          e.preventDefault();
          void saveRef.current();
        }
      }}
      sx={(t: Theme) => ({
        display: active ? 'flex' : 'none',
        flexDirection: 'column',
        flex: 1,
        minHeight: 0,
        backgroundColor: t.prism.surface.paper,
        color: t.prism.text.primary,
      })}
    >
      <Box
        sx={(t: Theme) => ({
          height: 36,
          flex: 'none',
          display: 'flex',
          alignItems: 'center',
          gap: 2,
          px: 4,
          backgroundColor: t.palette.background.paper,
          borderBottom: `1px solid ${t.prism.border.hairline}`,
        })}
      >
        <DescriptionOutlinedIcon sx={{ fontSize: 16, color: 'text.secondary' }} />
        <Typography
          data-testid="doc-editor-filepath"
          sx={(t: Theme) => ({ fontFamily: t.prism.font.mono, fontSize: '12px', fontWeight: 600 })}
        >
          {path}
        </Typography>
        {dirty ? (
          <Box
            data-testid="doc-state"
            data-state="edited"
            sx={{ display: 'inline-flex', alignItems: 'center', gap: 1.5 }}
          >
            <Box
              data-testid="doc-edited-dot"
              title="Unsaved changes"
              sx={(t: Theme) => ({
                width: 8,
                height: 8,
                borderRadius: '50%',
                backgroundColor: t.prism.status.needsYou.solid,
              })}
            />
            <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>Edited · Ctrl+S saves</Typography>
          </Box>
        ) : (
          <Typography
            data-testid="doc-state"
            data-state="saved"
            sx={(t: Theme) => ({ fontSize: '12px', color: t.prism.status.ok.fg })}
          >
            Saved
          </Typography>
        )}
        {note && (
          <Typography data-testid="doc-note" sx={{ fontSize: '12px', color: 'text.secondary' }}>
            {note}
          </Typography>
        )}
        <Box sx={{ flex: 1 }} />
        <Box
          role="group"
          aria-label="Show this file as"
          sx={(t: Theme) => ({
            display: 'inline-flex',
            border: `1px solid ${t.prism.border.strong}`,
            borderRadius: `${t.prism.radius.control}px`,
            overflow: 'hidden',
          })}
        >
          {MODE_ORDER.map(([m, Icon, testId]) => (
            <Box
              key={m}
              component="button"
              type="button"
              data-testid={testId}
              aria-pressed={mode === m}
              title={MODE_HINT[m]}
              onClick={() => changeMode(m)}
              sx={segment(mode === m, false)}
            >
              <Icon sx={{ fontSize: 14 }} />
              {MODE_LABEL[m]}
            </Box>
          ))}
        </Box>
      </Box>
      {large && mode === 'source' && (
        <Box
          data-testid="doc-large-notice"
          role="note"
          sx={(t: Theme) => ({
            display: 'flex',
            alignItems: 'center',
            gap: 3,
            px: 4,
            py: 1.5,
            fontSize: '13px',
            color: t.prism.status.needsYou.fg,
            backgroundColor: t.prism.status.needsYou.bg,
            borderBottom: `1px solid ${t.prism.status.needsYou.border}`,
          })}
        >
          <span>This file is large, so it opens as plain text.</span>
          <Box
            component="button"
            type="button"
            data-testid="doc-large-live"
            onClick={() => changeMode('live')}
            sx={(t: Theme) => ({ ...segment(false, false)(t), border: `1px solid ${t.prism.border.strong}`, borderRadius: `${t.prism.radius.control}px` })}
          >
            Show it formatted anyway
          </Box>
        </Box>
      )}
      {conflict !== null && (
        <DiskNotice
          testIdPrefix="doc-disk"
          onReload={() => {
            load(conflict);
            viewRef.current?.focus();
          }}
          onKeep={() => {
            baselineRef.current = conflict;
            setConflict(null);
            refreshDirty();
            viewRef.current?.focus();
          }}
        />
      )}
      {ask === 'reload' && (
        <AskCard
          testId="doc-reload-ask"
          message="This file has changes you have not saved. Loading it again from disk drops them."
          confirm="Load it again"
          onCancel={() => {
            setAsk(null);
            viewRef.current?.focus();
          }}
          onConfirm={() => {
            setAsk(null);
            void doReload();
          }}
        />
      )}
      {ask === 'code' && (
        <AskCard
          testId="doc-code-ask"
          message="This file has changes you have not saved. They are saved first, then the file opens in the code editor."
          confirm="Save and open"
          onCancel={() => {
            setAsk(null);
            viewRef.current?.focus();
          }}
          onConfirm={() => {
            setAsk(null);
            void saveRef.current().then((ok) => ok && onOpenAsCodeRef.current?.(path));
          }}
        />
      )}
      <Box
        ref={hostRef}
        data-testid="doc-editor-surface"
        sx={{
          flex: 1,
          minHeight: 0,
          position: 'relative',
          display: mode === 'read' ? 'none' : 'block',
          '& .cm-editor': { height: '100%' },
        }}
      />
      {mode === 'read' && (
        <Box
          ref={readRef}
          tabIndex={0}
          data-testid="doc-reading"
          aria-label={`Reading ${path}`}
          onScroll={() => publishOutlineRef.current(false)}
          sx={{ flex: 1, minHeight: 0, overflow: 'auto', outline: 'none', px: 4, py: 4 }}
        >
          <Box sx={{ maxWidth: 760, mx: 'auto' }}>
            <MarkdownView source={readText} variant="document" baseDir={dirOf(path)} testId="doc-reading-text" />
          </Box>
        </Box>
      )}
      {linkCard && (
        <LinkPopover
          anchor={linkCard.anchor}
          info={linkCard.info}
          onClose={closeCards}
          onApply={(text, url) => {
            const view = viewRef.current;
            if (view) applyLink(view, linkCard.info, text, url);
            closeCards();
          }}
          onRemove={() => {
            const view = viewRef.current;
            if (view) removeLink(view, linkCard.info);
            closeCards();
          }}
        />
      )}
      {pictureCard && (
        <PicturePopover
          anchor={pictureCard.anchor}
          files={projectFiles ?? []}
          docDir={dirOf(path)}
          initialAlt={pictureCard.alt}
          onClose={closeCards}
          onInsert={(alt, src) => {
            const view = viewRef.current;
            if (view) insertPicture(view, pictureCard.range, alt, src);
            closeCards();
          }}
        />
      )}
    </Box>
  );
};

export default MarkdownFileEditor;
