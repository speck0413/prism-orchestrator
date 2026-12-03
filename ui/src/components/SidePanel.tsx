import React, { useState } from 'react';
import { Box, Typography } from '@mui/material';
import FolderOpenOutlinedIcon from '@mui/icons-material/FolderOpenOutlined';
import FolderOutlinedIcon from '@mui/icons-material/FolderOutlined';
import DataObjectOutlinedIcon from '@mui/icons-material/DataObjectOutlined';
import DescriptionOutlinedIcon from '@mui/icons-material/DescriptionOutlined';
import TuneOutlinedIcon from '@mui/icons-material/TuneOutlined';
import CodeOutlinedIcon from '@mui/icons-material/CodeOutlined';
import FlagOutlinedIcon from '@mui/icons-material/FlagOutlined';
import FiberManualRecordIcon from '@mui/icons-material/FiberManualRecord';
import type { FacetTokens } from '../theme/facetTheme';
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
  waves: string[][];
  openWorkspaces: WorkspaceSummary[];
  activeWorkspaceRoot: string;
  workspaceFiles: WorkspaceFileEntry[];
  selectedTicketId: string | null;
  onSelectTicket: (ticketId: string) => void;
  onSelectTab: (tab: ViewTabId) => void;
  onSwitchWorkspace: (workspaceRoot: string) => void;
  onOpenFileInEditor: (relativePath: string) => void;
}

const STATUS_DOT: Record<Ticket['status'], string> = {
  verified: 'var(--prism-status-ok-fg)',
  in_qa: 'var(--prism-status-needs-you-fg)',
  in_progress: 'var(--prism-status-running-fg)',
  queued: 'var(--prism-status-waiting-fg)',
  blocked: 'var(--prism-status-error-fg)',
  awaiting_human: 'var(--prism-status-needs-you-fg)',
  superseded: 'var(--prism-status-waiting-border)',
};

export const SidePanel: React.FC<SidePanelProps> = ({
  tokens,
  dag,
  waves,
  openWorkspaces,
  activeWorkspaceRoot,
  workspaceFiles,
  selectedTicketId,
  onSelectTicket,
  onSelectTab,
  onSwitchWorkspace,
  onOpenFileInEditor,
}) => {
  const [width, setWidth] = useState<number>(240);

  const handleMouseDown = (e: React.MouseEvent) => {
    e.preventDefault();
    const startX = e.clientX;
    const startWidth = width;
    const onMove = (moveEvent: MouseEvent) => {
      const next = Math.min(252, Math.max(232, startWidth + (moveEvent.clientX - startX)));
      setWidth(next);
    };
    const onUp = () => {
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
    };
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
  };

  const ticketById = new Map(dag.tickets.map((t) => [t.id, t]));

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
      aria-label="Explorer and Outline side panel"
      data-testid="facet-side-panel"
      sx={{
        width,
        minWidth: 232,
        maxWidth: 252,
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
      {/* EXPLORER (Single-source navigation: Workspaces live exclusively here) */}
      <Box
        data-testid="side-panel-explorer"
        sx={{
          flex: '0 0 auto',
          maxHeight: '48%',
          overflowY: 'auto',
          borderBottom: `1px solid ${tokens.border}`,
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
            EXPLORER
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
                      onDoubleClick={() => onOpenFileInEditor('.prism/tickets-dag.json')}
                      title="Click for Kanban, double-click to edit in Monaco"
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
                      onDoubleClick={() => onOpenFileInEditor('docs/PRD.md')}
                      title="Click for PRD view, double-click to edit in Monaco"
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
                      onDoubleClick={() => onOpenFileInEditor('prism.config.toml')}
                      title="Double-click to open prism.config.toml in Monaco"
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

                    {extraCodeFiles.map((file) => (
                      <Box
                        key={file.relative_path}
                        component="button"
                        type="button"
                        data-testid={`explorer-file-${file.relative_path}`}
                        onDoubleClick={() => onOpenFileInEditor(file.relative_path)}
                        title={`Double-click to open ${file.relative_path} in Monaco Editor`}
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

      {/* OUTLINE (Beneath Explorer) */}
      <Box
        data-testid="side-panel-outline"
        sx={{
          flex: 1,
          minHeight: 0,
          display: 'flex',
          flexDirection: 'column',
          overflow: 'hidden',
        }}
      >
        <Box
          sx={{
            height: 24,
            px: 2,
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            flexShrink: 0,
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
            OUTLINE
          </Typography>
          <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
            {waves.length} waves
          </Typography>
        </Box>

        <Box sx={{ flex: 1, overflowY: 'auto', px: 1, pb: 2 }}>
          {waves.map((waveIds, idx) => (
            <Box key={idx} sx={{ mb: 1 }}>
              <Typography
                sx={{
                  px: 1,
                  height: 20,
                  lineHeight: '20px',
                  fontSize: '12px',
                  fontWeight: 600,
                  color: tokens.textMuted,
                }}
              >
                Wave {idx}
              </Typography>
              {waveIds.map((id) => {
                const ticket = ticketById.get(id);
                if (!ticket) return null;
                const isSelected = selectedTicketId === ticket.id;
                return (
                  <Box
                    key={ticket.id}
                    component="button"
                    type="button"
                    data-testid={`outline-ticket-${ticket.id}`}
                    onClick={() => onSelectTicket(ticket.id)}
                    sx={{
                      width: '100%',
                      height: 22,
                      px: 1.5,
                      display: 'flex',
                      alignItems: 'center',
                      gap: 1,
                      border: 'none',
                      borderRadius: '2px',
                      bgcolor: isSelected ? tokens.selectionBg : 'transparent',
                      color: isSelected
                        ? tokens.selectionFg
                        : tokens.textPrimary,
                      cursor: 'pointer',
                      fontSize: '12px',
                      textAlign: 'left',
                      '&:hover': {
                        bgcolor: isSelected
                          ? tokens.selectionBg
                          : tokens.hoverBg,
                      },
                    }}
                  >
                    <FiberManualRecordIcon
                      sx={{ width: 8, height: 8, color: STATUS_DOT[ticket.status], flexShrink: 0 }}
                    />
                    <span style={{ fontWeight: 600, flexShrink: 0 }}>
                      {ticket.id}
                    </span>
                    <span
                      style={{
                        overflow: 'hidden',
                        textOverflow: 'ellipsis',
                        whiteSpace: 'nowrap',
                      }}
                    >
                      {ticket.title}
                    </span>
                  </Box>
                );
              })}
            </Box>
          ))}

          <Typography
            sx={{
              px: 1,
              mt: 1,
              height: 20,
              lineHeight: '20px',
              fontSize: '12px',
              fontWeight: 600,
              color: tokens.textMuted,
            }}
          >
            Milestones
          </Typography>
          {dag.milestones.map((m) => (
            <Box
              key={m.id}
              sx={{
                height: 22,
                px: 1.5,
                display: 'flex',
                alignItems: 'center',
                gap: 1,
                fontSize: '12px',
                color: tokens.textPrimary,
              }}
            >
              <FlagOutlinedIcon
                sx={{
                  fontSize: 13,
                  flexShrink: 0,
                  color: m.vision_e2e_passed ? 'var(--prism-status-ok-fg)' : tokens.textMuted,
                }}
              />
              <span
                title={`${m.version} ${m.label}`}
                style={{
                  overflow: 'hidden',
                  textOverflow: 'ellipsis',
                  whiteSpace: 'nowrap',
                }}
              >
                {m.version} {m.label}
              </span>
            </Box>
          ))}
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
