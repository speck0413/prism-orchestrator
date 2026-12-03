import React from 'react';
import { Box, FormControlLabel, Radio, RadioGroup, Switch, TextField, Typography } from '@mui/material';
import type { FacetTokens } from '../theme/facetTheme';
import type { ThemeMode, WindowPrefs } from '../types/prism';
import { SettingsCard } from './settings/SettingsParts';

/** Fired after the Window settings are saved, so the shell reads them again. */
export const WINDOW_PREFS_EVENT = 'prism-window-prefs';

interface WindowSettingsSectionProps {
  tokens: FacetTokens;
  /** The preferences in the page's draft (null while they are being read). */
  prefs: WindowPrefs | null;
  onChange: (next: WindowPrefs) => void;
  theme: ThemeMode;
  onThemeChange: (mode: ThemeMode) => void;
  /** Why the preferences could not be read or saved. */
  error: string | null;
}

const THEMES: { value: ThemeMode; label: string }[] = [
  { value: 'light', label: 'Light' },
  { value: 'dark', label: 'Dark' },
  { value: 'system', label: 'Follow Windows' },
];

/**
 * Settings › Window: the theme and how PRISM opens on this computer. A preference of this
 * computer's user, kept by the app itself and not in any project. Part of the page's one Save;
 * the size and position apply the next time PRISM starts.
 */
export const WindowSettingsSection: React.FC<WindowSettingsSectionProps> = ({
  tokens,
  prefs,
  onChange,
  theme,
  onThemeChange,
  error,
}) => {
  const update = (patch: Partial<WindowPrefs>) => {
    if (prefs) onChange({ ...prefs, ...patch });
  };

  const sizeField = (testId: string, label: string, key: 'default_width' | 'default_height', min: number) => (
    <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
      <Typography component="label" htmlFor={testId} sx={{ fontSize: '13px', fontWeight: 600 }}>
        {label}
      </Typography>
      <TextField
        size="small"
        type="number"
        value={prefs?.[key] ?? ''}
        onChange={(e) => {
          const parsed = Number(e.target.value);
          if (Number.isFinite(parsed) && parsed >= min) update({ [key]: Math.floor(parsed) });
        }}
        inputProps={{ id: testId, 'data-testid': testId, min }}
        sx={{ width: 140, '& .MuiInputBase-root': { fontSize: '13px', height: 30 } }}
      />
    </Box>
  );
  const toggle = (
    testId: string,
    label: string,
    help: string,
    key: 'remember_geometry' | 'reopen_maximized' | 'skip_suggestions' | 'attention_alerts',
  ) => (
    <FormControlLabel
      sx={{ alignItems: 'flex-start', m: 0, gap: 1 }}
      control={
        <Switch
          size="small"
          checked={prefs?.[key] ?? false}
          onChange={(e) => update({ [key]: e.target.checked })}
          inputProps={{ 'data-testid': testId } as React.InputHTMLAttributes<HTMLInputElement>}
        />
      }
      label={
        <Box>
          <Typography sx={{ fontSize: '13px', fontWeight: 600 }}>{label}</Typography>
          <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>{help}</Typography>
        </Box>
      }
    />
  );

  return (
    <>
      {error && (
        <Typography data-testid="window-settings-error" role="alert" sx={{ fontSize: '13px', color: 'var(--prism-status-error-fg)' }}>
          {error}
        </Typography>
      )}
      <SettingsCard title="Theme" testId="settings-section-window">
        <RadioGroup
          aria-label="Theme"
          value={theme}
          onChange={(e) => onThemeChange(e.target.value as ThemeMode)}
        >
          {THEMES.map((t) => (
            <FormControlLabel
              key={t.value}
              value={t.value}
              control={<Radio size="small" inputProps={{ 'data-testid': `settings-theme-${t.value}` } as React.InputHTMLAttributes<HTMLInputElement>} />}
              label={<Typography sx={{ fontSize: '13px' }}>{t.label}</Typography>}
            />
          ))}
        </RadioGroup>
      </SettingsCard>
      <SettingsCard
        title="Opening"
        lead="It never fills the screen by itself: on a screen of 1920×1080 or smaller it opens at about 85% of it. You can always maximise it yourself."
      >
        <Box sx={{ display: 'flex', gap: 3, flexWrap: 'wrap' }}>
          {sizeField('window-default-width', 'Default width', 'default_width', 1024)}
          {sizeField('window-default-height', 'Default height', 'default_height', 640)}
        </Box>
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
        {toggle(
          'settings-attention-alerts',
          'Tell me when the build needs me',
          'Flashes the taskbar and shows a system notification when the build needs you or finishes while PRISM is in the background.',
          'attention_alerts',
        )}
        {toggle(
          'settings-skip-suggestions',
          'Skip planning suggestions',
          'Turns off the questions, checks and sharper-wording cards when you describe a new project.',
          'skip_suggestions',
        )}
      </SettingsCard>
    </>
  );
};
