// One prompt or agent role file in the document editor, embedded in Settings (design spec H1 rows 4 and 6, M8):
// template tags are chips and are never changed by a format command, the placeholders the file may use are
// listed beside it, a tag PRISM does not know is underlined, and the file can be compared with, or put back to,
// the built-in version. Saving writes exactly the text in the editor.
import React, { lazy, Suspense, useCallback, useEffect, useMemo, useState } from 'react';
import { Box, Button, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import type { PromptFileContent, WorkspaceFileContent } from '../types/prism';
import { readPromptFile, readWorkspaceFile, restorePromptFiles, savePromptFile } from '../api/prismClient';
import { knownPlaceholders, diffLines, documentedPlaceholders, unknownPlaceholders } from './promptDocs';
import { SideBySideDiff } from './SideBySideDiff';

const MarkdownFileEditor = lazy(() => import('../editor/MarkdownFileEditor'));

const README = '.prism/prompts/README.md';
const noop = () => undefined;

interface PromptEditorPanelProps {
  workspaceRoot: string;
  /** Project-relative path under `.prism/prompts/` or `.prism/agents/`. */
  path: string;
  /** Test id of the box that holds the editor (`prompt-editor`, `settings-agent-spec-editor`). */
  editorTestId: string;
  /** Unsaved changes in this file came or went. */
  onDirtyChange: (path: string, dirty: boolean) => void;
  /** The file was saved or restored: lists that show its state should look again. */
  onChanged?: () => void;
  onClose?: () => void;
  /** Close asked while there are unsaved changes (the section decides what to do). */
  closeLabel?: string;
}

export const PromptEditorPanel: React.FC<PromptEditorPanelProps> = ({
  workspaceRoot,
  path,
  editorTestId,
  onDirtyChange,
  onChanged,
  onClose,
  closeLabel = 'Close',
}) => {
  const [file, setFile] = useState<PromptFileContent | null>(null);
  const [readme, setReadme] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [text, setText] = useState('');
  const [compare, setCompare] = useState<{ left: string; right: string } | null>(null);
  const [confirmRestore, setConfirmRestore] = useState(false);
  const [version, setVersion] = useState(0);
  const [dirty, setDirty] = useState(false);

  const load = useCallback(async () => {
    try {
      const loaded = await readPromptFile(path, workspaceRoot || undefined);
      setFile(loaded);
      setText(loaded.content);
      setError(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }, [path, workspaceRoot]);
  useEffect(() => {
    setFile(null);
    setCompare(null);
    setConfirmRestore(false);
    setNotice(null);
    void load();
  }, [load]);
  useEffect(() => {
    let live = true;
    readWorkspaceFile(README, workspaceRoot || undefined)
      .then((f) => live && setReadme(f.content))
      .catch(() => live && setReadme(null));
    return () => {
      live = false;
    };
  }, [workspaceRoot]);

  const known = useMemo(() => (file ? knownPlaceholders(readme, path, file.default_content) : null), [file, readme, path]);
  const documented = useMemo(() => documentedPlaceholders(readme, path), [readme, path]);
  const unknown = useMemo(() => (known ? unknownPlaceholders(text, known) : []), [known, text]);

  const editorFile: WorkspaceFileContent | null = useMemo(
    () => (file ? { relative_path: path, language: 'markdown', content: file.content } : null),
    [file, path],
  );

  const onSave = useCallback(
    async (rel: string, content: string) => {
      try {
        const saved = await savePromptFile(rel, content, workspaceRoot || undefined);
        setFile(saved);
        setNotice(null);
        onChanged?.();
        return true;
      } catch (err) {
        setNotice(err instanceof Error ? err.message : String(err));
        return false;
      }
    },
    [workspaceRoot, onChanged],
  );
  const readDisk = useCallback(
    (rel: string): Promise<WorkspaceFileContent | null> =>
      readPromptFile(rel, workspaceRoot || undefined)
        .then((f) => ({ relative_path: rel, language: 'markdown', content: f.content }))
        .catch(() => null),
    [workspaceRoot],
  );
  const track = useCallback(
    (rel: string, isDirty: boolean) => {
      setDirty(isDirty);
      onDirtyChange(rel, isDirty);
    },
    [onDirtyChange],
  );
  // Leaving with the editor open must not leave the page believing a file is unsaved.
  useEffect(() => () => onDirtyChange(path, false), [path, onDirtyChange]);

  /** The text in the editor now (unsaved edits included), or what was loaded. */
  const bufferNow = (): string => {
    const docs = (window as unknown as { __prismDocs?: Record<string, { value: () => string }> }).__prismDocs;
    return docs?.[path]?.value() ?? file?.content ?? '';
  };

  const hasBuiltIn = file?.default_content != null;
  const sameAsBuiltIn = hasBuiltIn && file?.content === file?.default_content && !dirty;
  const restore = async () => {
    setConfirmRestore(false);
    try {
      await restorePromptFiles(path, workspaceRoot || undefined);
      await load();
      setCompare(null);
      setVersion((n) => n + 1);
      setNotice('Restored to the built-in version.');
      onChanged?.();
    } catch (err) {
      setNotice(err instanceof Error ? err.message : String(err));
    }
  };

  if (error) {
    return (
      <Typography role="alert" data-testid="prompt-editor-error" sx={{ fontSize: '13px', color: 'var(--prism-status-error-fg)' }}>
        {error}
      </Typography>
    );
  }

  return (
    <Box data-testid="prompt-editor-panel" data-path={path} sx={{ display: 'flex', flexDirection: 'column', gap: 1.5 }}>
      <Box sx={{ display: 'flex', alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
        <Typography sx={(t: Theme) => ({ fontFamily: t.prism.font.mono, fontSize: '13px', fontWeight: 600, flex: 1, minWidth: 0 })}>
          {path.replace(/^\.prism\/(prompts|agents)\//, '')}
        </Typography>
        <Button
          size="small"
          variant="outlined"
          data-testid="prompt-compare-btn"
          disabled={!hasBuiltIn}
          title={hasBuiltIn ? undefined : 'This file has no built-in version'}
          aria-pressed={compare !== null}
          onClick={() => (compare ? setCompare(null) : setCompare({ left: file?.default_content ?? '', right: bufferNow() }))}
        >
          {compare ? 'Hide the comparison' : 'Compare with the built-in'}
        </Button>
        <Button
          size="small"
          variant="outlined"
          data-testid="prompt-restore-builtin"
          disabled={!hasBuiltIn || sameAsBuiltIn}
          title={hasBuiltIn ? undefined : 'This file has no built-in version'}
          onClick={() => setConfirmRestore(true)}
        >
          Restore the built-in version
        </Button>
        {onClose && (
          <Button size="small" data-testid="prompt-editor-close" onClick={onClose}>
            {closeLabel}
          </Button>
        )}
      </Box>
      {confirmRestore && (
        <Box
          role="alertdialog"
          aria-label="Restore the built-in version"
          data-testid="prompt-restore-ask"
          sx={(t: Theme) => ({
            display: 'flex',
            alignItems: 'center',
            gap: 2,
            px: 3,
            py: 1.5,
            color: t.prism.status.needsYou.fg,
            backgroundColor: t.prism.status.needsYou.bg,
            border: `1px solid ${t.prism.status.needsYou.border}`,
            borderRadius: `${t.prism.radius.control}px`,
          })}
        >
          <Typography sx={{ fontSize: '13px', flex: 1 }}>
            This replaces the text of this file, including changes you have not saved, with the version that came with PRISM.
          </Typography>
          <Button size="small" variant="outlined" color="inherit" data-testid="prompt-restore-ask-cancel" onClick={() => setConfirmRestore(false)}>
            Cancel
          </Button>
          <Button size="small" variant="contained" autoFocus data-testid="prompt-restore-ask-confirm" onClick={() => void restore()}>
            Restore
          </Button>
        </Box>
      )}
      {notice && (
        <Typography data-testid="prompt-editor-notice" role="status" sx={{ fontSize: '13px', color: 'text.secondary' }}>
          {notice}
        </Typography>
      )}
      {compare && (
        <SideBySideDiff
          testId="prompt-compare"
          lines={diffLines(compare.left, compare.right)}
          leftTitle="Built-in version"
          rightTitle="Your version"
        />
      )}
      <Box sx={{ display: 'flex', gap: 2, flexWrap: 'wrap', alignItems: 'stretch' }}>
        <Box
          data-testid={editorTestId}
          sx={(t: Theme) => ({
            flex: '1 1 460px',
            minWidth: 0,
            height: 420,
            minHeight: 160,
            maxHeight: '80vh',
            resize: 'vertical',
            overflow: 'hidden',
            display: 'flex',
            flexDirection: 'column',
            border: `1px solid ${t.prism.border.strong}`,
            borderRadius: `${t.prism.radius.control}px`,
          })}
        >
          {editorFile && (
            <Suspense fallback={null}>
              <MarkdownFileEditor
                key={`${path}:${version}`}
                file={editorFile}
                active
                knownTags={known}
                onText={setText}
                onSave={onSave}
                readDisk={readDisk}
                onDirtyChange={track}
                onStatus={noop}
              />
            </Suspense>
          )}
        </Box>
        <Box
          component="aside"
          data-testid="prompt-placeholders"
          aria-label="Placeholders for this file"
          sx={(t: Theme) => ({
            flex: '0 1 260px',
            minWidth: 200,
            display: 'flex',
            flexDirection: 'column',
            gap: 1,
            p: 2,
            border: `1px solid ${t.prism.border.hairline}`,
            borderRadius: `${t.prism.radius.control}px`,
            backgroundColor: t.prism.surface.sunken,
            maxHeight: 420,
            overflow: 'auto',
          })}
        >
          <Typography sx={{ fontSize: '13px', fontWeight: 700 }}>Placeholders</Typography>
          <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>
            PRISM fills <code>{'{{name}}'}</code> in when it sends this text to an agent. Keep each tag exactly as it is written.
          </Typography>
          {documented.length === 0 ? (
            <Typography data-testid="prompt-placeholders-none" sx={{ fontSize: '12px', color: 'text.secondary' }}>
              This file lists no placeholders of its own.
            </Typography>
          ) : (
            <Box component="ul" sx={{ m: 0, p: 0, listStyle: 'none', display: 'flex', flexWrap: 'wrap', gap: 0.75 }}>
              {documented.map((name) => (
                <Box
                  component="li"
                  key={name}
                  data-testid={`prompt-placeholder-${name}`}
                  sx={(t: Theme) => ({
                    fontFamily: t.prism.font.mono,
                    fontSize: '12px',
                    px: 0.75,
                    borderRadius: `${t.prism.radius.control}px`,
                    color: t.prism.status.usage.fg,
                    backgroundColor: t.prism.status.usage.bg,
                    overflowWrap: 'anywhere',
                  })}
                >
                  {`{{${name}}}`}
                </Box>
              ))}
            </Box>
          )}
          {unknown.length > 0 && (
            <Box
              role="alert"
              data-testid="prompt-unknown-tags"
              sx={(t: Theme) => ({ color: t.prism.status.error.fg, display: 'flex', flexDirection: 'column', gap: 0.5 })}
            >
              <Typography sx={{ fontSize: '12px', fontWeight: 700, color: 'inherit' }}>PRISM does not know these</Typography>
              {unknown.map((name) => (
                <Typography key={name} data-testid={`prompt-unknown-${name}`} sx={(t: Theme) => ({ fontFamily: t.prism.font.mono, fontSize: '12px', color: 'inherit' })}>
                  {`{{${name}}}`}
                </Typography>
              ))}
              <Typography sx={{ fontSize: '12px', color: 'inherit' }}>
                A tag it does not know stays in the prompt as written, and the run reports it once.
              </Typography>
            </Box>
          )}
        </Box>
      </Box>
    </Box>
  );
};
