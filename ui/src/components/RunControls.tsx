import React, { useEffect, useRef, useState } from 'react';
import {
  Box,
  Button,
  Dialog,
  DialogActions,
  DialogContent,
  DialogContentText,
  DialogTitle,
  Typography,
} from '@mui/material';
import { BusyButton } from './BusyButton';
import type { FacetTokens } from '../theme/facetTheme';
import { acceptanceLine, runStatusLine, type RunControlStatus } from '../types/prism';

interface RunControlsProps {
  tokens: FacetTokens;
  status: RunControlStatus | null;
  onPause: () => Promise<void> | void;
  onStop: () => Promise<void> | void;
  onResume: () => Promise<void> | void;
  /** Changes when the command palette asks to stop the run: the confirmation dialog opens. */
  stopRequestToken?: number;
}

const BUTTON_SX = { height: 24, fontSize: '12px', textTransform: 'none', px: 1.5 } as const;

/**
 * Run controls and one status line, shown for every run in the workspace (started here or with
 * `prism run`). Pause waits for the agent steps in flight; Stop now ends them at once and they
 * are redone on resume.
 *
 * The old command-bar test IDs (`exec-run-btn`, `exec-pause-btn`, `exec-resume-btn`) stay on the
 * wrappers of the matching buttons.
 */
export const RunControls: React.FC<RunControlsProps> = ({
  tokens,
  status,
  onPause,
  onStop,
  onResume,
  stopRequestToken = 0,
}) => {
  const [confirmOpen, setConfirmOpen] = useState(false);
  // Only a change after this mounted asks for the dialog (a remount must not reopen it).
  const seenStopToken = useRef(stopRequestToken);
  useEffect(() => {
    if (stopRequestToken !== seenStopToken.current) {
      seenStopToken.current = stopRequestToken;
      setConfirmOpen(true);
    }
  }, [stopRequestToken]);
  const [stopping, setStopping] = useState(false);
  const [pausing, setPausing] = useState(false);
  const [starting, setStarting] = useState(false);
  const phase = status?.phase ?? 'not_started';
  const active = phase === 'running' || phase === 'pausing';
  const canPause = phase === 'running';
  const canResume = !active && phase !== 'completed';
  const label = phase === 'not_started' ? 'Start' : 'Resume';
  const working = status?.working ?? [];

  const pause = async () => {
    setPausing(true);
    try {
      await onPause();
    } finally {
      setPausing(false);
    }
  };
  const resume = async () => {
    setStarting(true);
    try {
      await onResume();
    } finally {
      setStarting(false);
    }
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

  const wrap = 'inline-flex' as const;
  return (
    <Box
      data-testid="run-controls"
      sx={{
        px: 2,
        py: 0.5,
        display: 'flex',
        alignItems: 'center',
        gap: 1.5,
        flexWrap: 'wrap',
        borderBottom: `1px solid ${tokens.border}`,
        bgcolor: tokens.panelBg,
        flexShrink: 0,
      }}
    >
      <Typography
        data-testid="run-control-status"
        data-phase={phase}
        sx={{ fontSize: '12px', fontWeight: 700, color: tokens.textPrimary }}
      >
        {runStatusLine(status)}
      </Typography>
      {status?.acceptance && (
        <Typography
          data-testid="run-acceptance"
          data-phase={status.acceptance.phase}
          sx={{ fontSize: '12px', color: tokens.textMuted }}
        >
          {acceptanceLine(status.acceptance)}
        </Typography>
      )}
      <span style={{ display: wrap }} data-testid="exec-pause-btn">
        <BusyButton
          size="small"
          variant="outlined"
          data-testid="run-control-pause"
          busy={pausing || phase === 'pausing'}
          busyLabel="Pausing…"
          disabled={!canPause}
          onClick={() => void pause()}
          title="Pause after the agent steps in progress finish"
          sx={BUTTON_SX}
        >
          Pause (after current steps)
        </BusyButton>
      </span>
      <BusyButton
        size="small"
        variant="outlined"
        color="error"
        data-testid="run-control-stop"
        busy={stopping}
        busyLabel="Stopping…"
        disabled={!active}
        onClick={() => setConfirmOpen(true)}
        title="Stop all agents immediately"
        sx={BUTTON_SX}
      >
        Stop now
      </BusyButton>
      <span style={{ display: wrap }} data-testid="exec-run-btn">
        <span style={{ display: wrap }} data-testid="exec-resume-btn">
          <BusyButton
            size="small"
            variant="contained"
            data-testid="run-control-resume"
            busy={starting}
            busyLabel={label === 'Start' ? 'Starting…' : 'Resuming…'}
            disabled={!canResume}
            onClick={() => void resume()}
            title="Start the run again; stopped steps are redone"
            sx={BUTTON_SX}
          >
            {label}
          </BusyButton>
        </span>
      </span>
      {status && (status.awaiting_human.length > 0 || status.awaiting_approval.length > 0) && (
        <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
          Waiting on you: {[...status.awaiting_human, ...status.awaiting_approval].join(', ')}
        </Typography>
      )}
      {status && (status.waiting_for_base ?? []).length > 0 && (
        <Typography data-testid="run-waiting-for-base" sx={{ fontSize: '12px', color: tokens.textMuted }}>
          Waiting for the integration branch to be fixed: {(status.waiting_for_base ?? []).join(', ')}
        </Typography>
      )}
      {status && status.waiting_for_usage.length > 0 && (
        <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
          Waiting for usage: {status.waiting_for_usage.join(', ')}
        </Typography>
      )}

      <Dialog open={confirmOpen} onClose={() => !stopping && setConfirmOpen(false)}>
        <DialogTitle>Stop the run now?</DialogTitle>
        <DialogContent data-testid="run-stop-dialog">
          <DialogContentText>
            All agents are stopped immediately.{' '}
            {working.length > 0
              ? `The steps in progress (${working
                  .map((w) => `${w.ticket_id}: ${w.state_id}`)
                  .join(', ')}) are interrupted and redone when you resume`
              : 'Any step in progress is interrupted and redone when you resume'}
            , in the same agent session where possible. Finished work is kept.
          </DialogContentText>
        </DialogContent>
        <DialogActions>
          <Button
            data-testid="run-stop-cancel"
            disabled={stopping}
            onClick={() => setConfirmOpen(false)}
          >
            Keep running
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
