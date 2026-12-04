import React from 'react';
import { Box, ListItemIcon, ListItemText, Menu, MenuItem, Typography } from '@mui/material';
import CodeOutlinedIcon from '@mui/icons-material/CodeOutlined';
import NotesOutlinedIcon from '@mui/icons-material/NotesOutlined';
import VisibilityOutlinedIcon from '@mui/icons-material/VisibilityOutlined';
import { DOC_MODE_EVENT } from '../editor/events';
import { MODE_HINT, MODE_LABEL, type DocMode } from '../editor/extensions/modes';
import TerminalOutlinedIcon from '@mui/icons-material/TerminalOutlined';
import CheckCircleOutlineIcon from '@mui/icons-material/CheckCircleOutline';
import WarningAmberOutlinedIcon from '@mui/icons-material/WarningAmberOutlined';
import ChecklistOutlinedIcon from '@mui/icons-material/ChecklistOutlined';
import PersonOutlineIcon from '@mui/icons-material/PersonOutline';
import PaidOutlinedIcon from '@mui/icons-material/PaidOutlined';
import SellOutlinedIcon from '@mui/icons-material/SellOutlined';
import TrackChangesOutlinedIcon from '@mui/icons-material/TrackChangesOutlined';
import { STATUS_VAR } from '../theme/tokens';
import type { FacetTokens } from '../theme/facetTheme';
import type { LaunchMode } from '../types/prism';
import { harnessWords } from '../utils/words';

interface StatusBarProps {
  tokens: FacetTokens;
  activeHarness: string;
  /** The tool's version when it was found ("2.1.4"); null while unknown. */
  toolVersion?: string | null;
  /** Whether the project's AI tool was found on this computer; null while unknown. */
  toolFound?: boolean | null;
  ticketCount: number;
  milestoneCount?: number;
  launchMode: LaunchMode;
  activeStableTag: string | null;
  drawerOpen: boolean;
  onToggleDrawer: () => void;
  /** Short usage summary, e.g. "$3.20 · 1.2M tokens"; opens Usage and cost. */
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
  /** The scope the board shows ("USB serial drivers", "All scopes · 2"); opens the scope menu. */
  scopeText?: string | null;
  onOpenScopes?: (anchor: HTMLElement) => void;
  /** The document editor that is showing: its mode, word count and the caret's line. */
  doc?: { mode: DocMode; words: number; line: number | null } | null;
}

export const StatusBar: React.FC<StatusBarProps> = ({
  tokens,
  activeHarness,
  toolVersion = null,
  toolFound = null,
  ticketCount,
  milestoneCount = 0,
  launchMode,
  activeStableTag,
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
  scopeText = null,
  onOpenScopes,
}) => {
  const [modeAnchor, setModeAnchor] = React.useState<HTMLElement | null>(null);
  const [clock, setClock] = React.useState(() => Date.now());
  React.useEffect(() => {
    if (!planning) return;
    const timer = window.setInterval(() => setClock(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [planning]);
  const elapsed = planning ? Math.max(0, Math.floor((clock - planning.startedAt) / 1000)) : 0;

  const toolName = harnessWords(activeHarness);
  const toolText = `AI tool: ${toolName}${toolVersion ? ` ${toolVersion}` : ''}`;
  const toolMissing = toolFound === false;
  const checkedText =
    launchMode === 'stable'
      ? activeStableTag
        ? `Checked version ${activeStableTag.replace(/^prism-stable-/, '')}`
        : 'No checked version yet'
      : 'Experimental (HEAD)';
  const countsText = `${ticketCount} ${ticketCount === 1 ? 'ticket' : 'tickets'} · ${milestoneCount} ${milestoneCount === 1 ? 'milestone' : 'milestones'}`;

  /** The words of an item: shown in full, and below 1100 px hidden from the eye but still read out (7.8). */
  const label = (text: React.ReactNode, testId?: string) => (
    <Box component="span" className="sb-label" data-testid={testId}>
      {text}
    </Box>
  );
  const buttonSx = {
    height: 20,
    px: 1,
    display: 'inline-flex',
    alignItems: 'center',
    gap: 0.75,
    border: 'none',
    borderRadius: 0.5,
    bgcolor: 'transparent',
    color: 'inherit',
    fontFamily: 'inherit',
    fontSize: '12px',
    cursor: 'pointer',
    whiteSpace: 'nowrap',
    '&:hover': { bgcolor: tokens.hoverBg, color: tokens.textPrimary },
  } as const;
  const plainSx = { display: 'inline-flex', alignItems: 'center', gap: 0.75, whiteSpace: 'nowrap' } as const;
  const iconSx = { fontSize: 14 } as const;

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
        gap: 2,
        px: 2,
        bgcolor: tokens.panelBg,
        color: tokens.textMuted,
        borderTop: `1px solid ${tokens.border}`,
        fontSize: '12px',
        userSelect: 'none',
        overflow: 'hidden',
        '@media (max-width: 1099px)': {
          '& .sb-label': {
            position: 'absolute',
            width: '1px',
            height: '1px',
            overflow: 'hidden',
            clipPath: 'inset(50%)',
            whiteSpace: 'nowrap',
          },
          '& .sb-opt, & .sb-label-rest': { display: 'none' },
        },
      }}
    >
      <Box sx={{ display: 'flex', alignItems: 'center', gap: 3, minWidth: 0 }}>
        <Box component="span" data-testid="status-tool" data-found={toolFound === null ? 'unknown' : String(toolFound)} title={toolMissing ? `${toolName} was not found on this computer` : toolText} sx={plainSx}>
          {toolMissing ? (
            <WarningAmberOutlinedIcon sx={{ ...iconSx, color: STATUS_VAR.needsYou.fg }} />
          ) : (
            <CheckCircleOutlineIcon sx={{ ...iconSx, color: toolFound ? STATUS_VAR.ok.fg : tokens.textMuted }} />
          )}
          {label(toolMissing ? `AI tool: ${toolName} not found` : toolText)}
        </Box>
        <Box component="span" data-testid="status-counts" title={countsText} sx={plainSx}>
          <ChecklistOutlinedIcon sx={iconSx} />
          {label(countsText)}
        </Box>
        {scopeText && onOpenScopes && (
          <Box
            component="button"
            type="button"
            data-testid="status-scope"
            title="Scopes: choose what the board shows and what builds"
            aria-haspopup="dialog"
            aria-label={`Scope: ${scopeText}`}
            onClick={(e: React.MouseEvent<HTMLElement>) => onOpenScopes(e.currentTarget)}
            sx={buttonSx}
          >
            <TrackChangesOutlinedIcon sx={iconSx} />
            {label(scopeText)}
          </Box>
        )}
        {waitingToJoin > 0 && (
          <Box component="span" data-testid="status-waiting-to-join" sx={plainSx}>
            {waitingToJoin} {waitingToJoin === 1 ? 'ticket' : 'tickets'} waiting to join the build
          </Box>
        )}
        {needsCount > 0 && onOpenNeeds && (
          <Box
            component="button"
            type="button"
            data-testid="status-needs-you"
            title="Open the requests that wait for you"
            onClick={onOpenNeeds}
            sx={{ ...buttonSx, fontWeight: 600, color: STATUS_VAR.needsYou.fg }}
            aria-label={`${needsCount} ${needsCount === 1 ? 'needs' : 'need'} you`}
          >
            <PersonOutlineIcon sx={iconSx} />
            <span>{needsCount}</span>
            <span className="sb-label-rest">{needsCount === 1 ? ' needs' : ' need'} you</span>
          </Box>
        )}
        {planning && (
          <Box
            component="button"
            type="button"
            data-testid="status-add-planning"
            onClick={onOpenPlanning}
            sx={buttonSx}
          >
            Planning an addition to {planning.project}… {Math.floor(elapsed / 60)}:{String(elapsed % 60).padStart(2, '0')} — Open
          </Box>
        )}
      </Box>

      <Box sx={{ display: 'flex', alignItems: 'center', gap: 2.5, flexShrink: 0 }}>
        {doc && (
          <Typography component="div" data-testid="status-doc" sx={{ fontSize: '12px', color: 'inherit', display: 'inline-flex', alignItems: 'center', gap: 2.5 }}>
            <Box
              component="button"
              type="button"
              data-testid="status-doc-mode"
              title="Change how this file is shown"
              aria-haspopup="menu"
              onClick={(e: React.MouseEvent<HTMLElement>) => setModeAnchor(e.currentTarget)}
              sx={buttonSx}
            >
              {MODE_LABEL[doc.mode]}
            </Box>
            <Menu anchorEl={modeAnchor} open={Boolean(modeAnchor)} onClose={() => setModeAnchor(null)}>
              {(['source', 'live', 'read'] as const).map((m) => (
                <MenuItem
                  key={m}
                  data-testid={`status-doc-mode-${m}`}
                  selected={doc.mode === m}
                  onClick={() => {
                    setModeAnchor(null);
                    window.dispatchEvent(new CustomEvent(DOC_MODE_EVENT, { detail: m }));
                  }}
                >
                  <ListItemIcon>
                    {m === 'source' ? <CodeOutlinedIcon fontSize="small" /> : m === 'live' ? <NotesOutlinedIcon fontSize="small" /> : <VisibilityOutlinedIcon fontSize="small" />}
                  </ListItemIcon>
                  <ListItemText primary={MODE_LABEL[m]} secondary={MODE_HINT[m]} />
                </MenuItem>
              ))}
            </Menu>
            <span className="sb-opt" data-testid="status-doc-words">{doc.words} {doc.words === 1 ? 'word' : 'words'}</span>
            {doc.line !== null && <span className="sb-opt" data-testid="status-doc-line">Line {doc.line}</span>}
          </Typography>
        )}
        {onOpenUsage && (
          <Box
            component="button"
            type="button"
            data-testid="status-usage-summary"
            title="Cost and tokens so far. Click for details."
            aria-label={`Usage and cost: ${usageSummary ?? 'no usage yet'}`}
            onClick={onOpenUsage}
            sx={buttonSx}
          >
            <PaidOutlinedIcon sx={iconSx} />
            {label(usageSummary ?? 'Usage')}
          </Box>
        )}
        <Box component="span" data-testid="status-checked-version" title={checkedText} sx={plainSx}>
          <SellOutlinedIcon sx={iconSx} />
          {label(checkedText)}
        </Box>
        <Box
          component="button"
          type="button"
          data-testid="status-engineering-drawer-toggle"
          aria-pressed={drawerOpen}
          title="Changes and logs"
          onClick={onToggleDrawer}
          sx={{
            ...buttonSx,
            bgcolor: drawerOpen ? tokens.selectionBg : 'transparent',
            color: drawerOpen ? tokens.textPrimary : 'inherit',
            fontWeight: drawerOpen ? 600 : 400,
          }}
        >
          <TerminalOutlinedIcon sx={iconSx} />
          {label('Changes and logs')}
        </Box>
      </Box>
    </Box>
  );
};
