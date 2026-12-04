import React, { useEffect, useRef, useState } from 'react';
import { Box, Button, Chip, Typography } from '@mui/material';
import SaveOutlinedIcon from '@mui/icons-material/SaveOutlined';
import Editor, { loader } from '@monaco-editor/react';
import * as monaco from 'monaco-editor';
import type { FacetTokens } from '../theme/facetTheme';
import type { ThemeMode, WorkspaceFileContent } from '../types/prism';
import { FILE_SAVE_EVENT, FOCUS_EDITOR_EVENT } from '../editor/events';
import { registerFileEditor } from '../editor/fileEditors';
import { DiskNotice } from '../editor/DiskNotice';

// Configure Monaco locally so zero external CDN requests are ever made.
if (typeof window !== 'undefined') {
  const win = window as unknown as Record<string, unknown>;
  if (!win.MonacoEnvironment) {
    win.MonacoEnvironment = {
      getWorker: () => {
        const blob = new Blob(['self.onmessage = () => {};'], {
          type: 'application/javascript',
        });
        return new Worker(URL.createObjectURL(blob));
      },
    };
  }
}
loader.config({ monaco });
if (typeof window !== 'undefined') {
  const win = window as unknown as Record<string, unknown>;
  if (!win.monaco) {
    win.monaco = monaco;
  }
}


interface CodeEditorViewProps {
  tokens: FacetTokens;
  themeMode: ThemeMode;
  file: WorkspaceFileContent;
  onSaveFile?: (relativePath: string, content: string) => Promise<unknown>;
  /** False while another tab shows (the editor stays mounted so unsaved edits survive). */
  active?: boolean;
  /** Told when the file gains or loses unsaved edits, so closing it or the window can ask first. */
  onDirtyChange?: (relativePath: string, dirty: boolean) => void;
}

export const CodeEditorView: React.FC<CodeEditorViewProps> = ({
  tokens,
  themeMode,
  file,
  onSaveFile,
  active = true,
  onDirtyChange,
}) => {
  const [draft, setDraft] = useState(file.content);
  // What the file held when this text was loaded or saved. Unsaved edits are the difference from it.
  const [baseline, setBaseline] = useState(file.content);
  // New text that arrived from disk while the draft had unsaved edits: the person decides.
  const [incoming, setIncoming] = useState<string | null>(null);
  const lastPath = useRef(file.relative_path);
  const [saving, setSaving] = useState(false);
  const [savedNotice, setSavedNotice] = useState(false);
  const editorRef = useRef<monaco.editor.IStandaloneCodeEditor | null>(null);

  useEffect(() => {
    if (lastPath.current !== file.relative_path) {
      // A different file: start from its text.
      lastPath.current = file.relative_path;
      setDraft(file.content);
      setBaseline(file.content);
      setIncoming(null);
      return;
    }
    if (file.content === baseline) return;
    if (file.content === draft) {
      // Our own save came back.
      setBaseline(file.content);
      setIncoming(null);
    } else if (draft === baseline) {
      // No unsaved edits: the new text is simply loaded.
      setDraft(file.content);
      setBaseline(file.content);
    } else {
      setIncoming(file.content);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [file.relative_path, file.content]);

  useEffect(() => {
    setSavedNotice(false);
  }, [file.relative_path]);

  const isDirty = draft !== baseline;

  const handleSave = async () => {
    if (!onSaveFile || saving) return;
    const latestContent = editorRef.current?.getValue() ?? draft;
    setDraft(latestContent);
    setSaving(true);
    try {
      await onSaveFile(file.relative_path, latestContent);
      setSavedNotice(true);
      setTimeout(() => setSavedNotice(false), 2000);
    } finally {
      setSaving(false);
    }
  };

  const saveRef = useRef(handleSave);
  saveRef.current = handleSave;
  const activeRef = useRef(active);
  activeRef.current = active;

  // Unsaved edits are reported, and the "Save your changes?" ask can save this buffer.
  const path = file.relative_path;
  useEffect(() => {
    onDirtyChange?.(path, isDirty);
  }, [path, isDirty, onDirtyChange]);
  useEffect(() => () => onDirtyChange?.(path, false), [path, onDirtyChange]);
  useEffect(
    () =>
      registerFileEditor(path, {
        save: async () => {
          try {
            await saveRef.current();
            return true;
          } catch {
            return false;
          }
        },
      }),
    [path],
  );

  // Showing the tab, or a double-click in the Project panel: the caret goes into the file.
  useEffect(() => {
    if (active) editorRef.current?.focus();
  }, [active]);
  useEffect(() => {
    const onFocus = () => {
      if (activeRef.current) editorRef.current?.focus();
    };
    window.addEventListener(FOCUS_EDITOR_EVENT, onFocus);
    return () => window.removeEventListener(FOCUS_EDITOR_EVENT, onFocus);
  }, []);
  useEffect(() => {
    const onSave = () => {
      if (activeRef.current) void saveRef.current();
    };
    window.addEventListener(FILE_SAVE_EVENT, onSave);
    return () => window.removeEventListener(FILE_SAVE_EVENT, onSave);
  }, []);

  return (
    <Box
      data-testid="monaco-code-editor-view"
      onKeyDown={(e) => {
        if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
          e.preventDefault();
          void handleSave();
        }
      }}
      sx={{
        height: '100%',
        display: 'flex',
        flexDirection: 'column',
        bgcolor: tokens.contentBg,
        color: tokens.textPrimary,
      }}
    >
      <Box
        sx={{
          height: 28,
          px: 2,
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          bgcolor: tokens.panelBg,
          borderBottom: `1px solid ${tokens.border}`,
          flexShrink: 0,
          gap: 1,
        }}
      >
        <Typography
          data-testid="monaco-editor-filepath"
          sx={{ fontSize: '12px', fontWeight: 600 }}
        >
          {file.relative_path}
          {isDirty ? ' ●' : ''}
        </Typography>
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
          {savedNotice && (
            <Typography
              data-testid="monaco-saved-badge"
              sx={{ fontSize: '12px', color: 'var(--prism-status-ok-fg)', fontWeight: 600 }}
            >
              Saved
            </Typography>
          )}
          {onSaveFile && (
            <Button
              size="small"
              variant={isDirty ? 'contained' : 'outlined'}
              startIcon={<SaveOutlinedIcon sx={{ fontSize: 13 }} />}
              data-testid="monaco-save-btn"
              disabled={saving}
              onClick={() => void handleSave()}
              sx={{
                height: 20,
                px: 1,
                fontSize: '12px',
                textTransform: 'none',
                minWidth: 0,
              }}
            >
              {saving ? 'Saving…' : 'Save'}
            </Button>
          )}
          <Chip
            size="small"
            label={file.language}
            sx={{
              height: 18,
              fontSize: '12px',
              bgcolor: tokens.contentBg,
              color: tokens.textMuted,
              border: `1px solid ${tokens.border}`,
            }}
          />
        </Box>
      </Box>

      {incoming !== null && (
        <DiskNotice
          testIdPrefix="monaco-disk"
          onReload={() => {
            setDraft(incoming);
            setBaseline(incoming);
            setIncoming(null);
          }}
          onKeep={() => {
            setBaseline(incoming);
            setIncoming(null);
          }}
        />
      )}

      <Box sx={{ flex: 1, minHeight: 0 }}>
        <Editor
          height="100%"
          language={file.language}
          value={draft}
          onMount={(editor) => {
            editorRef.current = editor;
            if (activeRef.current) editor.focus();
          }}
          onChange={(val) => setDraft(val ?? '')}
          theme={themeMode === 'dark' ? 'vs-dark' : 'vs'}
          options={{
            readOnly: false,
            minimap: { enabled: false },
            fontSize: 12,
            lineNumbers: 'on',
            scrollBeyondLastLine: false,
            automaticLayout: true,
            renderLineHighlight: 'line',
          }}
        />
      </Box>
    </Box>
  );
};
