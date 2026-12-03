// Step 3: how it is built. The usual setup in one sentence, a collapsed "Change who does what"
// with the two model pickers, the permission question, and a collapsed Advanced section. The
// technical names (harness, MCP, PRD, slice) are only in tooltips and inside Advanced.
import React, { useEffect, useState } from 'react';
import {
  Accordion,
  AccordionDetails,
  AccordionSummary,
  Box,
  Checkbox,
  FormControlLabel,
  MenuItem,
  Radio,
  RadioGroup,
  Select,
  Switch,
  Typography,
} from '@mui/material';
import ExpandMoreIcon from '@mui/icons-material/ExpandMore';
import MemoryOutlinedIcon from '@mui/icons-material/MemoryOutlined';
import { detectHarnesses } from '../../api/prismClient';
import type { FacetTokens } from '../../theme/facetTheme';
import type { HarnessInfo, TestStrategy, WorkflowSummary } from '../../types/prism';
import { harnessWords, modelDisplayName, toolVersionWords } from '../../utils/words';
import { ModelPicker } from '../models/ModelPicker';
import { WorkflowDiagram } from '../WorkflowSettingsSection';

export const KNOWN_SKILLS = ['prism-orchestrator-cli', 'grill-me', 'to-spec', 'to-tickets', 'facet-ui-audit'];
export const KNOWN_MCPS = ['filesystem', 'git-audit', 'playwright-e2e', 'sqlite'];

export interface StepSetupProps {
  tokens: FacetTokens;
  currentWorkspaceRoot?: string;
  planningModel: string;
  executionModel: string;
  harness: string;
  onPlanningModel: (id: string) => void;
  onExecutionModel: (id: string) => void;
  onHarness: (id: string) => void;
  runWithoutAsking: boolean;
  onRunWithoutAsking: (value: boolean) => void;
  workflows: WorkflowSummary[];
  workflowId: string;
  onWorkflow: (id: string) => void;
  testStrategy: TestStrategy;
  onStrategy: (value: TestStrategy) => void;
  skipSuggestions: boolean;
  onSkipSuggestions: (skip: boolean) => void;
  genericDueDiligence: boolean;
  onDueDiligence: (on: boolean) => void;
  skills: string[];
  mcpServers: string[];
  onToggleSkill: (id: string) => void;
  onToggleMcp: (id: string) => void;
}

const sectionSx = (tokens: FacetTokens) => ({
  border: `1px solid ${tokens.border}`,
  borderRadius: 1,
  bgcolor: tokens.panelBg,
  '&:before': { display: 'none' },
});

export const StepSetup: React.FC<StepSetupProps> = (p) => {
  const { tokens } = p;
  const [tools, setTools] = useState<HarnessInfo[]>([]);
  useEffect(() => {
    let live = true;
    void detectHarnesses(false, p.currentWorkspaceRoot)
      .then((list) => live && setTools(list))
      .catch(() => live && setTools([]));
    return () => {
      live = false;
    };
  }, [p.currentWorkspaceRoot]);
  const foundTools = tools.filter((t) => t.found);
  const toolOptions = foundTools.some((t) => t.name === p.harness)
    ? foundTools
    : [...foundTools, { name: p.harness, display_name: harnessWords(p.harness), found: false, version: null, path: null, experimental: false }];
  const workflow = p.workflows.find((w) => w.id === p.workflowId);

  return (
    <Box data-testid="wizard-step-2" sx={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
      <Box
        data-testid="wizard-setup-summary"
        sx={{ border: `1px solid ${tokens.border}`, borderRadius: 1, p: 2, display: 'flex', gap: 2, alignItems: 'flex-start', bgcolor: tokens.panelBg }}
      >
        <Box sx={{ color: tokens.focusRing, display: 'flex', mt: 0.25 }}>
          <MemoryOutlinedIcon />
        </Box>
        <Box sx={{ flex: 1, minWidth: 0 }}>
          <Typography component="h3" sx={{ fontSize: '14px', fontWeight: 600 }}>
            The usual setup
          </Typography>
          <Typography sx={{ fontSize: '14px', mt: 0.5 }} data-testid="wizard-setup-sentence">
            <b>{modelDisplayName(p.planningModel)}</b> plans and reviews, <b>{modelDisplayName(p.executionModel)}</b> writes the code,
            using <b>{harnessWords(p.harness)}</b>. Each finished feature is tried in the real app, the way a person would use it.
          </Typography>
          <Accordion
            disableGutters
            square
            elevation={0}
            TransitionProps={{ unmountOnExit: true }}
            data-testid="wizard-who-card"
            sx={{ mt: 1, bgcolor: 'transparent', '&:before': { display: 'none' } }}
          >
            <AccordionSummary expandIcon={<ExpandMoreIcon />} data-testid="wizard-who-toggle" sx={{ px: 0, minHeight: 36, '& .MuiAccordionSummary-content': { my: 0.5 } }}>
              <Typography sx={{ fontSize: '14px', color: tokens.focusRing }}>Change who does what</Typography>
            </AccordionSummary>
            <AccordionDetails sx={{ px: 0, display: 'grid', gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' }, gap: 2 }}>
              <Box>
                <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mb: 0.5 }}>Plans and reviews</Typography>
                <ModelPicker
                  testId="wizard-planning-model-select"
                  label="Plans and reviews"
                  value={p.planningModel}
                  harness={p.harness}
                  workspaceRoot={p.currentWorkspaceRoot}
                  defaultHarness={p.harness}
                  minWidth={240}
                  onChange={(choice) => {
                    p.onPlanningModel(choice.model);
                    if (choice.harness && choice.harness !== p.harness) p.onHarness(choice.harness);
                  }}
                />
                <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mt: 0.5 }}>
                  The stronger model, used less often.
                </Typography>
              </Box>
              <Box>
                <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mb: 0.5 }}>Writes the code</Typography>
                <ModelPicker
                  testId="wizard-execution-model-select"
                  label="Writes the code"
                  value={p.executionModel}
                  harness={p.harness}
                  workspaceRoot={p.currentWorkspaceRoot}
                  defaultHarness={p.harness}
                  minWidth={240}
                  onChange={(choice) => {
                    p.onExecutionModel(choice.model);
                    if (choice.harness && choice.harness !== p.harness) p.onHarness(choice.harness);
                  }}
                />
                <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mt: 0.5 }}>
                  A fast, inexpensive model does most of the work.
                </Typography>
              </Box>
            </AccordionDetails>
          </Accordion>
        </Box>
      </Box>

      <Box
        data-testid="wizard-permission-card"
        sx={{ border: `1px solid ${tokens.border}`, borderRadius: 1, p: 2, bgcolor: tokens.panelBg }}
      >
        <Typography id="wizard-permission-label" sx={{ fontSize: '14px', fontWeight: 600 }}>
          May the agents run commands without asking you?
        </Typography>
        <RadioGroup
          aria-labelledby="wizard-permission-label"
          value={p.runWithoutAsking ? 'everything' : 'project'}
          onChange={(e) => p.onRunWithoutAsking(e.target.value === 'everything')}
        >
          <FormControlLabel
            value="project"
            control={<Radio size="small" inputProps={{ 'data-testid': 'wizard-permission-project' } as React.InputHTMLAttributes<HTMLInputElement>} />}
            label={
              <Box title="Sets the permission mode to project_commands. You can change it later in Settings.">
                <Typography sx={{ fontSize: '14px' }}>
                  <b>Yes, the project’s own build and test commands</b> (recommended)
                </Typography>
                <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                  The agents edit the project’s files and run its tests, build, format and lint, and read-only git and local
                  commits. Anything else is refused and the build stops and asks you.
                </Typography>
              </Box>
            }
            sx={{ alignItems: 'flex-start', mt: 1, mr: 0 }}
          />
          <FormControlLabel
            value="everything"
            control={<Radio size="small" inputProps={{ 'data-testid': 'wizard-permission-everything' } as React.InputHTMLAttributes<HTMLInputElement>} />}
            label={
              <Box title="Sets the permission mode to allow_everything. You can change it later in Settings.">
                <Typography sx={{ fontSize: '14px' }}>
                  <b>Yes, everything</b>
                </Typography>
                <Typography sx={{ fontSize: '12px', color: tokens.textMuted }} data-testid="wizard-permission-explanation">
                  {p.runWithoutAsking
                    ? 'The agents may run any command and change any file you can on this computer, without stopping to ask. Only keep this on for a computer where that is acceptable, and never where passwords or work systems are within reach.'
                    : 'Never waits for you. Only for a folder you can afford to lose.'}
                </Typography>
              </Box>
            }
            sx={{ alignItems: 'flex-start', mt: 1, mr: 0 }}
          />
        </RadioGroup>
        <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mt: 1 }}>
          You can change this later in Settings.
        </Typography>
      </Box>

      <Accordion
        disableGutters
        square
        elevation={0}
        TransitionProps={{ unmountOnExit: true }}
        data-testid="wizard-advanced-card"
        sx={sectionSx(tokens)}
      >
        <AccordionSummary expandIcon={<ExpandMoreIcon />} data-testid="wizard-advanced-toggle" sx={{ px: 2 }}>
          <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>Advanced</Typography>
        </AccordionSummary>
        <AccordionDetails data-testid="wizard-advanced" sx={{ px: 2, display: 'flex', flexDirection: 'column', gap: 2 }}>
          <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' }, gap: 2 }}>
            <Box data-testid="wizard-workflow-card">
              <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>How work flows</Typography>
              <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mb: 0.5 }}>
                The steps each piece of work goes through before it is accepted.
              </Typography>
              <Select
                size="small"
                fullWidth
                value={p.workflowId}
                onChange={(e) => p.onWorkflow(String(e.target.value))}
                data-testid="wizard-workflow-select"
                sx={{ fontSize: '14px' }}
              >
                {(p.workflows.length > 0 ? p.workflows : [{ id: 'prism-e2e', name: 'Real-app checks only' } as WorkflowSummary]).map((w) => (
                  <MenuItem key={w.id} value={w.id} data-testid={`wizard-workflow-option-${w.id}`} sx={{ fontSize: '14px' }}>
                    {w.name}
                    {w.id === 'prism-e2e' ? ' (default)' : ''}
                  </MenuItem>
                ))}
              </Select>
            </Box>
            <Box>
              <Typography sx={{ fontSize: '14px', fontWeight: 600 }} title="The installed command-line assistant the models work through.">
                AI coding tool
              </Typography>
              <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mb: 0.5 }}>
                Others appear here when they are found on this computer.
              </Typography>
              <Select
                size="small"
                fullWidth
                value={p.harness}
                onChange={(e) => p.onHarness(String(e.target.value))}
                data-testid="wizard-harness-select"
                sx={{ fontSize: '14px' }}
              >
                {toolOptions.map((t) => (
                  <MenuItem key={t.name} value={t.name} data-testid={`wizard-harness-option-${t.name}`} sx={{ fontSize: '14px' }}>
                    {t.display_name}
                    {t.version ? ` ${toolVersionWords(t.version, t)}` : ''}
                    {t.found ? '' : ' (not found)'}
                  </MenuItem>
                ))}
              </Select>
            </Box>
          </Box>

          {workflow && (
            <Box>
              <Typography data-testid="wizard-workflow-description" sx={{ fontSize: '12px' }}>
                {workflow.description}
              </Typography>
              <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>Best for: {workflow.best_for}</Typography>
              <Box sx={{ mt: 1, maxWidth: 420 }}>
                <WorkflowDiagram workflow={workflow} tokens={tokens} testIdPrefix="wizard-workflow-diagram" />
              </Box>
            </Box>
          )}

          {(p.workflowId === 'prism-e2e' || p.workflowId === 'prism-tdd') && (
            <Box data-testid="wizard-test-strategy">
              <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>How should the work be checked?</Typography>
              <RadioGroup value={p.testStrategy} onChange={(e) => p.onStrategy(e.target.value as TestStrategy)}>
                <FormControlLabel
                  value="e2e_only"
                  control={<Radio size="small" inputProps={{ 'data-testid': 'wizard-test-strategy-e2e_only' } as React.InputHTMLAttributes<HTMLInputElement>} />}
                  label={
                    <Box title="End-to-end tests only.">
                      <Typography sx={{ fontSize: '14px' }}>Try each finished feature the way a person would use it (recommended)</Typography>
                    </Box>
                  }
                  sx={{ alignItems: 'flex-start', mr: 0 }}
                />
                <FormControlLabel
                  value="tdd"
                  control={<Radio size="small" inputProps={{ 'data-testid': 'wizard-test-strategy-tdd' } as React.InputHTMLAttributes<HTMLInputElement>} />}
                  label={
                    <Box title="Test-driven development.">
                      <Typography sx={{ fontSize: '14px' }}>Also write the checks before the code</Typography>
                      <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>Slower and more thorough.</Typography>
                    </Box>
                  }
                  sx={{ alignItems: 'flex-start', mr: 0 }}
                />
              </RadioGroup>
            </Box>
          )}

          <FormControlLabel
            sx={{ m: 0, alignItems: 'flex-start' }}
            control={
              <Checkbox
                size="small"
                checked={!p.skipSuggestions}
                onChange={(e) => p.onSkipSuggestions(!e.target.checked)}
                inputProps={{ 'data-testid': 'wizard-suggest-checkbox' } as React.InputHTMLAttributes<HTMLInputElement>}
              />
            }
            label={
              <Box>
                <Typography sx={{ fontSize: '14px' }}>Suggest edge cases and sharper wording after planning</Typography>
                <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                  Questions and checks that make the plan more complete. You can also switch them in Settings.
                </Typography>
              </Box>
            }
          />

          <FormControlLabel
            sx={{ m: 0, alignItems: 'flex-start' }}
            control={
              <Switch
                size="small"
                checked={p.genericDueDiligence}
                onChange={(e) => p.onDueDiligence(e.target.checked)}
                inputProps={{ 'data-testid': 'wizard-due-diligence-toggle' } as React.InputHTMLAttributes<HTMLInputElement>}
              />
            }
            label={
              <Box title="Generic Prompt Due Diligence">
                <Typography sx={{ fontSize: '14px' }}>Break big ideas into small steps before starting</Typography>
                <Typography data-testid="wizard-due-diligence-notice" sx={{ fontSize: '12px', color: tokens.textMuted }}>
                  A broad request (for example “build an office suite”) is first split into its parts, so every step stays small and
                  checkable.
                </Typography>
              </Box>
            }
          />

          <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' }, gap: 2 }}>
            <Box>
              <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>Extra instructions for the agents (skills)</Typography>
              {KNOWN_SKILLS.map((skill) => (
                <FormControlLabel
                  key={skill}
                  sx={{ display: 'flex', m: 0 }}
                  control={<Checkbox size="small" checked={p.skills.includes(skill)} onChange={() => p.onToggleSkill(skill)} />}
                  label={<Typography sx={{ fontSize: '14px' }}>{skill}</Typography>}
                />
              ))}
            </Box>
            <Box>
              <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>Extra tools for the agents (MCP servers)</Typography>
              {KNOWN_MCPS.map((mcp) => (
                <FormControlLabel
                  key={mcp}
                  sx={{ display: 'flex', m: 0 }}
                  control={<Checkbox size="small" checked={p.mcpServers.includes(mcp)} onChange={() => p.onToggleMcp(mcp)} />}
                  label={<Typography sx={{ fontSize: '14px' }}>{mcp}</Typography>}
                />
              ))}
            </Box>
          </Box>
        </AccordionDetails>
      </Accordion>
    </Box>
  );
};
