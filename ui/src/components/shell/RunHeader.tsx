import React, { useEffect, useRef, useState } from 'react';
import {
  Box,
  Button,
  CircularProgress,
  Dialog,
  DialogActions,
  DialogContent,
  DialogContentText,
  DialogTitle,
  IconButton,
  ListItemText,
  Menu,
  MenuItem,
  Typography,
} from '@mui/material';
import { keyframes } from '@mui/material/styles';
import ErrorOutlineIcon from '@mui/icons-material/ErrorOutline';
import PersonOutlineIcon from '@mui/icons-material/PersonOutline';
import ScheduleOutlinedIcon from '@mui/icons-material/ScheduleOutlined';
import PauseCircleOutlineIcon from '@mui/icons-material/PauseCircleOutline';
import CheckCircleOutlineIcon from '@mui/icons-material/CheckCircleOutline';
import PlayArrowIcon from '@mui/icons-material/PlayArrow';
import PauseIcon from '@mui/icons-material/Pause';
import OpenInNewIcon from '@mui/icons-material/OpenInNew';
import NotificationsNoneOutlinedIcon from '@mui/icons-material/NotificationsNoneOutlined';
import RefreshOutlinedIcon from '@mui/icons-material/RefreshOutlined';
import MoreHorizIcon from '@mui/icons-material/MoreHoriz';
import AddIcon from '@mui/icons-material/Add';
import { STATUS_VAR } from '../../theme/tokens';
import type { ActiveStep } from '../../types/prism';
import { BusyButton } from '../BusyButton';
import { stepWords } from '../../utils/words';
import type {
  MenuId,
  PrimaryId,
  RunHeaderState,
  RunHeadline,
  SecondaryId,
} from './runHeadline';

export interface RunHeaderCost {
  spentUsd: number;
  /** Null: no cap is set. */
  capUsd: number | null;
  /** False with cost tracking off: the button says "Usage" and shows tokens instead. */
  enabled: boolean;
  tokensText?: string;
}

interface RunHeaderProps {
  headline: RunHeadline;
  cost: RunHeaderCost | null;
  /** The steps in flight, for the Stop dialog's wording. */
  working: ActiveStep[];
  onPrimary: (id: PrimaryId) => Promise<void | boolean> | void;
  onSecondary: (id: SecondaryId) => void;
  onMenu: (id: Exclude<MenuId, 'stop'>) => void;
  onStop: () => Promise<void> | void;
  /** Changes when the command palette asks to stop the run: the confirmation dialog opens. */
  stopRequestToken?: number;
}

const sheen = keyframes`
  from { transform: translateX(-100%); }
  to { transform: translateX(100%); }
`;
const pulse = keyframes`
  0%, 100% { box-shadow: 0 0 0 0 transparent; }
  50% { box-shadow: 0 0 0 6px var(--prism-status-needs-you-bg); }
`;

const STATE_ICON: Record<Exclude<RunHeaderState, 'building' | 'starting' | 'pausing'>, React.ElementType> = {
  lost: ErrorOutlineIcon,
  needs: PersonOutlineIcon,
  usage: ScheduleOutlinedIcon,
  paused: PauseCircleOutlineIcon,
  finished: CheckCircleOutlineIcon,
  notstarted: PlayArrowIcon,
};

const PRIMARY_ICON: Partial<Record<PrimaryId, React.ElementType>> = {
  retry: RefreshOutlinedIcon,
  review: NotificationsNoneOutlinedIcon,
  pause: PauseIcon,
  resume: PlayArrowIcon,
  start: PlayArrowIcon,
  'open-app': OpenInNewIcon,
  'add-features': AddIcon,
};

/** The testid the old controls carried, kept on the matching new control. */
function legacyTestId(id: PrimaryId): string {
  if (id === 'pause') return 'run-control-pause';
  if (id === 'resume' || id === 'start') return 'run-control-resume';
  return `run-primary-${id}`;
}

function formatUsd(v: number): string {
  return `$${v.toFixed(2)}`;
}

/**
 * The run header: one band under the ribbon that says what the build is doing, how far it is,
 * what it is doing now, what it has cost, and the one thing to press. Everything it says comes
 * from `runHeadline`, so there is exactly one headline.
 */
export const RunHeader: React.FC<RunHeaderProps> = ({
  headline,
  cost,
  working,
  onPrimary,
  onSecondary,
  onMenu,
  onStop,
  stopRequestToken = 0,
}) => {
  const { state, tone } = headline;
  const colors = STATUS_VAR[tone];
  const [busyId, setBusyId] = useState<PrimaryId | null>(null);
  const [menuAnchor, setMenuAnchor] = useState<HTMLElement | null>(null);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [stopping, setStopping] = useState(false);

  // Only a change after this mounted asks for the dialog (a remount must not reopen it).
  const seenStopToken = useRef(stopRequestToken);
  useEffect(() => {
    if (stopRequestToken !== seenStopToken.current) {
      seenStopToken.current = stopRequestToken;
      setConfirmOpen(true);
    }
  }, [stopRequestToken]);

  // The busy look lasts from the click until the run changes state.
  useEffect(() => {
    setBusyId(null);
  }, [state]);

  const press = async (id: PrimaryId) => {
    setBusyId(id);
    try {
      // `false` says the action failed (its error is shown next to the header): rest again.
      if ((await onPrimary(id)) === false) setBusyId(null);
    } catch {
      setBusyId(null);
    }
    // A press that changes nothing (Review, Open the app) must not stay busy.
    if (id === 'review' || id === 'open-app' || id === 'add-features') setBusyId(null);
  };

  const confirmStop = async () => {
    setStopping(true);
    try {
      await onStop();
    } finally {
      setStopping(false);
      setConfirmOpen(false);
    }
  };

  const pct = headline.total > 0 ? Math.round((headline.done / headline.total) * 100) : 0;
  const live = state === 'building' || state === 'needs' || state === 'starting';
  const progressWords = `${headline.done} of ${headline.total} tickets done`;
  const primary = headline.primary;
  const primaryBusy = busyId === primary.id || primary.id === 'busy';
  const PrimaryIcon = PRIMARY_ICON[primary.id];
  const needs = state === 'needs';
  const spin = state === 'building' || state === 'starting' || state === 'pausing';
  const StateIcon = spin ? null : STATE_ICON[state as keyof typeof STATE_ICON];
  const capNear = cost?.enabled && cost.capUsd !== null && cost.spentUsd >= cost.capUsd * 0.9;

  return (
    <Box
      data-testid="run-header"
      data-state={state}
      data-phase={state}
      sx={{
        display: 'flex',
        alignItems: 'center',
        gap: 3,
        px: 2,
        py: 1,
        minHeight: 64,
        flexShrink: 0,
        borderBottom: 1,
        borderColor: needs ? colors.border : 'divider',
        bgcolor: needs ? colors.bg : 'background.paper',
        containerType: 'inline-size',
        position: 'relative',
      }}
    >
      {/* Said once for screen readers: only a change of state or of the request count. */}
      <Box
        role="status"
        aria-live="polite"
        sx={{ position: 'absolute', width: 1, height: 1, overflow: 'hidden', clip: 'rect(0 0 0 0)' }}
      >
        {headline.word}. {headline.sub}
      </Box>

      <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.5, flex: 'none', minWidth: 170 }}>
        <Box
          aria-hidden
          sx={{
            width: 36,
            height: 36,
            borderRadius: '50%',
            display: 'grid',
            placeItems: 'center',
            flex: 'none',
            bgcolor: needs ? colors.solid : colors.bg,
            color: needs ? colors.onSolid : colors.fg,
            animation: needs ? `${pulse} 2s ease-in-out infinite` : undefined,
            '@media (prefers-reduced-motion: reduce)': { animation: 'none' },
          }}
        >
          {StateIcon ? (
            <StateIcon fontSize="small" />
          ) : (
            <CircularProgress size={18} thickness={5} color="inherit" />
          )}
        </Box>
        <Box>
          <Typography
            data-testid="run-state-word"
            data-state={state}
            sx={{ fontSize: '16px', fontWeight: 600, lineHeight: 1.2, color: colors.fg, whiteSpace: 'nowrap' }}
          >
            {headline.word}
          </Typography>
          <Typography
            data-testid="run-state-sub"
            sx={{ fontSize: '12px', color: 'text.secondary', whiteSpace: 'nowrap' }}
          >
            {headline.sub}
          </Typography>
        </Box>
      </Box>

      <Box sx={{ flex: '0 1 230px', minWidth: 130 }}>
        <Typography data-testid="run-progress-text" sx={{ fontSize: '12px', color: 'text.secondary' }}>
          <Box component="b" sx={{ color: 'text.primary' }}>
            {headline.done} of {headline.total}
          </Box>{' '}
          tickets done
        </Typography>
        <Box
          data-testid="run-progress"
          role="progressbar"
          aria-valuemin={0}
          aria-valuemax={headline.total}
          aria-valuenow={headline.done}
          aria-label={progressWords}
          sx={{
            mt: 0.5,
            height: 6,
            borderRadius: 999,
            bgcolor: 'action.selected',
            overflow: 'hidden',
            position: 'relative',
          }}
        >
          <Box
            sx={{
              height: '100%',
              width: `${Math.max(pct, headline.done > 0 ? 2 : 0)}%`,
              bgcolor: STATUS_VAR[state === 'finished' ? 'ok' : 'running'].solid,
              borderRadius: 999,
              position: 'relative',
              overflow: 'hidden',
              '&::after': live
                ? {
                    content: '""',
                    position: 'absolute',
                    inset: 0,
                    background:
                      'linear-gradient(90deg, transparent, var(--prism-status-running-bg), transparent)',
                    animation: `${sheen} 1.6s linear infinite`,
                    opacity: 0.6,
                    '@media (prefers-reduced-motion: reduce)': { animation: 'none' },
                  }
                : undefined,
            }}
          />
        </Box>
        {headline.acceptance && (
          <Typography
            data-testid="run-acceptance"
            sx={{ fontSize: '12px', color: 'text.secondary', mt: 0.25 }}
          >
            {headline.acceptance}
          </Typography>
        )}
      </Box>

      <Box
        data-testid="run-now"
        sx={{ flex: '1 1 200px', minWidth: 0, fontSize: '13px', '@container (max-width: 1000px)': { display: 'none' } }}
      >
        <Typography sx={{ fontSize: '12px', fontWeight: 600, color: 'text.secondary' }}>
          {headline.nowLabel}
        </Typography>
        {headline.now.map((line, i) => (
          <Typography
            key={i}
            component="div"
            sx={{
              fontSize: '13px',
              overflow: 'hidden',
              display: '-webkit-box',
              WebkitBoxOrient: 'vertical',
              WebkitLineClamp: headline.now.length > 1 ? 1 : 2,
              color: state === 'lost' ? 'text.secondary' : 'text.primary',
            }}
          >
            {line.map((seg, j) => (
              <Box
                key={j}
                component="span"
                sx={{
                  fontWeight: seg.strong ? 700 : undefined,
                  color: seg.muted ? 'text.secondary' : undefined,
                }}
              >
                {seg.text}
              </Box>
            ))}
          </Typography>
        ))}
      </Box>

      {cost && (
        <Box
          component="button"
          type="button"
          data-testid="run-cost"
          title="Usage and cost details"
          onClick={() => onMenu('usage')}
          sx={{
            flex: 'none',
            textAlign: 'right',
            border: 0,
            bgcolor: 'transparent',
            color: 'text.primary',
            cursor: 'pointer',
            px: 1,
            py: 0.5,
            borderRadius: 1,
            font: 'inherit',
            '&:hover': { bgcolor: 'action.hover' },
            '@container (max-width: 820px)': { display: 'none' },
          }}
        >
          {cost.enabled ? (
            <>
              <Typography component="span" sx={{ display: 'block', fontSize: '12px', color: 'text.secondary' }}>
                Spent so far
              </Typography>
              <Typography
                component="span"
                sx={{
                  display: 'block',
                  fontSize: '14px',
                  fontWeight: 700,
                  fontVariantNumeric: 'tabular-nums',
                  color: capNear ? STATUS_VAR.needsYou.fg : 'text.primary',
                }}
              >
                {formatUsd(cost.spentUsd)}
              </Typography>
              {cost.capUsd !== null && (
                <Typography component="span" sx={{ display: 'block', fontSize: '12px', color: 'text.secondary' }}>
                  cap {formatUsd(cost.capUsd)}
                </Typography>
              )}
            </>
          ) : (
            <>
              <Typography component="span" sx={{ display: 'block', fontSize: '12px', color: 'text.secondary' }}>
                Usage
              </Typography>
              <Typography component="span" sx={{ display: 'block', fontSize: '14px', fontWeight: 700 }}>
                {cost.tokensText ?? 'Details'}
              </Typography>
            </>
          )}
        </Box>
      )}

      <Box sx={{ display: 'flex', alignItems: 'center', gap: 1, flex: 'none', ml: 'auto' }}>
        {headline.secondary && (
          <Button
            size="small"
            data-testid={headline.secondary.id === 'pause' ? 'run-control-pause' : 'run-secondary'}
            data-secondary={headline.secondary.id}
            onClick={() => onSecondary(headline.secondary!.id)}
            sx={{ textTransform: 'none' }}
          >
            {headline.secondary.label}
          </Button>
        )}
        <span
          data-testid="run-primary"
          data-primary={primary.id}
          style={{ display: 'inline-flex' }}
        >
          <span
            style={{ display: 'inline-flex' }}
            data-testid={primary.id === 'start' || primary.id === 'resume' ? 'exec-run-btn' : undefined}
          >
            <span
              style={{ display: 'inline-flex' }}
              data-testid={
                primary.id === 'pause'
                  ? 'exec-pause-btn'
                  : primary.id === 'start' || primary.id === 'resume'
                    ? 'exec-resume-btn'
                    : undefined
              }
            >
              <BusyButton
                variant="contained"
                data-testid={legacyTestId(primary.id)}
                busy={primaryBusy}
                busyLabel={primary.busyLabel ?? primary.label}
                startIcon={PrimaryIcon ? <PrimaryIcon /> : undefined}
                onClick={() => void press(primary.id)}
                sx={{
                  textTransform: 'none',
                  height: 36,
                  px: 2,
                  fontSize: '14px',
                  ...(needs
                    ? {
                        bgcolor: colors.solid,
                        color: colors.onSolid,
                        '&:hover': { bgcolor: colors.solid, filter: 'brightness(0.92)' },
                      }
                    : primary.id === 'pause' || primary.id === 'retry'
                      ? {
                          bgcolor: 'transparent',
                          color: 'text.primary',
                          border: 1,
                          borderColor: 'divider',
                          boxShadow: 'none',
                          '&:hover': { bgcolor: 'action.hover', boxShadow: 'none' },
                        }
                      : {}),
                }}
              >
                {primary.label}
              </BusyButton>
            </span>
          </span>
        </span>
        <IconButton
          size="small"
          aria-label="More build actions"
          aria-haspopup="menu"
          title="More build actions"
          data-testid="run-more"
          onClick={(e) => setMenuAnchor(e.currentTarget)}
        >
          <MoreHorizIcon />
        </IconButton>
        <Menu
          anchorEl={menuAnchor}
          open={Boolean(menuAnchor)}
          onClose={() => setMenuAnchor(null)}
          slotProps={{ list: { 'aria-label': 'More build actions' } }}
        >
          {headline.menu.map((item) => (
            <MenuItem
              key={item.id}
              disabled={item.disabled}
              data-testid={item.id === 'stop' ? 'run-control-stop' : `run-menu-${item.id}`}
              onClick={() => {
                setMenuAnchor(null);
                if (item.id === 'stop') setConfirmOpen(true);
                else if (item.id === 'pause') void onPrimary('pause');
                else onMenu(item.id);
              }}
            >
              <ListItemText primary={item.label} />
            </MenuItem>
          ))}
        </Menu>
      </Box>

      <Dialog open={confirmOpen} onClose={() => !stopping && setConfirmOpen(false)}>
        <DialogTitle>Stop the build now?</DialogTitle>
        <DialogContent data-testid="run-stop-dialog">
          <DialogContentText>
            All agents stop immediately.{' '}
            {working.length > 0
              ? `The steps in progress (${working
                  .map((w) => `${w.ticket_id} ${stepWords(w.state_id)}`)
                  .join(', ')}) are interrupted and redone when you resume`
              : 'Any step in progress is interrupted and redone when you resume'}
            , in the same agent session where possible. Finished work is kept.
          </DialogContentText>
          <DialogContentText sx={{ mt: 1, fontSize: '12px' }}>
            To let them finish first, use Pause instead.
          </DialogContentText>
        </DialogContent>
        <DialogActions>
          <Button
            data-testid="run-stop-cancel"
            disabled={stopping}
            onClick={() => setConfirmOpen(false)}
          >
            Keep building
          </Button>
          <Button
            data-testid="run-stop-confirm"
            color="error"
            variant="contained"
            disabled={stopping}
            onClick={() => void confirmStop()}
          >
            Stop now
          </Button>
        </DialogActions>
      </Dialog>
    </Box>
  );
};
