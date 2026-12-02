import React from 'react';
import { Button, CircularProgress } from '@mui/material';
import type { ButtonProps } from '@mui/material';

export interface BusyButtonProps extends Omit<ButtonProps, 'children'> {
  /** The action is under way: show a spinner, disable the button and show `busyLabel`. */
  busy?: boolean;
  /** The label while busy, for example "Creating…". Defaults to the normal label. */
  busyLabel?: React.ReactNode;
  children: React.ReactNode;
}

/**
 * The one busy-button pattern: a spinner inside the button, the button disabled, and the label
 * changed to say what is happening. The spinner takes the button's text colour, so it follows
 * the theme in both modes.
 */
export const BusyButton: React.FC<BusyButtonProps> = ({
  busy = false,
  busyLabel,
  disabled,
  startIcon,
  children,
  ...rest
}) => (
  <Button
    {...rest}
    disabled={disabled || busy}
    aria-busy={busy || undefined}
    data-busy={busy ? 'true' : undefined}
    startIcon={
      busy ? (
        <CircularProgress
          size={14}
          thickness={5}
          color="inherit"
          aria-hidden
          data-testid="busy-spinner"
        />
      ) : (
        startIcon
      )
    }
  >
    {busy && busyLabel !== undefined ? busyLabel : children}
  </Button>
);
