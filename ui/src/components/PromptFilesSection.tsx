import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Box, Button, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import type { FacetTokens } from '../theme/facetTheme';
import type { PromptFileStatus } from '../types/prism';
import { listPromptFiles, restorePromptFiles } from '../api/prismClient';
import { SettingsCard } from './settings/SettingsParts';
import { PromptEditorPanel } from './PromptEditorPanel';

interface PromptFilesSectionProps {
  tokens: FacetTokens;
  workspaceRoot: string;
  /** A file open in the editor on this page has (or no longer has) unsaved changes. */
  onDirtyChange: (path: string, dirty: boolean) => void;
}

const GROUP_LABELS: Record<string, string> = {
  agents: 'Role instructions',
  slice: 'Agent prompts',
  shared: 'Shared parts',
  milestone: 'Milestone check',
  planner: 'Automatic planner',
  plan: 'Project planning',
  notes: 'Notes PRISM adds',
  reasons: 'Why work stopped',
  probe: 'Usage checks',
  board: 'Activity messages',
  skill: 'Skill file',
  bridge: 'Local models (tool calling)',
  docs: 'How templates work',
  custom: 'Your own files',
};

/** The state of a file against the built-in one, in the words the page uses. */
export function promptState(status: string): { label: string; tone: 'quiet' | 'ok' | 'attention' | 'error' } {
  switch (status) {
    case 'default':
      return { label: 'Built-in', tone: 'quiet' };
    case 'modified':
      return { label: 'Changed by you', tone: 'attention' };
    case 'outdated':
      return { label: 'Newer built-in available', tone: 'attention' };
    case 'missing':
      return { label: 'Missing', tone: 'error' };
    case 'custom':
      return { label: 'Your own file', tone: 'ok' };
    default:
      return { label: status, tone: 'quiet' };
  }
}

/**
 * Settings › Prompts: every file an agent's instructions come from, with what it is used for and
 * its state against the built-in version. Edit opens the file in the document editor on this page
 * (template tags kept as they are, the placeholders beside it); the page's Save writes it too.
 * Restoring is an action.
 */
export const PromptFilesSection: React.FC<PromptFilesSectionProps> = ({ tokens, workspaceRoot, onDirtyChange }) => {
  const [editing, setEditing] = useState<string | null>(null);
  const [dirtyPath, setDirtyPath] = useState<string | null>(null);
  const [armedClose, setArmedClose] = useState(false);
  /** A restore from the table puts new text under an open editor: show it again from the file. */
  const [epoch, setEpoch] = useState(0);
  const panelRef = useRef<HTMLDivElement | null>(null);
  const track = useCallback(
    (path: string, dirty: boolean) => {
      setDirtyPath((prev) => (dirty ? path : prev === path ? null : prev));
      onDirtyChange(path, dirty);
    },
    [onDirtyChange],
  );
  useEffect(() => {
    if (editing) panelRef.current?.scrollIntoView?.({ block: 'start' });
  }, [editing]);
  const [files, setFiles] = useState<PromptFileStatus[]>([]);
  const [notice, setNotice] = useState<{ text: string; error: boolean } | null>(null);

  const refresh = useCallback(async () => {
    try {
      setFiles(await listPromptFiles(workspaceRoot));
    } catch (err) {
      setNotice({ text: err instanceof Error ? err.message : String(err), error: true });
    }
  }, [workspaceRoot]);
  useEffect(() => {
    void refresh();
  }, [refresh]);

  const groups = useMemo(() => {
    const out: Record<string, PromptFileStatus[]> = {};
    for (const file of files) (out[file.group] ??= []).push(file);
    return out;
  }, [files]);

  const edit = (path: string) => {
    if (dirtyPath && dirtyPath !== path) {
      setNotice({ text: `Save ${shortName(dirtyPath)} first (Ctrl+S, or Save below), then open another file.`, error: true });
      return;
    }
    setNotice(null);
    setEditing(editing === path ? null : path);
  };
  const close = () => {
    if (dirtyPath && !armedClose) {
      setArmedClose(true);
      setNotice({ text: 'This file has unsaved changes. Save it with Ctrl+S, or press Close again to drop them.', error: true });
      return;
    }
    setArmedClose(false);
    setNotice(null);
    setEditing(null);
  };

  const run = async (action: () => Promise<string | void>) => {
    try {
      const text = await action();
      setEpoch((n) => n + 1);
      setNotice(text ? { text, error: false } : null);
    } catch (err) {
      setNotice({ text: err instanceof Error ? err.message : String(err), error: true });
    }
    await refresh();
  };

  const shortName = (path: string) => path.replace(/^\.prism\/(prompts|agents)\//, '');
  const toneColor = (tone: string) => (t: Theme) =>
    tone === 'attention'
      ? t.prism.status.needsYou.fg
      : tone === 'ok'
        ? t.prism.status.ok.fg
        : tone === 'error'
          ? t.prism.status.error.fg
          : t.prism.text.secondary;
  const cell = { fontSize: '13px', py: 0.5, pr: 2, verticalAlign: 'middle' as const };

  return (
    <SettingsCard testId="settings-section-prompts">
      <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
        <Typography sx={{ fontSize: '13px', color: tokens.textMuted, flex: 1 }}>
          These are plain files in your project. Agents read them again every time one starts, so a change
          applies to the next agent. Only Restore ever replaces your text.
        </Typography>
        <Button
          size="small"
          variant="outlined"
          data-testid="prompt-restore-all"
          onClick={() =>
            void run(async () => {
              const restored = await restorePromptFiles(null, workspaceRoot);
              return `${restored.length} file(s) restored to the built-in version.`;
            })
          }
        >
          Restore all to built-in
        </Button>
      </Box>
      {notice && (
        <Typography
          data-testid="prompt-notice"
          role={notice.error ? 'alert' : 'status'}
          sx={{ fontSize: '13px', color: notice.error ? 'var(--prism-status-error-fg)' : 'var(--prism-status-ok-fg)' }}
        >
          {notice.text}
        </Typography>
      )}
      {editing && (
        <Box ref={panelRef} data-testid="prompt-editor-host">
          <PromptEditorPanel
            key={`${editing}:${epoch}`}
            workspaceRoot={workspaceRoot}
            path={editing}
            editorTestId="prompt-editor"
            onDirtyChange={track}
            onChanged={() => void refresh()}
            onClose={close}
          />
        </Box>
      )}
      <Box component="table" data-testid="prompt-file-list" sx={{ borderCollapse: 'collapse', width: '100%' }}>
        <thead>
          <tr style={{ textAlign: 'left', color: tokens.textMuted, fontSize: 12 }}>
            <th>File</th>
            <th>Used by</th>
            <th>State</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {Object.entries(groups).map(([group, entries]) => (
            <React.Fragment key={group}>
              <tr data-testid={`prompt-group-${group}`}>
                <Box component="td" colSpan={4} sx={{ fontSize: '12px', fontWeight: 700, color: tokens.textMuted, pt: 1.5, pb: 0.25 }}>
                  {GROUP_LABELS[group] ?? group}
                </Box>
              </tr>
              {entries.map((file) => {
                const state = promptState(file.status);
                const name = shortName(file.path);
                return (
                  <tr key={file.path} data-testid={`prompt-file-${name}`}>
                    <Box component="td" sx={cell}>
                      <code>{name}</code>
                    </Box>
                    <Box component="td" sx={{ ...cell, color: tokens.textMuted }}>{file.purpose}</Box>
                    <Box component="td" sx={cell}>
                      <Box
                        component="span"
                        data-testid={`prompt-status-${name}`}
                        sx={(t: Theme) => ({
                          fontSize: '12px',
                          px: 0.75,
                          borderRadius: `${t.prism.radius.pill}px`,
                          border: `1px solid ${t.prism.border.strong}`,
                          color: toneColor(state.tone)(t),
                          whiteSpace: 'nowrap',
                        })}
                      >
                        {state.label}
                      </Box>
                    </Box>
                    <Box component="td" sx={{ ...cell, textAlign: 'right', whiteSpace: 'nowrap' }}>
                      {file.status !== 'default' && file.status !== 'custom' && file.status !== 'missing' && (
                        <Button
                          size="small"
                          data-testid={`prompt-restore-${name}`}
                          onClick={() =>
                            void run(async () => {
                              await restorePromptFiles(file.path, workspaceRoot);
                              return `${name} restored to the built-in version.`;
                            })
                          }
                        >
                          Restore
                        </Button>
                      )}
                      <Button
                        size="small"
                        variant="outlined"
                        data-testid={`prompt-edit-${name}`}
                        disabled={file.status === 'missing'}
                        onClick={() => edit(file.path)}
                      >
                        {editing === file.path ? 'Editing' : 'Edit'}
                      </Button>
                    </Box>
                  </tr>
                );
              })}
            </React.Fragment>
          ))}
        </tbody>
      </Box>
    </SettingsCard>
  );
};
