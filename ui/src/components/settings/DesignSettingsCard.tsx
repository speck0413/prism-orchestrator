// Settings › How work flows › "How apps look": which UI guide agents follow when they build or review a
// graphical app (`[design]` in prism.config.toml), and whether every screen is also tried at phone width.
// It edits the page's draft; the one Save writes it.
import React from 'react';
import { Box, Button, FormControlLabel, Radio, RadioGroup, Switch, TextField, Typography } from '@mui/material';
import type { DesignConfig, PrismConfig } from '../../types/prism';
import { listWorkspaceFiles } from '../../api/prismClient';
import { OpenFileContext } from '../../markdown/openFileContext';
import { SettingsCard } from './SettingsParts';

export const PRISM_GUIDE_PATH = '.prism/design/prism/ui-guide.md';

export type DesignChoice = 'prism' | 'none' | 'custom';

/** The design section as saved, with the defaults written out (PRISM's guide, phone pass on). */
export function designOf(config: PrismConfig): DesignConfig {
  return { system: config.design?.system ?? 'prism', phone: config.design?.phone !== false };
}

export function choiceOf(system: string): DesignChoice {
  return system === 'prism' ? 'prism' : system === 'none' ? 'none' : 'custom';
}

/** What is wrong with a guide path, in plain words (the same rules as prism-core's `[design]` check); null when fine. */
export function designPathProblem(path: string): string | null {
  const value = path.trim();
  if (value === '') return 'Pick a markdown file inside the project.';
  if (/^([a-zA-Z]:|\/|\\)/.test(value)) return 'The guide must be a file inside the project, so the path cannot start at the root of the disk.';
  if (value.split(/[/\\]/).some((part) => part === '..')) return 'The guide must stay inside the project, so the path cannot go up a folder (..).';
  if (!value.toLowerCase().endsWith('.md')) return 'The guide must be a markdown file (its name ends in .md).';
  return null;
}

/** The problem that stops Save, if any: only a custom guide can be wrong. */
export function designProblem(config: PrismConfig): string | null {
  const { system } = designOf(config);
  return choiceOf(system) === 'custom' ? designPathProblem(system) : null;
}

interface DesignSettingsCardProps {
  workspaceRoot: string;
  draft: PrismConfig;
  setDraft: React.Dispatch<React.SetStateAction<PrismConfig>>;
}

export const DesignSettingsCard: React.FC<DesignSettingsCardProps> = ({ workspaceRoot, draft, setDraft }) => {
  const design = designOf(draft);
  const openFile = React.useContext(OpenFileContext);
  const [choice, setChoice] = React.useState<DesignChoice>(() => choiceOf(design.system));
  const [path, setPath] = React.useState(() => (choiceOf(design.system) === 'custom' ? design.system : ''));
  const [files, setFiles] = React.useState<string[]>([]);

  // A discard or a reload changes the draft from outside: follow it.
  React.useEffect(() => {
    const next = choiceOf(design.system);
    setChoice((current) => (current === 'custom' && next === 'custom' ? current : next));
    if (next === 'custom') setPath(design.system);
  }, [design.system]);

  React.useEffect(() => {
    if (choice !== 'custom') return undefined;
    let stopped = false;
    listWorkspaceFiles(workspaceRoot || undefined).then(
      (list) => {
        if (!stopped) {
          setFiles(
            list
              .map((f) => f.relative_path)
              .filter((p) => p.toLowerCase().endsWith('.md') && !p.startsWith('.prism/'))
              .sort(),
          );
        }
      },
      () => undefined,
    );
    return () => {
      stopped = true;
    };
  }, [choice, workspaceRoot]);

  const write = (patch: Partial<DesignConfig>) =>
    setDraft((prev) => ({ ...prev, design: { ...designOf(prev), ...patch } }));

  const pick = (next: DesignChoice) => {
    setChoice(next);
    write({ system: next === 'custom' ? path : next });
  };
  const problem = choice === 'custom' ? designPathProblem(path) : null;
  const guidePath = choice === 'custom' ? path.trim() : PRISM_GUIDE_PATH;
  const canOpen = choice !== 'none' && !problem && !!openFile;

  return (
    <SettingsCard
      title="How apps look"
      lead="The look and feel guide the agents follow when they build or review an app with a screen."
      testId="settings-section-design"
      keyName="[design]"
    >
      <RadioGroup
        aria-label="Which guide the agents follow"
        value={choice}
        onChange={(e) => pick(e.target.value as DesignChoice)}
        data-testid="settings-design-system"
      >
        <FormControlLabel
          value="prism"
          control={<Radio inputProps={{ 'data-testid': 'settings-design-prism' } as React.InputHTMLAttributes<HTMLInputElement>} />}
          label="PRISM's guide (recommended)"
        />
        <FormControlLabel
          value="none"
          control={<Radio inputProps={{ 'data-testid': 'settings-design-none' } as React.InputHTMLAttributes<HTMLInputElement>} />}
          label="None: the agents get no look and feel guidance"
        />
        <FormControlLabel
          value="custom"
          control={<Radio inputProps={{ 'data-testid': 'settings-design-custom' } as React.InputHTMLAttributes<HTMLInputElement>} />}
          label="Your own guide…"
        />
      </RadioGroup>
      {choice === 'custom' && (
        <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
          <TextField
            size="small"
            label="Guide file in the project"
            placeholder="docs/design-system.md"
            value={path}
            onChange={(e) => {
              setPath(e.target.value);
              write({ system: e.target.value });
            }}
            error={!!problem}
            helperText={problem ?? 'A markdown file inside the project. Agents follow it instead of PRISM\'s guide.'}
            inputProps={{ 'data-testid': 'settings-design-path', list: 'settings-design-files' }}
            FormHelperTextProps={{ 'data-testid': 'settings-design-path-help' } as object}
            InputLabelProps={{ sx: { fontSize: '12px' } }}
          />
          <datalist id="settings-design-files">
            {files.map((file) => (
              <option key={file} value={file} />
            ))}
          </datalist>
        </Box>
      )}
      <Typography sx={{ fontSize: '13px', color: 'text.secondary' }} data-testid="settings-design-note">
        {choice === 'prism' &&
          'New apps start from PRISM\'s colours, spacing and shell, and every screen is checked against the guide.'}
        {choice === 'none' && 'Nothing about looks goes into the agents\' instructions, and new apps get no starter styling.'}
        {choice === 'custom' &&
          'Agents follow your file. New apps still get PRISM\'s starter styling, which you can change or remove in the project.'}
      </Typography>
      <FormControlLabel
        control={
          <Switch
            checked={design.phone}
            onChange={(e) => write({ phone: e.target.checked })}
            inputProps={{ 'data-testid': 'settings-design-phone' } as React.InputHTMLAttributes<HTMLInputElement>}
          />
        }
        label="Also check every screen at phone width"
      />
      <Box>
        <Button
          size="small"
          variant="outlined"
          data-testid="settings-design-open"
          disabled={!canOpen}
          onClick={() => openFile?.(guidePath, '')}
        >
          Open the guide
        </Button>
      </Box>
    </SettingsCard>
  );
};
