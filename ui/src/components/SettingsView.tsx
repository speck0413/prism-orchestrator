import React, { useCallback, useEffect, useRef, useState } from 'react';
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
import { InlineError } from './common/InlineError';
import { errorWords, type ErrorWords } from '../utils/errorWords';
import AddOutlinedIcon from '@mui/icons-material/AddOutlined';
import DeleteOutlineIcon from '@mui/icons-material/DeleteOutline';
import RefreshOutlinedIcon from '@mui/icons-material/RefreshOutlined';
import TableRowsOutlinedIcon from '@mui/icons-material/TableRowsOutlined';
import AccountTreeOutlinedIcon from '@mui/icons-material/AccountTreeOutlined';
import DescriptionOutlinedIcon from '@mui/icons-material/DescriptionOutlined';
import { useModelCatalog } from './models/useModelCatalog';
import {
  computeEffectiveModelPool,
  configuredFallbackModels,
  detectExtras,
  getWindowPrefs,
  loadFullConfig,
  setRunCap,
  setWindowPrefs,
} from '../api/prismClient';
import { BusyButton } from './BusyButton';
import { COST_TRACKING_EVENT } from './BudgetControls';
import { pricingProblem } from './PricingSettings';
import { AutomationSettingsSection, DEFAULT_RUNNER } from './AutomationSettingsSection';
import { PermissionsSettingsSection } from './PermissionsSettingsSection';
import { AgentsSettingsSection } from './AgentsSettingsSection';
import { PromptFilesSection } from './PromptFilesSection';
import { WorkflowSettingsSection } from './WorkflowSettingsSection';
import { DesignSettingsCard, designProblem } from './settings/DesignSettingsCard';
import { StateStepOptions } from './StateStepOptions';
import { WINDOW_PREFS_EVENT, WindowSettingsSection } from './WindowSettingsSection';
import { AiToolsCard } from './settings/AiToolsCard';
import { NavToolsCard } from './settings/NavToolsCard';
import { RolesTable } from './settings/RolesTable';
import { SettingsBar } from './settings/SettingsBar';
import { Disclosure } from './settings/SettingsParts';
import { SpendingSection } from './settings/SpendingSection';
import { configChanged, dirtySections } from './settings/settingsDirty';
import { registerSettingsSaver } from './settings/settingsSave';
import { saveFileEditor } from '../editor/fileEditors';
import { PromptEditorPanel } from './PromptEditorPanel';
import { SETTINGS_NAV, SettingsNav } from './settings/SettingsNav';
import {
  SETTINGS_SECTION_EVENT,
  takePendingSettingsSection,
  type SettingsSectionId,
} from './settings/settingsSections';
import type { FacetTokens } from '../theme/facetTheme';
import type {
  AgentSpecFile,
  DetectedExtras,
  ModelCatalog,
  ModelCheckReport,
  ModelsConfig,
  PrismConfig,
  ReleaseMilestone,
  StandupReviewConfig,
  StateDefinition,
  ThemeMode,
  TransitionPolicy,
  WindowPrefs,
} from '../types/prism';
import type { ReviewGenerationReport } from '../api/prismClient';

interface SettingsViewProps {
  tokens: FacetTokens;
  /** The chosen theme (light, dark or follow Windows); the page's Theme field is a draft of it. */
  themeSetting: ThemeMode;
  workspaceRoot: string;
  config: PrismConfig;
  modelCatalog: ModelCatalog | null;
  agentSpecs: AgentSpecFile[];
  milestones?: ReleaseMilestone[];
  onSaveFullConfig: (config: PrismConfig) => Promise<void>;
  onGenerateStandupReview?: (milestoneId: string) => Promise<ReviewGenerationReport>;
  onRefreshModels: (harnessOverride?: string) => Promise<ModelCatalog | null>;
  onCheckModelEndpoint: (model: string) => Promise<ModelCheckReport>;
  onSetTheme: (mode: ThemeMode) => void;
  onClose: () => void;
}

/** Which section a save error belongs to, by what it talks about. */
const SAVE_ERROR_SECTIONS: [RegExp, SettingsSectionId][] = [
  [/max_run_usd|spending|cap\b|budget|pric/i, 'spending'],
  [/harness|binary|model/i, 'ai'],
  [/permission/i, 'permissions'],
  [/state machine|context_limits|standup/i, 'advanced'],
];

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
  themeSetting,
  workspaceRoot,
  config,
  modelCatalog,
  agentSpecs,
  milestones = [],
  onSaveFullConfig,
  onGenerateStandupReview,
  onRefreshModels,
  onCheckModelEndpoint,
  onSetTheme,
  onClose,
}) => {
  // What was last saved, and the draft every field edits. Nothing is written until Save.
  const [baseline, setBaseline] = useState<PrismConfig>(() => structuredClone(config));
  const [draft, setDraft] = useState<PrismConfig>(() => structuredClone(config));
  const [section, setSection] = useState<SettingsSectionId>(() => takePendingSettingsSection() ?? 'ai');
  const [savedBanner, setSavedBanner] = useState(false);
  const [selectedReviewMilestone, setSelectedReviewMilestone] = useState<string>(
    () => milestones[0]?.id ?? '',
  );
  const [generatingReview, setGeneratingReview] = useState(false);
  const [reviewGenResult, setReviewGenResult] = useState<string | null>(null);
  const [reviewGenError, setReviewGenError] = useState<string | null>(null);

  // The parts of the page that are not in prism.config.toml are drafts too.
  const [winSaved, setWinSaved] = useState<WindowPrefs | null>(null);
  const [winDraft, setWinDraft] = useState<WindowPrefs | null>(null);
  const [winError, setWinError] = useState<string | null>(null);
  const [themeDraft, setThemeDraft] = useState<ThemeMode>(themeSetting);
  // Prompt and role files open in the document editor on this page. Each is a file of its own, but a change
  // in one counts as an unsaved change of the page, and the page's one Save writes it too.
  const [embedded, setEmbedded] = useState<Record<string, SettingsSectionId>>({});
  const [embeddedReset, setEmbeddedReset] = useState(0);
  const seen = useRef(new Set<SettingsSectionId>());
  const trackEmbedded = (id: SettingsSectionId) => (path: string, isDirty: boolean) =>
    setEmbedded((prev) => {
      if (isDirty === (path in prev)) return prev;
      const next = { ...prev };
      if (isDirty) next[path] = id;
      else delete next[path];
      return next;
    });
  const [specNotice, setSpecNotice] = useState<string | null>(null);
  const [extras, setExtras] = useState<DetectedExtras>({ skills: [], mcp_servers: [] });
  const [saveErrors, setSaveErrors] = useState<Partial<Record<SettingsSectionId, string>>>({});
  const [savedTick, setSavedTick] = useState(0);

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
  const pickerCatalog = useModelCatalog(workspaceRoot || undefined);
  const [refreshingModels, setRefreshingModels] = useState(false);
  const [refreshModelsError, setRefreshModelsError] = useState<ErrorWords | null>(null);
  const [savingConfig, setSavingConfig] = useState(false);
  const [checkingEndpoint, setCheckingEndpoint] = useState<string | null>(null);
  const [endpointCheckResult, setEndpointCheckResult] =
    useState<ModelCheckReport | null>(null);
  const [endpointCheckError, setEndpointCheckError] = useState<ErrorWords | null>(null);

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

  // Agent role file chosen in Advanced
  const [selectedSpecPath, setSelectedSpecPath] = useState<string>(
    agentSpecs[0]?.relative_path ?? '',
  );

  const resetDrafts = useCallback(
    (from: PrismConfig) => {
      setBaseline(structuredClone(from));
      setDraft(structuredClone(from));
      setAllowedInput((from.models?.allowed ?? []).join(', '));
      setDeniedInput((from.models?.denied ?? []).join(', '));
      setListCmdInput((from.models?.list_models_command ?? []).join(' '));
      setSaveErrors({});
    },
    [],
  );

  useEffect(() => {
    resetDrafts(config);
    setEndpointCheckResult(null);
    setEndpointCheckError(null);
    // Reset the draft only when switching projects: a refreshed copy of the saved settings must
    // not clobber unsaved edits.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [workspaceRoot]);

  useEffect(() => {
    let live = true;
    getWindowPrefs()
      .then((p) => {
        if (!live) return;
        setWinSaved(p);
        setWinDraft(p);
      })
      .catch((err) => live && setWinError(err instanceof Error ? err.message : String(err)));
    return () => {
      live = false;
    };
  }, []);
  useEffect(() => setThemeDraft(themeSetting), [themeSetting]);
  useEffect(() => {
    let live = true;
    detectExtras(workspaceRoot || undefined)
      .then((found) => live && setExtras(found))
      .catch(() => live && setExtras({ skills: [], mcp_servers: [] }));
    return () => {
      live = false;
    };
  }, [workspaceRoot]);

  useEffect(() => {
    if (agentSpecs.length > 0 && !agentSpecs.some((s) => s.relative_path === selectedSpecPath)) {
      setSelectedSpecPath(agentSpecs[0].relative_path);
    }
  }, [agentSpecs, selectedSpecPath]);

  // The ribbon's Go to commands and the model picker's links move between sections while this page is open.
  useEffect(() => {
    takePendingSettingsSection();
    const onSection = (e: Event) => {
      takePendingSettingsSection();
      setSection((e as CustomEvent<SettingsSectionId>).detail);
    };
    window.addEventListener(SETTINGS_SECTION_EVENT, onSection);
    return () => window.removeEventListener(SETTINGS_SECTION_EVENT, onSection);
  }, []);
  seen.current.add(section);
  const sectionInfo = SETTINGS_NAV.find((n) => n.id === section) ?? SETTINGS_NAV[0];

  /** Every section edits the one draft; an edit clears the "saved" mark. */
  const setDraftSaved: React.Dispatch<React.SetStateAction<PrismConfig>> = (update) => {
    setSavedBanner(false);
    setDraft(update);
  };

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
    setRefreshModelsError(null);
    try {
      await onRefreshModels(draft.harness.active);
      void pickerCatalog.refresh();
    } catch (err) {
      setRefreshModelsError(errorWords(err, 'refreshing the model list'));
    } finally {
      setRefreshingModels(false);
    }
  };

  const handleCheckEndpointClick = async (modelKey: string) => {
    setCheckingEndpoint(modelKey);
    setEndpointCheckError(null);
    try {
      const report = await onCheckModelEndpoint(modelKey);
      setEndpointCheckResult(report);
    } catch (err) {
      setEndpointCheckResult(null);
      setEndpointCheckError(errorWords(err, 'checking that address'));
    } finally {
      setCheckingEndpoint(null);
    }
  };

  const updateStandupDraft = (next: StandupReviewConfig) => {
    setSavedBanner(false);
    setDraft((prev) => ({ ...prev, standup_review: next }));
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
    if (spec.relative_path === selectedSpecPath) return;
    if (selectedSpecPath in embedded) {
      setSpecNotice(`Save ${selectedSpecPath.split('/').pop()} first (Ctrl+S, or Save below), then pick another file.`);
      return;
    }
    setSpecNotice(null);
    setSelectedSpecPath(spec.relative_path);
  };

  // An action that wrote the cap at once (approving a proposal or a request): the saved copy and
  // the draft both take it, so it does not count as an unsaved change.
  const applyCapNow = (cap: number | null) => {
    const patch = (prev: PrismConfig): PrismConfig => ({
      ...prev,
      runner: { ...DEFAULT_RUNNER, ...(prev.runner ?? {}), max_run_usd: cap },
    });
    setBaseline(patch);
    setDraft(patch);
  };
  // A template was applied: PRISM wrote the steps to the project at once.
  const stepsWrittenNow = async () => {
    try {
      const fresh = await loadFullConfig(workspaceRoot || undefined);
      const patch = (prev: PrismConfig): PrismConfig => ({ ...prev, state_machines: fresh.state_machines });
      setBaseline(patch);
      setDraft(patch);
    } catch {
      // The steps on screen stay as they were; the next Save writes them.
    }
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

  // ---- the one save ----
  const WINDOW_KEYS = [
    'default_width',
    'default_height',
    'remember_geometry',
    'reopen_maximized',
    'skip_suggestions',
    'attention_alerts',
  ] as const;
  const windowDirty =
    winSaved !== null &&
    winDraft !== null &&
    WINDOW_KEYS.some((k) => (winSaved[k] ?? false) !== (winDraft[k] ?? false));
  const themeDirty = themeDraft !== themeSetting;
  const embeddedIn = (id: SettingsSectionId) => Object.values(embedded).includes(id);
  const dirtyIds = dirtySections(draft, baseline, {
    window: windowDirty || themeDirty,
    agentFiles: embeddedIn('advanced'),
  });
  if (embeddedIn('prompts')) dirtyIds.add('prompts');
  const dirty = dirtyIds.size > 0;
  const errorText = Object.values(saveErrors).filter(Boolean).join(' ');

  const handleSaveAll = async (): Promise<boolean> => {
    const priceProblem = pricingProblem(draft.pricing ?? null);
    if (priceProblem) {
      setSaveErrors({ spending: priceProblem });
      return false;
    }
    const guideProblem = designProblem(draft);
    if (guideProblem) {
      setSaveErrors({ flow: guideProblem });
      return false;
    }
    setSavingConfig(true);
    const errors: Partial<Record<SettingsSectionId, string>> = {};
    const message = (err: unknown) => (err instanceof Error ? err.message : String(err));
    try {
      if (configChanged(draft, baseline)) {
        const was = baseline.runner?.max_run_usd ?? null;
        const now = draft.runner?.max_run_usd ?? null;
        try {
          await onSaveFullConfig(draft);
          // Writing the cap through its own command also drops a one-off cap kept for a stopped build.
          if (now !== null && now !== was) await setRunCap(now, workspaceRoot || undefined).catch(() => undefined);
          if ((baseline.budget?.enabled !== false) !== (draft.budget?.enabled !== false)) {
            window.dispatchEvent(new CustomEvent(COST_TRACKING_EVENT, { detail: draft.budget?.enabled !== false }));
          }
          setBaseline(structuredClone(draft));
          setSavedTick((n) => n + 1);
        } catch (err) {
          const text = message(err);
          const hit = SAVE_ERROR_SECTIONS.find(([re]) => re.test(text))?.[1];
          const home = hit && dirtyIds.has(hit) ? hit : dirtyIds.has(section) ? section : ([...dirtyIds][0] ?? section);
          errors[home] = text;
        }
      }
      for (const [path, id] of Object.entries(embedded)) {
        if (!(await saveFileEditor(path))) errors[id] = `${path.split('/').pop()} was not saved. The editor says why.`;
      }
      if (windowDirty && winDraft) {
        try {
          // The window's last position is kept by the app itself: only the preferences are written.
          const fresh = await getWindowPrefs();
          const merged: WindowPrefs = { ...fresh };
          for (const k of WINDOW_KEYS) (merged as unknown as Record<string, unknown>)[k] = winDraft[k];
          const saved = await setWindowPrefs(merged);
          setWinSaved(saved);
          setWinDraft(saved);
          window.dispatchEvent(new CustomEvent(WINDOW_PREFS_EVENT, { detail: saved }));
        } catch (err) {
          errors.window = message(err);
        }
      }
      if (themeDirty) onSetTheme(themeDraft);
    } finally {
      setSavingConfig(false);
    }
    setSaveErrors(errors);
    const ok = Object.keys(errors).length === 0;
    if (ok) setSavedBanner(true);
    return ok;
  };

  const handleDiscard = () => {
    resetDrafts(baseline);
    setWinDraft(winSaved);
    setThemeDraft(themeSetting);
    setEmbeddedReset((n) => n + 1);
    setSpecNotice(null);
    setSavedBanner(false);
  };

  const latestCommands = useRef({
    save: async (): Promise<boolean> => true,
    discard: () => {},
  });
  latestCommands.current = { save: handleSaveAll, discard: handleDiscard };
  useEffect(() => {
    const onCommand = (e: Event) => {
      const kind = (e as CustomEvent<'save' | 'discard'>).detail;
      if (kind === 'save') void latestCommands.current.save();
      else if (kind === 'discard') latestCommands.current.discard();
    };
    window.addEventListener(SETTINGS_COMMAND_EVENT, onCommand);
    registerSettingsSaver(() => latestCommands.current.save());
    return () => {
      window.removeEventListener(SETTINGS_COMMAND_EVENT, onCommand);
      registerSettingsSaver(null);
    };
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

  const contextLimitEntries = Object.entries(draft.context_limits).sort(([a], [b]) =>
    a === 'default' ? -1 : b === 'default' ? 1 : a.localeCompare(b),
  );

  const selectedDiagramState =
    currentMachine.states.find((s) => s.id === selectedDiagramStateId) ??
    currentMachine.states[0] ??
    null;
  const sectionError = saveErrors[section] ?? null;
  const capError = saveErrors.spending && /cap|max_run_usd|spend/i.test(saveErrors.spending) ? saveErrors.spending : null;

  // Skills and MCP servers: only what was found, or nothing at all (a name the project lists that was not found is left as it is).
  const skillNames = extras.skills.map((i) => i.name);
  const mcpNames = extras.mcp_servers.map((i) => i.name);
  const foundWhere = (list: DetectedExtras['skills'], name: string) =>
    list.find((i) => i.name === name)?.source === 'tool' ? ' (from the AI tool)' : '';

  return (
    <Box
      data-testid="settings-dialog"
      role="region"
      aria-label="PRISM Settings"
      sx={{
        position: 'relative',
        height: '100%',
        display: 'flex',
        flexDirection: 'column',
        bgcolor: tokens.contentBg,
        color: tokens.textPrimary,
      }}
    >
      {/* Top bar: the title and Close. Saving is the floating bar's job (the ribbon's Save does the same). */}
      <Box
        sx={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          flexWrap: 'wrap',
          gap: 1.5,
          px: 3,
          py: 1.25,
          borderBottom: `1px solid ${tokens.border}`,
        }}
      >
        <Typography variant="h2" component="h1" title="prism.config.toml">
          Settings
        </Typography>
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
          {savedBanner && !dirty && (
            <Typography
              data-testid="settings-saved-badge"
              role="status"
              sx={{ fontSize: '13px', color: 'var(--prism-status-ok-fg)', fontWeight: 600 }}
            >
              Settings saved
            </Typography>
          )}
          <Button variant="outlined" size="small" onClick={onClose}>
            Close
          </Button>
        </Box>
      </Box>

      <Box sx={{ flex: 1, minHeight: 0, display: 'flex' }}>
        <SettingsNav section={section} onSelect={setSection} dirty={dirtyIds} />
        <Box data-testid="settings-view" data-section={section} sx={{ flex: 1, minWidth: 0, overflowY: 'auto', p: 3 }}>
          <Box
            data-testid={`settings-page-${section}`}
            sx={{ maxWidth: 860, mx: 'auto', display: 'flex', flexDirection: 'column', gap: 2.5, pb: 10 }}
          >
            <Box>
              <Typography variant="h2" component="h2" data-testid="settings-section-title">
                {sectionInfo.label}
              </Typography>
              <Typography sx={{ fontSize: '14px', color: tokens.textMuted }}>{sectionInfo.lead}</Typography>
            </Box>
            {sectionError && (
              sectionError === designProblem(draft) ? (
                <InlineError
                  testId="settings-section-error"
                  words={{
                    kind: 'unknown',
                    sentence: `The settings were not saved. ${sectionError}`,
                    suggestion: 'Fix the guide file under "How apps look", then save again.',
                    details: sectionError,
                  }}
                />
              ) : (
                <InlineError testId="settings-section-error" error={sectionError} doing="saving these settings" />
              )
            )}

            {section === 'ai' && (
              <>
                <AiToolsCard workspaceRoot={workspaceRoot || undefined} draft={draft} setDraft={setDraftSaved} />
                <NavToolsCard draft={draft} setDraft={setDraftSaved} />
                <Box data-testid="settings-models-status" sx={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 1, flexWrap: 'wrap' }}>
                  <Typography sx={{ fontSize: '13px', color: tokens.textMuted }}>
                    The model lists the pickers show come from the tools above.
                  </Typography>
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
                {refreshModelsError && (
                  <InlineError
                    testId="settings-refresh-models-error"
                    words={refreshModelsError}
                    onDismiss={() => setRefreshModelsError(null)}
                    actions={[{ label: 'Try again', onClick: () => void handleRefreshModelsClick(), testId: 'settings-refresh-models-retry' }]}
                  />
                )}
                <RolesTable workspaceRoot={workspaceRoot || undefined} draft={draft} setDraft={setDraftSaved} />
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
                Local model addresses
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
              {endpointCheckError && (
                <InlineError testId="settings-endpoint-check-error" words={endpointCheckError} onDismiss={() => setEndpointCheckError(null)} />
              )}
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
                <AgentsSettingsSection
                  tokens={tokens}
                  workspaceRoot={workspaceRoot}
                  draft={draft}
                  setDraft={setDraftSaved}
                  sectionSx={sectionCardSx}
                />
              </>
            )}

            {section === 'spending' && (
              <SpendingSection
                tokens={tokens}
                draft={draft}
                setDraft={setDraftSaved}
                onCapWritten={applyCapNow}
                savedTick={savedTick}
                capError={capError}
              />
            )}

            {section === 'permissions' && (
              <>
                <PermissionsSettingsSection
                  tokens={tokens}
                  workspaceRoot={workspaceRoot}
                  draft={draft}
                  setDraft={setDraftSaved}
                />
                <AutomationSettingsSection tokens={tokens} draft={draft} setDraft={setDraftSaved} sectionSx={sectionCardSx} part="tools" />
              </>
            )}

            {section === 'flow' && (
              <>
                <WorkflowSettingsSection
                  tokens={tokens}
                  workspaceRoot={workspaceRoot}
                  stepLabels={draft.state_machines.implementation.states.map((st) => st.label)}
                  onApplied={() => void stepsWrittenNow()}
                />
                <DesignSettingsCard workspaceRoot={workspaceRoot} draft={draft} setDraft={setDraftSaved} />
                <AutomationSettingsSection tokens={tokens} draft={draft} setDraft={setDraftSaved} sectionSx={sectionCardSx} part="flow" />
              </>
            )}

            {(section === 'prompts' || seen.current.has('prompts')) && (
              // Stays mounted once opened, so an unsaved prompt survives a look at another section.
              <Box sx={{ display: section === 'prompts' ? 'contents' : 'none' }}>
                <PromptFilesSection
                  key={embeddedReset}
                  tokens={tokens}
                  workspaceRoot={workspaceRoot}
                  onDirtyChange={trackEmbedded('prompts')}
                />
              </Box>
            )}

            {section === 'window' && (
              <WindowSettingsSection
                tokens={tokens}
                prefs={winDraft}
                onChange={(next) => {
                  setSavedBanner(false);
                  setWinDraft(next);
                }}
                theme={themeDraft}
                onThemeChange={(mode) => {
                  setSavedBanner(false);
                  setThemeDraft(mode);
                }}
                error={winError}
              />
            )}

            {(section === 'advanced' || seen.current.has('advanced')) && (
              <Box sx={{ display: section === 'advanced' ? 'contents' : 'none' }}>
                <Disclosure id="models" title="Model list rules" summary="Allowed and blocked models, a custom list command" keyName="models.allowed, models.denied">
<Box data-testid="settings-section-models" sx={{ display: 'flex', flexDirection: 'column', gap: 1.5 }}>
                  <Box>
                    
                    <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                      The models that can be chosen are the ones the tools found that are allowed, minus the blocked ones. An empty allowed list permits every model that was found.
                    </Typography>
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
            <Typography sx={{ fontSize: '12px', fontWeight: 600 }} title="models.aliases">
              Model nicknames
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
                </Box>
</Disclosure>
                {(skillNames.length > 0 || mcpNames.length > 0 || draft.harness.skills.length > 0 || draft.harness.mcp_servers.length > 0) && (
<Disclosure id="extras" title="Extra instructions and tools" summary="Not used yet: saved, but not passed to the agents" keyName="harness.skills, harness.mcp_servers">
<Box data-testid="settings-section-skills" sx={{ display: 'flex', flexDirection: 'column', gap: 1.5 }}>
          <Typography data-testid="settings-extras-unused" sx={{ fontSize: '12px', color: tokens.textMuted }}>
            Not used yet. PRISM saves these choices but does not pass skills or tool servers to the agents, so
            ticking one changes nothing today.
            {draft.harness.skills.length + draft.harness.mcp_servers.length > 0 &&
              ` Listed in this project: ${[...draft.harness.skills, ...draft.harness.mcp_servers].join(', ')}.`}
          </Typography>
                  
          <Box sx={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 2 }}>
            {skillNames.length > 0 && (
            <Box
              data-testid="settings-skills-card"
              sx={{
                p: 1.5,
                bgcolor: tokens.contentBg,
                border: `1px solid ${tokens.border}`,
                borderRadius: '3px',
              }}
            >
              <Typography sx={{ fontSize: '12px', fontWeight: 600, mb: 0.5 }}>
                Skills found (not used yet)
              </Typography>
              <Box sx={{ display: 'flex', flexWrap: 'wrap', gap: 0.5 }}>
                {skillNames.map((skill) => (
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
                    label={<Typography sx={{ fontSize: '12px' }}>{skill}{foundWhere(extras.skills, skill)}</Typography>}
                  />
                ))}
              </Box>
            </Box>
            )}

            {mcpNames.length > 0 && (
            <Box
              data-testid="settings-mcp-card"
              sx={{
                p: 1.5,
                bgcolor: tokens.contentBg,
                border: `1px solid ${tokens.border}`,
                borderRadius: '3px',
              }}
            >
              <Typography sx={{ fontSize: '12px', fontWeight: 600, mb: 0.5 }}>
                Tool servers found (MCP, not used yet)
              </Typography>
              <Box sx={{ display: 'flex', flexWrap: 'wrap', gap: 0.5 }}>
                {mcpNames.map((mcp) => (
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
                    label={<Typography sx={{ fontSize: '12px' }}>{mcp}{foundWhere(extras.mcp_servers, mcp)}</Typography>}
                  />
                ))}
              </Box>
            </Box>
            )}
          </Box>
                </Box>
</Disclosure>
)}
        {/* 3. Model-Aware Context Limits ([context_limits]) */}
        <Disclosure id="context" title="Context limits" summary="How much each model can read at once" keyName="context_limits">
<Box data-testid="settings-section-context-limits" sx={{ display: 'flex', flexDirection: 'column', gap: 1.5 }}>
          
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
              inputProps={{ 'aria-label': 'Model to limit' }}
              value={newModelKey}
              onChange={(e) => setNewModelKey(e.target.value)}
              sx={{ width: 220 }}
            />
            <TextField
              size="small"
              type="number"
              inputProps={{ 'aria-label': 'Context limit for the new model' }}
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
</Disclosure>

        {/* 3. Dual State Machine Editor (Tabular + Interactive Diagram) */}
        <Disclosure id="steps" title="Step editor" summary="Edit the planning and building steps as a table or diagram" keyName="state_machines">
<Box data-testid="settings-section-state-machines" sx={{ display: 'flex', flexDirection: 'column', gap: 1.5 }}>
          <Box
            sx={{
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              flexWrap: 'wrap',
              gap: 1.5,
            }}
          >
            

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
                SelectDisplayProps={{ 'aria-label': 'Transition policy preset' } as object}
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
</Disclosure>

        {/* 4. Inline Agent Spec Viewer / Editor (.prism/agents/*.md) */}
        <Disclosure id="agents" title="Agent role files" summary="The role description files agents load" keyName=".prism/agents">
<Box data-testid="settings-section-agent-specs" sx={{ display: 'flex', flexDirection: 'column', gap: 1.5 }}>
          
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

            <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1, minWidth: 0 }}>
              {specNotice && (
                <Typography data-testid="settings-agent-spec-notice" role="status" sx={{ fontSize: '12px', color: tokens.textMuted }}>
                  {specNotice}
                </Typography>
              )}
              {selectedSpecPath && (
                <PromptEditorPanel
                  key={`${selectedSpecPath}:${embeddedReset}`}
                  workspaceRoot={workspaceRoot}
                  path={selectedSpecPath}
                  editorTestId="settings-agent-spec-editor"
                  onDirtyChange={trackEmbedded('advanced')}
                />
              )}
            </Box>
          </Box>
        </Box>
</Disclosure>

        {/* 5. Preserved Slice 5 Stand-up review videos */}
        <Disclosure id="standup" title="Stand-up review videos" summary="Narrated milestone summaries, voice and output folder" keyName="standup_review">
<Box data-testid="settings-section-standup-review" sx={{ display: 'flex', flexDirection: 'column', gap: 1.5 }}>
          

          <FormControlLabel
            control={
              <Switch
                size="small"
                checked={standupDraft.enabled}
                inputProps={{
                  'aria-label': 'Automated stand-up review reels',
                  'data-testid': 'settings-standup-enabled-toggle',
                } as React.InputHTMLAttributes<HTMLInputElement>}
                onChange={(e) => updateStandupDraft({ ...standupDraft, enabled: e.target.checked })}
              />
            }
            label={
              <Typography sx={{ fontSize: '12px' }}>
                Automated stand-up review reels (opt-in)
              </Typography>
            }
          />

          <Box sx={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 1.5 }}>
            <TextField
              label="TTS Engine"
              size="small"
              value={standupDraft.tts_engine}
              onChange={(e) => {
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
                onChange={(e) =>
                  updateStandupDraft({ ...standupDraft, require_all_milestone_slices: e.target.checked })
                }
              />
            }
            label={
              <Typography sx={{ fontSize: '12px' }}>
                Require 100% milestone slice coverage gate
              </Typography>
            }
          />

          <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.5, flexWrap: 'wrap' }}>
            {onGenerateStandupReview && milestones.length > 0 && (
              <>
                <Select
                  size="small"
                  value={selectedReviewMilestone || milestones[0]?.id || ''}
                  onChange={(e) => setSelectedReviewMilestone(String(e.target.value))}
                  data-testid="settings-standup-milestone-select"
                  SelectDisplayProps={{ 'aria-label': 'Milestone to make a review for' } as object}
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
                  {generatingReview ? 'Generating…' : 'Generate stand-up review'}
                </Button>
              </>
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
            <InlineError testId="settings-standup-generate-error" error={reviewGenError} doing="making the review video" sx={{ mt: 1 }} />
          )}
        </Box>
</Disclosure>
              </Box>
            )}
          </Box>
        </Box>
      </Box>
      {dirty && (
        <SettingsBar
          saving={savingConfig}
          error={errorText || null}
          onDiscard={handleDiscard}
          onSave={() => void handleSaveAll()}
        />
      )}
    </Box>
  );
};
