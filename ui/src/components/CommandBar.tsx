import React from 'react';
import { Box, IconButton, Tooltip, Typography } from '@mui/material';
import RefreshOutlinedIcon from '@mui/icons-material/RefreshOutlined';
import MenuOpenOutlinedIcon from '@mui/icons-material/MenuOpenOutlined';
import ViewKanbanOutlinedIcon from '@mui/icons-material/ViewKanbanOutlined';
import TimelineOutlinedIcon from '@mui/icons-material/TimelineOutlined';
import GridOnOutlinedIcon from '@mui/icons-material/GridOnOutlined';
import SearchOutlinedIcon from '@mui/icons-material/SearchOutlined';
import ContrastOutlinedIcon from '@mui/icons-material/ContrastOutlined';
import InfoOutlinedIcon from '@mui/icons-material/InfoOutlined';
import PlayArrowOutlinedIcon from '@mui/icons-material/PlayArrowOutlined';
import PauseOutlinedIcon from '@mui/icons-material/PauseOutlined';
import ReplayOutlinedIcon from '@mui/icons-material/ReplayOutlined';
import type { FacetTokens } from '../theme/facetTheme';
import type { RunStatus, ViewTabId } from '../types/prism';

interface CommandBarProps {
  tokens: FacetTokens;
  activeTab: ViewTabId;
  sidePanelOpen: boolean;
  hasSelection: boolean;
  runStatus?: RunStatus;
  /** A pause was asked of the active run and has not taken effect yet. */
  pauseRequested?: boolean;
  onReloadDag: () => void;
  onToggleSidePanel: () => void;
  onSelectTab: (tab: ViewTabId) => void;
  onOpenPalette: () => void;
  onToggleTheme: () => void;
  onClearSelection: () => void;
  onStartExecution?: () => void;
  onPauseExecution?: () => void;
  onResumeExecution?: () => void;
}

interface CommandGroupProps {
  label: string;
  tokens: FacetTokens;
  children: React.ReactNode;
  isLast?: boolean;
}

const CommandGroup: React.FC<CommandGroupProps> = ({
  label,
  tokens,
  children,
  isLast,
}) => (
  <Box
    sx={{
      display: 'flex',
      flexDirection: 'column',
      alignItems: 'center',
      justifyContent: 'space-between',
      height: '100%',
      px: 2,
      py: '2px',
      borderRight: isLast ? 'none' : `1px solid ${tokens.border}`,
    }}
  >
    <Box sx={{ display: 'flex', alignItems: 'center', gap: 0.5 }}>{children}</Box>
    <Typography
      sx={{
        fontSize: '12px',
        lineHeight: '14px',
        color: tokens.textMuted,
        userSelect: 'none',
      }}
    >
      {label}
    </Typography>
  </Box>
);

export const CommandBar: React.FC<CommandBarProps> = ({
  tokens,
  activeTab,
  sidePanelOpen,
  hasSelection,
  runStatus = 'idle',
  pauseRequested = false,
  onReloadDag,
  onToggleSidePanel,
  onSelectTab,
  onOpenPalette,
  onToggleTheme,
  onClearSelection,
  onStartExecution,
  onPauseExecution,
  onResumeExecution,
}) => {
  const iconBtnSx = (active = false) => ({
    width: 28,
    height: 28,
    p: 0,
    color: active ? tokens.selectionFg : tokens.textPrimary,
    bgcolor: active ? tokens.selectionBg : 'transparent',
    '&:hover': {
      bgcolor: active ? tokens.selectionBg : tokens.hoverBg,
    },
  });

  return (
    <Box
      role="toolbar"
      aria-label="Facet icon command bar"
      data-testid="facet-command-bar"
      sx={{
        height: 48,
        minHeight: 48,
        maxHeight: 48,
        flexShrink: 0,
        display: 'flex',
        alignItems: 'stretch',
        bgcolor: tokens.panelBg,
        borderBottom: `1px solid ${tokens.border}`,
        pl: '44px',
      }}
    >
      <CommandGroup label="Workspace" tokens={tokens}>
        <Tooltip title="Reload tickets-dag.json from prism-core">
          <IconButton
            size="small"
            aria-label="Reload DAG"
            onClick={onReloadDag}
            sx={iconBtnSx(false)}
          >
            <RefreshOutlinedIcon sx={{ fontSize: 16 }} />
          </IconButton>
        </Tooltip>
        <Tooltip title="Toggle Side Panel (Ctrl+B)">
          <IconButton
            size="small"
            aria-label="Toggle side panel"
            onClick={onToggleSidePanel}
            sx={iconBtnSx(sidePanelOpen)}
          >
            <MenuOpenOutlinedIcon sx={{ fontSize: 16 }} />
          </IconButton>
        </Tooltip>
      </CommandGroup>

      <CommandGroup label="Planning" tokens={tokens}>
        <Tooltip title="Kanban view">
          <IconButton
            size="small"
            aria-label="Switch to Kanban"
            onClick={() => onSelectTab('kanban')}
            sx={iconBtnSx(activeTab === 'kanban')}
          >
            <ViewKanbanOutlinedIcon sx={{ fontSize: 16 }} />
          </IconButton>
        </Tooltip>
        <Tooltip title="Gantt dependency timeline">
          <IconButton
            size="small"
            aria-label="Switch to Gantt"
            onClick={() => onSelectTab('gantt')}
            sx={iconBtnSx(activeTab === 'gantt')}
          >
            <TimelineOutlinedIcon sx={{ fontSize: 16 }} />
          </IconButton>
        </Tooltip>
        <Tooltip title="Vertical Slices Matrix">
          <IconButton
            size="small"
            aria-label="Switch to Vertical Slices Matrix"
            onClick={() => onSelectTab('matrix')}
            sx={iconBtnSx(activeTab === 'matrix')}
          >
            <GridOnOutlinedIcon sx={{ fontSize: 16 }} />
          </IconButton>
        </Tooltip>
      </CommandGroup>

      <CommandGroup label="Inspect" tokens={tokens}>
        <Tooltip title="Command Palette (Ctrl+P / Ctrl+K)">
          <IconButton
            size="small"
            aria-label="Open command palette"
            onClick={onOpenPalette}
            sx={iconBtnSx(false)}
          >
            <SearchOutlinedIcon sx={{ fontSize: 16 }} />
          </IconButton>
        </Tooltip>
        <Tooltip
          title={
            hasSelection
              ? 'Deselect ticket and close Inspector (Esc)'
              : 'Select any ticket to open Inspector'
          }
        >
          <span>
            <IconButton
              size="small"
              aria-label="Clear ticket selection"
              disabled={!hasSelection}
              onClick={onClearSelection}
              sx={iconBtnSx(hasSelection)}
            >
              <InfoOutlinedIcon sx={{ fontSize: 16 }} />
            </IconButton>
          </span>
        </Tooltip>
      </CommandGroup>

      <CommandGroup
        label={pauseRequested ? 'Run · pause requested' : `Run · ${runStatus}`}
        tokens={tokens}
      >
        <Tooltip title="Start parallel DAG execution run">
          <span>
            <IconButton
              size="small"
              aria-label="Start execution run"
              data-testid="exec-run-btn"
              disabled={runStatus === 'running' || !onStartExecution}
              onClick={onStartExecution}
              sx={iconBtnSx(runStatus === 'running')}
            >
              <PlayArrowOutlinedIcon sx={{ fontSize: 16 }} />
            </IconButton>
          </span>
        </Tooltip>
        <Tooltip title="Pause active execution run cleanly">
          <span>
            <IconButton
              size="small"
              aria-label="Pause execution run"
              data-testid="exec-pause-btn"
              disabled={runStatus !== 'running' || pauseRequested || !onPauseExecution}
              onClick={onPauseExecution}
              sx={iconBtnSx(runStatus === 'paused')}
            >
              <PauseOutlinedIcon sx={{ fontSize: 16 }} />
            </IconButton>
          </span>
        </Tooltip>
        <Tooltip title="Resume execution from persisted run-state.json">
          <span>
            <IconButton
              size="small"
              aria-label="Resume execution run"
              data-testid="exec-resume-btn"
              disabled={
                (runStatus !== 'paused' && runStatus !== 'blocked') ||
                !onResumeExecution
              }
              onClick={onResumeExecution}
              sx={iconBtnSx(false)}
            >
              <ReplayOutlinedIcon sx={{ fontSize: 16 }} />
            </IconButton>
          </span>
        </Tooltip>
      </CommandGroup>

      <CommandGroup label="Appearance" tokens={tokens} isLast>
        <Tooltip title="Toggle Light / Dark+ theme">
          <IconButton
            size="small"
            aria-label="Toggle theme"
            onClick={onToggleTheme}
            sx={iconBtnSx(false)}
          >
            <ContrastOutlinedIcon sx={{ fontSize: 16 }} />
          </IconButton>
        </Tooltip>
      </CommandGroup>
    </Box>
  );
};
