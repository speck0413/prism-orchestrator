// The new-project wizard's frame: the title, "Step n of N", a stepper whose finished steps can be
// clicked, the body, and a footer whose one primary button is always the next action. A click on
// the backdrop does nothing; Escape and Cancel ask first (the caller decides what asking means).
import React from 'react';
import { Box, Button, Dialog, IconButton, Typography } from '@mui/material';
import CloseIcon from '@mui/icons-material/Close';
import CheckIcon from '@mui/icons-material/Check';
import type { FacetTokens } from '../../theme/facetTheme';
import { STEP_NAMES, type StepKey } from './wizardModel';

interface Props {
  open: boolean;
  tokens: FacetTokens;
  steps: StepKey[];
  step: number;
  /** Finished steps cannot be clicked (a copy from GitHub is under way, say). */
  stepperLocked?: boolean;
  onGoTo: (index: number) => void;
  onRequestClose: () => void;
  children: React.ReactNode;
  /** Right side of the footer: Back, then the primary button. */
  footer: React.ReactNode;
}

export const WizardFrame: React.FC<Props> = ({ open, tokens, steps, step, stepperLocked, onGoTo, onRequestClose, children, footer }) => (
  <Dialog
    open={open}
    onClose={(_event, reason) => {
      if (reason === 'backdropClick') return;
      onRequestClose();
    }}
    maxWidth={false}
    aria-labelledby="wizard-title"
    PaperProps={{
      'data-testid': 'setup-wizard-modal',
      sx: {
        width: 'min(860px, calc(100vw - 48px))',
        height: 'min(880px, calc(100vh - 32px))',
        maxHeight: 'calc(100vh - 32px)',
        m: 0,
        '@media (max-width: 899.95px)': { width: '100vw', height: '100vh', maxHeight: '100vh', maxWidth: '100vw', borderRadius: 0 },
        '& .MuiInputBase-root': { fontSize: '14px' },
        '& .MuiInputLabel-root': { fontSize: '14px' },
        '& .MuiFormHelperText-root': { fontSize: '12px' },
      },
    } as object}
  >
    <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.5, px: 3, pt: 2, pb: 1 }}>
      <Typography id="wizard-title" component="h2" data-testid="wizard-title" sx={{ fontSize: '18px', fontWeight: 600 }}>
        New project
      </Typography>
      <Typography data-testid="wizard-step-count" sx={{ fontSize: '12px', color: tokens.textMuted, flex: 1 }}>
        Step {step + 1} of {steps.length}
      </Typography>
      <IconButton size="small" aria-label="Close" data-testid="wizard-close" onClick={onRequestClose}>
        <CloseIcon fontSize="small" />
      </IconButton>
    </Box>

    <Box
      component="ol"
      data-testid="setup-wizard-stepper"
      aria-label="Steps"
      sx={{ display: 'flex', gap: 0.5, listStyle: 'none', m: 0, px: 3, pb: 1.5, borderBottom: `1px solid ${tokens.border}`, overflowX: 'auto' }}
    >
      {steps.map((key, i) => {
        const done = i < step;
        const current = i === step;
        return (
          <Box component="li" key={key} sx={{ flex: '1 1 0', minWidth: 0 }}>
            <Box
              component="button"
              type="button"
              data-testid={`wizard-stepper-${key}`}
              data-state={done ? 'done' : current ? 'current' : 'todo'}
              aria-current={current ? 'step' : undefined}
              disabled={!done || stepperLocked}
              onClick={() => onGoTo(i)}
              sx={{
                width: '100%',
                display: 'flex',
                alignItems: 'center',
                gap: 0.5,
                border: 'none',
                borderBottom: `3px solid ${current ? tokens.accent : done ? tokens.focusRing : tokens.border}`,
                bgcolor: 'transparent',
                color: current ? tokens.textPrimary : done ? tokens.focusRing : tokens.textMuted,
                fontWeight: current ? 600 : 400,
                fontSize: '12px',
                fontFamily: 'inherit',
                py: 0.75,
                px: 0.5,
                textAlign: 'left',
                cursor: done && !stepperLocked ? 'pointer' : 'default',
                '&:focus-visible': { outline: `2px solid ${tokens.focusRing}`, outlineOffset: 1 },
              }}
            >
              {done && <CheckIcon sx={{ fontSize: 14 }} />}
              <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{STEP_NAMES[key]}</span>
            </Box>
          </Box>
        );
      })}
    </Box>

    <Box
      data-testid="wizard-body"
      sx={{ flex: 1, minHeight: 0, overflowY: 'auto', px: 3, py: 2.5, display: 'flex', flexDirection: 'column', gap: 2 }}
    >
      {children}
    </Box>

    <Box sx={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 1, px: 3, py: 1.5, borderTop: `1px solid ${tokens.border}` }}>
      <Button size="small" data-testid="wizard-cancel-btn" onClick={onRequestClose}>
        Cancel
      </Button>
      <Box sx={{ display: 'flex', gap: 1, alignItems: 'center', flexWrap: 'wrap', justifyContent: 'flex-end' }}>{footer}</Box>
    </Box>
  </Dialog>
);
