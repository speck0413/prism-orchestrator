// The document editor for .md files, Source mode (design spec I1, batch M3): CodeMirror 6, one editor per open
// file. The editor holds the buffer; the file on disk is only touched by Save, which writes exactly the buffer.
// This module is loaded on demand (React.lazy in App), so CodeMirror is its own chunk.
import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Box, Tooltip, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import { useTheme } from '@mui/material/styles';
import DescriptionOutlinedIcon from '@mui/icons-material/DescriptionOutlined';
import CodeOutlinedIcon from '@mui/icons-material/CodeOutlined';
import NotesOutlinedIcon from '@mui/icons-material/NotesOutlined';
import VisibilityOutlinedIcon from '@mui/icons-material/VisibilityOutlined';
import { Compartment, EditorState } from '@codemirror/state';
import {
  EditorView,
  drawSelection,
  highlightActiveLine,
  highlightActiveLineGutter,
  keymap,
  lineNumbers,
} from '@codemirror/view';
import { defaultKeymap, history, historyKeymap } from '@codemirror/commands';
import { findNext, findPrevious, search, searchKeymap } from '@codemirror/search';
import { markdown, markdownLanguage } from '@codemirror/lang-markdown';
import type { WorkspaceFileContent } from '../types/prism';
import { findLanguage } from '../markdown/highlight';
import { countWords, parseDocText } from './bytes';
import { DiskNotice } from './DiskNotice';
import { FILE_SAVE_EVENT } from './events';
import { registerFileEditor } from './fileEditors';
import { EDITOR_ATTR } from './scope';
import { createFindPanel, openReplace } from './findPanel';
import { editorHighlighting, editorTheme } from './theme';

export interface DocStatus {
  mode: 'Source';
  words: number;
  line: number;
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
}

/** Tests can shorten the check for a changed file: `window.__PRISM_FILE_POLL_MS = 200`. */
function pollMs(): number {
  const ms = (window as unknown as { __PRISM_FILE_POLL_MS?: number }).__PRISM_FILE_POLL_MS;
  return typeof ms === 'number' && ms > 0 ? ms : 2000;
}

const themeCompartment = new Compartment();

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
}) => {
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
    setDirty(serialize() !== baselineRef.current);
  }, [serialize]);

  const publishStatus = useCallback(() => {
    const view = viewRef.current;
    if (!view || !activeRef.current) return;
    propsRef.current.onStatus({
      mode: 'Source',
      words: countWords(view.state.doc.toString()),
      line: view.state.doc.lineAt(view.state.selection.main.head).number,
    });
  }, []);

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
        lineNumbers(),
        highlightActiveLine(),
        highlightActiveLineGutter(),
        drawSelection(),
        history(),
        EditorView.lineWrapping,
        markdown({ base: markdownLanguage, codeLanguages: (info) => findLanguage(info) }),
        editorHighlighting(),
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
          if (u.docChanged || u.selectionSet) schedulePublishRef.current();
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
    view?.focus();
    publishStatus();
    return () => propsRef.current.onStatus(null);
  }, [active, publishStatus]);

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
      data-mode="source"
      {...{ [EDITOR_ATTR]: 'true' }}
      onKeyDown={(e: React.KeyboardEvent) => {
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
          <Box
            component="button"
            type="button"
            data-testid="doc-mode-source"
            aria-pressed="true"
            title="Every character as typed"
            sx={segment(true, false)}
          >
            <CodeOutlinedIcon sx={{ fontSize: 14 }} />
            Source
          </Box>
          <Tooltip title="Coming next">
            <span style={{ display: 'inline-flex' }}>
              <Box
                component="button"
                type="button"
                disabled
                data-testid="doc-mode-live"
                aria-pressed="false"
                sx={segment(false, true)}
              >
                <NotesOutlinedIcon sx={{ fontSize: 14 }} />
                Live preview
              </Box>
            </span>
          </Tooltip>
          <Tooltip title="Coming next">
            <span style={{ display: 'inline-flex' }}>
              <Box
                component="button"
                type="button"
                disabled
                data-testid="doc-mode-read"
                aria-pressed="false"
                sx={segment(false, true)}
              >
                <VisibilityOutlinedIcon sx={{ fontSize: 14 }} />
                Reading
              </Box>
            </span>
          </Tooltip>
        </Box>
      </Box>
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
      <Box
        ref={hostRef}
        data-testid="doc-editor-surface"
        sx={{ flex: 1, minHeight: 0, position: 'relative', '& .cm-editor': { height: '100%' } }}
      />
    </Box>
  );
};

export default MarkdownFileEditor;
