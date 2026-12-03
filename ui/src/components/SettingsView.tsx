import React, { useEffect, useRef, useState } from 'react';
import {
  Box,
  Button,
  Checkbox,
  Chip,
  Divider,
  FormControlLabel,
  IconButton,
  MenuItem,
  Select,
  Switch,
  TextField,
  Typography,
} from '@mui/material';
import AddOutlinedIcon from '@mui/icons-material/AddOutlined';
import DeleteOutlineIcon from '@mui/icons-material/DeleteOutline';
import RefreshOutlinedIcon from '@mui/icons-material/RefreshOutlined';
import TableRowsOutlinedIcon from '@mui/icons-material/TableRowsOutlined';
import AccountTreeOutlinedIcon from '@mui/icons-material/AccountTreeOutlined';
import DescriptionOutlinedIcon from '@mui/icons-material/DescriptionOutlined';
import { computeEffectiveModelPool, configuredFallbackModels } from '../api/prismClient';
import { BusyButton } from './BusyButton';
import { AutomationSettingsSection } from './AutomationSettingsSection';
import { PermissionsSettingsSection } from './PermissionsSettingsSection';
import { AgentsSettingsSection } from './AgentsSettingsSection';
import { PromptFilesSection } from './PromptFilesSection';
import { WorkflowSettingsSection } from './WorkflowSettingsSection';
import { StateStepOptions } from './StateStepOptions';
import { WindowSettingsSection } from './WindowSettingsSection';
import type { FacetTokens } from '../theme/facetTheme';
import type {
  AgentSpecFile,
  ModelCatalog,
  ModelCheckReport,
  ModelsConfig,
  PrismConfig,
  ReleaseMilestone,
  StandupReviewConfig,
  StateDefinition,
  ThemeMode,
  TransitionPolicy,
} from '../types/prism';
import type { ReviewGenerationReport } from '../api/prismClient';

interface SettingsViewProps {
  tokens: FacetTokens;
  themeMode: ThemeMode;
  workspaceRoot: string;
  config: PrismConfig;
  modelCatalog: ModelCatalog | null;
  agentSpecs: AgentSpecFile[];
  milestones?: ReleaseMilestone[];
  onSaveFullConfig: (config: PrismConfig) => Promise<void>;
  onSaveStandupConfig: (standup: StandupReviewConfig) => Promise<void>;
  onGenerateStandupReview?: (milestoneId: string) => Promise<ReviewGenerationReport>;
  onSaveAgentSpec: (relativePath: string, content: string) => Promise<void>;
  onRefreshModels: (harnessOverride?: string) => Promise<ModelCatalog | null>;
  onCheckModelEndpoint: (model: string) => Promise<ModelCheckReport>;
  onToggleTheme: () => void;
  onClose: () => void;
}

const HARNESS_OPTIONS = [
  'opencode',
  'pi',
  'claude',
  'antigravity',
  'codex',
  'custom',
];

const KNOWN_SKILLS = [
  'prism-orchestrator-cli',
  'grill-me',
  'to-spec',
  'to-tickets',
  'facet-ui-audit',
];

const KNOWN_MCPS = ['filesystem', 'git-audit', 'playwright-e2e', 'sqlite'];

const POLICY_OPTIONS: { value: TransitionPolicy; label: string; description: string }[] = [
  {
    value: 'back_any_forward_one',
    label: 'Back any, forward one (Recommended)',
    description: 'Advance strictly +1 forward through gates; regress to any earlier state.',
  },
  {
    value: 'next_previous_only',
    label: 'Next / previous only',
    description: 'Strict linear stepping: only +1 forward or -1 backward.',
  },
  {
    value: 'to_any',
    label: 'To any state',
    description: 'Unrestricted transition graph between all configured states.',
  },
];

const DEFAULT_STANDUP: StandupReviewConfig = {
  enabled: false,
  tts_engine: 'kokoro',
  tts_voice: 'af_heart',
  output_dir: '.prism/reviews',
  require_all_milestone_slices: true,
};

const DEFAULT_MODELS: ModelsConfig = {
  allowed: [],
  denied: [],
  aliases: {},
  list_models_command: null,
  endpoints: {},
};

const TIER_ALIAS_KEYS = [
  'planning',
  'fast',
  'balanced',
  'reasoning',
  'e2e_vision',
] as const;

function parseCommaList(raw: string): string[] {
  return raw
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean);
}

/** The ribbon's Settings commands reach this page through two window events (the page owns its
 *  draft): the ribbon sends `save` / `discard`, the page reports whether it has unsaved changes. */
export const SETTINGS_COMMAND_EVENT = 'prism:settings-command';
export const SETTINGS_STATE_EVENT = 'prism:settings-state';

export const SettingsView: React.FC<SettingsViewProps> = ({
  tokens,
  themeMode,
  workspaceRoot,
  config,
  modelCatalog,
  agentSpecs,
  milestones = [],
  onSaveFullConfig,
  onSaveStandupConfig,
  onGenerateStandupReview,
  onSaveAgentSpec,
  onRefreshModels,
  onCheckModelEndpoint,
  onToggleTheme,
  onClose,
}) => {
  const [draft, setDraft] = useState<PrismConfig>(() => structuredClone(config));
  const [savedBanner, setSavedBanner] = useState(false);
  const [standupSaved, setStandupSaved] = useState(false);
  const [selectedReviewMilestone, setSelectedReviewMilestone] = useState<string>(
    () => milestones[0]?.id ?? '',
  );
  const [generatingReview, setGeneratingReview] = useState(false);
  const [reviewGenResult, setReviewGenResult] = useState<string | null>(null);
  const [reviewGenError, setReviewGenError] = useState<string | null>(null);

  // [models] policy & discovery controls
  const [allowedInput, setAllowedInput] = useState<string>(() =>
    (config.models?.allowed ?? []).join(', '),
  );
  const [deniedInput, setDeniedInput] = useState<string>(() =>
    (config.models?.denied ?? []).join(', '),
  );
  const [listCmdInput, setListCmdInput] = useState<string>(() =>
    (config.models?.list_models_command ?? []).join(' '),
  );
  const [refreshingModels, setRefreshingModels] = useState(false);
  const [savingConfig, setSavingConfig] = useState(false);
  const [checkingEndpoint, setCheckingEndpoint] = useState<string | null>(null);
  const [endpointCheckResult, setEndpointCheckResult] =
    useState<ModelCheckReport | null>(null);

  // Context limit add row
  const [newModelKey, setNewModelKey] = useState('');
  const [newModelLimit, setNewModelLimit] = useState('128000');

  // State machine editor controls
  const [activeMachine, setActiveMachine] = useState<'planning' | 'implementation'>(
    'planning',
  );
  const [smViewMode, setSmViewMode] = useState<'tabular' | 'diagram'>('tabular');
  const [selectedDiagramStateId, setSelectedDiagramStateId] = useState<string | null>(
    null,
  );

  // Agent spec editor controls
  const [selectedSpecPath, setSelectedSpecPath] = useState<string>(
    agentSpecs[0]?.relative_path ?? '',
  );
  const [specDraftContent, setSpecDraftContent] = useState<string>(
    agentSpecs[0]?.content ?? '',
  );
  const [specSaved, setSpecSaved] = useState(false);

  useEffect(() => {
    setDraft(structuredClone(config));
    setAllowedInput((config.models?.allowed ?? []).join(', '));
    setDeniedInput((config.models?.denied ?? []).join(', '));
    setListCmdInput((config.models?.list_models_command ?? []).join(' '));
    setEndpointCheckResult(null);
    // Reset draft only when switching workspaces; avoid clobbering unsaved edits
    // when standup_review saves independently.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [workspaceRoot]);

  useEffect(() => {
    if (agentSpecs.length > 0 && !agentSpecs.some((s) => s.relative_path === selectedSpecPath)) {
      setSelectedSpecPath(agentSpecs[0].relative_path);
      setSpecDraftContent(agentSpecs[0].content);
    }
  }, [agentSpecs, selectedSpecPath]);

  const standupDraft: StandupReviewConfig = draft.standup_review ?? DEFAULT_STANDUP;
  const modelsDraft: ModelsConfig = draft.models ?? DEFAULT_MODELS;
  const currentMachine = draft.state_machines[activeMachine];

  const updateModelsDraft = (updater: (prev: ModelsConfig) => ModelsConfig) => {
    setSavedBanner(false);
    setDraft((prev) => ({
      ...prev,
      models: updater(prev.models ?? structuredClone(DEFAULT_MODELS)),
    }));
  };

  const discoveredCandidates =
    modelCatalog && modelCatalog.discovered_models.length > 0
      ? modelCatalog.discovered_models
      : configuredFallbackModels(draft);
  const effectivePoolPreview = computeEffectiveModelPool(
    modelsDraft,
    discoveredCandidates,
  );

  const handleRefreshModelsClick = async () => {
    setRefreshingModels(true);
    try {
      await onRefreshModels(draft.harness.active);
    } finally {
      setRefreshingModels(false);
    }
  };

  const handleCheckEndpointClick = async (modelKey: string) => {
    setCheckingEndpoint(modelKey);
    try {
      const report = await onCheckModelEndpoint(modelKey);
      setEndpointCheckResult(report);
    } finally {
      setCheckingEndpoint(null);
    }
  };

  const updateStandupDraft = (next: StandupReviewConfig) => {
    setDraft((prev) => ({ ...prev, standup_review: next }));
  };

  const handleSaveAll = async () => {
    setSavingConfig(true);
    try {
      await onSaveFullConfig(draft);
      setSavedBanner(true);
    } finally {
      setSavingConfig(false);
    }
  };

  const handleSaveStandupOnly = async (next: StandupReviewConfig) => {
    updateStandupDraft(next);
    await onSaveStandupConfig(next);
    setStandupSaved(true);
  };

  const toggleSkill = (skill: string) => {
    setSavedBanner(false);
    setDraft((prev) => {
      const has = prev.harness.skills.includes(skill);
      return {
        ...prev,
        harness: {
          ...prev.harness,
          skills: has
            ? prev.harness.skills.filter((s) => s !== skill)
            : [...prev.harness.skills, skill],
        },
      };
    });
  };

  const toggleMcp = (mcp: string) => {
    setSavedBanner(false);
    setDraft((prev) => {
      const has = prev.harness.mcp_servers.includes(mcp);
      return {
        ...prev,
        harness: {
          ...prev.harness,
          mcp_servers: has
            ? prev.harness.mcp_servers.filter((m) => m !== mcp)
            : [...prev.harness.mcp_servers, mcp],
        },
      };
    });
  };

  const updateStateRow = (index: number, patch: Partial<StateDefinition>) => {
    setSavedBanner(false);
    setDraft((prev) => {
      const machine = prev.state_machines[activeMachine];
      const nextStates = machine.states.map((st, idx) =>
        idx === index ? { ...st, ...patch } : st,
      );
      return {
        ...prev,
        state_machines: {
          ...prev.state_machines,
          [activeMachine]: { ...machine, states: nextStates },
        },
      };
    });
  };

  const addStateRow = () => {
    setSavedBanner(false);
    setDraft((prev) => {
      const machine = prev.state_machines[activeMachine];
      const nextIdx = machine.states.length + 1;
      const nextState: StateDefinition = {
        id: `${activeMachine}_step_${nextIdx}`,
        label: `Custom step ${nextIdx}`,
        agent_spec: null,
        required_commands: [],
      };
      return {
        ...prev,
        state_machines: {
          ...prev.state_machines,
          [activeMachine]: {
            ...machine,
            states: [...machine.states, nextState],
          },
        },
      };
    });
  };

  const removeStateRow = (index: number) => {
    if (currentMachine.states.length <= 1) return;
    setSavedBanner(false);
    setDraft((prev) => {
      const machine = prev.state_machines[activeMachine];
      return {
        ...prev,
        state_machines: {
          ...prev.state_machines,
          [activeMachine]: {
            ...machine,
            states: machine.states.filter((_, idx) => idx !== index),
          },
        },
      };
    });
  };

  const handleSelectSpec = (spec: AgentSpecFile) => {
    setSelectedSpecPath(spec.relative_path);
    setSpecDraftContent(spec.content);
    setSpecSaved(false);
  };

  const handleSaveSpec = async () => {
    if (!selectedSpecPath || !specDraftContent.trim()) return;
    await onSaveAgentSpec(selectedSpecPath, specDraftContent);
    setSpecSaved(true);
  };

  const sectionCardSx = {
    p: 2.5,
    bgcolor: tokens.panelBg,
    border: `1px solid ${tokens.border}`,
    borderRadius: '3px',
    display: 'flex',
    flexDirection: 'column',
    gap: 1.5,
  };

  const dirty = JSON.stringify(draft) !== JSON.stringify(config);
  const latestCommands = useRef({
    save: () => {},
    discard: () => {},
  });
  latestCommands.current = {
    save: () => void handleSaveAll(),
    discard: () => {
      setDraft(structuredClone(config));
      setAllowedInput((config.models?.allowed ?? []).join(', '));
      setDeniedInput((config.models?.denied ?? []).join(', '));
      setListCmdInput((config.models?.list_models_command ?? []).join(' '));
      setSavedBanner(false);
    },
  };
  useEffect(() => {
    const onCommand = (e: Event) => {
      const kind = (e as CustomEvent<'save' | 'discard'>).detail;
      if (kind === 'save') latestCommands.current.save();
      else if (kind === 'discard') latestCommands.current.discard();
    };
    window.addEventListener(SETTINGS_COMMAND_EVENT, onCommand);
    return () => window.removeEventListener(SETTINGS_COMMAND_EVENT, onCommand);
  }, []);
  useEffect(() => {
    window.dispatchEvent(new CustomEvent(SETTINGS_STATE_EVENT, { detail: { dirty } }));
  }, [dirty]);
  useEffect(
    () => () => {
      window.dispatchEvent(new CustomEvent(SETTINGS_STATE_EVENT, { detail: { dirty: false } }));
    },
    [],
  );

  const allSkills = [...new Set([...KNOWN_SKILLS, ...draft.harness.skills])];
  const allMcps = [...new Set([...KNOWN_MCPS, ...draft.harness.mcp_servers])];
  const contextLimitEntries = Object.entries(draft.context_limits).sort(([a], [b]) =>
    a === 'default' ? -1 : b === 'default' ? 1 : a.localeCompare(b),
  );

  const selectedDiagramState =
    currentMachine.states.find((s) => s.id === selectedDiagramStateId) ??
    currentMachine.states[0] ??
    null;

  return (
    <Box
      data-testid="settings-dialog"
      role="region"
      aria-label="PRISM Settings"
      sx={{
        height: '100%',
        overflowY: 'auto',
        p: 3,
        bgcolor: tokens.contentBg,
        color: tokens.textPrimary,
      }}
    >
      <Box
        data-testid="settings-view"
        sx={{
          maxWidth: 1020,
          mx: 'auto',
          display: 'flex',
          flexDirection: 'column',
          gap: 2.5,
          pb: 4,
        }}
      >
        {/* Top Header */}
        <Box
          sx={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            flexWrap: 'wrap',
            gap: 1.5,
            pb: 1.5,
            borderBottom: `1px solid ${tokens.border}`,
          }}
        >
          <Box>
            <Typography sx={{ fontSize: '15px', fontWeight: 700 }}>
              PRISM Settings (prism.config.toml)
            </Typography>
            <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
              Configure pluggable harness, model context ceilings, dual state machines, agent specs, and stand-up review reels.
            </Typography>
          </Box>
          <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
            {savedBanner && (
              <Typography
                data-testid="settings-saved-badge"
                sx={{ fontSize: '12px', color: 'var(--prism-status-ok-fg)', fontWeight: 600 }}
              >
                Config saved
              </Typography>
            )}
            <BusyButton
              variant="contained"
              size="small"
              data-testid="settings-save-all-btn"
              busy={savingConfig}
              busyLabel="Saving…"
              onClick={() => void handleSaveAll()}
            >
              Save configuration
            </BusyButton>
            <Button variant="outlined" size="small" onClick={onToggleTheme}>
              {themeMode === 'dark' ? 'Light theme' : 'Dark theme'}
            </Button>
            <Button variant="outlined" size="small" onClick={onClose}>
              Close
            </Button>
          </Box>
        </Box>

        {/* 1. Harness, Skills & MCP Servers */}
        <Box sx={sectionCardSx} data-testid="settings-section-harness">
          <Typography sx={{ fontSize: '13px', fontWeight: 700 }}>
            Pluggable harness, project-scoped Skills &amp; MCP servers
          </Typography>

          <Box sx={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 2 }}>
            <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.75 }}>
              <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                Active harness
              </Typography>
              <Select
                size="small"
                value={draft.harness.active}
                data-testid="settings-harness-select"
                onChange={(e) => {
                  setSavedBanner(false);
                  setDraft((prev) => ({
                    ...prev,
                    harness: { ...prev.harness, active: String(e.target.value) },
                  }));
                }}
                sx={{ height: 30, fontSize: '12px' }}
              >
                {HARNESS_OPTIONS.map((h) => (
                  <MenuItem key={h} value={h} sx={{ fontSize: '12px' }}>
                    {h}
                  </MenuItem>
                ))}
              </Select>
            </Box>

            <TextField
              label="Optional explicit binary path"
              size="small"
              value={draft.harness.binary_path ?? ''}
              placeholder="/usr/local/bin/opencode"
              onChange={(e) => {
                setSavedBanner(false);
                const val = e.target.value.trim();
                setDraft((prev) => ({
                  ...prev,
                  harness: { ...prev.harness, binary_path: val ? val : null },
                }));
              }}
              InputLabelProps={{ sx: { fontSize: '12px' } }}
            />
          </Box>

          <Box sx={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 2 }}>
            <Box
              sx={{
                p: 1.5,
                bgcolor: tokens.contentBg,
                border: `1px solid ${tokens.border}`,
                borderRadius: '3px',
              }}
            >
              <Typography sx={{ fontSize: '12px', fontWeight: 600, mb: 0.5 }}>
                Project-scoped Skills
              </Typography>
              <Box sx={{ display: 'flex', flexWrap: 'wrap', gap: 0.5 }}>
                {allSkills.map((skill) => (
                  <FormControlLabel
                    key={skill}
                    sx={{ mr: 1.5 }}
                    control={
                      <Checkbox
                        size="small"
                        checked={draft.harness.skills.includes(skill)}
                        onChange={() => toggleSkill(skill)}
                        inputProps={{ 'data-testid': `settings-skill-${skill}` } as React.InputHTMLAttributes<HTMLInputElement>}
                      />
                    }
                    label={<Typography sx={{ fontSize: '12px' }}>{skill}</Typography>}
                  />
                ))}
              </Box>
            </Box>

            <Box
              sx={{
                p: 1.5,
                bgcolor: tokens.contentBg,
                border: `1px solid ${tokens.border}`,
                borderRadius: '3px',
              }}
            >
              <Typography sx={{ fontSize: '12px', fontWeight: 600, mb: 0.5 }}>
                Registered MCP servers
              </Typography>
              <Box sx={{ display: 'flex', flexWrap: 'wrap', gap: 0.5 }}>
                {allMcps.map((mcp) => (
                  <FormControlLabel
                    key={mcp}
                    sx={{ mr: 1.5 }}
                    control={
                      <Checkbox
                        size="small"
                        checked={draft.harness.mcp_servers.includes(mcp)}
                        onChange={() => toggleMcp(mcp)}
                        inputProps={{ 'data-testid': `settings-mcp-${mcp}` } as React.InputHTMLAttributes<HTMLInputElement>}
                      />
                    }
                    label={<Typography sx={{ fontSize: '12px' }}>{mcp}</Typography>}
                  />
                ))}
              </Box>
            </Box>
          </Box>
        </Box>

        {/* 2. Model Discovery, Policy, Tier Aliases & Endpoints ([models]) */}
        <Box sx={sectionCardSx} data-testid="settings-section-models">
          <Box
            sx={{
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              flexWrap: 'wrap',
              gap: 1,
            }}
          >
            <Box>
              <Typography sx={{ fontSize: '13px', fontWeight: 700 }}>
                Model discovery, policy &amp; tier aliases ([models])
              </Typography>
              <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                Deterministic pool: <code>(discovered ∩ allowed) − denied</code>. Empty allowlist permits all discovered models.
              </Typography>
            </Box>
            <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
              <Chip
                size="small"
                data-testid="settings-models-verification-badge"
                label={
                  modelCatalog?.verified
                    ? 'Verified'
                    : modelCatalog?.from_cache
                      ? 'Cached (unverified)'
                      : 'Unverified (fallback)'
                }
                sx={{
                  height: 22,
                  fontSize: '12px',
                  fontWeight: 600,
                  bgcolor: tokens.contentBg,
                  color: modelCatalog?.verified ? 'var(--prism-status-ok-fg)' : tokens.textMuted,
                  border: `1px solid ${tokens.border}`,
                }}
              />
              <BusyButton
                size="small"
                variant="outlined"
                data-testid="settings-refresh-models-btn"
                busy={refreshingModels}
                busyLabel="Refreshing…"
                startIcon={<RefreshOutlinedIcon sx={{ fontSize: 15 }} />}
                onClick={() => void handleRefreshModelsClick()}
              >
                Refresh models
              </BusyButton>
            </Box>
          </Box>

          {/* Effective selectable pool preview */}
          <Box
            data-testid="settings-effective-models-pool"
            sx={{
              p: 1.5,
              bgcolor: tokens.contentBg,
              border: `1px solid ${tokens.border}`,
              borderRadius: '3px',
              display: 'flex',
              flexDirection: 'column',
              gap: 1,
            }}
          >
            <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>
              Effective selectable pool ({effectivePoolPreview.length})
            </Typography>
            <Box sx={{ display: 'flex', flexWrap: 'wrap', gap: 0.75 }}>
              {effectivePoolPreview.length === 0 ? (
                <Typography sx={{ fontSize: '12px', color: 'var(--prism-status-error-fg)' }}>
                  No models pass the current allowlist/denylist rules.
                </Typography>
              ) : (
                effectivePoolPreview.map((model) => (
                  <Chip
                    key={model}
                    size="small"
                    label={model}
                    data-testid={`settings-effective-model-${model}`}
                    sx={{
                      height: 20,
                      fontSize: '12px',
                      bgcolor: tokens.panelBg,
                      color: tokens.textPrimary,
                      border: `1px solid ${tokens.border}`,
                    }}
                  />
                ))
              )}
            </Box>
          </Box>

          {/* Planning Mode & Execution model selectors (populated from effective pool) */}
          <Box sx={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 2 }}>
            <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.75 }}>
              <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                Planning mode default model
              </Typography>
              <Select
                size="small"
                value={draft.planning.default_model}
                data-testid="settings-planning-model-select"
                onChange={(e) => {
                  setSavedBanner(false);
                  setDraft((prev) => ({
                    ...prev,
                    planning: {
                      ...prev.planning,
                      default_model: String(e.target.value),
                    },
                  }));
                }}
                sx={{ height: 30, fontSize: '12px' }}
              >
                {!effectivePoolPreview.includes(draft.planning.default_model) && (
                  <MenuItem
                    value={draft.planning.default_model}
                    disabled
                    sx={{ fontSize: '12px' }}
                  >
                    {draft.planning.default_model} (not in effective pool)
                  </MenuItem>
                )}
                {effectivePoolPreview.map((m) => (
                  <MenuItem key={m} value={m} sx={{ fontSize: '12px' }}>
                    {m}
                  </MenuItem>
                ))}
              </Select>
            </Box>

            <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.75 }}>
              <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                Default execution model
              </Typography>
              <Select
                size="small"
                value={draft.planning.default_execution_model}
                data-testid="settings-execution-model-select"
                onChange={(e) => {
                  setSavedBanner(false);
                  setDraft((prev) => ({
                    ...prev,
                    planning: {
                      ...prev.planning,
                      default_execution_model: String(e.target.value),
                    },
                  }));
                }}
                sx={{ height: 30, fontSize: '12px' }}
              >
                {!effectivePoolPreview.includes(
                  draft.planning.default_execution_model,
                ) && (
                  <MenuItem
                    value={draft.planning.default_execution_model}
                    disabled
                    sx={{ fontSize: '12px' }}
                  >
                    {draft.planning.default_execution_model} (not in effective pool)
                  </MenuItem>
                )}
                {effectivePoolPreview.map((m) => (
                  <MenuItem key={m} value={m} sx={{ fontSize: '12px' }}>
                    {m}
                  </MenuItem>
                ))}
              </Select>
            </Box>
          </Box>

          {/* Allowlist & Denylist policy inputs */}
          <Box sx={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 2 }}>
            <TextField
              label="Allowed models (comma-separated; blank = all)"
              size="small"
              value={allowedInput}
              placeholder="claude-sonnet-5.5, inkling-2-mini"
              onChange={(e) => {
                const raw = e.target.value;
                setAllowedInput(raw);
                updateModelsDraft((prev) => ({
                  ...prev,
                  allowed: parseCommaList(raw),
                }));
              }}
              inputProps={{ 'data-testid': 'settings-models-allowed' }}
              InputLabelProps={{ sx: { fontSize: '12px' } }}
            />
            <TextField
              label="Denied models (comma-separated)"
              size="small"
              value={deniedInput}
              placeholder="local-qwen"
              onChange={(e) => {
                const raw = e.target.value;
                setDeniedInput(raw);
                updateModelsDraft((prev) => ({
                  ...prev,
                  denied: parseCommaList(raw),
                }));
              }}
              inputProps={{ 'data-testid': 'settings-models-denied' }}
              InputLabelProps={{ sx: { fontSize: '12px' } }}
            />
          </Box>

          {/* Logical tier aliases */}
          <Box
            sx={{
              p: 1.5,
              bgcolor: tokens.contentBg,
              border: `1px solid ${tokens.border}`,
              borderRadius: '3px',
              display: 'flex',
              flexDirection: 'column',
              gap: 1.25,
            }}
          >
            <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>
              Logical tier aliases ([models.aliases])
            </Typography>
            <Box
              sx={{
                display: 'grid',
                gridTemplateColumns: 'repeat(auto-fill, minmax(180px, 1fr))',
                gap: 1.25,
              }}
            >
              {TIER_ALIAS_KEYS.map((tier) => (
                <TextField
                  key={tier}
                  label={tier}
                  size="small"
                  value={modelsDraft.aliases[tier] ?? ''}
                  placeholder="target model ID"
                  onChange={(e) => {
                    const val = e.target.value;
                    updateModelsDraft((prev) => {
                      const nextAliases = { ...prev.aliases };
                      if (val.trim()) {
                        nextAliases[tier] = val.trim();
                      } else {
                        delete nextAliases[tier];
                      }
                      return { ...prev, aliases: nextAliases };
                    });
                  }}
                  inputProps={{ 'data-testid': `settings-alias-${tier}` }}
                  InputLabelProps={{ sx: { fontSize: '12px' } }}
                />
              ))}
            </Box>
          </Box>

          {/* Optional custom list_models_command */}
          <TextField
            label="Custom harness list_models_command (space-separated tokens, optional)"
            size="small"
            fullWidth
            value={listCmdInput}
            placeholder="my-harness models --json"
            onChange={(e) => {
              const raw = e.target.value;
              setListCmdInput(raw);
              const tokensList = raw
                .split(/\s+/)
                .map((t) => t.trim())
                .filter(Boolean);
              updateModelsDraft((prev) => ({
                ...prev,
                list_models_command: tokensList.length > 0 ? tokensList : null,
              }));
            }}
            inputProps={{ 'data-testid': 'settings-models-list-cmd' }}
            InputLabelProps={{ sx: { fontSize: '12px' } }}
          />

          {/* Configured Endpoints & Pre-flight Check */}
          {Object.keys(modelsDraft.endpoints).length > 0 && (
            <Box
              sx={{
                p: 1.5,
                bgcolor: tokens.contentBg,
                border: `1px solid ${tokens.border}`,
                borderRadius: '3px',
                display: 'flex',
                flexDirection: 'column',
                gap: 1,
              }}
            >
              <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>
                Configured model endpoints ([models.endpoints.*])
              </Typography>
              {Object.entries(modelsDraft.endpoints)
                .sort(([a], [b]) => a.localeCompare(b))
                .map(([key, ep]) => (
                  <Box
                    key={key}
                    data-testid={`settings-endpoint-row-${key}`}
                    sx={{
                      display: 'flex',
                      alignItems: 'center',
                      justifyContent: 'space-between',
                      flexWrap: 'wrap',
                      gap: 1,
                      p: 1,
                      bgcolor: tokens.panelBg,
                      border: `1px solid ${tokens.border}`,
                      borderRadius: '3px',
                    }}
                  >
                    <Box>
                      <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>
                        {key} {ep.display_name ? `— ${ep.display_name}` : ''}
                      </Typography>
                      <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                        {ep.base_url} · model: <code>{ep.model}</code>
                      </Typography>
                    </Box>
                    <BusyButton
                      size="small"
                      variant="outlined"
                      data-testid={`settings-check-endpoint-${key}`}
                      busy={checkingEndpoint === key}
                      busyLabel="Checking…"
                      onClick={() => void handleCheckEndpointClick(key)}
                    >
                      Check endpoint
                    </BusyButton>
                  </Box>
                ))}
              {endpointCheckResult && (
                <Typography
                  data-testid="settings-endpoint-check-result"
                  sx={{
                    fontSize: '12px',
                    color: endpointCheckResult.ok ? 'var(--prism-status-ok-fg)' : 'var(--prism-status-error-fg)',
                  }}
                >
                  [{endpointCheckResult.resolved_model}] {endpointCheckResult.message}
                </Typography>
              )}
            </Box>
          )}
        </Box>

        <WindowSettingsSection tokens={tokens} sectionSx={sectionCardSx} />

        <WorkflowSettingsSection
          tokens={tokens}
          workspaceRoot={workspaceRoot}
          sectionSx={sectionCardSx}
        />

        <PromptFilesSection
          tokens={tokens}
          workspaceRoot={workspaceRoot}
          sectionSx={sectionCardSx}
        />

        <AgentsSettingsSection
          tokens={tokens}
          availableModels={effectivePoolPreview}
          draft={draft}
          setDraft={(update) => {
            setSavedBanner(false);
            setDraft(update);
          }}
          sectionSx={sectionCardSx}
        />

        <PermissionsSettingsSection
          tokens={tokens}
          workspaceRoot={workspaceRoot}
          draft={draft}
          setDraft={(update) => {
            setSavedBanner(false);
            setDraft(update);
          }}
          sectionSx={sectionCardSx}
        />

        <AutomationSettingsSection
          tokens={tokens}
          draft={draft}
          setDraft={(update) => {
            setSavedBanner(false);
            setDraft(update);
          }}
          sectionSx={sectionCardSx}
        />

        {/* 3. Model-Aware Context Limits ([context_limits]) */}
        <Box sx={sectionCardSx} data-testid="settings-section-context-limits">
          <Typography sx={{ fontSize: '13px', fontWeight: 700 }}>
            Model-aware context limits ([context_limits])
          </Typography>
          <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
            Token ceilings used by the Inspector and Engineering Audit panel to flag context pressure before pricing cliffs.
          </Typography>

          <Box
            sx={{
              display: 'grid',
              gridTemplateColumns: 'repeat(auto-fill, minmax(220px, 1fr))',
              gap: 1.5,
            }}
          >
            {contextLimitEntries.map(([model, limit]) => (
              <TextField
                key={model}
                label={model}
                size="small"
                type="number"
                value={limit}
                onChange={(e) => {
                  const parsed = Math.max(1000, Number(e.target.value) || 0);
                  setSavedBanner(false);
                  setDraft((prev) => ({
                    ...prev,
                    context_limits: { ...prev.context_limits, [model]: parsed },
                  }));
                }}
                inputProps={{
                  step: 4000,
                  'data-testid': `settings-limit-${model}`,
                }}
                InputLabelProps={{ sx: { fontSize: '12px' } }}
              />
            ))}
          </Box>

          <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.5 }}>
            <TextField
              size="small"
              placeholder="Add model key (e.g. gpt-5-mini)"
              value={newModelKey}
              onChange={(e) => setNewModelKey(e.target.value)}
              sx={{ width: 220 }}
            />
            <TextField
              size="small"
              type="number"
              value={newModelLimit}
              onChange={(e) => setNewModelLimit(e.target.value)}
              sx={{ width: 130 }}
            />
            <Button
              size="small"
              variant="outlined"
              startIcon={<AddOutlinedIcon sx={{ fontSize: 15 }} />}
              disabled={!newModelKey.trim()}
              onClick={() => {
                const key = newModelKey.trim();
                const val = Math.max(1000, Number(newModelLimit) || 100000);
                setDraft((prev) => ({
                  ...prev,
                  context_limits: { ...prev.context_limits, [key]: val },
                }));
                setNewModelKey('');
                setSavedBanner(false);
              }}
            >
              Add limit
            </Button>
          </Box>
        </Box>

        {/* 3. Dual State Machine Editor (Tabular + Interactive Diagram) */}
        <Box sx={sectionCardSx} data-testid="settings-section-state-machines">
          <Box
            sx={{
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              flexWrap: 'wrap',
              gap: 1.5,
            }}
          >
            <Typography sx={{ fontSize: '13px', fontWeight: 700 }}>
              Dual state machine editor (Planning + Implementation)
            </Typography>

            <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
              {/* Machine selector */}
              <Button
                size="small"
                variant={activeMachine === 'planning' ? 'contained' : 'outlined'}
                data-testid="sm-machine-planning"
                onClick={() => {
                  setActiveMachine('planning');
                  setSelectedDiagramStateId(null);
                }}
              >
                Planning ({draft.state_machines.planning.states.length})
              </Button>
              <Button
                size="small"
                variant={activeMachine === 'implementation' ? 'contained' : 'outlined'}
                data-testid="sm-machine-implementation"
                onClick={() => {
                  setActiveMachine('implementation');
                  setSelectedDiagramStateId(null);
                }}
              >
                Implementation ({draft.state_machines.implementation.states.length})
              </Button>

              <Divider orientation="vertical" flexItem sx={{ mx: 0.5, borderColor: tokens.border }} />

              {/* View mode toggle: Tabular vs State Diagram */}
              <Button
                size="small"
                variant={smViewMode === 'tabular' ? 'contained' : 'outlined'}
                startIcon={<TableRowsOutlinedIcon sx={{ fontSize: 15 }} />}
                data-testid="sm-mode-tabular"
                onClick={() => setSmViewMode('tabular')}
              >
                Tabular editor
              </Button>
              <Button
                size="small"
                variant={smViewMode === 'diagram' ? 'contained' : 'outlined'}
                startIcon={<AccountTreeOutlinedIcon sx={{ fontSize: 15 }} />}
                data-testid="sm-mode-diagram"
                onClick={() => setSmViewMode('diagram')}
              >
                State diagram
              </Button>
            </Box>
          </Box>

          {/* Transition Policy Preset */}
          <Box
            sx={{
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              flexWrap: 'wrap',
              gap: 1.5,
              p: 1.5,
              bgcolor: tokens.contentBg,
              border: `1px solid ${tokens.border}`,
              borderRadius: '3px',
            }}
          >
            <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.5 }}>
              <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>
                Transition policy preset:
              </Typography>
              <Select
                size="small"
                value={currentMachine.policy}
                data-testid="sm-policy-select"
                onChange={(e) => {
                  setSavedBanner(false);
                  const nextPolicy = e.target.value as TransitionPolicy;
                  setDraft((prev) => ({
                    ...prev,
                    state_machines: {
                      ...prev.state_machines,
                      [activeMachine]: {
                        ...prev.state_machines[activeMachine],
                        policy: nextPolicy,
                      },
                    },
                  }));
                }}
                sx={{ minWidth: 240, height: 28, fontSize: '12px' }}
              >
                {POLICY_OPTIONS.map((p) => (
                  <MenuItem key={p.value} value={p.value} sx={{ fontSize: '12px' }}>
                    {p.label}
                  </MenuItem>
                ))}
              </Select>
            </Box>
            <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
              {POLICY_OPTIONS.find((p) => p.value === currentMachine.policy)?.description}
            </Typography>
          </Box>

          {smViewMode === 'tabular' ? (
            <Box data-testid="sm-tabular-editor" sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
              {currentMachine.states.map((st, idx) => (
                <React.Fragment key={`${activeMachine}-${idx}`}>
                <Box
                  sx={{
                    display: 'grid',
                    gridTemplateColumns: '28px 150px 1fr 1fr 32px',
                    gap: 1,
                    alignItems: 'center',
                    p: 1,
                    bgcolor: tokens.contentBg,
                    border: `1px solid ${tokens.border}`,
                    borderRadius: '3px',
                  }}
                >
                  <Typography sx={{ fontSize: '12px', fontWeight: 700, color: tokens.textMuted, textAlign: 'center' }}>
                    {idx + 1}
                  </Typography>
                  <TextField
                    size="small"
                    label="State ID"
                    value={st.id}
                    onChange={(e) => updateStateRow(idx, { id: e.target.value })}
                    InputLabelProps={{ sx: { fontSize: '12px' } }}
                  />
                  <TextField
                    size="small"
                    label="Label"
                    value={st.label}
                    onChange={(e) => updateStateRow(idx, { label: e.target.value })}
                    InputLabelProps={{ sx: { fontSize: '12px' } }}
                  />
                  <TextField
                    size="small"
                    label="Agent spec (blank = human gate)"
                    value={st.agent_spec ?? ''}
                    onChange={(e) =>
                      updateStateRow(idx, {
                        agent_spec: e.target.value.trim() ? e.target.value : null,
                      })
                    }
                    InputLabelProps={{ sx: { fontSize: '12px' } }}
                  />
                  <IconButton
                    size="small"
                    aria-label={`Remove state ${st.id}`}
                    disabled={currentMachine.states.length <= 1}
                    onClick={() => removeStateRow(idx)}
                  >
                    <DeleteOutlineIcon sx={{ fontSize: 16 }} />
                  </IconButton>
                </Box>
                {activeMachine === 'implementation' && (
                  <StateStepOptions
                    tokens={tokens}
                    state={st}
                    otherStateIds={currentMachine.states
                      .filter((_, other) => other !== idx)
                      .map((other) => other.id)}
                    onChange={(patch) => updateStateRow(idx, patch)}
                  />
                )}
                </React.Fragment>
              ))}
              <Box>
                <Button
                  size="small"
                  variant="outlined"
                  startIcon={<AddOutlinedIcon sx={{ fontSize: 15 }} />}
                  data-testid="sm-add-state-btn"
                  onClick={addStateRow}
                >
                  Add state
                </Button>
              </Box>
            </Box>
          ) : (
            <Box
              data-testid="sm-diagram-view"
              sx={{
                p: 2,
                bgcolor: tokens.contentBg,
                border: `1px solid ${tokens.border}`,
                borderRadius: '3px',
                display: 'flex',
                flexDirection: 'column',
                gap: 1.5,
              }}
            >
              <Box sx={{ overflowX: 'auto' }}>
                {(() => {
                  const nodeW = 160;
                  const nodeH = 48;
                  const gapX = 48;
                  const startX = 24;
                  const startY = 48;
                  const count = currentMachine.states.length;
                  const svgWidth = Math.max(640, startX * 2 + count * nodeW + (count - 1) * gapX);
                  const svgHeight = 148;
                  return (
                    <svg
                      width={svgWidth}
                      height={svgHeight}
                      role="img"
                      aria-label={`${activeMachine} state machine diagram`}
                    >
                      <defs>
                        <marker
                          id="sm-arrow"
                          markerWidth="8"
                          markerHeight="6"
                          refX="7"
                          refY="3"
                          orient="auto"
                        >
                          <polygon points="0 0, 8 3, 0 6" fill={tokens.accent} />
                        </marker>
                        <marker
                          id="sm-back-arrow"
                          markerWidth="8"
                          markerHeight="6"
                          refX="7"
                          refY="3"
                          orient="auto"
                        >
                          <polygon points="0 0, 8 3, 0 6" fill={tokens.textMuted} />
                        </marker>
                      </defs>

                      {/* Forward (+1) connectors */}
                      {currentMachine.states.slice(0, -1).map((st, idx) => {
                        const x1 = startX + idx * (nodeW + gapX) + nodeW;
                        const x2 = startX + (idx + 1) * (nodeW + gapX);
                        const y = startY + nodeH / 2;
                        return (
                          <path
                            key={`fwd-${st.id}`}
                            d={`M ${x1} ${y} H ${x2 - 4}`}
                            fill="none"
                            stroke={tokens.accent}
                            strokeWidth={2}
                            markerEnd="url(#sm-arrow)"
                          />
                        );
                      })}

                      {/* Policy-specific backward/jump connectors (orthogonal) */}
                      {currentMachine.policy === 'back_any_forward_one' &&
                        count > 1 &&
                        currentMachine.states.slice(1).map((st, idx) => {
                          const fromIdx = idx + 1;
                          const fromX = startX + fromIdx * (nodeW + gapX) + nodeW / 2;
                          const toX = startX + nodeW / 2;
                          const fromY = startY + nodeH;
                          const laneY = startY + nodeH + 18 + idx * 10;
                          return (
                            <path
                              key={`back-${st.id}`}
                              d={`M ${fromX} ${fromY} V ${laneY} H ${toX} V ${fromY + 4}`}
                              fill="none"
                              stroke={tokens.textMuted}
                              strokeDasharray="4 3"
                              strokeWidth={1.25}
                              markerEnd="url(#sm-back-arrow)"
                            />
                          );
                        })}

                      {currentMachine.policy === 'next_previous_only' &&
                        currentMachine.states.slice(1).map((st, idx) => {
                          const fromX = startX + (idx + 1) * (nodeW + gapX);
                          const toX = startX + idx * (nodeW + gapX) + nodeW;
                          const y = startY + nodeH / 2 + 12;
                          return (
                            <path
                              key={`prev-${st.id}`}
                              d={`M ${fromX} ${y} H ${toX + 4}`}
                              fill="none"
                              stroke={tokens.textMuted}
                              strokeDasharray="3 3"
                              strokeWidth={1.25}
                              markerEnd="url(#sm-back-arrow)"
                            />
                          );
                        })}

                      {currentMachine.policy === 'to_any' && count > 1 && (
                        <path
                          d={`M ${startX + nodeW / 2} ${startY} V 16 H ${
                            startX + (count - 1) * (nodeW + gapX) + nodeW / 2
                          } V ${startY - 4}`}
                          fill="none"
                          stroke="var(--prism-status-ok-fg)"
                          strokeDasharray="4 3"
                          strokeWidth={1.5}
                          markerEnd="url(#sm-arrow)"
                        />
                      )}

                      {/* Clickable state nodes */}
                      {currentMachine.states.map((st, idx) => {
                        const x = startX + idx * (nodeW + gapX);
                        const isSelected = selectedDiagramState?.id === st.id;
                        return (
                          <g
                            key={st.id}
                            data-testid={`sm-diagram-node-${st.id}`}
                            style={{ cursor: 'pointer' }}
                            onClick={() => setSelectedDiagramStateId(st.id)}
                          >
                            <rect
                              x={x}
                              y={startY}
                              width={nodeW}
                              height={nodeH}
                              rx={4}
                              fill={isSelected ? tokens.selectionBg : tokens.panelBg}
                              stroke={isSelected ? tokens.accent : tokens.border}
                              strokeWidth={isSelected ? 2 : 1}
                            />
                            <text
                              x={x + 10}
                              y={startY + 20}
                              fill={isSelected ? tokens.selectionFg : tokens.textPrimary}
                              fontSize="12"
                              fontWeight="700"
                            >
                              {st.id}
                            </text>
                            <text
                              x={x + 10}
                              y={startY + 36}
                              fill={isSelected ? tokens.selectionFg : tokens.textMuted}
                              fontSize="11"
                            >
                              {st.label.length > 22 ? `${st.label.slice(0, 21)}…` : st.label}
                            </text>
                          </g>
                        );
                      })}
                    </svg>
                  );
                })()}
              </Box>

              {selectedDiagramState && (
                <Box
                  sx={{
                    p: 1.5,
                    bgcolor: tokens.panelBg,
                    border: `1px solid ${tokens.border}`,
                    borderRadius: '3px',
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'space-between',
                    flexWrap: 'wrap',
                    gap: 1,
                  }}
                >
                  <Typography sx={{ fontSize: '12px' }}>
                    Selected state: <strong>{selectedDiagramState.label}</strong> (
                    <code>{selectedDiagramState.id}</code>) · Agent spec:{' '}
                    <code>{selectedDiagramState.agent_spec ?? 'Human approval gate'}</code>
                  </Typography>
                  <Chip
                    size="small"
                    label={`Policy: ${currentMachine.policy}`}
                    sx={{ height: 20, fontSize: '12px' }}
                  />
                </Box>
              )}
            </Box>
          )}
        </Box>

        {/* 4. Inline Agent Spec Viewer / Editor (.prism/agents/*.md) */}
        <Box sx={sectionCardSx} data-testid="settings-section-agent-specs">
          <Typography sx={{ fontSize: '13px', fontWeight: 700 }}>
            Agent specifications (.prism/agents/*.md)
          </Typography>
          <Box sx={{ display: 'grid', gridTemplateColumns: '220px 1fr', gap: 2 }}>
            <Box
              sx={{
                display: 'flex',
                flexDirection: 'column',
                gap: 0.5,
                p: 1,
                bgcolor: tokens.contentBg,
                border: `1px solid ${tokens.border}`,
                borderRadius: '3px',
                maxHeight: 220,
                overflowY: 'auto',
              }}
            >
              {agentSpecs.map((spec) => {
                const active = spec.relative_path === selectedSpecPath;
                return (
                  <Box
                    key={spec.relative_path}
                    component="button"
                    type="button"
                    data-testid={`settings-agent-spec-${spec.name}`}
                    onClick={() => handleSelectSpec(spec)}
                    sx={{
                      width: '100%',
                      height: 24,
                      px: 1,
                      display: 'flex',
                      alignItems: 'center',
                      gap: 1,
                      border: 'none',
                      borderRadius: '2px',
                      bgcolor: active ? tokens.selectionBg : 'transparent',
                      color: active ? tokens.selectionFg : tokens.textPrimary,
                      fontSize: '12px',
                      cursor: 'pointer',
                      textAlign: 'left',
                      '&:hover': { bgcolor: active ? tokens.selectionBg : tokens.hoverBg },
                    }}
                  >
                    <DescriptionOutlinedIcon sx={{ fontSize: 13, flexShrink: 0 }} />
                    <span
                      style={{
                        overflow: 'hidden',
                        textOverflow: 'ellipsis',
                        whiteSpace: 'nowrap',
                      }}
                    >
                      {spec.name}
                    </span>
                  </Box>
                );
              })}
            </Box>

            <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
              <TextField
                multiline
                minRows={6}
                maxRows={10}
                fullWidth
                value={specDraftContent}
                onChange={(e) => {
                  setSpecDraftContent(e.target.value);
                  setSpecSaved(false);
                }}
                inputProps={{
                  'data-testid': 'settings-agent-spec-editor',
                  style: {
                    fontFamily: 'ui-monospace, SFMono-Regular, Menlo, monospace',
                    fontSize: '12px',
                  },
                }}
              />
              <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.5 }}>
                <Button
                  size="small"
                  variant="outlined"
                  data-testid="settings-agent-spec-save-btn"
                  disabled={!selectedSpecPath || !specDraftContent.trim()}
                  onClick={() => void handleSaveSpec()}
                >
                  Save agent spec
                </Button>
                <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                  {selectedSpecPath}
                </Typography>
                {specSaved && (
                  <Typography
                    data-testid="settings-agent-spec-saved-badge"
                    sx={{ fontSize: '12px', color: 'var(--prism-status-ok-fg)', fontWeight: 600 }}
                  >
                    Spec saved
                  </Typography>
                )}
              </Box>
            </Box>
          </Box>
        </Box>

        {/* 5. Preserved Slice 5 Automated Stand-Up Review Reels ([standup_review]) */}
        <Box sx={sectionCardSx} data-testid="settings-section-standup-review">
          <Typography sx={{ fontSize: '13px', fontWeight: 700 }}>
            Automated Stand-Up Review Reels ([standup_review])
          </Typography>

          <FormControlLabel
            control={
              <Switch
                size="small"
                checked={standupDraft.enabled}
                inputProps={{
                  'aria-label': 'Automated Stand-Up Review Reels',
                  'data-testid': 'settings-standup-enabled-toggle',
                } as React.InputHTMLAttributes<HTMLInputElement>}
                onChange={(e) => {
                  const next = { ...standupDraft, enabled: e.target.checked };
                  void handleSaveStandupOnly(next);
                }}
              />
            }
            label={
              <Typography sx={{ fontSize: '12px' }}>
                Automated Stand-Up Review Reels (opt-in)
              </Typography>
            }
          />

          <Box sx={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 1.5 }}>
            <TextField
              label="TTS Engine"
              size="small"
              value={standupDraft.tts_engine}
              onChange={(e) => {
                setStandupSaved(false);
                updateStandupDraft({ ...standupDraft, tts_engine: e.target.value });
              }}
              inputProps={{ 'data-testid': 'settings-standup-tts-engine' }}
              InputLabelProps={{ sx: { fontSize: '12px' } }}
            />
            <TextField
              label="TTS Voice"
              size="small"
              value={standupDraft.tts_voice}
              onChange={(e) => {
                setStandupSaved(false);
                updateStandupDraft({ ...standupDraft, tts_voice: e.target.value });
              }}
              inputProps={{ 'data-testid': 'settings-standup-tts-voice' }}
              InputLabelProps={{ sx: { fontSize: '12px' } }}
            />
          </Box>

          <TextField
            label="Output Directory"
            size="small"
            fullWidth
            value={standupDraft.output_dir}
            onChange={(e) => {
              setStandupSaved(false);
              updateStandupDraft({ ...standupDraft, output_dir: e.target.value });
            }}
            inputProps={{ 'data-testid': 'settings-standup-output-dir' }}
            InputLabelProps={{ sx: { fontSize: '12px' } }}
          />

          <FormControlLabel
            control={
              <Switch
                size="small"
                checked={standupDraft.require_all_milestone_slices}
                inputProps={{
                  'aria-label': 'Require all milestone slices',
                  'data-testid': 'settings-standup-require-all',
                } as React.InputHTMLAttributes<HTMLInputElement>}
                onChange={(e) => {
                  const next = {
                    ...standupDraft,
                    require_all_milestone_slices: e.target.checked,
                  };
                  void handleSaveStandupOnly(next);
                }}
              />
            }
            label={
              <Typography sx={{ fontSize: '12px' }}>
                Require 100% milestone slice coverage gate
              </Typography>
            }
          />

          <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.5, flexWrap: 'wrap' }}>
            <Button
              variant="contained"
              size="small"
              data-testid="settings-standup-save-btn"
              onClick={() => void handleSaveStandupOnly(standupDraft)}
            >
              Save to prism.config.toml
            </Button>
            {onGenerateStandupReview && milestones.length > 0 && (
              <>
                <Select
                  size="small"
                  value={selectedReviewMilestone || milestones[0]?.id || ''}
                  onChange={(e) => setSelectedReviewMilestone(String(e.target.value))}
                  data-testid="settings-standup-milestone-select"
                  sx={{ fontSize: '12px', minWidth: 150, height: 30 }}
                >
                  {milestones.map((m) => (
                    <MenuItem key={m.id} value={m.id} sx={{ fontSize: '12px' }}>
                      {m.id} ({m.version})
                    </MenuItem>
                  ))}
                </Select>
                <Button
                  variant="outlined"
                  size="small"
                  disabled={generatingReview}
                  data-testid="settings-standup-generate-btn"
                  onClick={async () => {
                    const targetId = selectedReviewMilestone || milestones[0]?.id;
                    if (!targetId) return;
                    setGeneratingReview(true);
                    setReviewGenError(null);
                    setReviewGenResult(null);
                    try {
                      const rep = await onGenerateStandupReview(targetId);
                      setReviewGenResult(
                        `Generated ${rep.video_path} (${rep.covered_tickets.length} slices, ${rep.narration_tracks.length} audio tracks)`,
                      );
                    } catch (err) {
                      setReviewGenError(
                        err instanceof Error ? err.message : String(err),
                      );
                    } finally {
                      setGeneratingReview(false);
                    }
                  }}
                >
                  {generatingReview ? 'Generating…' : 'Generate Stand-Up Review'}
                </Button>
              </>
            )}
            {standupSaved && (
              <Typography
                data-testid="settings-standup-saved-badge"
                sx={{ fontSize: '12px', color: 'var(--prism-status-ok-fg)', fontWeight: 600 }}
              >
                Synced
              </Typography>
            )}
          </Box>
          {reviewGenResult && (
            <Typography
              data-testid="settings-standup-generate-result"
              sx={{ mt: 1, fontSize: '12px', color: 'var(--prism-status-ok-fg)', fontFamily: 'monospace' }}
            >
              {reviewGenResult}
            </Typography>
          )}
          {reviewGenError && (
            <Typography
              data-testid="settings-standup-generate-error"
              sx={{ mt: 1, fontSize: '12px', color: 'var(--prism-status-error-fg)', fontFamily: 'monospace' }}
            >
              {reviewGenError}
            </Typography>
          )}
        </Box>
      </Box>
    </Box>
  );
};
