import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { Box, Button, TextField, Typography } from '@mui/material';
import type { FacetTokens } from '../theme/facetTheme';
import type { PromptFileContent, PromptFileStatus } from '../types/prism';
import {
  listPromptFiles,
  readPromptFile,
  restorePromptFiles,
  savePromptFile,
} from '../api/prismClient';

interface PromptFilesSectionProps {
  tokens: FacetTokens;
  workspaceRoot: string;
  sectionSx: object;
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
  board: 'Agent Chat messages',
  skill: 'Skill file',
  bridge: 'Local models (tool calling)',
  docs: 'How templates work',
  custom: 'Your own files',
};

const STATUS_COLORS: Record<string, string> = {
  default: 'var(--prism-status-ok-fg)',
  modified: 'var(--prism-status-needs-you-fg)',
  missing: 'var(--prism-status-error-fg)',
  custom: 'var(--prism-status-running-fg)',
};

/**
 * Settings: every file an agent's instructions come from, grouped by purpose, with its status
 * against the factory default, an editor, a diff and "Restore factory default".
 */
export const PromptFilesSection: React.FC<PromptFilesSectionProps> = ({
  tokens,
  workspaceRoot,
  sectionSx,
}) => {
  const [files, setFiles] = useState<PromptFileStatus[]>([]);
  const [selected, setSelected] = useState<PromptFileContent | null>(null);
  const [draft, setDraft] = useState('');
  const [showDiff, setShowDiff] = useState(false);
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

  const run = async (action: () => Promise<string | void>) => {
    try {
      const text = await action();
      setNotice(text ? { text, error: false } : null);
    } catch (err) {
      setNotice({ text: err instanceof Error ? err.message : String(err), error: true });
    }
    await refresh();
  };

  const open = (path: string) =>
    run(async () => {
      const content = await readPromptFile(path, workspaceRoot);
      setSelected(content);
      setDraft(content.content);
      setShowDiff(false);
    });
  const adopt = (content: PromptFileContent) => {
    setSelected(content);
    setDraft(content.content);
  };

  const shortName = (path: string) => path.replace(/^\.prism\/(prompts|agents)\//, '');

  return (
    <Box sx={sectionSx} data-testid="settings-section-prompts">
      <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
        <Typography sx={{ fontSize: '13px', fontWeight: 700 }}>
          What the agents are told (prompt and role files)
        </Typography>
        <Button
          size="small"
          data-testid="prompt-restore-all"
          onClick={() =>
            void run(async () => {
              const restored = await restorePromptFiles(null, workspaceRoot);
              if (selected) adopt(await readPromptFile(selected.path, workspaceRoot));
              return `${restored.length} file(s) restored to the factory default.`;
            })
          }
          sx={{ ml: 'auto', height: 24, fontSize: '12px' }}
        >
          Restore all to factory default
        </Button>
      </Box>
      <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
        Everything an agent reads comes from these files and is read again every time an agent
        starts. Edit them freely; only &quot;Restore factory default&quot; ever replaces your text.
      </Typography>
      {notice && (
        <Typography
          data-testid="prompt-notice"
          sx={{ fontSize: '12px', color: notice.error ? 'var(--prism-status-error-fg)' : 'var(--prism-status-ok-fg)' }}
        >
          {notice.text}
        </Typography>
      )}
      <Box sx={{ display: 'grid', gridTemplateColumns: 'minmax(260px, 340px) 1fr', gap: 2 }}>
        <Box
          data-testid="prompt-file-list"
          sx={{ display: 'flex', flexDirection: 'column', gap: 1, maxHeight: 420, overflowY: 'auto' }}
        >
          {Object.entries(groups).map(([group, entries]) => (
            <Box key={group} data-testid={`prompt-group-${group}`}>
              <Typography sx={{ fontSize: '12px', color: tokens.textMuted, fontWeight: 700 }}>
                {GROUP_LABELS[group] ?? group}
              </Typography>
              {entries.map((file) => (
                <Box
                  key={file.path}
                  component="button"
                  type="button"
                  data-testid={`prompt-file-${shortName(file.path)}`}
                  title={file.purpose}
                  onClick={() => void open(file.path)}
                  sx={{
                    display: 'flex',
                    alignItems: 'center',
                    gap: 1,
                    width: '100%',
                    textAlign: 'left',
                    border: 'none',
                    borderRadius: '2px',
                    cursor: 'pointer',
                    fontSize: '12px',
                    py: 0.25,
                    px: 0.5,
                    bgcolor: selected?.path === file.path ? tokens.selectionBg : 'transparent',
                    color: selected?.path === file.path ? tokens.selectionFg : tokens.textPrimary,
                  }}
                >
                  <span style={{ flex: 1, overflow: 'hidden', textOverflow: 'ellipsis' }}>
                    {shortName(file.path)}
                  </span>
                  <span
                    data-testid={`prompt-status-${shortName(file.path)}`}
                    style={{
                      fontSize: 12,
                      padding: '0 5px',
                      borderRadius: 2,
                      border: `1px solid ${STATUS_COLORS[file.status] ?? tokens.border}`,
                      color: STATUS_COLORS[file.status] ?? tokens.textMuted,
                    }}
                  >
                    {file.status === 'modified'
                      ? 'changed by you'
                      : file.status === 'outdated'
                        ? 'outdated default (will upgrade)'
                        : file.status}
                  </span>
                </Box>
              ))}
            </Box>
          ))}
        </Box>
        <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1, minWidth: 0 }}>
          {selected ? (
            <>
              <Typography data-testid="prompt-editor-path" sx={{ fontSize: '12px', fontWeight: 600 }}>
                {selected.path}
              </Typography>
              <TextField
                multiline
                minRows={10}
                maxRows={18}
                value={draft}
                onChange={(e) => setDraft(e.target.value)}
                inputProps={{ 'data-testid': 'prompt-editor', spellCheck: false }}
                sx={{ '& .MuiInputBase-root': { fontSize: '12px', fontFamily: 'monospace' } }}
              />
              <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap' }}>
                <Button
                  size="small"
                  variant="contained"
                  data-testid="prompt-save"
                  disabled={draft === selected.content}
                  onClick={() =>
                    void run(async () => {
                      adopt(await savePromptFile(selected.path, draft, workspaceRoot));
                      return 'Saved. The next agent that starts reads it.';
                    })
                  }
                  sx={{ height: 26, fontSize: '12px' }}
                >
                  Save
                </Button>
                <Button
                  size="small"
                  data-testid="prompt-diff-toggle"
                  disabled={selected.default_content === null}
                  onClick={() => setShowDiff((prev) => !prev)}
                  sx={{ height: 26, fontSize: '12px' }}
                >
                  {showDiff ? 'Hide changes' : 'Show changes from factory default'}
                </Button>
                <Button
                  size="small"
                  color="warning"
                  data-testid="prompt-restore"
                  disabled={selected.default_content === null}
                  onClick={() =>
                    void run(async () => {
                      await restorePromptFiles(selected.path, workspaceRoot);
                      adopt(await readPromptFile(selected.path, workspaceRoot));
                      return 'Restored to the factory default.';
                    })
                  }
                  sx={{ height: 26, fontSize: '12px' }}
                >
                  Restore factory default
                </Button>
              </Box>
              {showDiff && (
                <Box
                  component="pre"
                  data-testid="prompt-diff"
                  sx={{
                    m: 0,
                    p: 1,
                    fontSize: '12px',
                    maxHeight: 200,
                    overflow: 'auto',
                    bgcolor: tokens.contentBg,
                    border: `1px solid ${tokens.border}`,
                    whiteSpace: 'pre-wrap',
                  }}
                >
                  {selected.diff || 'No changes: this is the factory default.'}
                </Box>
              )}
            </>
          ) : (
            <Typography data-testid="prompt-editor-empty" sx={{ fontSize: '12px', color: tokens.textMuted }}>
              Choose a file on the left to read or change it.
            </Typography>
          )}
        </Box>
      </Box>
    </Box>
  );
};
