import React, { useEffect, useRef, useState } from 'react';
import { Box, Button, Chip, Typography } from '@mui/material';
import SaveOutlinedIcon from '@mui/icons-material/SaveOutlined';
import Editor, { loader } from '@monaco-editor/react';
import * as monaco from 'monaco-editor';
import type { FacetTokens } from '../theme/facetTheme';
import type { ThemeMode, WorkspaceFileContent } from '../types/prism';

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

/** The ribbon's File › Save reaches the editor (which owns its text) through this window event. */
export const FILE_SAVE_EVENT = 'prism:file-save';

interface CodeEditorViewProps {
  tokens: FacetTokens;
  themeMode: ThemeMode;
  file: WorkspaceFileContent;
  onSaveFile?: (relativePath: string, content: string) => Promise<void>;
}

export const CodeEditorView: React.FC<CodeEditorViewProps> = ({
  tokens,
  themeMode,
  file,
  onSaveFile,
}) => {
  const [draft, setDraft] = useState(file.content);
  const [saving, setSaving] = useState(false);
  const [savedNotice, setSavedNotice] = useState(false);
  const editorRef = useRef<monaco.editor.IStandaloneCodeEditor | null>(null);

  useEffect(() => {
    setDraft(file.content);
  }, [file.relative_path, file.content]);

  useEffect(() => {
    setSavedNotice(false);
  }, [file.relative_path]);

  const isDirty = draft !== file.content;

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
  useEffect(() => {
    const onSave = () => void saveRef.current();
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

      <Box sx={{ flex: 1, minHeight: 0 }}>
        <Editor
          height="100%"
          language={file.language}
          value={draft}
          onMount={(editor) => {
            editorRef.current = editor;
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
