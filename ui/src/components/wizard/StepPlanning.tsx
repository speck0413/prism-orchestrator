// The new-project wizard's Planning step: the progress panel while the plan is written, Cancel, and
// what is shown when planning stops part-way.
import React from 'react';
import { Box, Button, Typography } from '@mui/material';
import ErrorOutlineIcon from '@mui/icons-material/ErrorOutline';
import { STATUS_VAR } from '../../theme/tokens';
import { PlanProgress, type ProgressStage } from './PlanProgress';
import type { FailureView } from './planModel';

interface StepPlanningProps {
  stages: ProgressStage[];
  bar: { done: number; total: number | null };
  elapsed: string;
  done: boolean;
  failure: { view: FailureView; details: string } | null;
  /** Something is kept from the attempt that stopped, so Continue picks it up. */
  canResume: boolean;
  onCancel: () => void;
  onStartOver: () => void;
  onContinue: () => void;
}

export const StepPlanning: React.FC<StepPlanningProps> = (p) => {
  if (p.failure) {
    return (
      <Box
        data-testid="wizard-plan-failed"
        data-kind={p.failure.view.kind}
        sx={{ display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 1.5, textAlign: 'center', py: 3, maxWidth: 560, mx: 'auto' }}
      >
        <Box sx={{ width: 48, height: 48, borderRadius: '50%', display: 'grid', placeItems: 'center', bgcolor: STATUS_VAR.error.bg, color: STATUS_VAR.error.fg }}>
          <ErrorOutlineIcon />
        </Box>
        <Typography component="h3" sx={{ fontSize: '16px', fontWeight: 600, m: 0 }}>
          Planning stopped part-way
        </Typography>
        <Typography data-testid="wizard-plan-failed-sentence" sx={{ fontSize: '14px', color: 'text.secondary' }}>
          {p.failure.view.sentence}
        </Typography>
        <Box sx={{ display: 'flex', gap: 1 }}>
          <Button data-testid="wizard-plan-start-over" onClick={p.onStartOver} sx={{ textTransform: 'none' }}>
            Start over
          </Button>
          <Button variant="contained" data-testid="wizard-plan-continue" onClick={p.onContinue} sx={{ textTransform: 'none' }}>
            {p.canResume ? 'Continue from where it stopped' : 'Try again'}
          </Button>
        </Box>
        <Box component="details" sx={{ alignSelf: 'stretch', textAlign: 'left' }}>
          <summary style={{ cursor: 'pointer', fontSize: 13 }}>Details</summary>
          <Box
            component="code"
            data-testid="wizard-plan-failed-details"
            sx={{ display: 'block', mt: 1, p: 1, fontSize: '12px', bgcolor: 'action.hover', borderRadius: 1, whiteSpace: 'pre-wrap', wordBreak: 'break-word' }}
          >
            {p.failure.details}
          </Box>
        </Box>
      </Box>
    );
  }
  return (
    <Box sx={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
      <Box>
        <Typography component="h3" data-testid="wizard-planning-heading" sx={{ fontSize: '16px', fontWeight: 600, m: 0 }}>
          {p.done ? 'The plan is ready' : 'Writing the plan…'}
        </Typography>
        <Typography data-testid="wizard-planning-note" sx={{ fontSize: '14px', color: 'text.secondary' }}>
          {p.done
            ? 'Have a look before anything is built.'
            : 'This usually takes 3 to 6 minutes. You can leave this open and do something else.'}
        </Typography>
      </Box>
      <PlanProgress stages={p.stages} bar={p.bar} elapsed={p.elapsed} complete={p.done} />
      {!p.done && (
        <Box>
          <Button data-testid="wizard-cancel-planning" onClick={p.onCancel} sx={{ textTransform: 'none' }}>
            Cancel planning
          </Button>
        </Box>
      )}
    </Box>
  );
};
