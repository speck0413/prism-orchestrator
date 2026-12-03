import React from 'react';
import { Box, Tooltip, Typography } from '@mui/material';
import SearchIcon from '@mui/icons-material/Search';
import DarkModeOutlinedIcon from '@mui/icons-material/DarkModeOutlined';
import LightModeOutlinedIcon from '@mui/icons-material/LightModeOutlined';
import RocketLaunchOutlinedIcon from '@mui/icons-material/RocketLaunchOutlined';
import ScienceOutlinedIcon from '@mui/icons-material/ScienceOutlined';
import PlayArrowIcon from '@mui/icons-material/PlayArrow';
import type { FacetTokens } from '../theme/facetTheme';
import type { LaunchMode, LaunchResult, ThemeMode } from '../types/prism';

interface TitleBarProps {
  tokens: FacetTokens;
  projectName: string;
  themeMode: ThemeMode;
  launchMode: LaunchMode;
  activeStableTag: string | null;
  launching?: boolean;
  lastLaunchResult?: LaunchResult | null;
  onOpenPalette: () => void;
  onToggleTheme: () => void;
  onChangeLaunchMode: (mode: LaunchMode) => void;
  onLaunchApp?: (mode: LaunchMode) => void;
}

export const TitleBar: React.FC<TitleBarProps> = ({
  tokens,
  projectName,
  themeMode,
  launchMode,
  activeStableTag,
  launching = false,
  lastLaunchResult = null,
  onOpenPalette,
  onToggleTheme,
  onChangeLaunchMode,
  onLaunchApp,
}) => {
  return (
    <Box
      component="header"
      data-testid="facet-title-bar"
      sx={{
        height: 28,
        minHeight: 28,
        maxHeight: 28,
        flexShrink: 0,
        display: 'grid',
        gridTemplateColumns: '1fr auto 1fr',
        alignItems: 'center',
        px: 2,
        bgcolor: tokens.panelBg,
        color: tokens.textPrimary,
        borderBottom: `1px solid ${tokens.border}`,
        userSelect: 'none',
      }}
    >
      {/* Left: Brand & Project */}
      <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.5, minWidth: 0 }}>
        <Box
          sx={{
            width: 14,
            height: 14,
            borderRadius: '2px',
            bgcolor: tokens.accent,
            color: '#ffffff',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            fontSize: '10px',
            fontWeight: 700,
            flexShrink: 0,
          }}
        >
          P
        </Box>
        <Typography
          sx={{
            fontSize: '12px',
            fontWeight: 600,
            color: tokens.textPrimary,
            whiteSpace: 'nowrap',
            overflow: 'hidden',
            textOverflow: 'ellipsis',
          }}
        >
          {projectName ? `PRISM — ${projectName}` : 'PRISM'}
        </Typography>
      </Box>

      {/* Center: Command / Search Palette Trigger (~440px) */}
      <Box
        component="button"
        type="button"
        data-testid="command-palette-trigger"
        onClick={onOpenPalette}
        aria-label="Open command and search palette (Ctrl+P or Ctrl+K)"
        sx={{
          width: 440,
          maxWidth: '42vw',
          height: 22,
          px: 2,
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'center',
          gap: 1.5,
          bgcolor: tokens.contentBg,
          color: tokens.textMuted,
          border: `1px solid ${tokens.border}`,
          borderRadius: '3px',
          cursor: 'pointer',
          fontSize: '12px',
          '&:hover': {
            bgcolor: tokens.hoverBg,
            color: tokens.textPrimary,
          },
        }}
      >
        <SearchIcon sx={{ fontSize: 14 }} />
        <span>Search commands &amp; tickets (Ctrl+P / Ctrl+K)</span>
      </Box>

      {/* Right: Launch Stable/Experimental + Theme Toggle */}
      <Box
        sx={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'flex-end',
          gap: 1.5,
        }}
      >
        <Box
          role="group"
          aria-label="Launch mode"
          data-testid="launch-mode-control"
          sx={{
            display: 'inline-flex',
            alignItems: 'center',
            height: 22,
            border: `1px solid ${tokens.border}`,
            borderRadius: '3px',
            overflow: 'hidden',
            bgcolor: tokens.contentBg,
          }}
        >
          <Tooltip
            title={
              activeStableTag
                ? `Launch verified Vision E2E release (${activeStableTag})`
                : 'Launch latest verified Stable release'
            }
          >
            <Box
              component="button"
              type="button"
              data-testid="launch-mode-stable"
              aria-pressed={launchMode === 'stable'}
              onClick={() => onChangeLaunchMode('stable')}
              sx={{
                height: '100%',
                px: 1.5,
                display: 'inline-flex',
                alignItems: 'center',
                gap: 0.75,
                border: 'none',
                cursor: 'pointer',
                fontSize: '12px',
                fontWeight: launchMode === 'stable' ? 600 : 400,
                bgcolor:
                  launchMode === 'stable' ? tokens.selectionBg : 'transparent',
                color:
                  launchMode === 'stable'
                    ? tokens.selectionFg
                    : tokens.textMuted,
              }}
            >
              <RocketLaunchOutlinedIcon sx={{ fontSize: 13 }} />
              <span>Launch: Stable</span>
            </Box>
          </Tooltip>
          <Box
            sx={{ width: '1px', height: '100%', bgcolor: tokens.border }}
            aria-hidden="true"
          />
          <Tooltip title="Launch live HEAD worktree build (Experimental)">
            <Box
              component="button"
              type="button"
              data-testid="launch-mode-experimental"
              aria-pressed={launchMode === 'experimental'}
              onClick={() => onChangeLaunchMode('experimental')}
              sx={{
                height: '100%',
                px: 1.5,
                display: 'inline-flex',
                alignItems: 'center',
                gap: 0.75,
                border: 'none',
                cursor: 'pointer',
                fontSize: '12px',
                fontWeight: launchMode === 'experimental' ? 600 : 400,
                bgcolor:
                  launchMode === 'experimental'
                    ? tokens.selectionBg
                    : 'transparent',
                color:
                  launchMode === 'experimental'
                    ? tokens.selectionFg
                    : tokens.textMuted,
              }}
            >
              <ScienceOutlinedIcon sx={{ fontSize: 13 }} />
              <span>Experimental</span>
            </Box>
          </Tooltip>
          {onLaunchApp && (
            <>
              <Box
                sx={{ width: '1px', height: '100%', bgcolor: tokens.border }}
                aria-hidden="true"
              />
              <Tooltip
                title={
                  lastLaunchResult
                    ? `Run ${launchMode} launch.json target (last: ${lastLaunchResult.message})`
                    : `Execute .prism/launch.json (${launchMode})`
                }
              >
                <Box
                  component="button"
                  type="button"
                  data-testid="launch-app-btn"
                  aria-label={`Run ${launchMode} app from launch.json`}
                  disabled={launching}
                  onClick={() => onLaunchApp(launchMode)}
                  sx={{
                    height: '100%',
                    px: 1.25,
                    display: 'inline-flex',
                    alignItems: 'center',
                    gap: 0.5,
                    border: 'none',
                    cursor: launching ? 'wait' : 'pointer',
                    fontSize: '12px',
                    fontWeight: 600,
                    bgcolor: lastLaunchResult
                      ? lastLaunchResult.ok
                        ? 'rgba(78, 201, 176, 0.18)'
                        : 'rgba(241, 76, 76, 0.22)'
                      : 'transparent',
                    color: lastLaunchResult
                      ? lastLaunchResult.ok
                        ? 'var(--prism-status-ok-fg)'
                        : 'var(--prism-status-error-fg)'
                      : tokens.textPrimary,
                    '&:hover': { bgcolor: tokens.hoverBg },
                  }}
                >
                  <PlayArrowIcon sx={{ fontSize: 14 }} />
                  <span>{launching ? 'Running…' : 'Run'}</span>
                </Box>
              </Tooltip>
            </>
          )}
        </Box>

        <Tooltip
          title={
            themeMode === 'dark'
              ? 'Switch to Light theme'
              : 'Switch to VS Code Dark+ theme'
          }
        >
          <Box
            component="button"
            type="button"
            data-testid="theme-toggle-btn"
            aria-label="Toggle Light and Dark+ theme"
            onClick={onToggleTheme}
            sx={{
              height: 22,
              px: 1.5,
              display: 'inline-flex',
              alignItems: 'center',
              gap: 0.75,
              border: `1px solid ${tokens.border}`,
              borderRadius: '3px',
              bgcolor: tokens.contentBg,
              color: tokens.textPrimary,
              cursor: 'pointer',
              fontSize: '12px',
              '&:hover': { bgcolor: tokens.hoverBg },
            }}
          >
            {themeMode === 'dark' ? (
              <LightModeOutlinedIcon sx={{ fontSize: 13 }} />
            ) : (
              <DarkModeOutlinedIcon sx={{ fontSize: 13 }} />
            )}
            <span>{themeMode === 'dark' ? 'Dark+' : 'Light'}</span>
          </Box>
        </Tooltip>
      </Box>
    </Box>
  );
};
