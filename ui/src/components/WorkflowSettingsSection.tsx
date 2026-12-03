import { MarkdownView } from '../markdown/MarkdownView';
import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { Box, Button, TextField, Typography } from '@mui/material';
import SmartToyOutlinedIcon from '@mui/icons-material/SmartToyOutlined';
import TerminalOutlinedIcon from '@mui/icons-material/TerminalOutlined';
import PersonOutlineIcon from '@mui/icons-material/PersonOutline';
import ChevronRightIcon from '@mui/icons-material/ChevronRight';
import type { Theme } from '@mui/material/styles';
import type { FacetTokens } from '../theme/facetTheme';
import { SettingsCard } from './settings/SettingsParts';
import type { WorkflowListing, WorkflowStep, WorkflowSummary } from '../types/prism';
import {
  applyWorkflow,
  exportWorkflow,
  importWorkflow,
  listWorkflows,
  saveWorkflow,
} from '../api/prismClient';

interface WorkflowSettingsSectionProps {
  tokens: FacetTokens;
  workspaceRoot: string;
  /** The steps in the page's draft, for a flow that came from no template. */
  stepLabels: string[];
  /** A template was applied: PRISM wrote the steps to the project's configuration at once. */
  onApplied: () => void;
}

const KIND_LABELS: Record<WorkflowStep['kind'], string> = {
  agent: 'An agent does this step',
  commands: 'PRISM runs commands (no agent)',
  human_gate: 'A person approves or rejects',
};

/** The icon of a step kind (agent, commands, person). */
export const StepKindIcon: React.FC<{ kind: WorkflowStep['kind']; color?: string }> = ({
  kind,
  color,
}) => {
  const sx = { fontSize: 18, color };
  if (kind === 'commands') return <TerminalOutlinedIcon sx={sx} titleAccess={KIND_LABELS[kind]} />;
  if (kind === 'human_gate') return <PersonOutlineIcon sx={sx} titleAccess={KIND_LABELS[kind]} />;
  return <SmartToyOutlinedIcon sx={sx} titleAccess={KIND_LABELS[kind]} />;
};

/** A workflow's steps as a simple vertical diagram: kind icon, label, where a failure goes. */
export const WorkflowDiagram: React.FC<{
  workflow: WorkflowSummary;
  tokens: FacetTokens;
  testIdPrefix: string;
}> = ({ workflow, tokens, testIdPrefix }) => (
  <Box
    data-testid={`${testIdPrefix}-${workflow.id}`}
    sx={{ display: 'flex', flexDirection: 'column', alignItems: 'stretch' }}
  >
    {workflow.steps.map((step, index) => (
      <React.Fragment key={step.id}>
        <Box
          data-testid={`${testIdPrefix}-step-${step.id}`}
          sx={{
            display: 'flex',
            gap: 1,
            alignItems: 'flex-start',
            border: `1px ${step.repair ? 'dashed' : 'solid'} ${tokens.border}`,
            borderRadius: '3px',
            p: 0.75,
          }}
        >
          <StepKindIcon kind={step.kind} color={tokens.textMuted} />
          <Box sx={{ minWidth: 0 }}>
            <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>
              {step.label}
              {step.milestone ? ' (once per milestone)' : ''}
            </Typography>
            <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
              {step.failure}
            </Typography>
          </Box>
        </Box>
        {index < workflow.steps.length - 1 && (
          <Typography
            aria-hidden
            sx={{ fontSize: '12px', color: tokens.textMuted, textAlign: 'center', lineHeight: 1.2 }}
          >
            {step.repair ? '' : '↓'}
          </Typography>
        )}
      </React.Fragment>
    ))}
  </Box>
);

/**
 * Settings: the templates the implementation flow can come from, a preview of the steps, and
 * Apply / Save current / Import / Export.
 */
export const WorkflowSettingsSection: React.FC<WorkflowSettingsSectionProps> = ({
  tokens,
  workspaceRoot,
  stepLabels,
  onApplied,
}) => {
  const [choosing, setChoosing] = useState(false);
  const [listing, setListing] = useState<WorkflowListing | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [notice, setNotice] = useState<{ text: string; error: boolean } | null>(null);
  const [saveName, setSaveName] = useState('');
  const [saveInProject, setSaveInProject] = useState(false);
  const [importPath, setImportPath] = useState('');
  const [exportPaths, setExportPaths] = useState<Record<string, string>>({});

  const refresh = useCallback(async () => {
    try {
      const next = await listWorkflows(workspaceRoot);
      setListing(next);
      setSelectedId((current) => current ?? next.applied ?? next.default_id);
    } catch (err) {
      setNotice({ text: err instanceof Error ? err.message : String(err), error: true });
    }
  }, [workspaceRoot]);
  useEffect(() => {
    void refresh();
  }, [refresh]);

  const run = async (action: () => Promise<string | void>) => {
    try {
      const text = await action();
      setNotice(text ? { text, error: false } : null);
    } catch (err) {
      setNotice({ text: err instanceof Error ? err.message : String(err), error: true });
    }
    await refresh();
  };

  const selected = useMemo(
    () => listing?.workflows.find((w) => w.id === selectedId) ?? null,
    [listing, selectedId],
  );
  const runActive = listing?.run_active ?? false;

  const inputSx = { '& .MuiInputBase-input': { fontSize: '12px', py: 0.5 } };

  const appliedWorkflow = listing?.workflows.find((w) => w.id === listing.applied) ?? null;
  const chipLabels = appliedWorkflow
    ? appliedWorkflow.steps.filter((st) => !st.repair).map((st) => st.label)
    : stepLabels;
  const currentName = appliedWorkflow?.name ?? 'Your own steps';

  return (
    <SettingsCard title="Steps for each ticket" testId="settings-section-workflow">
      <Typography sx={{ fontSize: '13px', color: tokens.textMuted }}>
        Every ticket goes through these steps before it merges.
      </Typography>
      {notice && (
        <Typography
          data-testid="workflow-notice"
          role={notice.error ? 'alert' : 'status'}
          sx={{ fontSize: '13px', color: notice.error ? 'var(--prism-status-error-fg)' : 'var(--prism-status-ok-fg)' }}
        >
          {notice.text}
        </Typography>
      )}
      {runActive && (
        <Typography data-testid="workflow-run-active" sx={{ fontSize: '13px', color: 'var(--prism-status-needs-you-fg)' }}>
          A build is running. The steps cannot be changed until it stops; the other changes on this page apply when the build is next started.
        </Typography>
      )}
      <Box data-testid="workflow-steps" sx={{ display: 'flex', gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
        {chipLabels.map((label, i) => (
          <React.Fragment key={`${label}-${i}`}>
            {i > 0 && <ChevronRightIcon aria-hidden sx={{ fontSize: 16, color: tokens.textMuted }} />}
            <Box
              component="span"
              data-testid="workflow-step-chip"
              sx={(t: Theme) => ({
                fontSize: '13px',
                px: 1,
                py: 0.25,
                borderRadius: `${t.prism.radius.pill}px`,
                border: `1px solid ${t.prism.status.running.border}`,
                bgcolor: t.prism.status.running.bg,
                color: t.prism.status.running.fg,
              })}
            >
              {i + 1}. {label}
            </Box>
          </React.Fragment>
        ))}
      </Box>
      <Typography sx={{ fontSize: '13px', color: tokens.textMuted }}>
        Template: <span data-testid="workflow-template-name">{currentName}</span>.{' '}
        <Button
          size="small"
          variant="text"
          data-testid="workflow-choose-another"
          aria-expanded={choosing}
          onClick={() => setChoosing((v) => !v)}
        >
          {choosing ? 'Hide the templates' : 'Choose another template…'}
        </Button>
      </Typography>
      {choosing && (<>
      <Box sx={{ display: 'grid', gridTemplateColumns: 'minmax(280px, 1fr) minmax(260px, 340px)', gap: 2 }}>
        <Box data-testid="workflow-list" sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
          {(listing?.workflows ?? []).map((w) => {
            const isCurrent = listing?.applied === w.id;
            return (
              <Box
                key={w.id}
                data-testid={`workflow-item-${w.id}`}
                onClick={() => setSelectedId(w.id)}
                sx={{
                  border: `1px solid ${selectedId === w.id ? tokens.accent ?? 'var(--prism-status-ok-fg)' : tokens.border}`,
                  borderRadius: '3px',
                  p: 1,
                  cursor: 'pointer',
                  display: 'flex',
                  flexDirection: 'column',
                  gap: 0.25,
                }}
              >
                <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
                  <Typography sx={{ fontSize: '13px', fontWeight: 700 }}>{w.name}</Typography>
                  {isCurrent && (
                    <Typography
                      data-testid={`workflow-current-${w.id}`}
                      sx={{ fontSize: '12px', color: 'var(--prism-status-ok-fg)', border: '1px solid var(--prism-status-ok-fg)', borderRadius: '8px', px: 0.75 }}
                    >
                      in use
                    </Typography>
                  )}
                  {w.origin !== 'factory' && (
                    <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                      {w.origin === 'user' ? 'yours' : 'this project'}
                    </Typography>
                  )}
                  <Box sx={{ ml: 'auto', display: 'flex', gap: 0.5 }}>
                    <Button
                      size="small"
                      variant="outlined"
                      data-testid={`workflow-apply-${w.id}`}
                      disabled={runActive || isCurrent}
                      onClick={(e) => {
                        e.stopPropagation();
                        void run(async () => {
                          const report = await applyWorkflow(w.id, {}, workspaceRoot);
                          onApplied();
                          return `Applied "${w.name}". The previous flow is saved to ${report.backup}.`;
                        });
                      }}
                      sx={{ height: 24, fontSize: '12px' }}
                    >
                      {isCurrent ? 'Applied' : 'Apply'}
                    </Button>
                    <Button
                      size="small"
                      data-testid={`workflow-export-${w.id}`}
                      onClick={(e) => {
                        e.stopPropagation();
                        void run(async () => {
                          const written = await exportWorkflow(
                            w.id,
                            exportPaths[w.id] ?? '',
                            workspaceRoot,
                          );
                          return `Exported to ${written}`;
                        });
                      }}
                      sx={{ height: 24, fontSize: '12px' }}
                    >
                      Export
                    </Button>
                  </Box>
                </Box>
                <Typography component="div" sx={{ fontSize: '12px' }}>
                  <MarkdownView source={w.description} variant="message" compact testId={`workflow-description-${w.id}`} />
                </Typography>
                <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                  Best for: {w.best_for}
                </Typography>
                <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                  Source:{' '}
                  {w.source_url ? (
                    <a
                      href={w.source_url}
                      target="_blank"
                      rel="noreferrer"
                      data-testid={`workflow-source-${w.id}`}
                      onClick={(e) => e.stopPropagation()}
                      style={{ color: tokens.textPrimary }}
                    >
                      {w.source_title}
                    </a>
                  ) : (
                    w.source_title
                  )}
                </Typography>
                <TextField
                  size="small"
                  placeholder="Export to (file.zip or folder; empty = Downloads)"
                  value={exportPaths[w.id] ?? ''}
                  onClick={(e) => e.stopPropagation()}
                  onChange={(e) => setExportPaths((prev) => ({ ...prev, [w.id]: e.target.value }))}
                  inputProps={{ 'data-testid': `workflow-export-path-${w.id}` }}
                  sx={inputSx}
                />
              </Box>
            );
          })}
        </Box>

        <Box data-testid="workflow-preview" sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
          {selected ? (
            <>
              <Typography sx={{ fontSize: '12px', fontWeight: 700 }}>
                Steps of {selected.name}
              </Typography>
              <WorkflowDiagram workflow={selected} tokens={tokens} testIdPrefix="workflow-diagram" />
              <Typography
                data-testid="workflow-attribution"
                sx={{ fontSize: '12px', color: tokens.textMuted }}
              >
                {selected.attribution_note}
              </Typography>
              {selected.parameters.length > 0 && (
                <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                  Uses your project&apos;s gate commands for:{' '}
                  {selected.parameters.map((p) => p.name).join(', ')}.
                </Typography>
              )}
            </>
          ) : (
            <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
              Select a template to see its steps.
            </Typography>
          )}
        </Box>
      </Box>

      <Box sx={{ display: 'flex', gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
        <TextField
          size="small"
          placeholder="Name for the current flow"
          value={saveName}
          onChange={(e) => setSaveName(e.target.value)}
          inputProps={{ 'data-testid': 'workflow-save-name' }}
          sx={{ ...inputSx, width: 240 }}
        />
        <label style={{ fontSize: 12, display: 'flex', gap: 4, alignItems: 'center' }}>
          <input
            type="checkbox"
            data-testid="workflow-save-in-project"
            checked={saveInProject}
            onChange={(e) => setSaveInProject(e.target.checked)}
          />
          Keep in this project only
        </label>
        <Button
          size="small"
          variant="outlined"
          data-testid="workflow-save"
          disabled={!saveName.trim()}
          onClick={() =>
            void run(async () => {
              const id = await saveWorkflow(saveName, '', saveInProject, workspaceRoot);
              setSaveName('');
              setSelectedId(id);
              return `Saved the current flow as "${id}".`;
            })
          }
          sx={{ height: 28, fontSize: '12px' }}
        >
          Save current as template
        </Button>
      </Box>
      <Box sx={{ display: 'flex', gap: 1, alignItems: 'center' }}>
        <TextField
          size="small"
          placeholder="Path of a template folder or .zip to import"
          value={importPath}
          onChange={(e) => setImportPath(e.target.value)}
          inputProps={{ 'data-testid': 'workflow-import-path' }}
          sx={{ ...inputSx, width: 380 }}
        />
        <Button
          size="small"
          variant="outlined"
          data-testid="workflow-import"
          onClick={() =>
            void run(async () => {
              const id = await importWorkflow(importPath, saveInProject, workspaceRoot);
              setImportPath('');
              setSelectedId(id);
              return `Imported "${id}".`;
            })
          }
          sx={{ height: 28, fontSize: '12px' }}
        >
          Import
        </Button>
      </Box>
      </>)}
    </SettingsCard>
  );
};
