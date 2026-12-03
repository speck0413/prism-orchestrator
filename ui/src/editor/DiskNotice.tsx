import React from 'react';
import { Box, Button, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';

interface DiskNoticeProps {
  testIdPrefix: string;
  onReload: () => void;
  onKeep: () => void;
}

/** "This file changed on disk": shown under an editor header when the file changed while it had unsaved edits. */
export const DiskNotice: React.FC<DiskNoticeProps> = ({ testIdPrefix, onReload, onKeep }) => (
  <Box
    role="status"
    data-testid={`${testIdPrefix}-notice`}
    sx={(t: Theme) => ({
      flex: 'none',
      display: 'flex',
      alignItems: 'center',
      gap: 2,
      px: 4,
      py: 1,
      backgroundColor: t.prism.status.needsYou.bg,
      borderBottom: `1px solid ${t.prism.status.needsYou.border}`,
      color: t.prism.status.needsYou.fg,
    })}
  >
    <Typography sx={{ fontSize: '13px', flex: 1 }}>
      This file changed on disk while you were editing it. Reload takes the new text and drops your changes. Keep
      mine keeps your text, and saving will replace the new version.
    </Typography>
    <Button size="small" variant="outlined" color="inherit" data-testid={`${testIdPrefix}-reload`} onClick={onReload}>
      Reload
    </Button>
    <Button size="small" variant="contained" data-testid={`${testIdPrefix}-keep`} onClick={onKeep}>
      Keep mine
    </Button>
  </Box>
);
