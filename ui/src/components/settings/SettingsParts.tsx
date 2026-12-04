// Small pieces every Settings section is built from: a card with a title and a plain lead, and a
// closed disclosure for the Advanced section. Colours and sizes come from the theme tokens.
import React, { useState } from 'react';
import { Box, ButtonBase, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import ChevronRightIcon from '@mui/icons-material/ChevronRight';
import ExpandMoreIcon from '@mui/icons-material/ExpandMore';

export const cardSx = (t: Theme) => ({
  p: 2,
  bgcolor: t.prism.surface.paper,
  border: `1px solid ${t.prism.border.hairline}`,
  borderRadius: `${t.prism.radius.card}px`,
  display: 'flex',
  flexDirection: 'column' as const,
  gap: 1.25,
});

interface SettingsCardProps {
  title?: string;
  lead?: React.ReactNode;
  testId?: string;
  /** A grey config key, shown on hover only. */
  keyName?: string;
  children?: React.ReactNode;
}

export const SettingsCard: React.FC<SettingsCardProps> = ({ title, lead, testId, keyName, children }) => (
  <Box data-testid={testId} sx={cardSx}>
    {(title || lead) && (
      <Box>
        {title && (
          <Typography variant="subtitle1" component="h3" title={keyName}>
            {title}
          </Typography>
        )}
        {lead && <Typography sx={{ fontSize: '13px', color: 'text.secondary' }}>{lead}</Typography>}
      </Box>
    )}
    {children}
  </Box>
);

interface DisclosureProps {
  id: string;
  title: string;
  summary: string;
  keyName?: string;
  children: React.ReactNode;
}

/** Advanced: one area per disclosure, closed until opened. */
export const Disclosure: React.FC<DisclosureProps> = ({ id, title, summary, keyName, children }) => {
  const [open, setOpen] = useState(false);
  return (
    <Box data-testid={`settings-disclosure-${id}`} sx={(t: Theme) => ({ ...cardSx(t), gap: 0, p: 0 })}>
      <ButtonBase
        data-testid={`settings-disclosure-toggle-${id}`}
        aria-expanded={open}
        aria-controls={`settings-disclosure-body-${id}`}
        onClick={() => setOpen((v) => !v)}
        sx={{ width: '100%', justifyContent: 'flex-start', textAlign: 'left', gap: 1, px: 2, py: 1.25 }}
      >
        {open ? <ExpandMoreIcon fontSize="small" /> : <ChevronRightIcon fontSize="small" />}
        <Typography component="span" sx={{ fontSize: '14px', fontWeight: 600 }}>
          {title}
        </Typography>
        <Typography component="span" sx={{ fontSize: '13px', color: 'text.secondary', flex: 1 }}>
          · {summary}
        </Typography>
        {keyName && (
          <Typography component="span" sx={{ fontSize: '12px', color: 'text.secondary', fontFamily: 'monospace' }}>
            {keyName}
          </Typography>
        )}
      </ButtonBase>
      {open && (
        <Box id={`settings-disclosure-body-${id}`} sx={{ px: 2, pb: 2, display: 'flex', flexDirection: 'column', gap: 1.5 }}>
          {children}
        </Box>
      )}
    </Box>
  );
};
