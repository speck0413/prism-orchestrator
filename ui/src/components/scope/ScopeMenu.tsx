// The scope menu: what the board shows, and whether each scope builds. Opened from the tab row,
// the status bar and the ribbon.
import React from 'react';
import { Box, Button, FormControlLabel, Popover, Switch, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import AddOutlinedIcon from '@mui/icons-material/AddOutlined';
import EditOutlinedIcon from '@mui/icons-material/EditOutlined';
import PlaylistAddOutlinedIcon from '@mui/icons-material/PlaylistAddOutlined';
import type { ScopeView } from '../../types/prism';
import { scopeProgressLine } from './scopeModel';
import type { ScopesController } from './useScopes';

interface Props {
  anchor: HTMLElement | null;
  scopes: ScopesController;
  ticketCount: number;
  onClose: () => void;
  onNew: () => void;
  onEdit: (id: string) => void;
  onAddFeatures: (id: string) => void;
}

const rowSx = (selected: boolean) => (t: Theme) => ({
  flex: 1,
  minWidth: 0,
  textAlign: 'left' as const,
  p: 1.25,
  border: `1px solid ${selected ? t.prism.status.running.border : 'transparent'}`,
  borderRadius: `${t.prism.radius.control}px`,
  bgcolor: selected ? t.prism.action.selected : 'transparent',
  color: t.prism.text.primary,
  fontFamily: 'inherit',
  cursor: 'pointer',
  '&:hover': { bgcolor: t.prism.action.hover },
});

export const ScopeMenu: React.FC<Props> = ({ anchor, scopes, ticketCount, onClose, onNew, onEdit, onAddFeatures }) => {
  const shown = scopes.shownScope;
  const act = (fn: () => void) => () => {
    onClose();
    fn();
  };
  const scopeRow = (s: ScopeView) => {
    const on = s.enabled !== false;
    return (
      <Box key={s.id} data-testid={`scope-menu-row-${s.id}`} sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
        <Box
          component="button"
          type="button"
          data-testid={`scope-row-${s.id}`}
          aria-pressed={shown?.id === s.id}
          onClick={() => {
            scopes.setShown(s.id);
            onClose();
          }}
          sx={rowSx(shown?.id === s.id)}
        >
          <Typography component="span" sx={{ display: 'block', fontSize: '13px', fontWeight: 600 }}>
            {s.display_name}
          </Typography>
          <Typography
            component="span"
            sx={(t: Theme) => ({ display: 'block', fontFamily: t.prism.font.mono, fontSize: '12px', color: t.prism.text.secondary, overflowWrap: 'anywhere' })}
          >
            {s.change.join(', ')}
          </Typography>
          <Typography component="span" sx={(t: Theme) => ({ display: 'block', fontSize: '12px', color: t.prism.text.secondary })}>
            {scopeProgressLine(s)}
          </Typography>
        </Box>
        <FormControlLabel
          sx={{ m: 0, flex: 'none', '& .MuiFormControlLabel-label': { fontSize: '12px', minWidth: 22 } }}
          label={on ? 'On' : 'Off'}
          control={
            <Switch
              size="small"
              checked={on}
              onChange={(e) => void scopes.toggle(s.id, e.target.checked)}
              inputProps={{ 'aria-label': `Building in ${s.display_name}`, 'data-testid': `scope-toggle-${s.id}`, role: 'switch' } as React.InputHTMLAttributes<HTMLInputElement>}
            />
          }
        />
      </Box>
    );
  };

  return (
    <Popover
      open={anchor !== null}
      anchorEl={anchor}
      onClose={onClose}
      transitionDuration={0}
      anchorOrigin={{ vertical: 'bottom', horizontal: 'left' }}
    >
      <Box data-testid="scope-menu" role="group" aria-label="Scopes" sx={{ width: 'min(440px, calc(100vw - 32px))', p: 1.5, display: 'flex', flexDirection: 'column', gap: 0.5 }}>
        <Typography sx={(t: Theme) => ({ fontSize: '12px', color: t.prism.text.secondary, px: 0.5 })}>Show on the board</Typography>
        <Box
          component="button"
          type="button"
          data-testid="scope-row-all"
          aria-pressed={shown === null}
          onClick={() => {
            scopes.setShown(null);
            onClose();
          }}
          sx={rowSx(shown === null)}
        >
          <Typography component="span" sx={{ display: 'block', fontSize: '13px', fontWeight: 600 }}>
            All scopes
          </Typography>
          <Typography component="span" sx={(t: Theme) => ({ display: 'block', fontSize: '12px', color: t.prism.text.secondary })}>
            {ticketCount} ticket{ticketCount === 1 ? '' : 's'}
          </Typography>
        </Box>
        {scopes.scopes.map(scopeRow)}
        {scopes.toggleError && (
          <Typography role="alert" data-testid="scope-toggle-error" sx={(t: Theme) => ({ fontSize: '12px', color: t.prism.status.error.fg, px: 0.5 })}>
            {scopes.toggleError}
          </Typography>
        )}
        <Typography sx={(t: Theme) => ({ fontSize: '12px', color: t.prism.text.secondary, px: 0.5, pt: 0.5 })}>
          Off means its tickets wait; work already running finishes its step. What the board shows does not change what builds.
        </Typography>
        <Box sx={(t: Theme) => ({ display: 'flex', flexDirection: 'column', alignItems: 'flex-start', gap: 0.25, pt: 1, mt: 0.5, borderTop: `1px solid ${t.prism.border.hairline}` })}>
          <Button size="small" startIcon={<AddOutlinedIcon />} data-testid="scope-menu-new" onClick={act(onNew)}>
            New scope…
          </Button>
          <Button size="small" startIcon={<EditOutlinedIcon />} disabled={!shown} data-testid="scope-menu-edit" onClick={act(() => shown && onEdit(shown.id))}>
            Edit this scope…
          </Button>
          <Button
            size="small"
            startIcon={<PlaylistAddOutlinedIcon />}
            disabled={!shown}
            data-testid="scope-menu-add-features"
            onClick={act(() => shown && onAddFeatures(shown.id))}
          >
            Add features in this scope…
          </Button>
          {!shown && (
            <Typography sx={(t: Theme) => ({ fontSize: '12px', color: t.prism.text.secondary, px: 0.5 })}>
              Choose one scope above to edit it or add features in it.
            </Typography>
          )}
        </Box>
      </Box>
    </Popover>
  );
};
