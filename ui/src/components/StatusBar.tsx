import React from 'react';
import { Box, Typography } from '@mui/material';
import TerminalOutlinedIcon from '@mui/icons-material/TerminalOutlined';
import type { FacetTokens } from '../theme/facetTheme';
import type { LaunchMode, ThemeMode } from '../types/prism';

interface StatusBarProps {
  tokens: FacetTokens;
  activeHarness: string;
  waveCount: number;
  readyCount: number;
  ticketCount: number;
  launchMode: LaunchMode;
  activeStableTag: string | null;
  themeMode: ThemeMode;
  drawerOpen: boolean;
  onToggleDrawer: () => void;
  /** Short usage summary, e.g. "1.2M tokens · $3.20"; opens the usage panel. */
  usageSummary?: string | null;
  onOpenUsage?: () => void;
  /** An addition is being planned while its dialog is closed. */
  planning?: { startedAt: number; project: string } | null;
  onOpenPlanning?: () => void;
  /** New tickets that wait for the build's next safe point. */
  waitingToJoin?: number;
  /** Requests that wait for a person: "n need you" opens the Needs-you panel. */
  needsCount?: number;
  onOpenNeeds?: () => void;
  /** The document editor that is showing: its mode, word count and the caret's line. */
  doc?: { mode: string; words: number; line: number } | null;
}

export const StatusBar: React.FC<StatusBarProps> = ({
  tokens,
  activeHarness,
  waveCount,
  readyCount,
  ticketCount,
  launchMode,
  activeStableTag,
  themeMode,
  drawerOpen,
  onToggleDrawer,
  usageSummary = null,
  onOpenUsage,
  planning = null,
  onOpenPlanning,
  waitingToJoin = 0,
  needsCount = 0,
  onOpenNeeds,
  doc = null,
}) => {
  const [clock, setClock] = React.useState(() => Date.now());
  React.useEffect(() => {
    if (!planning) return;
    const timer = window.setInterval(() => setClock(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [planning]);
  const elapsed = planning ? Math.max(0, Math.floor((clock - planning.startedAt) / 1000)) : 0;
  return (
    <Box
      component="footer"
      role="status"
      data-testid="facet-status-bar"
      sx={{
        height: 22,
        minHeight: 22,
        maxHeight: 22,
        flexShrink: 0,
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'space-between',
        px: 2,
        bgcolor: tokens.statusBarBg,
        color: tokens.statusBarFg,
        userSelect: 'none',
      }}
    >
      <Box sx={{ display: 'flex', alignItems: 'center', gap: 3 }}>
        <Typography sx={{ fontSize: '12px', color: 'inherit', fontWeight: 600 }}>
          Harness: {activeHarness}
        </Typography>
        <Typography sx={{ fontSize: '12px', color: 'inherit' }}>
          {ticketCount} slices · {waveCount} waves · {readyCount} ready
        </Typography>
      </Box>

      <Box sx={{ display: 'flex', alignItems: 'center', gap: 2.5 }}>
        {waitingToJoin > 0 && (
          <Typography data-testid="status-waiting-to-join" sx={{ fontSize: '12px', color: 'inherit' }}>
            {waitingToJoin} {waitingToJoin === 1 ? 'ticket' : 'tickets'} waiting to join the build
          </Typography>
        )}
        {needsCount > 0 && onOpenNeeds && (
          <Box
            component="button"
            type="button"
            data-testid="status-needs-you"
            title="Open the requests that wait for you"
            onClick={onOpenNeeds}
            sx={{ height: 20, px: 1, border: 'none', borderRadius: '2px', bgcolor: 'transparent', color: 'inherit', fontSize: '12px', fontWeight: 600, cursor: 'pointer', '&:hover': { bgcolor: 'rgba(255,255,255,0.16)' } }}
          >
            {needsCount} {needsCount === 1 ? 'needs' : 'need'} you
          </Box>
        )}
        {doc && (
          <Typography data-testid="status-doc" sx={{ fontSize: '12px', color: 'inherit', display: 'inline-flex', gap: 2.5 }}>
            <span data-testid="status-doc-mode">{doc.mode}</span>
            <span data-testid="status-doc-words">{doc.words} {doc.words === 1 ? 'word' : 'words'}</span>
            <span data-testid="status-doc-line">Line {doc.line}</span>
          </Typography>
        )}
        {planning && (
          <Box
            component="button"
            type="button"
            data-testid="status-add-planning"
            onClick={onOpenPlanning}
            sx={{ height: 20, px: 1, border: 'none', bgcolor: 'transparent', color: 'inherit', fontSize: '12px', cursor: 'pointer', '&:hover': { bgcolor: 'action.hover' } }}
          >
            Planning an addition to {planning.project}… {Math.floor(elapsed / 60)}:{String(elapsed % 60).padStart(2, '0')} — Open
          </Box>
        )}
        {onOpenUsage && (
          <Box
            component="button"
            type="button"
            data-testid="status-usage-summary"
            title="Cost and tokens so far. Click for details."
            onClick={onOpenUsage}
            sx={{
              height: 20,
              px: 1,
              border: 'none',
              borderRadius: '2px',
              bgcolor: 'transparent',
              color: 'inherit',
              fontSize: '12px',
              cursor: 'pointer',
              '&:hover': { bgcolor: 'rgba(255,255,255,0.16)' },
            }}
          >
            {usageSummary ?? 'Usage'}
          </Box>
        )}
        <Box
          component="button"
          type="button"
          data-testid="status-engineering-drawer-toggle"
          aria-pressed={drawerOpen}
          onClick={onToggleDrawer}
          sx={{
            height: 20,
            px: 1,
            display: 'inline-flex',
            alignItems: 'center',
            gap: 0.75,
            border: 'none',
            borderRadius: '2px',
            bgcolor: drawerOpen ? 'rgba(255,255,255,0.22)' : 'transparent',
            color: 'inherit',
            fontSize: '12px',
            fontWeight: drawerOpen ? 600 : 400,
            cursor: 'pointer',
            '&:hover': { bgcolor: 'rgba(255,255,255,0.16)' },
          }}
        >
          <TerminalOutlinedIcon sx={{ fontSize: 13 }} />
          <span>Engineering Drawer</span>
        </Box>
        <Typography sx={{ fontSize: '12px', color: 'inherit' }}>
          {launchMode === 'stable'
            ? `Stable (${activeStableTag ?? 'untagged'})`
            : 'Experimental (HEAD)'}
        </Typography>
        <Typography sx={{ fontSize: '12px', color: 'inherit' }}>
          Theme: {themeMode === 'dark' ? 'Dark' : 'Light'}
        </Typography>
      </Box>
    </Box>
  );
};
