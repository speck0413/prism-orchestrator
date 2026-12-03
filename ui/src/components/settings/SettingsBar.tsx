// The floating "You have unsaved changes" bar: bottom centre of the Settings page while the draft
// differs from what is saved. The ribbon's Save and Discard do the same two things.
import React from 'react';
import { Box, Button, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import { BusyButton } from '../BusyButton';

interface SettingsBarProps {
  saving: boolean;
  error: string | null;
  onDiscard: () => void;
  onSave: () => void;
}

export const SettingsBar: React.FC<SettingsBarProps> = ({ saving, error, onDiscard, onSave }) => (
  <Box
    role="region"
    aria-label="Unsaved changes"
    data-testid="settings-unsaved-bar"
    sx={(t: Theme) => ({
      position: 'absolute',
      left: '50%',
      transform: 'translateX(-50%)',
      bottom: 24,
      zIndex: 20,
      maxWidth: 'calc(100% - 32px)',
      display: 'flex',
      alignItems: 'center',
      flexWrap: 'wrap',
      justifyContent: 'center',
      gap: 1.5,
      py: 1.25,
      pl: 2,
      pr: 1.5,
      bgcolor: t.prism.surface.raised,
      border: `1px solid ${error ? t.prism.status.error.border : t.prism.border.strong}`,
      borderRadius: `${t.prism.radius.panel}px`,
      boxShadow: t.shadows[4],
    })}
  >
    <Box sx={{ display: 'flex', flexDirection: 'column' }}>
      <Typography sx={{ fontSize: '13px' }}>You have unsaved changes</Typography>
      {error && (
        <Typography
          data-testid="settings-bar-error"
          role="alert"
          sx={(t: Theme) => ({ fontSize: '12px', color: t.prism.status.error.fg })}
        >
          {error}
        </Typography>
      )}
    </Box>
    <Button size="small" variant="text" data-testid="settings-discard-btn" disabled={saving} onClick={onDiscard}>
      Discard
    </Button>
    <BusyButton
      size="small"
      variant="contained"
      data-testid="settings-save-all-btn"
      busy={saving}
      busyLabel="Saving…"
      onClick={onSave}
    >
      Save
    </BusyButton>
  </Box>
);
