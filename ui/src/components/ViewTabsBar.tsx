import React from 'react';
import { Box, IconButton } from '@mui/material';
import ViewKanbanOutlinedIcon from '@mui/icons-material/ViewKanbanOutlined';
import TimelineOutlinedIcon from '@mui/icons-material/TimelineOutlined';
import GridOnOutlinedIcon from '@mui/icons-material/GridOnOutlined';
import DescriptionOutlinedIcon from '@mui/icons-material/DescriptionOutlined';
import CodeOutlinedIcon from '@mui/icons-material/CodeOutlined';
import CloseIcon from '@mui/icons-material/Close';
import ForumOutlinedIcon from '@mui/icons-material/ForumOutlined';
import type { FacetTokens } from '../theme/facetTheme';
import type { CoreViewTabId, ViewTabId } from '../types/prism';

interface ViewTabsBarProps {
  tokens: FacetTokens;
  activeTab: ViewTabId;
  openFileTabs: string[];
  onSelectTab: (tab: ViewTabId) => void;
  onCloseFileTab: (relativePath: string) => void;
}

const VIEW_TABS: { id: CoreViewTabId; label: string; icon: React.ReactNode }[] = [
  { id: 'kanban', label: 'Kanban', icon: <ViewKanbanOutlinedIcon sx={{ fontSize: 13 }} /> },
  { id: 'board', label: 'Agent Chat', icon: <ForumOutlinedIcon sx={{ fontSize: 13 }} /> },
  { id: 'gantt', label: 'Gantt', icon: <TimelineOutlinedIcon sx={{ fontSize: 13 }} /> },
  {
    id: 'matrix',
    label: 'Vertical Slices Matrix',
    icon: <GridOnOutlinedIcon sx={{ fontSize: 13 }} />,
  },
  { id: 'prd', label: 'PRD', icon: <DescriptionOutlinedIcon sx={{ fontSize: 13 }} /> },
];

export const ViewTabsBar: React.FC<ViewTabsBarProps> = ({
  tokens,
  activeTab,
  openFileTabs,
  onSelectTab,
  onCloseFileTab,
}) => {
  return (
    <Box
      role="tablist"
      aria-label="Open planning views and code files"
      data-testid="facet-view-tabs"
      sx={{
        height: 22,
        minHeight: 22,
        maxHeight: 22,
        flexShrink: 0,
        display: 'flex',
        alignItems: 'stretch',
        bgcolor: tokens.panelBg,
        borderBottom: `1px solid ${tokens.border}`,
        pl: '44px',
        userSelect: 'none',
        overflowX: 'auto',
      }}
    >
      {VIEW_TABS.map((tab) => {
        const isActive = activeTab === tab.id;
        return (
          <Box
            key={tab.id}
            component="button"
            type="button"
            role="tab"
            id={`view-tab-${tab.id}`}
            data-testid={`view-tab-${tab.id}`}
            aria-selected={isActive}
            onClick={() => onSelectTab(tab.id)}
            sx={{
              height: '100%',
              px: 2.5,
              display: 'inline-flex',
              alignItems: 'center',
              gap: 1,
              border: 'none',
              borderRight: `1px solid ${tokens.border}`,
              borderTop: isActive
                ? `2px solid ${tokens.accent}`
                : '2px solid transparent',
              bgcolor: isActive ? tokens.contentBg : 'transparent',
              color: isActive ? tokens.textPrimary : tokens.textMuted,
              fontSize: '12px',
              fontWeight: isActive ? 600 : 400,
              cursor: 'pointer',
              flexShrink: 0,
              '&:hover': {
                bgcolor: isActive ? tokens.contentBg : tokens.hoverBg,
                color: tokens.textPrimary,
              },
            }}
          >
            {tab.icon}
            <span>{tab.label}</span>
          </Box>
        );
      })}

      {/* Open workspace code file tabs (strictly files, never workspaces) */}
      {openFileTabs.map((relativePath) => {
        const tabId: ViewTabId = `file:${relativePath}`;
        const isActive = activeTab === tabId;
        const fileName = relativePath.split('/').pop() ?? relativePath;
        return (
          <Box
            key={tabId}
            role="tab"
            data-testid={`file-tab-${relativePath}`}
            aria-selected={isActive}
            onClick={() => onSelectTab(tabId)}
            sx={{
              height: '100%',
              pl: 2,
              pr: 0.75,
              display: 'inline-flex',
              alignItems: 'center',
              gap: 0.75,
              borderRight: `1px solid ${tokens.border}`,
              borderTop: isActive
                ? `2px solid ${tokens.accent}`
                : '2px solid transparent',
              bgcolor: isActive ? tokens.contentBg : 'transparent',
              color: isActive ? tokens.textPrimary : tokens.textMuted,
              fontSize: '12px',
              fontWeight: isActive ? 600 : 400,
              cursor: 'pointer',
              flexShrink: 0,
              '&:hover': {
                bgcolor: isActive ? tokens.contentBg : tokens.hoverBg,
                color: tokens.textPrimary,
              },
            }}
          >
            <CodeOutlinedIcon sx={{ fontSize: 13, color: 'var(--prism-status-ok-fg)' }} />
            <span>{fileName}</span>
            <IconButton
              size="small"
              aria-label={`Close ${fileName}`}
              onClick={(e) => {
                e.stopPropagation();
                onCloseFileTab(relativePath);
              }}
              sx={{ width: 16, height: 16, p: 0, color: 'inherit' }}
            >
              <CloseIcon sx={{ fontSize: 12 }} />
            </IconButton>
          </Box>
        );
      })}
    </Box>
  );
};
