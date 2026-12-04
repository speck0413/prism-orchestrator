import React, { useEffect, useState } from 'react';
import { Box, Button, Typography } from '@mui/material';
import type { FacetTokens } from '../theme/facetTheme';
import type { AllowEntry, PermissionMode, PrismConfig, ReviewerPermissions } from '../types/prism';
import { getEffectivePermissions } from '../api/prismClient';
import { SettingsCard } from './settings/SettingsParts';
import { originWords } from '../utils/words';

export const PERMISSION_MODES: { value: PermissionMode; label: string; description: string }[] = [
  {
    value: 'project_commands',
    label: 'This project’s commands (recommended)',
    description:
      'Agents edit files and run this project’s own commands (tests, build, format, lint, local git commits); anything else is refused and asks you.',
  },
  {
    value: 'approved_list',
    label: 'Project commands plus my list',
    description:
      'The project’s commands plus the ones you approved by name below; anything else is refused and asks you.',
  },
  {
    value: 'allow_everything',
    label: 'Allow everything',
    description:
      'Agents run any command without asking. Only for a sandbox, container or VM.',
  },
];

export const REVIEWER_PERMISSIONS: {
  value: ReviewerPermissions;
  label: string;
  description: string;
}[] = [
  {
    value: 'allow_everything',
    label: 'Allow everything (default)',
    description:
      'Reviewers run any command in their own throwaway copy of the project, so they can drive the app, set environment variables and use fixtures.',
  },
  {
    value: 'same_as_agents',
    label: 'Same as the other agents',
    description:
      'Reviewers get the same permissions as the other agents; a command outside them is refused and asks you.',
  },
];

export const ALLOW_EVERYTHING_WARNING =
  'Warning: allow everything lets agents run ANY command and touch ANY file your account can, with no prompt and no review. Use it only in a sandbox, container or VM with no secrets or live accounts in reach.';

interface PermissionsSettingsSectionProps {
  tokens: FacetTokens;
  workspaceRoot: string;
  draft: PrismConfig;
  setDraft: React.Dispatch<React.SetStateAction<PrismConfig>>;
}

/** "What agents may run": the mode, the effective command list and the user's own commands. */
export const PermissionsSettingsSection: React.FC<PermissionsSettingsSectionProps> = ({
  tokens,
  workspaceRoot,
  draft,
  setDraft,
}) => {
  const mode: PermissionMode = draft.permissions?.mode ?? 'project_commands';
  const reviewers: ReviewerPermissions = draft.permissions?.reviewers ?? 'allow_everything';
  const userCommands = draft.permissions?.allowed_commands ?? [];
  const [projectRows, setProjectRows] = useState<AllowEntry[]>([]);
  const [newCommand, setNewCommand] = useState('');

  useEffect(() => {
    let cancelled = false;
    void getEffectivePermissions(workspaceRoot)
      .then((eff) => {
        if (!cancelled) setProjectRows(eff.entries.filter((e) => e.source !== 'user'));
      })
      .catch(() => {
        if (!cancelled) setProjectRows([]);
      });
    return () => {
      cancelled = true;
    };
  }, [workspaceRoot]);

  const setPermissions = (patch: Partial<NonNullable<PrismConfig['permissions']>>) =>
    setDraft((prev) => ({
      ...prev,
      permissions: {
        mode: prev.permissions?.mode ?? 'project_commands',
        reviewers: prev.permissions?.reviewers ?? 'allow_everything',
        allowed_commands: prev.permissions?.allowed_commands ?? [],
        ...patch,
      },
    }));

  const addCommand = () => {
    const command = newCommand.trim();
    if (!command || userCommands.includes(command)) return;
    setPermissions({ allowed_commands: [...userCommands, command] });
    setNewCommand('');
  };

  const helpSx = { fontSize: '12px', color: tokens.textMuted };
  const rowSx = {
    display: 'grid',
    gridTemplateColumns: 'minmax(160px, 1fr) 90px 2fr auto',
    gap: 1,
    alignItems: 'center',
    fontSize: '12px',
    py: 0.25,
    borderBottom: `1px solid ${tokens.border}`,
  };

  return (
    <>
    <SettingsCard
      title="What agents may run"
      lead="File edits are always allowed. This decides which commands agents may run without asking."
      keyName="permissions"
      testId="settings-section-permissions"
    >

      <Box role="radiogroup" aria-label="What agents may run" sx={{ display: 'flex', flexDirection: 'column', gap: 0.75 }}>
        {PERMISSION_MODES.map((option) => (
          <label
            key={option.value}
            style={{ display: 'flex', gap: 8, alignItems: 'flex-start', cursor: 'pointer' }}
          >
            <input
              type="radio"
              name="permission-mode"
              data-testid={`settings-permission-mode-${option.value}`}
              checked={mode === option.value}
              onChange={() => setPermissions({ mode: option.value })}
            />
            <span>
              <span style={{ fontSize: 12, fontWeight: 600 }}>{option.label}</span>
              <br />
              <span
                data-testid={`settings-permission-mode-${option.value}-description`}
                style={{ fontSize: 12, color: tokens.textMuted }}
              >
                {option.description}
              </span>
            </span>
          </label>
        ))}
      </Box>

      {mode === 'allow_everything' && (
        <Typography
          data-testid="settings-permission-warning"
          sx={{ fontSize: '12px', color: 'var(--prism-status-needs-you-fg)', fontWeight: 600 }}
        >
          {ALLOW_EVERYTHING_WARNING}
        </Typography>
      )}
    </SettingsCard>

      {mode !== 'allow_everything' && (
      <SettingsCard
        title="Allowed commands"
        testId="settings-allowed-commands"
      >
        <Box data-testid="settings-permission-list" sx={{ display: 'flex', flexDirection: 'column' }}>
          <Typography sx={{ fontSize: '13px', fontWeight: 600, mt: 0.5 }}>
            Agents may run {projectRows.length + userCommands.length} command
            {projectRows.length + userCommands.length === 1 ? '' : 's'}
          </Typography>
          {projectRows.map((row) => (
            <Box key={row.command} sx={rowSx} data-testid="settings-permission-project-row">
              <code>{row.command}</code>
              <span style={{ color: tokens.textMuted }}>{row.source}</span>
              <span style={{ color: tokens.textMuted }}>{originWords(row.origin)}</span>
              <span />
            </Box>
          ))}
          {userCommands.map((command, index) => (
            <Box key={command} sx={rowSx} data-testid="settings-permission-user-row">
              <code>{command}</code>
              <span style={{ color: tokens.textMuted }}>you</span>
              <span style={{ color: tokens.textMuted }}>added by you</span>
              <Button
                size="small"
                data-testid={`settings-permission-remove-${index}`}
                onClick={() =>
                  setPermissions({
                    allowed_commands: userCommands.filter((c) => c !== command),
                  })
                }
                sx={{ fontSize: '12px', height: 22 }}
              >
                Remove
              </Button>
            </Box>
          ))}
          <Box sx={{ display: 'flex', gap: 1, mt: 1, alignItems: 'center' }}>
            <input
              data-testid="settings-permission-add-input"
              value={newCommand}
              placeholder="Add a command, e.g. make lint"
              onChange={(e) => setNewCommand(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') addCommand();
              }}
              style={{
                flex: 1,
                height: 26,
                fontSize: 12,
                backgroundColor: tokens.contentBg,
                color: tokens.textPrimary,
                border: `1px solid ${tokens.border}`,
                borderRadius: 3,
                padding: '0 6px',
              }}
            />
            <Button
              size="small"
              variant="outlined"
              data-testid="settings-permission-add-btn"
              disabled={!newCommand.trim()}
              onClick={addCommand}
              sx={{ fontSize: '12px', height: 26 }}
            >
              Add
            </Button>
          </Box>
          <Typography sx={helpSx}>
            A command also covers the same command with other arguments (adding <code>cargo test</code>{' '}
            allows <code>cargo test --quiet</code>). A build in progress uses the new list from its
            next step.
          </Typography>
        </Box>
      </SettingsCard>
      )}

    <SettingsCard title="Reviewers (milestone and release checks)">
      <Box
        role="radiogroup"
        aria-label="Reviewers (milestone and release checks)"
        sx={{ display: 'flex', flexDirection: 'column', gap: 0.75 }}
      >
        {REVIEWER_PERMISSIONS.map((option) => (
          <label
            key={option.value}
            style={{ display: 'flex', gap: 8, alignItems: 'flex-start', cursor: 'pointer' }}
          >
            <input
              type="radio"
              name="reviewer-permissions"
              data-testid={`settings-reviewers-${option.value}`}
              checked={reviewers === option.value}
              onChange={() => setPermissions({ reviewers: option.value })}
            />
            <span>
              <span style={{ fontSize: 12, fontWeight: 600 }}>{option.label}</span>
              <br />
              <span
                data-testid={`settings-reviewers-${option.value}-description`}
                style={{ fontSize: 12, color: tokens.textMuted }}
              >
                {option.description}
              </span>
            </span>
          </label>
        ))}
      </Box>
      {reviewers === 'allow_everything' && mode !== 'allow_everything' && (
        <Typography
          data-testid="settings-reviewers-warning"
          sx={{ fontSize: '12px', color: 'var(--prism-status-needs-you-fg)', fontWeight: 600 }}
        >
          {ALLOW_EVERYTHING_WARNING}
        </Typography>
      )}
    </SettingsCard>
    </>
  );
};
