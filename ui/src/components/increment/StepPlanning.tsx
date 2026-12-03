// Step 2 of "Add features": the progress panel while the new work is planned, Cancel, and what is
// shown when planning stops part-way.
import React from 'react';
import { Box, Button, Typography } from '@mui/material';
import ErrorOutlineIcon from '@mui/icons-material/ErrorOutline';
import { STATUS_VAR } from '../../theme/tokens';
import { PlanProgress } from '../wizard/PlanProgress';
import type { PlanStageView } from './logic';

interface StepPlanningProps {
  project: string;
  building: boolean;
  stages: PlanStageView[];
  bar: { done: number; total: number | null };
  elapsed: string;
  done: boolean;
  failure: string | null;
  onCancel: () => void;
  onStartOver: () => void;
  onContinue: () => void;
}

export const StepPlanning: React.FC<StepPlanningProps> = (p) => {
  if (p.failure !== null) {
    return (
      <Box
        data-testid="add-plan-failed"
        sx={{ display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 1.5, textAlign: 'center', py: 3, maxWidth: 520, mx: 'auto' }}
      >
        <Box sx={{ width: 48, height: 48, borderRadius: '50%', display: 'grid', placeItems: 'center', bgcolor: STATUS_VAR.error.bg, color: STATUS_VAR.error.fg }}>
          <ErrorOutlineIcon />
        </Box>
        <Typography component="h3" sx={{ fontSize: '16px', fontWeight: 600, m: 0 }}>
          Planning stopped part-way
        </Typography>
        <Typography sx={{ fontSize: '14px', color: 'text.secondary' }}>
          Planning the new work did not finish, so nothing was kept. Nothing in {p.project} was changed.
        </Typography>
        <Box sx={{ display: 'flex', gap: 1 }}>
          <Button data-testid="add-start-over" onClick={p.onStartOver} sx={{ textTransform: 'none' }}>
            Start over
          </Button>
          <Button variant="contained" data-testid="add-continue" onClick={p.onContinue} sx={{ textTransform: 'none' }}>
            Continue from where it stopped
          </Button>
        </Box>
        <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>
          There is no saved part to pick up yet, so this plans the new work again from the start.
        </Typography>
        <Box component="details" sx={{ alignSelf: 'stretch', textAlign: 'left' }}>
          <summary style={{ cursor: 'pointer', fontSize: 13 }}>Details</summary>
          <Box component="code" data-testid="add-plan-failed-details" sx={{ display: 'block', mt: 1, p: 1, fontSize: '12px', bgcolor: 'action.hover', borderRadius: 1, whiteSpace: 'pre-wrap', wordBreak: 'break-word' }}>
            {p.failure}
          </Box>
        </Box>
      </Box>
    );
  }
  return (
    <Box sx={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
      <Box>
        <Typography component="h3" data-testid="add-planning-heading" sx={{ fontSize: '16px', fontWeight: 600, m: 0 }}>
          {p.done ? 'The plan for the new work is ready' : 'Planning the new work…'}
        </Typography>
        <Typography sx={{ fontSize: '14px', color: 'text.secondary' }}>
          {p.done
            ? 'Have a look before anything is added.'
            : `This usually takes 1 to 3 minutes. Nothing in the project changes until you have reviewed it.${p.building ? ' The build carries on meanwhile.' : ''}`}
        </Typography>
      </Box>
      <PlanProgress stages={p.stages} bar={p.bar} elapsed={p.elapsed} complete={p.done} />
      {!p.done && (
        <Box>
          <Button data-testid="add-cancel-planning" onClick={p.onCancel} sx={{ textTransform: 'none' }}>
            Cancel planning
          </Button>
        </Box>
      )}
    </Box>
  );
};
