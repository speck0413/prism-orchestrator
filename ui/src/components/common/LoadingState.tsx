import React from 'react';
import { Box, CircularProgress, Skeleton, Typography } from '@mui/material';

export interface LoadingStateProps {
  /** What is being waited for, as a sentence ending in an ellipsis: "Opening your project…". */
  text: string;
  /** `spinner` centres a spinner and the text; `skeleton` draws grey outlines of the content that is coming. */
  variant?: 'spinner' | 'skeleton';
  /** Skeleton only: how many outlines. */
  rows?: number;
  size?: 'area' | 'compact';
  testId: string;
}

/**
 * The shared loading layout: a spinner with words, or grey outlines of what is coming. It is a
 * polite live region, so the words are announced once.
 */
export const LoadingState: React.FC<LoadingStateProps> = ({ text, variant = 'spinner', rows = 2, size = 'area', testId }) => (
  <Box
    data-testid={testId}
    role="status"
    aria-live="polite"
    sx={{
      flex: size === 'area' ? 1 : undefined,
      display: 'flex',
      flexDirection: 'column',
      alignItems: variant === 'skeleton' ? 'stretch' : 'center',
      justifyContent: variant === 'skeleton' ? 'flex-start' : 'center',
      gap: 1.5,
      p: size === 'area' ? 3 : 1.5,
      color: 'text.secondary',
    }}
  >
    {variant === 'spinner' ? (
      <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.5 }}>
        <CircularProgress size={20} thickness={4} color="inherit" aria-hidden />
        <Typography sx={{ fontSize: '13px', color: 'inherit' }}>{text}</Typography>
      </Box>
    ) : (
      <>
        <Typography sx={{ fontSize: '13px', color: 'inherit' }}>{text}</Typography>
        {Array.from({ length: rows }, (_, i) => (
          <Skeleton key={i} variant="rounded" height={56} animation="wave" data-testid={`${testId}-row`} />
        ))}
      </>
    )}
  </Box>
);
