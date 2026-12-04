// Above the board's columns: one chip per scope to filter by, "New scope", and a line saying what
// the shown scope may change, can read and is checked with.
import React from 'react';
import { Box, Button, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import AddOutlinedIcon from '@mui/icons-material/AddOutlined';
import EditOutlinedIcon from '@mui/icons-material/EditOutlined';
import PowerSettingsNewOutlinedIcon from '@mui/icons-material/PowerSettingsNewOutlined';
import type { ScopeView, Ticket } from '../../types/prism';
import type { ScopesController } from './useScopes';

interface Props {
  scopes: ScopesController;
  tickets: Ticket[];
  onNew: () => void;
  onEdit: (id: string) => void;
}

const chipSx = (pressed: boolean) => (t: Theme) => ({
  display: 'inline-flex',
  alignItems: 'center',
  gap: 0.75,
  height: 28,
  px: 1.5,
  fontFamily: 'inherit',
  fontSize: '13px',
  cursor: 'pointer',
  borderRadius: `${t.prism.radius.pill}px`,
  border: `1px solid ${pressed ? t.prism.status.running.border : t.prism.border.hairline}`,
  bgcolor: pressed ? t.prism.status.running.bg : t.prism.surface.raised,
  color: pressed ? t.prism.status.running.fg : t.prism.text.primary,
  fontWeight: pressed ? 700 : 400,
  '&:hover': { bgcolor: pressed ? t.prism.status.running.bg : t.prism.action.hover },
  '&:focus-visible': { outline: `2px solid ${t.prism.accent.fg}`, outlineOffset: 1 },
});

export function captionFor(s: ScopeView): { change: string; readMore: number; check: string | null } {
  const ticket = s.checks?.ticket ?? [];
  return { change: s.change.join(', '), readMore: (s.read ?? []).length, check: ticket[0] ?? null };
}

export const ScopeStrip: React.FC<Props> = ({ scopes, tickets, onNew, onEdit }) => {
  const live = tickets.filter((t) => t.status !== 'superseded');
  const shown = scopes.shownScope;
  const cap = shown ? captionFor(shown) : null;
  return (
    <Box data-testid="scope-strip" role="group" aria-label="Show tickets of" sx={{ display: 'flex', flexDirection: 'column', gap: 0.75, flex: 'none' }}>
      <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
        <Box
          component="button"
          type="button"
          data-testid="scope-chip-all"
          aria-pressed={shown === null}
          onClick={() => scopes.setShown(null)}
          sx={chipSx(shown === null)}
        >
          All scopes <span data-testid="scope-chip-count-all">{live.length}</span>
        </Box>
        {scopes.scopes.map((s) => {
          const count = live.filter((t) => t.scope === s.id).length;
          const off = s.enabled === false;
          return (
            <Box
              key={s.id}
              component="button"
              type="button"
              data-testid={`scope-chip-${s.id}`}
              data-off={off ? 'true' : undefined}
              aria-pressed={shown?.id === s.id}
              onClick={() => scopes.setShown(s.id)}
              sx={chipSx(shown?.id === s.id)}
            >
              <span style={off ? { textDecoration: 'line-through' } : undefined}>{s.display_name}</span>{' '}
              <span data-testid={`scope-chip-count-${s.id}`}>{count}</span>
              {off && (
                <>
                  <PowerSettingsNewOutlinedIcon aria-hidden sx={{ fontSize: 14 }} />
                  <span>Off</span>
                </>
              )}
            </Box>
          );
        })}
        <Button size="small" startIcon={<AddOutlinedIcon />} data-testid="scope-strip-new" onClick={onNew} sx={{ height: 28 }}>
          New scope
        </Button>
      </Box>
      <Box sx={{ display: 'flex', gap: 1.5, alignItems: 'center', minHeight: 24, flexWrap: 'wrap' }}>
        {cap && shown ? (
          <>
            <Typography data-testid="scope-caption" sx={(t: Theme) => ({ fontSize: '12px', color: t.prism.text.secondary })}>
              May change{' '}
              <Box component="code" sx={(t: Theme) => ({ fontFamily: t.prism.font.mono })}>
                {cap.change}
              </Box>
              {cap.readMore > 0 ? ` · can read ${cap.readMore} more place${cap.readMore === 1 ? '' : 's'}` : ''}
              {cap.check ? (
                <>
                  {' · checked with '}
                  <Box component="code" sx={(t: Theme) => ({ fontFamily: t.prism.font.mono })}>
                    {cap.check}
                  </Box>
                </>
              ) : null}
            </Typography>
            <Button size="small" startIcon={<EditOutlinedIcon />} data-testid="scope-strip-edit" onClick={() => onEdit(shown.id)} sx={{ height: 24 }}>
              Edit scope
            </Button>
          </>
        ) : (
          <Typography data-testid="scope-caption" sx={(t: Theme) => ({ fontSize: '12px', color: t.prism.text.secondary })}>
            Every ticket stays inside its own scope.
          </Typography>
        )}
      </Box>
    </Box>
  );
};
