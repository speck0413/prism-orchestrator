import React, { useMemo, useState } from 'react';
import { FOCUS_EDITOR_EVENT } from '../editor/events';
import { Box, Typography } from '@mui/material';
import { ticketStatusWord } from '../utils/words';
import FolderOpenOutlinedIcon from '@mui/icons-material/FolderOpenOutlined';
import FolderOutlinedIcon from '@mui/icons-material/FolderOutlined';
import DataObjectOutlinedIcon from '@mui/icons-material/DataObjectOutlined';
import DescriptionOutlinedIcon from '@mui/icons-material/DescriptionOutlined';
import TuneOutlinedIcon from '@mui/icons-material/TuneOutlined';
import CodeOutlinedIcon from '@mui/icons-material/CodeOutlined';
import FlagOutlinedIcon from '@mui/icons-material/FlagOutlined';
import CheckCircleOutlineIcon from '@mui/icons-material/CheckCircleOutline';
import RadioButtonUncheckedIcon from '@mui/icons-material/RadioButtonUnchecked';
import AutorenewIcon from '@mui/icons-material/Autorenew';
import ErrorOutlineIcon from '@mui/icons-material/ErrorOutline';
import PersonOutlineIcon from '@mui/icons-material/PersonOutline';
import FactCheckOutlinedIcon from '@mui/icons-material/FactCheckOutlined';
import RemoveCircleOutlineIcon from '@mui/icons-material/RemoveCircleOutline';
import type { FacetTokens } from '../theme/facetTheme';
import { EmptyState } from './common/EmptyState';
import ListAltOutlinedIcon from '@mui/icons-material/ListAltOutlined';
import FolderOffOutlinedIcon from '@mui/icons-material/FolderOffOutlined';
import type {
  Ticket,
  TicketDag,
  ViewTabId,
  WorkspaceFileEntry,
  WorkspaceSummary,
} from '../types/prism';

interface SidePanelProps {
  tokens: FacetTokens;
  dag: TicketDag;
  openWorkspaces: WorkspaceSummary[];
  activeWorkspaceRoot: string;
  workspaceFiles: WorkspaceFileEntry[];
  selectedTicketId: string | null;
  onSelectTicket: (ticketId: string) => void;
  onSelectTab: (tab: ViewTabId) => void;
  onSwitchWorkspace: (workspaceRoot: string) => void;
  onOpenFileInEditor: (relativePath: string) => void;
}

const visuallyHidden: React.CSSProperties = {
  position: 'absolute',
  width: 1,
  height: 1,
  overflow: 'hidden',
  clip: 'rect(0 0 0 0)',
  whiteSpace: 'nowrap',
};

const STATUS_ICON: Record<Ticket['status'], { Icon: React.ElementType; color: string }> = {
  verified: { Icon: CheckCircleOutlineIcon, color: 'var(--prism-status-ok-fg)' },
  in_qa: { Icon: FactCheckOutlinedIcon, color: 'var(--prism-status-needs-you-fg)' },
  in_progress: { Icon: AutorenewIcon, color: 'var(--prism-status-running-fg)' },
  queued: { Icon: RadioButtonUncheckedIcon, color: 'var(--prism-status-waiting-fg)' },
  blocked: { Icon: ErrorOutlineIcon, color: 'var(--prism-status-error-fg)' },
  awaiting_human: { Icon: PersonOutlineIcon, color: 'var(--prism-status-needs-you-fg)' },
  superseded: { Icon: RemoveCircleOutlineIcon, color: 'var(--prism-status-waiting-fg)' },
};

type SideTab = 'plan' | 'files';

export const SidePanel: React.FC<SidePanelProps> = ({
  tokens,
  dag,
  openWorkspaces,
  activeWorkspaceRoot,
  workspaceFiles,
  selectedTicketId,
  onSelectTicket,
  onSelectTab,
  onSwitchWorkspace,
  onOpenFileInEditor,
}) => {
  /** A double-click opens the file and then puts the caret in it (the second click would take focus back). */
  const openAndFocus = (relativePath: string) => {
    onOpenFileInEditor(relativePath);
    window.setTimeout(() => window.dispatchEvent(new CustomEvent(FOCUS_EDITOR_EVENT)), 60);
  };
  const [width, setWidth] = useState<number>(236);
  const [tab, setTab] = useState<SideTab>('plan');

  const handleMouseDown = (e: React.MouseEvent) => {
    e.preventDefault();
    const startX = e.clientX;
    const startWidth = width;
    const onMove = (moveEvent: MouseEvent) => {
      const next = Math.min(400, Math.max(180, startWidth + (moveEvent.clientX - startX)));
      setWidth(next);
    };
    const onUp = () => {
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
    };
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
  };

  // Plan: tickets under their milestone, in the plan's order; replaced tickets are left out.
  const planGroups = useMemo(() => {
    const live = dag.tickets.filter((t) => t.status !== 'superseded');
    const groups = dag.milestones.map((m) => ({
      key: m.id,
      label: `${m.version} · ${m.label}`,
      checked: m.vision_e2e_passed as boolean | null,
      tickets: live.filter((t) => t.milestone_id === m.id),
    }));
    const known = new Set(dag.milestones.map((m) => m.id));
    const loose = live.filter((t) => !t.milestone_id || !known.has(t.milestone_id));
    if (loose.length > 0) {
      groups.push({ key: 'none', label: groups.length > 0 ? 'Other tickets' : 'Tickets', checked: null, tickets: loose });
    }
    return groups.filter((g) => g.tickets.length > 0);
  }, [dag]);


  const workspacesToRender: WorkspaceSummary[] =
    openWorkspaces.length > 0
      ? openWorkspaces
      : [
          {
            workspace_root: activeWorkspaceRoot,
            project_id: dag.project_id,
            project_name: dag.project_name,
            active_phase: 'Implementation',
            verified_tickets: dag.tickets.filter((t) => t.status === 'verified').length,
            total_tickets: dag.tickets.length,
            last_modified_epoch_secs: 0,
            active_harness: 'opencode',
            is_active: true,
          },
        ];

  const extraCodeFiles = workspaceFiles
    .filter(
      (f) =>
        !f.relative_path.startsWith('.prism/') &&
        f.relative_path !== '.gitignore' &&
        f.relative_path !== 'docs/PRD.md' &&
        f.relative_path !== 'prism.config.toml',
    )
    .slice(0, 12);

  return (
    <Box
      component="aside"
      aria-label="Project"
      data-testid="facet-side-panel"
      sx={{
        width,
        minWidth: 180,
        maxWidth: 400,
        '@media (max-width: 1180px)': { width: Math.min(width, 200) },
        flexShrink: 0,
        position: 'relative',
        display: 'flex',
        flexDirection: 'column',
        bgcolor: tokens.panelBg,
        color: tokens.textPrimary,
        borderRight: `1px solid ${tokens.border}`,
        overflow: 'hidden',
      }}
    >
      <Box sx={{ p: 1, flexShrink: 0 }}>
        <Box
          role="group"
          aria-label="Project panel view"
          sx={{
            display: 'flex',
            p: '2px',
            gap: '2px',
            borderRadius: '6px',
            bgcolor: tokens.cardBg,
            border: `1px solid ${tokens.border}`,
          }}
        >
          {(['plan', 'files'] as const).map((id) => (
            <Box
              key={id}
              component="button"
              type="button"
              data-testid={`side-tab-${id}`}
              aria-pressed={tab === id}
              onClick={() => setTab(id)}
              sx={{
                flex: 1,
                height: 26,
                border: 'none',
                borderRadius: '4px',
                cursor: 'pointer',
                fontSize: '13px',
                fontWeight: 600,
                bgcolor: tab === id ? tokens.selectionBg : 'transparent',
                color: tab === id ? tokens.selectionFg : tokens.textMuted,
                '&:hover': { bgcolor: tab === id ? tokens.selectionBg : tokens.hoverBg },
              }}
            >
              {id === 'plan' ? 'Plan' : 'Files'}
            </Box>
          ))}
        </Box>
      </Box>

      {/* EXPLORER (Single-source navigation: Workspaces live exclusively here) */}
      <Box
        data-testid="side-panel-explorer"
        hidden={tab !== 'files'}
        sx={{
          flex: 1,
          minHeight: 0,
          display: tab === 'files' ? 'block' : 'none',
          overflowY: 'auto',
          pb: 1.5,
        }}
      >
        <Box
          sx={{
            height: 24,
            px: 2,
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
          }}
        >
          <Typography
            sx={{
              fontSize: '12px',
              fontWeight: 700,
              letterSpacing: '0.04em',
              color: tokens.textMuted,
            }}
          >
            PROJECTS
          </Typography>
          <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
            {workspacesToRender.length}{' '}
            {workspacesToRender.length === 1 ? 'workspace' : 'workspaces'}
          </Typography>
        </Box>

        <Box sx={{ px: 1, display: 'flex', flexDirection: 'column', gap: 0.5 }}>
          {workspacesToRender.map((ws) => {
            const isActive = ws.workspace_root === activeWorkspaceRoot;
            return (
              <Box key={ws.workspace_root}>
                <Box
                  component="button"
                  type="button"
                  data-testid={`explorer-workspace-${ws.project_id}`}
                  aria-current={isActive ? 'true' : undefined}
                  onClick={() => {
                    if (!isActive) {
                      onSwitchWorkspace(ws.workspace_root);
                    }
                  }}
                  sx={{
                    width: '100%',
                    height: 24,
                    px: 1,
                    display: 'flex',
                    alignItems: 'center',
                    gap: 1,
                    border: 'none',
                    borderRadius: '2px',
                    bgcolor: isActive ? tokens.selectionBg : 'transparent',
                    color: isActive ? tokens.selectionFg : tokens.textPrimary,
                    fontWeight: isActive ? 600 : 500,
                    cursor: 'pointer',
                    textAlign: 'left',
                    '&:hover': {
                      bgcolor: isActive ? tokens.selectionBg : tokens.hoverBg,
                    },
                  }}
                >
                  {isActive ? (
                    <FolderOpenOutlinedIcon sx={{ fontSize: 14, flexShrink: 0 }} />
                  ) : (
                    <FolderOutlinedIcon sx={{ fontSize: 14, flexShrink: 0, color: tokens.textMuted }} />
                  )}
                  <Typography
                    sx={{
                      fontSize: '12px',
                      fontWeight: 'inherit',
                      color: 'inherit',
                      whiteSpace: 'nowrap',
                      overflow: 'hidden',
                      textOverflow: 'ellipsis',
                    }}
                  >
                    {ws.project_name}
                  </Typography>
                </Box>

                {isActive && (
                  <Box>
                    <Box
                      component="button"
                      type="button"
                      data-testid="explorer-file-dag"
                      onClick={() => onSelectTab('kanban')}
                      onDoubleClick={() => openAndFocus('.prism/tickets-dag.json')}
                      title="Show the board; double-click to edit the file"
                      sx={{
                        width: '100%',
                        height: 22,
                        pl: 3,
                        pr: 1,
                        display: 'flex',
                        alignItems: 'center',
                        gap: 1,
                        border: 'none',
                        bgcolor: 'transparent',
                        color: tokens.textPrimary,
                        cursor: 'pointer',
                        fontSize: '12px',
                        textAlign: 'left',
                        '&:hover': { bgcolor: tokens.hoverBg },
                      }}
                    >
                      <DataObjectOutlinedIcon sx={{ fontSize: 13, color: tokens.accent }} />
                      <span>.prism/tickets-dag.json</span>
                    </Box>

                    <Box
                      component="button"
                      type="button"
                      data-testid="explorer-file-prd"
                      onClick={() => onSelectTab('prd')}
                      onDoubleClick={() => openAndFocus('docs/PRD.md')}
                      title="Show the specification; double-click to edit the file"
                      sx={{
                        width: '100%',
                        height: 22,
                        pl: 3,
                        pr: 1,
                        display: 'flex',
                        alignItems: 'center',
                        gap: 1,
                        border: 'none',
                        bgcolor: 'transparent',
                        color: tokens.textPrimary,
                        cursor: 'pointer',
                        fontSize: '12px',
                        textAlign: 'left',
                        '&:hover': { bgcolor: tokens.hoverBg },
                      }}
                    >
                      <DescriptionOutlinedIcon sx={{ fontSize: 13, color: tokens.textMuted }} />
                      <span>docs/PRD.md</span>
                    </Box>

                    <Box
                      component="button"
                      type="button"
                      data-testid="explorer-file-config"
                      onClick={() => onOpenFileInEditor('prism.config.toml')}
                      onDoubleClick={() => openAndFocus('prism.config.toml')}
                      title="Open prism.config.toml in the code editor"
                      sx={{
                        width: '100%',
                        height: 22,
                        pl: 3,
                        pr: 1,
                        display: 'flex',
                        alignItems: 'center',
                        gap: 1,
                        border: 'none',
                        bgcolor: 'transparent',
                        color: tokens.textMuted,
                        cursor: 'pointer',
                        fontSize: '12px',
                        textAlign: 'left',
                        '&:hover': { bgcolor: tokens.hoverBg, color: tokens.textPrimary },
                      }}
                    >
                      <TuneOutlinedIcon sx={{ fontSize: 13 }} />
                      <span>prism.config.toml</span>
                    </Box>

                    {workspaceFiles.length === 0 && (
                      <EmptyState
                        testId="files-empty"
                        size="compact"
                        icon={<FolderOffOutlinedIcon fontSize="small" />}
                        title="No other files yet"
                        sentence="The files PRISM and the build create will be listed here."
                      />
                    )}
                    {extraCodeFiles.map((file) => (
                      <Box
                        key={file.relative_path}
                        component="button"
                        type="button"
                        data-testid={`explorer-file-${file.relative_path}`}
                        onClick={() => onOpenFileInEditor(file.relative_path)}
                        onDoubleClick={() => openAndFocus(file.relative_path)}
                        title={`Open ${file.relative_path} in the code editor`}
                        sx={{
                          width: '100%',
                          height: 22,
                          pl: 3,
                          pr: 1,
                          display: 'flex',
                          alignItems: 'center',
                          gap: 1,
                          border: 'none',
                          bgcolor: 'transparent',
                          color: tokens.textPrimary,
                          cursor: 'pointer',
                          fontSize: '12px',
                          textAlign: 'left',
                          '&:hover': { bgcolor: tokens.hoverBg },
                        }}
                      >
                        <CodeOutlinedIcon sx={{ fontSize: 13, color: 'var(--prism-status-ok-fg)', flexShrink: 0 }} />
                        <span
                          style={{
                            overflow: 'hidden',
                            textOverflow: 'ellipsis',
                            whiteSpace: 'nowrap',
                          }}
                        >
                          {file.relative_path}
                        </span>
                      </Box>
                    ))}
                  </Box>
                )}
              </Box>
            );
          })}
        </Box>
      </Box>

      {/* PLAN: the tickets of each milestone, with a status icon, click to select */}
      <Box
        data-testid="side-panel-outline"
        hidden={tab !== 'plan'}
        sx={{
          flex: 1,
          minHeight: 0,
          display: tab === 'plan' ? 'flex' : 'none',
          flexDirection: 'column',
          overflow: 'hidden',
        }}
      >
        <Box sx={{ flex: 1, overflowY: 'auto', px: 1, pb: 2 }}>
          {planGroups.map((group) => (
            <Box key={group.key} sx={{ mb: 1 }} data-testid={`plan-group-${group.key}`}>
              <Typography
                variant="caption"
                component="h3"
                sx={{
                  px: 1,
                  py: 0.5,
                  display: 'flex',
                  alignItems: 'center',
                  gap: 0.75,
                  fontWeight: 600,
                  color: tokens.textMuted,
                }}
              >
                {group.checked !== null && (
                  <FlagOutlinedIcon
                    aria-hidden
                    sx={{
                      fontSize: 14,
                      flexShrink: 0,
                      color: group.checked ? 'var(--prism-status-ok-fg)' : tokens.textMuted,
                    }}
                  />
                )}
                <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                  {group.label}
                </span>
                {group.checked && <span style={{ fontWeight: 400 }}>(checked)</span>}
              </Typography>
              {group.tickets.map((ticket) => {
                const isSelected = selectedTicketId === ticket.id;
                const { Icon, color } = STATUS_ICON[ticket.status] ?? STATUS_ICON.queued;
                const word = ticketStatusWord(ticket.status);
                return (
                  <Box
                    key={ticket.id}
                    component="button"
                    type="button"
                    data-testid={`outline-ticket-${ticket.id}`}
                    data-status={ticket.status}
                    aria-current={isSelected ? 'true' : undefined}
                    title={`${ticket.id} ${ticket.title}: ${word}`}
                    onClick={() => onSelectTicket(ticket.id)}
                    sx={{
                      width: '100%',
                      minHeight: 28,
                      px: 1,
                      display: 'flex',
                      alignItems: 'center',
                      gap: 1,
                      border: 'none',
                      borderRadius: '4px',
                      bgcolor: isSelected ? tokens.selectionBg : 'transparent',
                      color: isSelected ? tokens.selectionFg : tokens.textPrimary,
                      cursor: 'pointer',
                      fontSize: '13px',
                      textAlign: 'left',
                      '&:hover': { bgcolor: isSelected ? tokens.selectionBg : tokens.hoverBg },
                    }}
                  >
                    <Icon aria-hidden sx={{ fontSize: 16, color, flexShrink: 0 }} />
                    <span style={{ fontWeight: 600, flexShrink: 0 }}>{ticket.id}</span>
                    <span
                      style={{
                        overflow: 'hidden',
                        textOverflow: 'ellipsis',
                        whiteSpace: 'nowrap',
                        minWidth: 0,
                      }}
                    >
                      {ticket.title}
                    </span>
                    <span style={visuallyHidden}>, {word}</span>
                  </Box>
                );
              })}
            </Box>
          ))}
          {planGroups.length === 0 && (
            <EmptyState
              testId="plan-empty"
              size="compact"
              icon={<ListAltOutlinedIcon fontSize="small" />}
              title="The plan has no tickets yet"
              sentence="Tickets appear here once PRISM has planned the project."
            />
          )}
        </Box>
      </Box>

      {/* Resize handle */}
      <Box
        role="separator"
        aria-orientation="vertical"
        aria-label="Resize side panel"
        onMouseDown={handleMouseDown}
        sx={{
          position: 'absolute',
          top: 0,
          right: 0,
          width: 4,
          height: '100%',
          cursor: 'col-resize',
          '&:hover': { bgcolor: tokens.accent },
        }}
      />
    </Box>
  );
};
