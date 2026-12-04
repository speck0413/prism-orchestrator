import React, { useId, useState } from 'react';
import { Box, Button, Collapse, IconButton, Typography } from '@mui/material';
import ErrorOutlineIcon from '@mui/icons-material/ErrorOutline';
import CloseIcon from '@mui/icons-material/Close';
import { STATUS_VAR } from '../../theme/tokens';
import { errorWords, type ErrorWords } from '../../utils/errorWords';

export interface InlineErrorAction {
  label: string;
  onClick: () => void;
  testId?: string;
}

export interface InlineErrorProps {
  /** What failed: either already put into words, or the raw error with `doing` to finish the fallback sentence. */
  words?: ErrorWords;
  error?: unknown;
  /** Finishes "Something went wrong while ..." for errors the mapper does not know. */
  doing?: string;
  /** Buttons for the suggested action, for example "Try again". The suggestion text is shown too. */
  actions?: InlineErrorAction[];
  onDismiss?: () => void;
  testId: string;
  sx?: object;
}

/** A closed "Details" holding raw backend text: the toggle and the text, `${testId}-details-toggle` and `${testId}-details`. */
export const DetailsDisclosure: React.FC<{ testId: string; details: string }> = ({ testId, details }) => {
  const [open, setOpen] = useState(false);
  const detailsId = useId();
  return (
    <Box sx={{ mt: 0.5 }}>
      <Button
        size="small"
        data-testid={`${testId}-details-toggle`}
        aria-expanded={open}
        aria-controls={detailsId}
        onClick={() => setOpen((v) => !v)}
        sx={{ px: 0.5 }}
      >
        {open ? 'Hide details' : 'Details'}
      </Button>
      <Collapse in={open} unmountOnExit>
        <Box
          component="pre"
          id={detailsId}
          data-testid={`${testId}-details`}
          sx={{
            m: 0,
            mt: 0.5,
            p: 1,
            fontSize: '12px',
            fontFamily: 'monospace',
            whiteSpace: 'pre-wrap',
            wordBreak: 'break-word',
            borderRadius: 0.5,
            border: 1,
            borderColor: 'divider',
            bgcolor: 'background.paper',
            color: 'text.primary',
            textAlign: 'left',
          }}
        >
          {details}
        </Box>
      </Collapse>
    </Box>
  );
};

/**
 * The one error pattern (design spec C9): the error colours, an alert icon, one plain sentence,
 * one suggested action and a closed "Details" holding the raw text. It is placed next to the
 * control whose action failed, and announces itself to screen readers.
 */
export const InlineError: React.FC<InlineErrorProps> = ({
  words,
  error,
  doing = 'doing that',
  actions,
  onDismiss,
  testId,
  sx,
}) => {
  const w = words ?? errorWords(error, doing);
  return (
    <Box
      role="alert"
      data-testid={testId}
      data-error-kind={w.kind}
      sx={{
        display: 'flex',
        gap: 1.25,
        alignItems: 'flex-start',
        p: 1.5,
        borderRadius: 1,
        border: 1,
        borderColor: STATUS_VAR.error.border,
        bgcolor: STATUS_VAR.error.bg,
        color: 'text.primary',
        ...sx,
      }}
    >
      <ErrorOutlineIcon fontSize="small" aria-hidden sx={{ color: STATUS_VAR.error.fg, mt: '2px' }} />
      <Box sx={{ flex: 1, minWidth: 0 }}>
        <Typography data-testid={`${testId}-sentence`} sx={{ fontSize: '14px', fontWeight: 600 }}>
          {w.sentence}
        </Typography>
        <Typography data-testid={`${testId}-suggestion`} sx={{ fontSize: '13px', color: 'text.secondary', mt: 0.25 }}>
          {w.suggestion}
        </Typography>
        <Box sx={{ display: 'flex', gap: 1, alignItems: 'center', flexWrap: 'wrap', mt: 0.75 }}>
          {actions?.map((a) => (
            <Button
              key={a.label}
              size="small"
              variant="outlined"
              data-testid={a.testId ?? `${testId}-action`}
              onClick={a.onClick}
            >
              {a.label}
            </Button>
          ))}
        </Box>
        {w.details && <DetailsDisclosure key={w.details} testId={testId} details={w.details} />}
      </Box>
      {onDismiss && (
        <IconButton size="small" aria-label="Dismiss this message" data-testid={`${testId}-dismiss`} onClick={onDismiss}>
          <CloseIcon fontSize="small" />
        </IconButton>
      )}
    </Box>
  );
};
