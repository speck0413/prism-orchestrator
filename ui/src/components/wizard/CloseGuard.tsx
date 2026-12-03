// "Close the new-project setup?": asked once anything has been typed.
import React from 'react';
import { Button, Dialog, DialogActions, DialogContent, DialogTitle, Typography } from '@mui/material';

interface Props {
  open: boolean;
  /** The planning the wizard started keeps its answers too. */
  onKeep: () => void;
  onDiscard: () => void;
  onBack: () => void;
}

export const CloseGuard: React.FC<Props> = ({ open, onKeep, onDiscard, onBack }) => (
  <Dialog
    open={open}
    onClose={(_e, reason) => {
      if (reason === 'backdropClick') return;
      onBack();
    }}
    maxWidth="xs"
    fullWidth
    role="alertdialog"
    aria-labelledby="wizard-guard-title"
    PaperProps={{ 'data-testid': 'wizard-close-guard' } as object}
  >
    <DialogTitle id="wizard-guard-title" sx={{ fontSize: '16px', fontWeight: 600 }}>
      Close the new-project setup?
    </DialogTitle>
    <DialogContent>
      <Typography sx={{ fontSize: '14px' }}>
        Your answers are kept as a draft. Next time, New project offers “Continue where you left off”.
      </Typography>
    </DialogContent>
    <DialogActions sx={{ px: 3, pb: 2 }}>
      <Button size="small" color="error" data-testid="wizard-guard-discard" onClick={onDiscard} sx={{ mr: 'auto' }}>
        Discard the draft
      </Button>
      <Button size="small" variant="outlined" data-testid="wizard-guard-back" onClick={onBack}>
        Go back
      </Button>
      <Button size="small" variant="contained" autoFocus data-testid="wizard-guard-keep" onClick={onKeep}>
        Keep draft and close
      </Button>
    </DialogActions>
  </Dialog>
);
