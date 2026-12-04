import React from 'react';
import { Box, Typography } from '@mui/material';
import { BusyButton } from '../BusyButton';

export interface StateAction {
  label: string;
  onClick: () => void;
  testId?: string;
  /** The action is under way: the button shows a spinner and `busyLabel`. */
  busy?: boolean;
  busyLabel?: string;
}

export interface EmptyStateProps {
  /** One icon, drawn inside the round 56 px badge. */
  icon: React.ReactNode;
  title: string;
  /** One line of secondary text. */
  sentence?: React.ReactNode;
  primary?: StateAction;
  secondary?: StateAction;
  /** Extra content under the actions, for example a closed Details. */
  children?: React.ReactNode;
  /** `area` fills and centres in its view; `compact` sits inside a panel or a list. */
  size?: 'area' | 'compact';
  testId: string;
  /** Colours the badge icon: the default is the muted text colour. */
  iconColor?: string;
}

/**
 * The shared "nothing here" layout (design spec C9): one icon, one plain sentence, one suggested
 * action, and optionally a second. Every list or view that can be empty uses it.
 */
export const EmptyState: React.FC<EmptyStateProps> = ({
  icon,
  title,
  sentence,
  primary,
  secondary,
  children,
  size = 'area',
  testId,
  iconColor,
}) => (
  <Box
    data-testid={testId}
    sx={{
      flex: size === 'area' ? 1 : undefined,
      display: 'flex',
      flexDirection: 'column',
      alignItems: 'center',
      justifyContent: size === 'area' ? 'center' : 'flex-start',
      gap: 1.25,
      p: size === 'area' ? 4 : 2,
      textAlign: 'center',
      mx: 'auto',
      maxWidth: size === 'area' ? 480 : 320,
    }}
  >
    <Box
      aria-hidden
      sx={{
        width: size === 'area' ? 56 : 40,
        height: size === 'area' ? 56 : 40,
        borderRadius: '50%',
        bgcolor: 'action.hover',
        color: iconColor ?? 'text.secondary',
        display: 'grid',
        placeItems: 'center',
      }}
    >
      {icon}
    </Box>
    <Typography
      component="h3"
      data-testid={`${testId}-title`}
      sx={{ fontSize: size === 'area' ? '18px' : '14px', fontWeight: 600 }}
    >
      {title}
    </Typography>
    {sentence && (
      <Typography data-testid={`${testId}-sentence`} sx={{ fontSize: '13px', color: 'text.secondary' }}>
        {sentence}
      </Typography>
    )}
    {(primary || secondary) && (
      <Box sx={{ display: 'flex', gap: 1.5, flexWrap: 'wrap', justifyContent: 'center', mt: 0.5 }}>
        {primary && (
          <BusyButton variant="contained" size="small" busy={primary.busy} busyLabel={primary.busyLabel} data-testid={primary.testId ?? `${testId}-primary`} onClick={primary.onClick}>
            {primary.label}
          </BusyButton>
        )}
        {secondary && (
          <BusyButton variant="outlined" size="small" busy={secondary.busy} busyLabel={secondary.busyLabel} data-testid={secondary.testId ?? `${testId}-secondary`} onClick={secondary.onClick}>
            {secondary.label}
          </BusyButton>
        )}
      </Box>
    )}
    {children}
  </Box>
);
