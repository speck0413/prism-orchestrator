// Two texts side by side with the changed lines marked. The rows come from the Changes drawer's own row builder.
import React, { useMemo } from 'react';
import { Box } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import type { GitDiffLine } from '../types/prism';
import { buildSideBySideRows } from './EngineeringDrawer';

interface SideBySideDiffProps {
  lines: GitDiffLine[];
  leftTitle: string;
  rightTitle: string;
  testId: string;
}

export const SideBySideDiff: React.FC<SideBySideDiffProps> = ({ lines, leftTitle, rightTitle, testId }) => {
  const rows = useMemo(() => buildSideBySideRows(lines), [lines]);
  const changed = lines.some((l) => l.kind !== 'context');
  const num = { px: 1, color: 'text.secondary', textAlign: 'right', userSelect: 'none' } as const;
  const text = { px: 1, whiteSpace: 'pre-wrap', overflowWrap: 'anywhere', minWidth: 0 } as const;
  return (
    <Box
      data-testid={testId}
      data-changed={changed ? 'true' : 'false'}
      sx={(t: Theme) => ({
        overflow: 'auto',
        maxHeight: 420,
        border: `1px solid ${t.prism.border.hairline}`,
        borderRadius: `${t.prism.radius.control}px`,
        backgroundColor: t.prism.surface.paper,
        fontFamily: t.prism.font.mono,
        fontSize: '12px',
      })}
    >
      <Box
        sx={(t: Theme) => ({
          display: 'grid',
          gridTemplateColumns: '36px 1fr 36px 1fr',
          fontWeight: 600,
          backgroundColor: t.prism.surface.sunken,
          borderBottom: `1px solid ${t.prism.border.hairline}`,
          lineHeight: '24px',
          position: 'sticky',
          top: 0,
        })}
      >
        <Box sx={{ gridColumn: '1 / 3', px: 1 }}>{leftTitle}</Box>
        <Box sx={{ gridColumn: '3 / 5', px: 1 }}>{rightTitle}</Box>
      </Box>
      {!changed && (
        <Box data-testid={`${testId}-same`} sx={{ p: 2, color: 'text.secondary', fontFamily: 'inherit' }}>
          No differences: this file is the built-in version.
        </Box>
      )}
      {changed &&
        rows.map((row, i) => (
          <Box key={i} data-testid={`${testId}-row`} sx={{ display: 'grid', gridTemplateColumns: '36px 1fr 36px 1fr', lineHeight: '20px' }}>
            <Box sx={num}>{row.leftNum ?? ''}</Box>
            <Box
              data-kind={row.leftKind}
              sx={(t: Theme) => ({
                ...text,
                borderRight: `1px solid ${t.prism.border.hairline}`,
                backgroundColor: row.leftKind === 'removed' ? t.prism.status.error.bg : 'transparent',
              })}
            >
              {row.leftText}
            </Box>
            <Box sx={num}>{row.rightNum ?? ''}</Box>
            <Box
              data-kind={row.rightKind}
              sx={(t: Theme) => ({ ...text, backgroundColor: row.rightKind === 'added' ? t.prism.status.ok.bg : 'transparent' })}
            >
              {row.rightText}
            </Box>
          </Box>
        ))}
    </Box>
  );
};
