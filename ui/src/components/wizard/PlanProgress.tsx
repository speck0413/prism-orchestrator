// The planning progress panel: a bar, a clock and a list of stages, each with a line that says what
// it is doing and, once done, what it found. The stages and their words come in as props, so the
// new-project wizard and "Add features" show the same panel.
import React from 'react';
import { Box, CircularProgress, LinearProgress, Typography } from '@mui/material';
import CheckIcon from '@mui/icons-material/Check';
import { STATUS_VAR } from '../../theme/tokens';

export interface ProgressStage {
  id: string;
  title: string;
  detail: string;
  state: 'pending' | 'running' | 'done';
  /** A short second line, such as "Trying that area once more". */
  caption?: string | null;
}

interface PlanProgressProps {
  stages: ProgressStage[];
  /** Units done and total; a null total shows an unfilled moving bar. */
  bar: { done: number; total: number | null };
  elapsed: string;
  complete?: boolean;
}

export const PlanProgress: React.FC<PlanProgressProps> = ({ stages, bar, elapsed, complete = false }) => {
  const determinate = bar.total !== null;
  const value = determinate ? Math.round((bar.done / Math.max(1, bar.total ?? 1)) * 100) : undefined;
  return (
    <Box
      data-testid="plan-progress"
      sx={{ border: 1, borderColor: 'divider', borderRadius: 1, p: 2, display: 'flex', flexDirection: 'column', gap: 1.5 }}
    >
      <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.5 }}>
        <Box sx={{ flex: 1 }}>
          <LinearProgress
            data-testid="plan-progress-bar"
            variant={determinate ? 'determinate' : 'indeterminate'}
            value={value}
            aria-label="Planning progress"
            aria-valuemin={0}
            aria-valuemax={bar.total ?? 0}
            aria-valuenow={bar.done}
            sx={{
              height: 8,
              borderRadius: 999,
              bgcolor: 'action.selected',
              '& .MuiLinearProgress-bar': { bgcolor: STATUS_VAR[complete ? 'ok' : 'running'].solid },
            }}
          />
        </Box>
        <Typography data-testid="plan-progress-elapsed" aria-label="Time so far" sx={{ fontSize: '13px', fontVariantNumeric: 'tabular-nums' }}>
          {elapsed}
        </Typography>
      </Box>
      <Box component="ol" sx={{ listStyle: 'none', m: 0, p: 0, display: 'flex', flexDirection: 'column', gap: 1 }}>
        {stages.map((s, i) => (
          <Box
            component="li"
            key={s.id}
            data-testid={`plan-stage-${s.id}`}
            data-state={s.state}
            sx={{ display: 'flex', gap: 1.5, alignItems: 'flex-start', opacity: s.state === 'pending' ? 0.7 : 1 }}
          >
            <Box
              aria-hidden
              sx={{
                width: 24,
                height: 24,
                borderRadius: '50%',
                flex: 'none',
                display: 'grid',
                placeItems: 'center',
                fontSize: '12px',
                bgcolor: s.state === 'done' ? STATUS_VAR.ok.bg : s.state === 'running' ? STATUS_VAR.running.bg : 'action.selected',
                color: s.state === 'done' ? STATUS_VAR.ok.fg : s.state === 'running' ? STATUS_VAR.running.fg : 'text.secondary',
              }}
            >
              {s.state === 'done' ? (
                <CheckIcon sx={{ fontSize: 16 }} />
              ) : s.state === 'running' ? (
                <CircularProgress size={14} thickness={5} color="inherit" />
              ) : (
                i + 1
              )}
            </Box>
            <Box sx={{ minWidth: 0 }}>
              <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>
                {s.title}
                <Box component="span" sx={{ position: 'absolute', width: 1, height: 1, overflow: 'hidden', clip: 'rect(0 0 0 0)' }}>
                  {s.state === 'done' ? ' (done)' : s.state === 'running' ? ' (in progress)' : ' (waiting)'}
                </Box>
              </Typography>
              <Typography sx={{ fontSize: '12px', color: 'text.secondary' }} data-testid={`plan-stage-${s.id}-detail`}>
                {s.detail}
              </Typography>
              {s.caption && (
                <Typography sx={{ fontSize: '12px', color: STATUS_VAR.waiting.fg }} data-testid={`plan-stage-${s.id}-caption`}>
                  {s.caption}
                </Typography>
              )}
            </Box>
          </Box>
        ))}
      </Box>
    </Box>
  );
};
