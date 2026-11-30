import React from 'react';
import { Box, IconButton, Tooltip } from '@mui/material';
import HomeOutlinedIcon from '@mui/icons-material/HomeOutlined';
import FolderCopyOutlinedIcon from '@mui/icons-material/FolderCopyOutlined';
import SearchOutlinedIcon from '@mui/icons-material/SearchOutlined';
import AccountTreeOutlinedIcon from '@mui/icons-material/AccountTreeOutlined';
import SettingsOutlinedIcon from '@mui/icons-material/SettingsOutlined';
import type { FacetTokens } from '../theme/facetTheme';

interface ActivityBarProps {
  tokens: FacetTokens;
  homeHubOpen: boolean;
  sidePanelOpen: boolean;
  settingsOpen: boolean;
  onOpenHomeHub: () => void;
  onToggleSidePanel: () => void;
  onOpenPalette: () => void;
  onFocusGantt: () => void;
  onOpenSettings: () => void;
}

export const ActivityBar: React.FC<ActivityBarProps> = ({
  tokens,
  homeHubOpen,
  sidePanelOpen,
  settingsOpen,
  onOpenHomeHub,
  onToggleSidePanel,
  onOpenPalette,
  onFocusGantt,
  onOpenSettings,
}) => {
  const btnSx = (active: boolean) => ({
    width: 36,
    height: 36,
    color: active ? tokens.textPrimary : tokens.textMuted,
    borderLeft: active
      ? `2px solid ${tokens.accent}`
      : '2px solid transparent',
    borderRadius: 0,
    '&:hover': {
      color: tokens.textPrimary,
      bgcolor: tokens.hoverBg,
    },
  });

  return (
    <Box
      component="nav"
      aria-label="Activity bar"
      data-testid="facet-activity-bar"
      sx={{
        width: 44,
        minWidth: 44,
        maxWidth: 44,
        flexShrink: 0,
        display: 'flex',
        flexDirection: 'column',
        alignItems: 'center',
        justifyContent: 'space-between',
        py: 1,
        bgcolor: tokens.activityBarBg,
        borderRight: `1px solid ${tokens.border}`,
      }}
    >
      <Box sx={{ display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 1 }}>
        <Tooltip title="Project Home Hub" placement="right">
          <IconButton
            data-testid="activity-home-btn"
            aria-label="Project Home Hub"
            aria-pressed={homeHubOpen}
            onClick={onOpenHomeHub}
            sx={btnSx(homeHubOpen)}
          >
            <HomeOutlinedIcon sx={{ fontSize: 20 }} />
          </IconButton>
        </Tooltip>
        <Tooltip title="Explorer & Workspaces (Ctrl+B)" placement="right">
          <IconButton
            data-testid="activity-explorer-btn"
            aria-label="Explorer and Workspaces"
            aria-pressed={sidePanelOpen}
            onClick={onToggleSidePanel}
            sx={btnSx(sidePanelOpen)}
          >
            <FolderCopyOutlinedIcon sx={{ fontSize: 20 }} />
          </IconButton>
        </Tooltip>
        <Tooltip title="Search & Command Palette (Ctrl+P / Ctrl+K)" placement="right">
          <IconButton
            data-testid="activity-search-btn"
            aria-label="Search and Command Palette"
            onClick={onOpenPalette}
            sx={btnSx(false)}
          >
            <SearchOutlinedIcon sx={{ fontSize: 20 }} />
          </IconButton>
        </Tooltip>
        <Tooltip title="Dependency DAG Timeline" placement="right">
          <IconButton
            aria-label="Open Gantt Dependency Timeline"
            onClick={onFocusGantt}
            sx={btnSx(false)}
          >
            <AccountTreeOutlinedIcon sx={{ fontSize: 20 }} />
          </IconButton>
        </Tooltip>
      </Box>

      {/* Settings pinned at bottom of the 44px Activity Bar */}
      <Tooltip title="Settings" placement="right">
        <IconButton
          data-testid="activity-settings-btn"
          aria-label="Settings"
          aria-pressed={settingsOpen}
          onClick={onOpenSettings}
          sx={btnSx(settingsOpen)}
        >
          <SettingsOutlinedIcon sx={{ fontSize: 20 }} />
        </IconButton>
      </Tooltip>
    </Box>
  );
};
