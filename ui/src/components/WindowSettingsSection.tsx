import React, { useEffect, useState } from 'react';
import { Box, Switch, TextField, Typography } from '@mui/material';
import type { FacetTokens } from '../theme/facetTheme';
import type { WindowPrefs } from '../types/prism';
import { getWindowPrefs, setWindowPrefs } from '../api/prismClient';

/** Fired after the Window settings are saved, so the shell reads them again. */
export const WINDOW_PREFS_EVENT = 'prism-window-prefs';

interface WindowSettingsSectionProps {
  tokens: FacetTokens;
  sectionSx: object;
}

/**
 * Settings: the "Window" group. A preference of this computer's user, kept by the app itself and
 * not in any project. Changes are saved at once and apply the next time PRISM starts.
 */
export const WindowSettingsSection: React.FC<WindowSettingsSectionProps> = ({ tokens, sectionSx }) => {
  const [prefs, setPrefs] = useState<WindowPrefs | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    getWindowPrefs()
      .then(setPrefs)
      .catch((err) => setError(err instanceof Error ? err.message : String(err)));
  }, []);

  const update = (patch: Partial<WindowPrefs>) => {
    if (!prefs) return;
    const next = { ...prefs, ...patch };
    setPrefs(next);
    setWindowPrefs(next)
      .then((saved) => {
        setPrefs(saved);
        window.dispatchEvent(new CustomEvent(WINDOW_PREFS_EVENT, { detail: saved }));
      })
      .catch((err) => setError(err instanceof Error ? err.message : String(err)));
  };

  const labelSx = { fontSize: '12px', fontWeight: 600 };
  const helpSx = { fontSize: '12px', color: tokens.textMuted };
  const sizeField = (testId: string, label: string, key: 'default_width' | 'default_height', min: number) => (
    <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
      <Typography sx={labelSx}>{label}</Typography>
      <TextField
        size="small"
        type="number"
        value={prefs?.[key] ?? ''}
        onChange={(e) => {
          const parsed = Number(e.target.value);
          if (Number.isFinite(parsed) && parsed >= min) update({ [key]: Math.floor(parsed) });
        }}
        inputProps={{ 'data-testid': testId, min }}
        sx={{ '& .MuiInputBase-root': { fontSize: '12px', height: 28 } }}
      />
    </Box>
  );
  const toggle = (testId: string, label: string, help: string, key: 'remember_geometry' | 'reopen_maximized' | 'skip_suggestions' | 'attention_alerts') => (
    <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
      <Typography sx={labelSx}>{label}</Typography>
      <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
        <Switch
          size="small"
          checked={prefs?.[key] ?? false}
          onChange={(e) => update({ [key]: e.target.checked })}
          inputProps={{ 'data-testid': testId } as React.InputHTMLAttributes<HTMLInputElement>}
        />
        <Typography sx={{ fontSize: '12px' }}>{prefs?.[key] ? 'On' : 'Off'}</Typography>
      </Box>
      <Typography sx={helpSx}>{help}</Typography>
    </Box>
  );

  return (
    <Box sx={sectionSx} data-testid="settings-section-window">
      <Typography sx={{ fontSize: '13px', fontWeight: 700 }}>Window</Typography>
      <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
        How PRISM opens on this computer. It never fills the screen by itself: on a screen of
        1920×1080 or smaller it opens at about 85% of it. You can always maximise it yourself.
      </Typography>
      {error && (
        <Typography data-testid="window-settings-error" sx={{ fontSize: '12px', color: 'var(--prism-status-error-fg)' }}>
          {error}
        </Typography>
      )}
      <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(4, 1fr)', gap: 2 }}>
        {sizeField('window-default-width', 'Default width', 'default_width', 1024)}
        {sizeField('window-default-height', 'Default height', 'default_height', 640)}
        {toggle(
          'window-remember-geometry',
          'Remember size and position',
          'Reopens where you left it; falls back to the default, centred, when that place is gone.',
          'remember_geometry',
        )}
        {toggle(
          'window-reopen-maximized',
          'Reopen maximised',
          'Only when it was maximised when you closed it.',
          'reopen_maximized',
        )}
      </Box>
      <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(4, 1fr)', gap: 2 }}>
        {toggle(
          'settings-skip-suggestions',
          'Skip planning suggestions',
          'Turns off the questions, checks and sharper-wording cards when you describe a new project.',
          'skip_suggestions',
        )}
        {toggle(
          'settings-attention-alerts',
          'Alert me when PRISM needs me',
          'Flashes the taskbar and shows a system notification when the build needs you or finishes while PRISM is in the background.',
          'attention_alerts',
        )}
      </Box>
    </Box>
  );
};
