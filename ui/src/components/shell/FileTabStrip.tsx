import React from 'react';
import { Box, IconButton } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import CloseIcon from '@mui/icons-material/Close';
import CodeOutlinedIcon from '@mui/icons-material/CodeOutlined';
import type { ViewTabId } from '../../types/prism';

interface FileTabStripProps {
  activeTab: ViewTabId;
  /** Name of the view the first tab goes back to ("Board", "Timeline"…). */
  viewLabel: string;
  /** The view that first tab returns to. */
  viewTab: ViewTabId;
  openFileTabs: string[];
  onSelectTab: (tab: ViewTabId) => void;
  onCloseFileTab: (relativePath: string) => void;
}

const tabSx = (active: boolean) => (t: Theme) => ({
  height: '100%',
  display: 'inline-flex',
  alignItems: 'center',
  gap: 1.5,
  px: 3,
  flex: 'none',
  fontFamily: 'inherit',
  fontSize: '13px',
  fontWeight: active ? 600 : 400,
  border: 'none',
  borderTop: `2px solid ${active ? t.prism.accent.fg : 'transparent'}`,
  borderRight: `1px solid ${t.prism.border.hairline}`,
  backgroundColor: active ? t.prism.surface.app : 'transparent',
  color: active ? t.prism.text.primary : t.prism.text.secondary,
  cursor: 'pointer',
  '&:hover': { backgroundColor: active ? t.prism.surface.app : t.prism.action.hover, color: t.prism.text.primary },
});

/** Shown only while a file is open: the current view first, then one closable tab per file. */
export const FileTabStrip: React.FC<FileTabStripProps> = ({
  activeTab,
  viewLabel,
  viewTab,
  openFileTabs,
  onSelectTab,
  onCloseFileTab,
}) => {
  if (openFileTabs.length === 0) return null;
  return (
    <Box
      role="tablist"
      aria-label="Open views and files"
      data-testid="file-tab-strip"
      sx={(t: Theme) => ({
        height: 30,
        flex: 'none',
        display: 'flex',
        alignItems: 'stretch',
        overflowX: 'auto',
        backgroundColor: t.prism.surface.paper,
        borderBottom: `1px solid ${t.prism.border.hairline}`,
      })}
    >
      <Box
        component="button"
        type="button"
        role="tab"
        data-testid="file-strip-view"
        aria-selected={!activeTab.startsWith('file:')}
        onClick={() => onSelectTab(viewTab)}
        sx={tabSx(!activeTab.startsWith('file:'))}
      >
        {viewLabel}
      </Box>
      {openFileTabs.map((relativePath) => {
        const tabId: ViewTabId = `file:${relativePath}`;
        const active = activeTab === tabId;
        const fileName = relativePath.split('/').pop() ?? relativePath;
        return (
          <Box
            key={tabId}
            role="tab"
            tabIndex={0}
            data-testid={`file-tab-${relativePath}`}
            aria-selected={active}
            onClick={() => onSelectTab(tabId)}
            onKeyDown={(e: React.KeyboardEvent) => {
              if (e.key === 'Enter' || e.key === ' ') {
                e.preventDefault();
                onSelectTab(tabId);
              }
            }}
            sx={(t: Theme) => ({ ...tabSx(active)(t), pr: 1 })}
          >
            <CodeOutlinedIcon sx={{ fontSize: 14, color: 'var(--prism-status-ok-fg)' }} />
            <span>{fileName}</span>
            <IconButton
              size="small"
              aria-label={`Close ${fileName}`}
              onClick={(e) => {
                e.stopPropagation();
                onCloseFileTab(relativePath);
              }}
              sx={{ width: 20, height: 20, p: 0, color: 'inherit' }}
            >
              <CloseIcon sx={{ fontSize: 14 }} />
            </IconButton>
          </Box>
        );
      })}
    </Box>
  );
};
