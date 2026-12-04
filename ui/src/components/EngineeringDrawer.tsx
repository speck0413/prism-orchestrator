import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Box, IconButton, LinearProgress, Tooltip, Typography, useTheme } from '@mui/material';
import CloseIcon from '@mui/icons-material/Close';
import RefreshOutlinedIcon from '@mui/icons-material/RefreshOutlined';
import DifferenceOutlinedIcon from '@mui/icons-material/DifferenceOutlined';
import ListAltOutlinedIcon from '@mui/icons-material/ListAltOutlined';
import MemoryOutlinedIcon from '@mui/icons-material/MemoryOutlined';
import { STATUS_VAR } from '../theme/tokens';
import type { FacetTokens } from '../theme/facetTheme';
import type {
  GitDiffLine,
  GitDiffReport,
  LaunchResult,
  RunState,
  Ticket,
} from '../types/prism';
import { formatUsage } from '../utils/format';
import { eventWords, stepWords } from '../utils/words';
import { EmptyState } from './common/EmptyState';
import HistoryOutlinedIcon from '@mui/icons-material/HistoryOutlined';
import SellOutlinedIcon from '@mui/icons-material/SellOutlined';

/** Changes, Logs and checks, Checked versions, Context use. */
export type DrawerTab = 'git' | 'audit' | 'versions' | 'context';

const TABS: { id: DrawerTab; label: string; icon: React.ReactNode }[] = [
  { id: 'git', label: 'Changes', icon: <DifferenceOutlinedIcon sx={{ fontSize: 16 }} /> },
  { id: 'audit', label: 'Logs and checks', icon: <ListAltOutlinedIcon sx={{ fontSize: 16 }} /> },
  { id: 'versions', label: 'Checked versions', icon: <SellOutlinedIcon sx={{ fontSize: 16 }} /> },
  { id: 'context', label: 'Context use', icon: <MemoryOutlinedIcon sx={{ fontSize: 16 }} /> },
];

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
  requestedTab?: { tab: DrawerTab; n: number } | null;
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
  const theme = useTheme();
  const mono = theme.prism.font.mono;
  const [drawerTab, setDrawerTab] = useState<DrawerTab>(requestedTab?.tab ?? 'git');
  useEffect(() => {
    if (requestedTab) setDrawerTab(requestedTab.tab);
  }, [requestedTab]);
  // The git report is read only while a tab that shows it is open.
  useEffect(() => {
    onGitViewChange?.(drawerTab === 'git' || drawerTab === 'versions');
    return () => onGitViewChange?.(false);
  }, [drawerTab, onGitViewChange]);
  const [selectedDiffPath, setSelectedDiffPath] = useState<string>('');

  // The drawer's height: drag the bar on its top edge, or use the arrow keys on it.
  const [height, setHeight] = useState(260);
  const drag = useRef<{ startY: number; startH: number } | null>(null);
  const clampHeight = useCallback((h: number) => Math.max(160, Math.min(Math.round(window.innerHeight * 0.6), h)), []);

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
          source: [subject, ev.state ? stepWords(ev.state) : null].filter(Boolean).join(' · '),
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
      const source = [ev.ticket_id, ev.milestone_id, ev.state ? stepWords(ev.state) : null, eventWords(ev.event_type)]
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

  const changedCount = gitReport?.status_entries.length ?? 0;
  const tagCount = gitReport?.stable_tags.length ?? 0;

  const onTabKey = (e: React.KeyboardEvent) => {
    const i = TABS.findIndex((t) => t.id === drawerTab);
    const next = e.key === 'ArrowRight' ? i + 1 : e.key === 'ArrowLeft' ? i - 1 : null;
    if (next === null) return;
    e.preventDefault();
    const target = TABS[(next + TABS.length) % TABS.length];
    setDrawerTab(target.id);
    window.setTimeout(() => document.querySelector<HTMLElement>(`[data-testid="drawer-tab-${target.id}"]`)?.focus(), 0);
  };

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
    fontFamily: 'inherit',
    fontSize: '13px',
    fontWeight: active ? 600 : 400,
    cursor: 'pointer',
    '&:hover': { color: tokens.textPrimary, bgcolor: tokens.hoverBg },
  });

  const logColor = (level: string) =>
    level === 'PASS'
      ? STATUS_VAR.ok.fg
      : level === 'WARN'
        ? STATUS_VAR.error.fg
        : level === 'COST' || level === 'PLAN'
          ? STATUS_VAR.needsYou.fg
          : STATUS_VAR.running.fg;

  const sectionTitle = (text: string) => (
    <Typography sx={{ fontSize: '12px', fontWeight: 600, color: tokens.textMuted, mb: 0.5 }}>{text}</Typography>
  );

  return (
    <Box
      component="section"
      aria-label="Changes and logs"
      data-testid="engineering-drawer"
      sx={{
        height,
        flexShrink: 0,
        display: 'flex',
        flexDirection: 'column',
        bgcolor: tokens.panelBg,
        color: tokens.textPrimary,
        borderTop: `1px solid ${tokens.border}`,
        overflow: 'hidden',
      }}
    >
      {/* Drag bar: resizes the drawer */}
      <Box
        role="separator"
        aria-orientation="horizontal"
        aria-label="Resize the changes and logs panel"
        aria-valuenow={height}
        tabIndex={0}
        data-testid="drawer-resize"
        onPointerDown={(e) => {
          drag.current = { startY: e.clientY, startH: height };
          (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
        }}
        onPointerMove={(e) => {
          if (drag.current) setHeight(clampHeight(drag.current.startH + (drag.current.startY - e.clientY)));
        }}
        onPointerUp={() => {
          drag.current = null;
        }}
        onKeyDown={(e) => {
          if (e.key === 'ArrowUp') setHeight((h) => clampHeight(h + 24));
          else if (e.key === 'ArrowDown') setHeight((h) => clampHeight(h - 24));
          else return;
          e.preventDefault();
        }}
        sx={{
          height: 4,
          flexShrink: 0,
          cursor: 'row-resize',
          bgcolor: 'transparent',
          '&:hover, &:focus-visible': { bgcolor: tokens.accent },
        }}
      />
      <Box
        sx={{
          height: 34,
          px: 1.5,
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          borderBottom: `1px solid ${tokens.border}`,
          flexShrink: 0,
        }}
      >
        <Box role="tablist" aria-label="Changes and logs" onKeyDown={onTabKey} sx={{ display: 'flex', alignItems: 'center', height: '100%', gap: 0.5 }}>
          {TABS.map((t) => (
            <Box
              key={t.id}
              component="button"
              type="button"
              role="tab"
              aria-selected={drawerTab === t.id}
              tabIndex={drawerTab === t.id ? 0 : -1}
              data-testid={`drawer-tab-${t.id}`}
              onClick={() => setDrawerTab(t.id)}
              sx={tabBtnSx(drawerTab === t.id)}
            >
              {t.icon}
              <span>{t.label}</span>
              {t.id === 'git' && changedCount > 0 && (
                <Box component="span" data-testid="drawer-changes-count" sx={{ fontSize: '12px', color: tokens.textMuted }}>
                  {changedCount}
                </Box>
              )}
              {t.id === 'versions' && tagCount > 0 && (
                <Box component="span" sx={{ fontSize: '12px', color: tokens.textMuted }}>
                  {tagCount}
                </Box>
              )}
            </Box>
          ))}
        </Box>

        <Box sx={{ display: 'flex', alignItems: 'center', gap: 0.5 }}>
          {(drawerTab === 'git' || drawerTab === 'versions') && (
            <Tooltip title="Refresh the changes and versions">
              <IconButton size="small" aria-label="Refresh git diff" onClick={onRefreshGit} sx={{ color: tokens.textMuted }}>
                <RefreshOutlinedIcon sx={{ fontSize: 16 }} />
              </IconButton>
            </Tooltip>
          )}
          <Tooltip title="Close">
            <IconButton
              size="small"
              data-testid="engineering-drawer-close-btn"
              aria-label="Close changes and logs"
              onClick={onClose}
              sx={{ color: tokens.textMuted }}
            >
              <CloseIcon sx={{ fontSize: 16 }} />
            </IconButton>
          </Tooltip>
        </Box>
      </Box>

      <Box sx={{ flex: 1, minHeight: 0, overflow: 'hidden', display: 'flex' }}>
        {drawerTab === 'git' && (
          <Box
            data-testid="drawer-panel-git"
            role="tabpanel"
            sx={{ flex: 1, minWidth: 0, display: 'grid', gridTemplateColumns: 'minmax(180px, 260px) 1fr', overflow: 'hidden' }}
          >
            <Box sx={{ borderRight: `1px solid ${tokens.border}`, p: 1.5, overflowY: 'auto' }}>
              {sectionTitle(`Changed files${gitReport?.branch ? ` on ${gitReport.branch}` : ''}`)}
              {gitReport && gitReport.status_entries.length > 0 ? (
                gitReport.status_entries.map((entry) => {
                  const selected = activeDiffFile?.path === entry.path;
                  return (
                    <Box
                      key={`${entry.code}-${entry.path}`}
                      component="button"
                      type="button"
                      data-testid={`drawer-file-${entry.path}`}
                      aria-pressed={selected}
                      onClick={() => setSelectedDiffPath(entry.path)}
                      sx={{
                        width: '100%',
                        minHeight: 26,
                        px: 1,
                        display: 'flex',
                        alignItems: 'center',
                        gap: 1,
                        border: 'none',
                        borderRadius: 0.5,
                        bgcolor: selected ? tokens.selectionBg : 'transparent',
                        color: tokens.textPrimary,
                        cursor: 'pointer',
                        fontFamily: 'inherit',
                        fontSize: '12px',
                        textAlign: 'left',
                        '&:hover': { bgcolor: selected ? tokens.selectionBg : tokens.hoverBg },
                      }}
                    >
                      <Box component="span" sx={{ fontWeight: 700, color: STATUS_VAR.needsYou.fg, width: 16, flexShrink: 0 }}>
                        {entry.code}
                      </Box>
                      <Box component="span" sx={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', fontFamily: mono }}>
                        {entry.path}
                      </Box>
                    </Box>
                  );
                })
              ) : (
                <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>Nothing has changed since the last save point.</Typography>
              )}
            </Box>

            <Box
              data-testid="git-side-by-side-diff"
              sx={{ flex: 1, minWidth: 0, overflow: 'auto', bgcolor: tokens.contentBg, fontFamily: mono, fontSize: '12px' }}
            >
              {activeDiffFile ? (
                <Box>
                  <Box sx={{ px: 2, py: 0.5, bgcolor: tokens.panelBg, borderBottom: `1px solid ${tokens.border}`, fontWeight: 600, position: 'sticky', top: 0 }}>
                    {activeDiffFile.path}
                  </Box>
                  {sideBySideRows.map((row, idx) => (
                    <Box key={idx} sx={{ display: 'grid', gridTemplateColumns: '40px 1fr 40px 1fr', lineHeight: '20px' }}>
                      <Box sx={{ px: 1, color: tokens.textMuted, textAlign: 'right', userSelect: 'none' }}>{row.leftNum ?? ''}</Box>
                      <Box
                        sx={{
                          px: 1,
                          whiteSpace: 'pre',
                          overflow: 'hidden',
                          textOverflow: 'ellipsis',
                          borderRight: `1px solid ${tokens.border}`,
                          bgcolor: row.leftKind === 'removed' ? STATUS_VAR.error.bg : 'transparent',
                        }}
                      >
                        {row.leftText}
                      </Box>
                      <Box sx={{ px: 1, color: tokens.textMuted, textAlign: 'right', userSelect: 'none' }}>{row.rightNum ?? ''}</Box>
                      <Box
                        sx={{
                          px: 1,
                          whiteSpace: 'pre',
                          overflow: 'hidden',
                          textOverflow: 'ellipsis',
                          bgcolor: row.rightKind === 'added' ? STATUS_VAR.ok.bg : 'transparent',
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
            role="tabpanel"
            sx={{ flex: 1, minWidth: 0, overflow: 'hidden', display: 'flex' }}
          >
            <Box
              data-testid="audit-logs-panel"
              sx={{
                flex: 1,
                p: 1.5,
                overflowY: 'auto',
                bgcolor: tokens.contentBg,
                fontFamily: mono,
                fontSize: '12px',
                display: 'flex',
                flexDirection: 'column',
                gap: 0.75,
              }}
            >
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
                  <Box component="span" sx={{ color: logColor(log.level), fontWeight: 700, flexShrink: 0 }}>
                    [{log.level}]
                  </Box>
                  <Box component="span" sx={{ color: tokens.textMuted, flexShrink: 0 }}>
                    {log.source}:
                  </Box>
                  <span data-log-text>{log.message}</span>
                </Box>
              ))}
            </Box>
          </Box>
        )}

        {drawerTab === 'versions' && (
          <Box data-testid="drawer-panel-versions" role="tabpanel" sx={{ flex: 1, minWidth: 0, p: 1.5, overflowY: 'auto' }}>
            {sectionTitle('Checked versions')}
            {gitReport && gitReport.stable_tags.length > 0 ? (
              <Box component="ul" sx={{ listStyle: 'none', m: 0, p: 0, display: 'flex', flexDirection: 'column', gap: 0.5, maxWidth: 520 }}>
                {gitReport.stable_tags.map((tag) => (
                  <Box
                    component="li"
                    key={tag}
                    data-testid={`git-stable-tag-${tag}`}
                    title={tag}
                    sx={{
                      display: 'flex',
                      alignItems: 'center',
                      gap: 1,
                      px: 1.5,
                      py: 0.75,
                      border: `1px solid ${STATUS_VAR.ok.border}`,
                      bgcolor: STATUS_VAR.ok.bg,
                      color: STATUS_VAR.ok.fg,
                      borderRadius: 1,
                      fontSize: '13px',
                    }}
                  >
                    <SellOutlinedIcon sx={{ fontSize: 16 }} />
                    <strong>{tag.replace(/^prism-stable-/, '')}</strong>
                    <Box component="span" sx={{ ml: 'auto', fontFamily: mono, fontSize: '12px', color: tokens.textMuted }}>
                      {tag}
                    </Box>
                  </Box>
                ))}
              </Box>
            ) : (
              <EmptyState
                testId="drawer-tags-empty"
                size="compact"
                icon={<SellOutlinedIcon fontSize="small" />}
                title="No checked versions yet"
                sentence="A version is marked as checked once a milestone passes its real-app check."
              />
            )}
          </Box>
        )}

        {drawerTab === 'context' && (
          <Box data-testid="drawer-panel-context" role="tabpanel" sx={{ flex: 1, minWidth: 0, p: 1.5, overflowY: 'auto', display: 'flex', flexDirection: 'column', gap: 1.25 }}>
            {sectionTitle("How full each agent's memory is")}
            {tickets.length === 0 && (
              <EmptyState
                testId="drawer-context-empty"
                size="compact"
                icon={<MemoryOutlinedIcon fontSize="small" />}
                title="No tickets yet"
                sentence="Each ticket's memory use shows here once there is a plan."
              />
            )}
            {tickets.map((t) => {
              const liveTicket = runState?.tickets[t.id];
              const modelName = liveTicket?.resolved_model || t.model_assignment.model;
              const ceiling = contextLimits[modelName] ?? contextLimits[t.model_assignment.model] ?? contextLimits.default ?? 100000;
              const used = liveTicket?.context_tokens ?? t.model_assignment.context_tokens;
              const pct = Math.min(100, Math.round((used / ceiling) * 100));
              const tone = pct >= 85 ? STATUS_VAR.error : pct >= 65 ? STATUS_VAR.needsYou : STATUS_VAR.ok;
              return (
                <Box key={t.id} data-testid={`audit-token-bar-${t.id}`} data-level={pct >= 85 ? 'high' : pct >= 65 ? 'medium' : 'low'} sx={{ display: 'flex', flexDirection: 'column', gap: 0.5, maxWidth: 720 }}>
                  <Box sx={{ display: 'flex', justifyContent: 'space-between', gap: 2, fontSize: '12px' }}>
                    <span>
                      <strong>{t.id}</strong> ({modelName}) · {stepWords(t.implementation_state)}
                    </span>
                    <Box component="span" sx={{ color: tokens.textMuted, flexShrink: 0 }}>
                      {used.toLocaleString()} / {ceiling.toLocaleString()} ({pct}%)
                    </Box>
                  </Box>
                  <LinearProgress
                    variant="determinate"
                    value={pct}
                    aria-label={`${t.id} memory use ${pct} percent`}
                    sx={{ height: 6, borderRadius: 1, bgcolor: tokens.chipBg, '& .MuiLinearProgress-bar': { bgcolor: tone.solid } }}
                  />
                </Box>
              );
            })}
          </Box>
        )}
      </Box>
    </Box>
  );
};
