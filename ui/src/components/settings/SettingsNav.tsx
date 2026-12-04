// The left list of the Settings page (design spec E1): seven sections, icons only below 1000 px.
import React from 'react';
import { Box, ButtonBase, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import MemoryOutlinedIcon from '@mui/icons-material/MemoryOutlined';
import PaidOutlinedIcon from '@mui/icons-material/PaidOutlined';
import ShieldOutlinedIcon from '@mui/icons-material/ShieldOutlined';
import AltRouteOutlinedIcon from '@mui/icons-material/AltRouteOutlined';
import DescriptionOutlinedIcon from '@mui/icons-material/DescriptionOutlined';
import WebAssetOutlinedIcon from '@mui/icons-material/WebAssetOutlined';
import TuneOutlinedIcon from '@mui/icons-material/TuneOutlined';
import type { SettingsSectionId } from './settingsSections';

export const SETTINGS_NAV: {
  id: SettingsSectionId;
  label: string;
  lead: string;
  Icon: React.ElementType;
}[] = [
  { id: 'ai', label: 'AI tools and models', lead: 'Which AI coding tools PRISM can use here, and which model does each kind of work.', Icon: MemoryOutlinedIcon },
  { id: 'spending', label: 'Spending', lead: 'How much a build may cost, and where prices come from.', Icon: PaidOutlinedIcon },
  { id: 'permissions', label: 'What agents may run', lead: 'The commands the agents may run without asking you.', Icon: ShieldOutlinedIcon },
  { id: 'flow', label: 'How work flows', lead: 'The steps each ticket goes through, and how work is checked.', Icon: AltRouteOutlinedIcon },
  { id: 'prompts', label: 'Prompts', lead: 'The instructions each agent gets. Each file is saved on its own.', Icon: DescriptionOutlinedIcon },
  { id: 'window', label: 'Window', lead: 'How PRISM looks and behaves on this computer.', Icon: WebAssetOutlinedIcon },
  { id: 'advanced', label: 'Advanced', lead: 'Model list rules, context limits, the step editor, agent files and stand-up reviews.', Icon: TuneOutlinedIcon },
];

interface SettingsNavProps {
  section: SettingsSectionId;
  onSelect: (section: SettingsSectionId) => void;
  /** Sections with unsaved changes get a dot. */
  dirty?: ReadonlySet<SettingsSectionId>;
}

export const SettingsNav: React.FC<SettingsNavProps> = ({ section, onSelect, dirty }) => (
  <Box
    component="nav"
    aria-label="Settings sections"
    data-testid="settings-nav"
    sx={(t: Theme) => ({
      flex: 'none',
      width: 220,
      p: 1,
      display: 'flex',
      flexDirection: 'column',
      gap: 0.25,
      overflowY: 'auto',
      borderRight: `1px solid ${t.prism.border.hairline}`,
      bgcolor: t.prism.surface.paper,
      '@media (max-width: 1000px)': { width: 52, alignItems: 'center' },
    })}
  >
    {SETTINGS_NAV.map(({ id, label, Icon }) => {
      const current = id === section;
      return (
        <ButtonBase
          key={id}
          data-testid={`settings-nav-${id}`}
          aria-current={current ? 'page' : undefined}
          aria-label={label}
          title={label}
          onClick={() => onSelect(id)}
          sx={(t: Theme) => ({
            width: '100%',
            justifyContent: 'flex-start',
            gap: 1.25,
            px: 1.25,
            minHeight: 36,
            borderRadius: `${t.prism.radius.control}px`,
            textAlign: 'left',
            color: current ? t.prism.text.primary : t.prism.text.secondary,
            bgcolor: current ? t.prism.action.selected : 'transparent',
            fontWeight: current ? 600 : 400,
            position: 'relative',
            '&:hover': { bgcolor: t.prism.action.hover },
            '@media (max-width: 1000px)': { width: 40, justifyContent: 'center', px: 0 },
          })}
        >
          <Icon fontSize="small" aria-hidden />
          <Typography
            component="span"
            sx={{ fontSize: '13px', fontWeight: 'inherit', '@media (max-width: 1000px)': { display: 'none' } }}
          >
            {label}
          </Typography>
          {dirty?.has(id) && (
            <Box
              component="span"
              role="img"
              aria-label="Has unsaved changes"
              title="Has unsaved changes"
              data-testid={`settings-nav-dot-${id}`}
              sx={(t: Theme) => ({
                width: 8,
                height: 8,
                borderRadius: '50%',
                flex: 'none',
                ml: 'auto',
                bgcolor: t.prism.status.needsYou.solid,
                '@media (max-width: 1000px)': { position: 'absolute', top: 6, right: 6, ml: 0 },
              })}
            />
          )}
        </ButtonBase>
      );
    })}
  </Box>
);
