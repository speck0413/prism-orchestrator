import React, { useEffect, useMemo, useState } from 'react';
import { Box, Chip, IconButton, LinearProgress, Tooltip, Typography } from '@mui/material';
import CloseIcon from '@mui/icons-material/Close';
import RefreshOutlinedIcon from '@mui/icons-material/RefreshOutlined';
import DifferenceOutlinedIcon from '@mui/icons-material/DifferenceOutlined';
import AssessmentOutlinedIcon from '@mui/icons-material/AssessmentOutlined';
import LocalOfferOutlinedIcon from '@mui/icons-material/LocalOfferOutlined';
import type { FacetTokens } from '../theme/facetTheme';
import type {
  GitDiffLine,
  GitDiffReport,
  LaunchResult,
  RunState,
  Ticket,
} from '../types/prism';
import { formatUsage } from '../utils/format';
import { EmptyState } from './common/EmptyState';
import HistoryOutlinedIcon from '@mui/icons-material/HistoryOutlined';
import SellOutlinedIcon from '@mui/icons-material/SellOutlined';

interface EngineeringDrawerProps {
  tokens: FacetTokens;
  tickets: Ticket[];
  contextLimits: Record<string, number>;
  gitReport: GitDiffReport | null;
  activeHarness?: string;
  runState?: RunState | null;
  lastLaunchResult?: LaunchResult | null;
  onRefreshGit: () => void;
  /** Tells the app whether the git view is the one showing, so it polls git only then. */
  onGitViewChange?: (open: boolean) => void;
  /** The ribbon asked for one of the two views (`n` changes with every request). */
  requestedTab?: { tab: 'git' | 'audit'; n: number } | null;
  onClose: () => void;
}

export interface SideBySideRow {
  leftNum: number | null;
  leftText: string;
  leftKind: 'context' | 'removed' | 'empty';
  rightNum: number | null;
  rightText: string;
  rightKind: 'context' | 'added' | 'empty';
}

export function buildSideBySideRows(lines: GitDiffLine[]): SideBySideRow[] {
  const rows: SideBySideRow[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (line.kind === 'context') {
      rows.push({
        leftNum: line.old_line,
        leftText: line.content,
        leftKind: 'context',
        rightNum: line.new_line,
        rightText: line.content,
        rightKind: 'context',
      });
      i += 1;
    } else if (line.kind === 'removed') {
      const removedBatch: GitDiffLine[] = [];
      while (i < lines.length && lines[i].kind === 'removed') {
        removedBatch.push(lines[i]);
        i += 1;
      }
      const addedBatch: GitDiffLine[] = [];
      while (i < lines.length && lines[i].kind === 'added') {
        addedBatch.push(lines[i]);
        i += 1;
      }
      const maxLen = Math.max(removedBatch.length, addedBatch.length);
      for (let j = 0; j < maxLen; j++) {
        const rem = removedBatch[j];
        const add = addedBatch[j];
        rows.push({
          leftNum: rem?.old_line ?? null,
          leftText: rem?.content ?? '',
          leftKind: rem ? 'removed' : 'empty',
          rightNum: add?.new_line ?? null,
          rightText: add?.content ?? '',
          rightKind: add ? 'added' : 'empty',
        });
      }
    } else {
      rows.push({
        leftNum: null,
        leftText: '',
        leftKind: 'empty',
        rightNum: line.new_line,
        rightText: line.content,
        rightKind: 'added',
      });
      i += 1;
    }
  }
  return rows;
}

export const EngineeringDrawer: React.FC<EngineeringDrawerProps> = ({
  tokens,
  tickets,
  contextLimits,
  gitReport,
  runState = null,
  lastLaunchResult = null,
  onRefreshGit,
  onGitViewChange,
  requestedTab = null,
  onClose,
}) => {
  const [drawerTab, setDrawerTab] = useState<'git' | 'audit'>(requestedTab?.tab ?? 'git');
  useEffect(() => {
    if (requestedTab) setDrawerTab(requestedTab.tab);
  }, [requestedTab]);
  useEffect(() => {
    onGitViewChange?.(drawerTab === 'git');
    return () => onGitViewChange?.(false);
  }, [drawerTab, onGitViewChange]);
  const [selectedDiffPath, setSelectedDiffPath] = useState<string>('');

  const activeDiffFile = useMemo(() => {
    if (!gitReport || gitReport.diff_files.length === 0) return null;
    return (
      gitReport.diff_files.find((f) => f.path === selectedDiffPath) ??
      gitReport.diff_files[0]
    );
  }, [gitReport, selectedDiffPath]);

  const sideBySideRows = useMemo(
    () => (activeDiffFile ? buildSideBySideRows(activeDiffFile.lines) : []),
    [activeDiffFile],
  );

  // Only what really happened: run events from the orchestrator, plus the last launch.
  const executionLogs = useMemo(() => {
    const liveEvents = (runState?.events ?? []).map((ev) => {
      const subject = ev.ticket_id ?? (ev.milestone_id ? `milestone ${ev.milestone_id}` : 'run');
      if (ev.event_type === 'usage') {
        const resumed = ev.session?.resumed ? ' · continued session' : '';
        return {
          level: 'COST',
          source: [subject, ev.state].filter(Boolean).join(' · '),
          message: `${ev.model ?? 'model'} used ${
            ev.usage ? formatUsage(ev.usage) : `${(ev.tokens ?? 0).toLocaleString()} tokens`
          }${resumed}`,
        };
      }
      if (ev.event_type === 'planner') {
        return {
          level: 'PLAN',
          source: `planner · ${subject}`,
          message: ev.model ? `${ev.message} [${ev.model}]` : ev.message,
        };
      }
      const level =
        ev.event_type === 'error' ||
        ev.event_type === 'escalation' ||
        (ev.exit_code !== null && ev.exit_code !== 0)
          ? 'WARN'
          : ev.event_type === 'command_exit' ||
              ev.event_type === 'merge' ||
              ev.event_type === 'milestone_e2e'
            ? 'PASS'
            : 'LIVE';
      const source = [ev.ticket_id, ev.milestone_id, ev.state, ev.event_type]
        .filter(Boolean)
        .join(' · ');
      const suffix = [
        ev.model ? `model=${ev.model}` : null,
        ev.exit_code !== null ? `exit=${ev.exit_code}` : null,
        ev.tokens !== null ? `tokens=${ev.tokens.toLocaleString()}` : null,
      ]
        .filter(Boolean)
        .join(' ');
      return {
        level,
        source: source || 'runner',
        message: suffix ? `${ev.message} [${suffix}]` : ev.message,
      };
    });

    if (lastLaunchResult) {
      liveEvents.push({
        level: lastLaunchResult.ok ? 'PASS' : 'WARN',
        source: `launch:${lastLaunchResult.mode}`,
        message: `${lastLaunchResult.message}${lastLaunchResult.stdout ? ` — ${lastLaunchResult.stdout}` : ''}`,
      });
    }

    return liveEvents;
  }, [runState, lastLaunchResult]);

  const tabBtnSx = (active: boolean) => ({
    height: '100%',
    px: 2,
    display: 'inline-flex',
    alignItems: 'center',
    gap: 0.75,
    border: 'none',
    borderBottom: active ? `2px solid ${tokens.accent}` : '2px solid transparent',
    bgcolor: 'transparent',
    color: active ? tokens.textPrimary : tokens.textMuted,
    fontSize: '12px',
    fontWeight: active ? 600 : 400,
    cursor: 'pointer',
    '&:hover': { color: tokens.textPrimary },
  });

  return (
    <Box
      component="section"
      aria-label="Engineering drawer"
      data-testid="engineering-drawer"
      sx={{
        height: 230,
        minHeight: 190,
        maxHeight: 280,
        flexShrink: 0,
        display: 'flex',
        flexDirection: 'column',
        bgcolor: tokens.panelBg,
        color: tokens.textPrimary,
        borderTop: `1px solid ${tokens.border}`,
        overflow: 'hidden',
      }}
    >
      {/* Drawer Header Bar */}
      <Box
        sx={{
          height: 28,
          px: 1.5,
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          borderBottom: `1px solid ${tokens.border}`,
          flexShrink: 0,
        }}
      >
        <Box sx={{ display: 'flex', alignItems: 'center', height: '100%', gap: 1 }}>
          <Box
            component="button"
            type="button"
            data-testid="drawer-tab-git"
            onClick={() => setDrawerTab('git')}
            sx={tabBtnSx(drawerTab === 'git')}
          >
            <DifferenceOutlinedIcon sx={{ fontSize: 14 }} />
            <span>Git &amp; Release Diff</span>
          </Box>
          <Box
            component="button"
            type="button"
            data-testid="drawer-tab-audit"
            onClick={() => setDrawerTab('audit')}
            sx={tabBtnSx(drawerTab === 'audit')}
          >
            <AssessmentOutlinedIcon sx={{ fontSize: 14 }} />
            <span>Audit &amp; Observability</span>
          </Box>
        </Box>

        <Box sx={{ display: 'flex', alignItems: 'center', gap: 0.5 }}>
          {drawerTab === 'git' && (
            <Tooltip title="Refresh git status and diff">
              <IconButton
                size="small"
                aria-label="Refresh git diff"
                onClick={onRefreshGit}
                sx={{ width: 22, height: 22, color: tokens.textMuted }}
              >
                <RefreshOutlinedIcon sx={{ fontSize: 14 }} />
              </IconButton>
            </Tooltip>
          )}
          <Tooltip title="Close Engineering Drawer">
            <IconButton
              size="small"
              data-testid="engineering-drawer-close-btn"
              aria-label="Close engineering drawer"
              onClick={onClose}
              sx={{ width: 22, height: 22, color: tokens.textMuted }}
            >
              <CloseIcon sx={{ fontSize: 14 }} />
            </IconButton>
          </Tooltip>
        </Box>
      </Box>

      {/* Drawer Body */}
      <Box sx={{ flex: 1, minHeight: 0, overflow: 'hidden', display: 'flex' }}>
        {drawerTab === 'git' && (
          <Box
            data-testid="drawer-panel-git"
            sx={{
              flex: 1,
              minWidth: 0,
              display: 'grid',
              gridTemplateColumns: '230px 1fr',
              overflow: 'hidden',
            }}
          >
            {/* Left column: Status + Stable Tags */}
            <Box
              sx={{
                borderRight: `1px solid ${tokens.border}`,
                p: 1.5,
                overflowY: 'auto',
                display: 'flex',
                flexDirection: 'column',
                gap: 1.5,
              }}
            >
              <Box>
                <Typography sx={{ fontSize: '12px', fontWeight: 700, color: tokens.textMuted, mb: 0.5 }}>
                  GIT STATUS ({gitReport?.branch ?? 'master'})
                </Typography>
                {gitReport && gitReport.status_entries.length > 0 ? (
                  gitReport.status_entries.map((entry) => (
                    <Box
                      key={`${entry.code}-${entry.path}`}
                      component="button"
                      type="button"
                      onClick={() => setSelectedDiffPath(entry.path)}
                      sx={{
                        width: '100%',
                        height: 22,
                        px: 1,
                        display: 'flex',
                        alignItems: 'center',
                        gap: 1,
                        border: 'none',
                        borderRadius: '2px',
                        bgcolor:
                          activeDiffFile?.path === entry.path
                            ? tokens.selectionBg
                            : 'transparent',
                        color:
                          activeDiffFile?.path === entry.path
                            ? tokens.selectionFg
                            : tokens.textPrimary,
                        cursor: 'pointer',
                        fontSize: '12px',
                        textAlign: 'left',
                      }}
                    >
                      <span style={{ fontWeight: 700, color: 'var(--prism-status-needs-you-fg)', width: 16 }}>
                        {entry.code}
                      </span>
                      <span
                        style={{
                          overflow: 'hidden',
                          textOverflow: 'ellipsis',
                          whiteSpace: 'nowrap',
                        }}
                      >
                        {entry.path}
                      </span>
                    </Box>
                  ))
                ) : (
                  <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                    Working tree clean.
                  </Typography>
                )}
              </Box>

              <Box>
                <Typography sx={{ fontSize: '12px', fontWeight: 700, color: tokens.textMuted, mb: 0.5 }}>
                  STABLE RELEASE TAGS
                </Typography>
                <Box sx={{ display: 'flex', flexWrap: 'wrap', gap: 0.75 }}>
                  {gitReport && gitReport.stable_tags.length > 0 ? (
                    gitReport.stable_tags.map((tag) => (
                      <Chip
                        key={tag}
                        size="small"
                        icon={<LocalOfferOutlinedIcon sx={{ fontSize: 12 }} />}
                        label={tag}
                        data-testid={`git-stable-tag-${tag}`}
                        sx={{
                          height: 20,
                          fontSize: '12px',
                          bgcolor: tokens.contentBg,
                          color: 'var(--prism-status-ok-fg)',
                          border: `1px solid ${tokens.border}`,
                        }}
                      />
                    ))
                  ) : (
                    <EmptyState
                      testId="drawer-tags-empty"
                      size="compact"
                      icon={<SellOutlinedIcon fontSize="small" />}
                      title="No checked versions yet"
                      sentence="A version is tagged prism-stable-… once a milestone passes its real-app check."
                    />
                  )}
                </Box>
              </Box>
            </Box>

            {/* Right column: Side-by-Side Diff */}
            <Box
              data-testid="git-side-by-side-diff"
              sx={{
                flex: 1,
                minWidth: 0,
                overflow: 'auto',
                bgcolor: tokens.contentBg,
                fontFamily: 'ui-monospace, SFMono-Regular, Menlo, monospace',
                fontSize: '12px',
              }}
            >
              {activeDiffFile ? (
                <Box>
                  <Box
                    sx={{
                      px: 2,
                      py: 0.5,
                      bgcolor: tokens.panelBg,
                      borderBottom: `1px solid ${tokens.border}`,
                      fontWeight: 600,
                    }}
                  >
                    {activeDiffFile.path} (Side-by-side diff)
                  </Box>
                  {sideBySideRows.map((row, idx) => (
                    <Box
                      key={idx}
                      sx={{
                        display: 'grid',
                        gridTemplateColumns: '36px 1fr 36px 1fr',
                        borderBottom: `1px solid ${tokens.border}22`,
                        lineHeight: '20px',
                      }}
                    >
                      <Box sx={{ px: 1, color: tokens.textMuted, textAlign: 'right', userSelect: 'none' }}>
                        {row.leftNum ?? ''}
                      </Box>
                      <Box
                        sx={{
                          px: 1,
                          whiteSpace: 'pre',
                          overflow: 'hidden',
                          textOverflow: 'ellipsis',
                          borderRight: `1px solid ${tokens.border}`,
                          bgcolor:
                            row.leftKind === 'removed'
                              ? 'rgba(241, 76, 76, 0.16)'
                              : 'transparent',
                        }}
                      >
                        {row.leftText}
                      </Box>
                      <Box sx={{ px: 1, color: tokens.textMuted, textAlign: 'right', userSelect: 'none' }}>
                        {row.rightNum ?? ''}
                      </Box>
                      <Box
                        sx={{
                          px: 1,
                          whiteSpace: 'pre',
                          overflow: 'hidden',
                          textOverflow: 'ellipsis',
                          bgcolor:
                            row.rightKind === 'added'
                              ? 'rgba(78, 201, 176, 0.16)'
                              : 'transparent',
                        }}
                      >
                        {row.rightText}
                      </Box>
                    </Box>
                  ))}
                </Box>
              ) : (
                <EmptyState
                  testId="drawer-changes-empty"
                  size="compact"
                  icon={<DifferenceOutlinedIcon fontSize="small" />}
                  title="No changes to show"
                  sentence="Edits to the project's files appear here as soon as there are any."
                />
              )}
            </Box>
          </Box>
        )}

        {drawerTab === 'audit' && (
          <Box
            data-testid="drawer-panel-audit"
            sx={{
              flex: 1,
              minWidth: 0,
              display: 'grid',
              gridTemplateColumns: '1fr 1fr',
              overflow: 'hidden',
            }}
          >
            {/* Context Token Usage Bars */}
            <Box
              sx={{
                p: 1.5,
                borderRight: `1px solid ${tokens.border}`,
                overflowY: 'auto',
                display: 'flex',
                flexDirection: 'column',
                gap: 1,
              }}
            >
              <Typography sx={{ fontSize: '12px', fontWeight: 700, color: tokens.textMuted }}>
                PER-TICKET CONTEXT TOKEN USAGE VS [context_limits]
              </Typography>
              {tickets.map((t) => {
                const liveTicket = runState?.tickets[t.id];
                const modelName = liveTicket?.resolved_model || t.model_assignment.model;
                const ceiling =
                  contextLimits[modelName] ??
                  contextLimits[t.model_assignment.model] ??
                  contextLimits.default ??
                  100000;
                const used =
                  liveTicket?.context_tokens ?? t.model_assignment.context_tokens;
                const pct = Math.min(100, Math.round((used / ceiling) * 100));
                const barColor =
                  pct >= 85 ? 'var(--prism-status-error-fg)' : pct >= 65 ? 'var(--prism-status-needs-you-fg)' : 'var(--prism-status-ok-fg)';
                return (
                  <Box
                    key={t.id}
                    data-testid={`audit-token-bar-${t.id}`}
                    sx={{ display: 'flex', flexDirection: 'column', gap: 0.25 }}
                  >
                    <Box sx={{ display: 'flex', justifyContent: 'space-between', fontSize: '12px' }}>
                      <span>
                        <strong>{t.id}</strong> ({modelName}) · {t.implementation_state}
                      </span>
                      <span style={{ color: tokens.textMuted }}>
                        {used.toLocaleString()} / {ceiling.toLocaleString()} ({pct}%)
                      </span>
                    </Box>
                    <LinearProgress
                      variant="determinate"
                      value={pct}
                      sx={{
                        height: 5,
                        borderRadius: '2px',
                        bgcolor: tokens.contentBg,
                        '& .MuiLinearProgress-bar': { bgcolor: barColor },
                      }}
                    />
                  </Box>
                );
              })}
            </Box>

            {/* Execution & Linter Logs */}
            <Box
              data-testid="audit-logs-panel"
              sx={{
                p: 1.5,
                overflowY: 'auto',
                bgcolor: tokens.contentBg,
                fontFamily: 'ui-monospace, SFMono-Regular, Menlo, monospace',
                fontSize: '12px',
                display: 'flex',
                flexDirection: 'column',
                gap: 0.75,
              }}
            >
              <Typography sx={{ fontSize: '12px', fontWeight: 700, color: tokens.textMuted, fontFamily: 'inherit' }}>
                RUN EVENTS
              </Typography>
              {executionLogs.length === 0 && (
                <EmptyState
                  testId="audit-logs-empty"
                  size="compact"
                  icon={<HistoryOutlinedIcon fontSize="small" />}
                  title="No run events yet"
                  sentence="They appear here as soon as a build runs."
                />
              )}
              {executionLogs.map((log, idx) => (
                <Box key={idx} sx={{ display: 'flex', gap: 1 }}>
                  <span
                    style={{
                      color:
                        log.level === 'PASS'
                          ? 'var(--prism-status-ok-fg)'
                          : log.level === 'WARN'
                            ? 'var(--prism-status-error-fg)'
                            : log.level === 'COST'
                              ? 'var(--prism-status-needs-you-fg)'
                              : log.level === 'PLAN'
                                ? 'var(--prism-status-needs-you-fg)'
                                : tokens.accent,
                      fontWeight: 700,
                      flexShrink: 0,
                    }}
                  >
                    [{log.level}]
                  </span>
                  <span style={{ color: tokens.textMuted, flexShrink: 0 }}>
                    {log.source}:
                  </span>
                  <span>{log.message}</span>
                </Box>
              ))}
            </Box>
          </Box>
        )}
      </Box>
    </Box>
  );
};
