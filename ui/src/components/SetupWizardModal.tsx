import { MarkdownView } from '../markdown/MarkdownView';
import React, { useEffect, useRef, useState } from 'react';
import { Alert, Box, Button, Checkbox, FormControlLabel, Typography, TextField } from '@mui/material';
import { MarkdownField, focusField } from '../markdown/MarkdownField';
import {
  STARTER_EXECUTION_MODEL,
  STARTER_HARNESS,
  STARTER_PLANNING_MODEL,
} from '../api/starterDefaults';
import type { FacetTokens } from '../theme/facetTheme';
import type {
  Clarification,
  CreateProjectRequest,
  EdgeDecision,
  GeneratedProjectPlan,
  GenerateProjectPlanRequest,
  PlanningChatResponse,
  PlanProgressEvent,
  PermissionPreview,
  PrismConfig,
  TestStrategy,
  Prerequisite,
  PrerequisiteStatus,
  ProjectDossier,
  RewriteSuggestion,
  ScopeNeed,
  ScopeView,
  SpecCheck,
  VagueAnswer,
  WorkflowSummary,
} from '../types/prism';
import {
  applyPlanDecisions,
  cancelProjectPlan,
  clearWizardDraft,
  defaultProjectsFolder,
  getWindowPrefs,
  inspectFolder,
  listWorkflows,
  loadWizardDraft,
  loadWizardPlan,
  previewAgentPermissions,
  saveWizardDraft,
  saveWizardPlan,
  scanImportFolder,
  repoScopeNeed,
  setWindowPrefs,
  suggestRewrites,
} from '../api/prismClient';
import { canPickFolder, pickFolder } from '../api/folderPicker';
import { BusyButton } from './BusyButton';
import { GithubStartPanel } from './GithubStartPanel';
import { STATUS_VAR } from '../theme/tokens';
import { ScopePicker } from './scope/ScopePicker';
import {
  ChecksCard,
  EdgeCaseCard,
  ITEMS_PER_CARD,
  RewriteCard,
  type CheckRow,
} from './PlanSuggestionCards';
import { CloseGuard } from './wizard/CloseGuard';
import { DetectionCard } from './wizard/DetectionCard';
import { StartStep } from './wizard/StartStep';
import { StepSetup } from './wizard/StepSetup';
import { WizardFrame } from './wizard/WizardFrame';
import {
  WIZARD_PATHS,
  isAnswersStep,
  makeDraft,
  isSavedPlan,
  resumeKey,
  type SavedWizardPlan,
  type StepKey,
  type WizardSource,
} from './wizard/wizardModel';
import type { ComputerStatus } from './wizard/ComputerCheckCard';
import { StepPlanning } from './wizard/StepPlanning';
import { StepReview } from './wizard/StepReview';
import { formatClock } from './increment/logic';
import {
  EMPTY_WIZARD_TRACK,
  capValue,
  describeFailure,
  harnessLabel,
  requestKey,
  trackWizardEvent,
  wizardBar,
  wizardStages,
  type CapChoice,
  type WizardTrack,
} from './wizard/planModel';

interface SetupWizardModalProps {
  open: boolean;
  /**
   * Bring an existing project folder into PRISM instead of starting a new one: the folder is read
   * first ("What we found"), only what the files do not answer is asked, and only the changes
   * the person wants are planned.
   */
  importMode?: boolean;
  tokens: FacetTokens;
  initialConfig: PrismConfig | null;
  effectiveModels?: string[];
  /** The workspace that is open now; new projects are suggested next to it. */
  currentWorkspaceRoot?: string;
  /** Pre-fills the project folder (an opened folder that has no project yet). */
  initialWorkspaceRoot?: string;
  /**
   * True in the desktop app: a project can only be created from a plan the planner generated.
   * False in the browser preview, where a placeholder outline stands in.
   */
  requireGeneratedPlan?: boolean;
  onClose: () => void;
  /** The folder chosen is already a PRISM project: close the wizard and open it as it is. */
  onOpenExistingProject?: (workspaceRoot: string) => void;
  /** Read the folder as soon as the wizard opens on it (a repository that was just copied). */
  scanInitialFolder?: boolean;
  /** Open the wizard on the "Start from a GitHub repository" choice. */
  initialSource?: 'github';
  onCreateProject: (
    request: CreateProjectRequest,
    options: { startBuilding: boolean },
  ) => Promise<void>;
  onDispatchPlanningChat?: (
    prompt: string,
    ticketIds?: string[],
    contextKind?: string,
    importDir?: string,
    importPaths?: string[],
    importScope?: string,
  ) => Promise<PlanningChatResponse | null>;
  /** A short message for the app's toast ("Planning cancelled. Nothing was created."). */
  onNotice?: (text: string) => void;
  onGenerateProjectPlan?: (
    request: GenerateProjectPlanRequest,
    /** Continue from what an earlier, failed attempt for the same request finished. */
    resume?: boolean,
  ) => Promise<GeneratedProjectPlan | null>;
  /** Check the plan's prerequisites on this computer. */
  onCheckPrerequisites?: (prerequisites: Prerequisite[]) => Promise<PrerequisiteStatus[]>;
  /** Subscribe to plan-generation progress; resolves to the unsubscribe function. */
  onSubscribePlanProgress?: (
    handler: (event: PlanProgressEvent) => void,
  ) => Promise<() => void>;
}

function slugify(name: string): string {
  return (
    name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '') || 'new-prism-project'
  );
}

function parentFolder(path: string | undefined): string {
  if (!path) return '/workspace';
  const trimmed = path.replace(/[\\/]+$/, '');
  const idx = Math.max(trimmed.lastIndexOf('/'), trimmed.lastIndexOf('\\'));
  return idx > 0 ? trimmed.slice(0, idx) : '/workspace';
}

/** The "Only look at these folders" text as a list: one per line or comma separated. */
function parseOnlyPaths(text: string): string[] {
  return text
    .split(/[\n,]/)
    .map((p) => p.trim())
    .filter(Boolean);
}

export const SetupWizardModal: React.FC<SetupWizardModalProps> = ({
  open,
  importMode: importProp = false,
  tokens,
  initialConfig,
  currentWorkspaceRoot,
  initialWorkspaceRoot,
  requireGeneratedPlan = false,
  onClose,
  onOpenExistingProject,
  scanInitialFolder,
  initialSource,
  onCreateProject,
  onDispatchPlanningChat,
  onGenerateProjectPlan,
  onNotice,
  onCheckPrerequisites,
  onSubscribePlanProgress,
}) => {
  const [baseFolder, setBaseFolder] = useState(() =>
    parentFolder(requireGeneratedPlan ? currentWorkspaceRoot : undefined),
  );
  const [step, setStep] = useState(0);
  /** Where a new project comes from: written from scratch, or copied from a GitHub repository. */
  const [source, setSource] = useState<WizardSource>(importProp ? 'import' : (initialSource ?? 'new'));
  const importMode = source !== 'new';
  const steps = WIZARD_PATHS[source];
  const stepKey: StepKey = steps[Math.min(step, steps.length - 1)];
  const [computerStatus, setComputerStatus] = useState<ComputerStatus>({ checking: true, blocked: false });
  const [guardOpen, setGuardOpen] = useState(false);
  const [draftBanner, setDraftBanner] = useState(false);
  const [fieldErrors, setFieldErrors] = useState<{ name?: string; target?: string; workflows?: string }>({});
  const githubSubmit = useRef<(() => void) | null>(null);
  const [githubState, setGithubState] = useState({ canClone: false, cloning: false });
  const [planningDispatching, setPlanningDispatching] = useState(false);
  const [planningError, setPlanningError] = useState<string | null>(null);
  const [wizardPlanningResponse, setWizardPlanningResponse] =
    useState<PlanningChatResponse | null>(null);
  /** Planning: `running` while the planner works, `failed` when it stopped part-way, `done` with a plan. */
  const [planStatus, setPlanStatus] = useState<'idle' | 'running' | 'done' | 'failed'>('idle');
  const [track, setTrack] = useState<WizardTrack>(EMPTY_WIZARD_TRACK);
  const [startedAt, setStartedAt] = useState(0);
  const [now, setNow] = useState(0);
  const [planFailure, setPlanFailure] = useState<string | null>(null);
  /** What the plan in `livePlan` was planned for; another request plans again. */
  const [planKey, setPlanKey] = useState<string | null>(null);
  /** Bumped by every planning run and by a cancel: an older run's answer is dropped. */
  const planRun = useRef(0);
  const [createError, setCreateError] = useState<string | null>(null);
  const [livePlan, setLivePlan] = useState<GeneratedProjectPlan | null>(null);
  /** The spending limit on the review step: the suggestion, an amount of the person's own, or none. */
  const [capChoice, setCapChoice] = useState<CapChoice>('suggested');
  const [capAmount, setCapAmount] = useState('');
  const [tightenOpen, setTightenOpen] = useState(false);
  const [projectName, setProjectName] = useState('');
  const [workspaceRoot, setWorkspaceRoot] = useState(`${baseFolder}/new-project`);
  const [workspaceRootTouched, setWorkspaceRootTouched] = useState(false);
  /** What the folder dialog's choice turned out to be, when it needs a word or a decision. */
  const [folderNote, setFolderNote] = useState<{
    kind: 'prism' | 'nonempty' | 'problem';
    path: string;
    message: string;
  } | null>(null);
  const [pickingFolder, setPickingFolder] = useState(false);

  // New projects start in the person's Documents folder, not wherever the app was launched from.
  useEffect(() => {
    if (!open || (requireGeneratedPlan && currentWorkspaceRoot)) return;
    let cancelled = false;
    void defaultProjectsFolder()
      .then((dir) => {
        if (!cancelled && dir) setBaseFolder(dir);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [open, requireGeneratedPlan, currentWorkspaceRoot]);
  useEffect(() => {
    if (!importMode && !workspaceRootTouched) {
      setWorkspaceRoot(`${baseFolder}/${projectName.trim() ? slugify(projectName) : 'new-project'}`);
    }
    // Only a new base folder moves the suggestion; typing a name does that itself.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [baseFolder]);
  const [targetUser, setTargetUser] = useState('');
  const [coreWorkflows, setCoreWorkflows] = useState('');
  const [constraints, setConstraints] = useState('');
  const [genericDueDiligence, setGenericDueDiligence] = useState(true);
  const [planningModel, setPlanningModel] = useState(STARTER_PLANNING_MODEL);
  const [executionModel, setExecutionModel] = useState(STARTER_EXECUTION_MODEL);
  const [harness, setHarness] = useState(STARTER_HARNESS);
  const [testStrategy, setTestStrategy] = useState<TestStrategy>('e2e_only');
  const [workflowId, setWorkflowId] = useState('prism-e2e');
  const [workflows, setWorkflows] = useState<WorkflowSummary[]>([]);
  const [runWithoutAsking, setRunWithoutAsking] = useState(false);
  const [permissionPreview, setPermissionPreview] = useState<PermissionPreview | null>(null);
  // Saved but not used yet: no harness launch reads them, so a new project starts with none.
  const [skills, setSkills] = useState<string[]>([]);
  const [mcpServers, setMcpServers] = useState<string[]>([]);
  const [submitting, setSubmitting] = useState(false);
  // Unattended is the default: creating the project also starts the build.
  const [startAfterCreate, setStartAfterCreate] = useState(true);

  // Importing an existing project: what the scan of the folder found, how the person runs it,
  // and the checks PRISM will run before a change is merged (editable on the review step).
  const [dossier, setDossier] = useState<ProjectDossier | null>(null);
  const [scanning, setScanning] = useState(false);
  const [scanError, setScanError] = useState<string | null>(null);
  /** "Only look at these folders": one per line or comma separated; empty = the whole project. */
  const [onlyPathsText, setOnlyPathsText] = useState('');
  const onlyPaths = parseOnlyPaths(onlyPathsText);
  const [runHow, setRunHow] = useState('');
  const [gateText, setGateText] = useState('');
  // A very large repository is brought in one scope at a time: how big it is, the scope chosen
  // (or "work on all of it anyway"), and the picker.
  const [scopeNeed, setScopeNeed] = useState<ScopeNeed | null>(null);
  const [scopeChoice, setScopeChoice] = useState<ScopeView | null>(null);
  const [scopeAnyway, setScopeAnyway] = useState(false);
  const [scopePickerOpen, setScopePickerOpen] = useState(false);

  /** A different folder: the scope chosen for the old one no longer applies. */
  const resetScope = () => {
    setScopeNeed(null);
    setScopeChoice(null);
    setScopeAnyway(false);
  };

  const chooseFolder = async () => {
    setPickingFolder(true);
    setFolderNote(null);
    try {
      const current = workspaceRoot.trim();
      const picked = await pickFolder({
        title: importMode ? 'Choose the project folder to import' : 'Choose a folder for the project',
        defaultPath: importMode && current ? current : baseFolder,
      });
      if (!picked) return;
      const found = await inspectFolder(picked);
      if (found.format_problem) {
        setFolderNote({ kind: 'problem', path: picked, message: found.format_problem });
        return;
      }
      if (found.is_prism_project) {
        const sum = found.prism_summary;
        setFolderNote({
          kind: 'prism',
          path: picked,
          message: sum
            ? `Found an existing PRISM project: ${sum.name}, ${sum.tickets_done} of ${sum.tickets_total} tickets done.`
            : 'Found an existing PRISM project.',
        });
        return;
      }
      if (!found.exists || !found.writable) {
        setFolderNote({
          kind: 'problem',
          path: picked,
          message: found.problem ?? `PRISM cannot write to ${picked}.`,
        });
        return;
      }
      setDossier(null);
      setScanError(null);
      if (importMode) {
        setWorkspaceRoot(picked);
        setWorkspaceRootTouched(true);
        void scanFolder(picked);
      } else if (found.empty) {
        setWorkspaceRoot(picked);
        setWorkspaceRootTouched(true);
      } else {
        setFolderNote({
          kind: 'nonempty',
          path: picked,
          message: `${picked} already has files in it. Import it as an existing project, or make a new folder inside it.`,
        });
      }
    } catch (err) {
      setFolderNote({
        kind: 'problem',
        path: '',
        message: err instanceof Error ? err.message : String(err),
      });
    } finally {
      setPickingFolder(false);
    }
  };

  const folderNoteView = folderNote && (
    <Alert
      severity={folderNote.kind === 'problem' ? 'error' : 'info'}
      data-testid="wizard-folder-note"
      sx={{ py: 0.5, fontSize: '13px' }}
      action={
        folderNote.kind === 'prism' && onOpenExistingProject ? (
          <Button
            size="small"
            data-testid="wizard-folder-open-existing"
            onClick={() => onOpenExistingProject(folderNote.path)}
          >
            Open it
          </Button>
        ) : folderNote.kind === 'nonempty' ? (
          <Box sx={{ display: 'flex', gap: 0.5 }}>
            {(
              <Button
                size="small"
                data-testid="wizard-folder-import-instead"
                onClick={() => switchToImport(folderNote.path)}
              >
                Import it
              </Button>
            )}
            <Button
              size="small"
              data-testid="wizard-folder-subfolder"
              onClick={() => {
                setWorkspaceRoot(
                  `${folderNote.path.replace(/[\\/]+$/, '')}/${slugify(projectName.trim() || 'new-project')}`,
                );
                setWorkspaceRootTouched(true);
                setFolderNote(null);
              }}
            >
              New subfolder
            </Button>
          </Box>
        ) : undefined
      }
    >
      {folderNote.message}
    </Alert>
  );

  const chooseFolderButton = canPickFolder() ? (
    <BusyButton
      size="small"
      variant="outlined"
      data-testid="wizard-choose-folder-btn"
      busy={pickingFolder}
      busyLabel="Choosing…"
      onClick={() => void chooseFolder()}
      sx={{ height: 40, flexShrink: 0 }}
    >
      {importMode ? 'Choose folder…' : 'Change…'}
    </BusyButton>
  ) : null;

  const scanFolder = async (pathOverride?: string, scopeOverride?: ScopeView | null) => {
    const path = (pathOverride ?? workspaceRoot).trim();
    if (!path) return;
    setScanning(true);
    setScanError(null);
    setDossier(null);
    try {
      const need = await repoScopeNeed(path).catch(() => null);
      setScopeNeed(need);
      const chosen = scopeOverride === undefined ? scopeChoice : scopeOverride;
      const found = await scanImportFolder(path, onlyPaths, chosen?.id);
      setDossier(found);
      if (!projectName.trim()) setProjectName(found.name);
    } catch (err) {
      setScanError(err instanceof Error ? err.message : String(err));
    } finally {
      setScanning(false);
    }
  };

  // Suggestions for people who are not specialists: sharper answers, edge-case questions and
  // "how we'll know it works". One card at a time; "Skip suggestions" turns them all off.
  const [skipSuggestions, setSkipSuggestions] = useState(false);
  const [checkingAnswers, setCheckingAnswers] = useState(false);
  const [rewriteQueue, setRewriteQueue] = useState<RewriteSuggestion[]>([]);
  const [rewriteIndex, setRewriteIndex] = useState(0);
  const [rewritesShown, setRewritesShown] = useState(0);
  const [handledAnswers, setHandledAnswers] = useState<string[]>([]);
  const [clarifications, setClarifications] = useState<Clarification[]>([]);
  /** `idle`: nothing to ask; `questions` and `checks`: a card is showing; `applying`: the answers
   *  are being added to the plan. */
  const [reviewPhase, setReviewPhase] = useState<'idle' | 'questions' | 'checks' | 'applying'>('idle');
  const [questionIndex, setQuestionIndex] = useState(0);
  const [answeredDecisions, setAnsweredDecisions] = useState<EdgeDecision[]>([]);
  const [checkRows, setCheckRows] = useState<CheckRow[]>([]);
  const [checkPage, setCheckPage] = useState(0);
  const [applyNote, setApplyNote] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    getWindowPrefs()
      .then((prefs) => {
        if (!cancelled) setSkipSuggestions(prefs.skip_suggestions === true);
      })
      .catch(() => {
        if (!cancelled) setSkipSuggestions(false);
      });
    return () => {
      cancelled = true;
    };
  }, [open]);

  const changeSkipSuggestions = (skip: boolean) => {
    setSkipSuggestions(skip);
    getWindowPrefs()
      .then((prefs) => setWindowPrefs({ ...prefs, skip_suggestions: skip }))
      .catch(() => undefined);
    if (skip) {
      // Everything on screen is dropped: the plan goes on as it is.
      setRewriteQueue([]);
      setReviewPhase((phase) => (phase === 'applying' ? phase : 'idle'));
    }
  };

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    listWorkflows(currentWorkspaceRoot)
      .then((listing) => {
        if (!cancelled) setWorkflows(listing.workflows);
      })
      .catch(() => {
        if (!cancelled) setWorkflows([]);
      });
    return () => {
      cancelled = true;
    };
  }, [open, currentWorkspaceRoot]);

  const chooseWorkflow = (id: string) => {
    setWorkflowId(id);
    if (id === 'prism-tdd') setTestStrategy('tdd');
    if (id === 'prism-e2e') setTestStrategy('e2e_only');
  };
  const chooseStrategy = (value: TestStrategy) => {
    setTestStrategy(value);
    setWorkflowId(value === 'tdd' ? 'prism-tdd' : 'prism-e2e');
  };

  /** Every answer back to what a new project starts with. */
  const resetForm = (config: PrismConfig, from: { source: WizardSource; root?: string }) => {
    planRun.current += 1;
    setLivePlan(null);
    setPlanStatus('idle');
    setPlanFailure(null);
    setPlanKey(null);
    setTrack(EMPTY_WIZARD_TRACK);
    setCapChoice('suggested');
    setCapAmount('');
    setTightenOpen(false);
    setCreateError(null);
    setPlanningError(null);
    setWizardPlanningResponse(null);
    setRewriteQueue([]);
    setRewriteIndex(0);
    setRewritesShown(0);
    setHandledAnswers([]);
    setClarifications([]);
    setReviewPhase('idle');
    setApplyNote(null);
    setDossier(null);
    setScanError(null);
    setRunHow('');
    setGateText('');
    setProjectName('');
    setTargetUser('');
    setCoreWorkflows('');
    setConstraints('');
    setFolderNote(null);
    setFieldErrors({});
    setGuardOpen(false);
    setSource(from.source);
    if (from.source !== 'new') {
      setWorkspaceRoot(from.root ?? '');
      setWorkspaceRootTouched(true);
    } else if (from.root) {
      setWorkspaceRoot(from.root);
      setWorkspaceRootTouched(true);
    } else {
      setWorkspaceRoot(`${baseFolder}/new-project`);
      setWorkspaceRootTouched(false);
    }
    setPlanningModel(config.models?.aliases?.planning || config.planning.default_model || STARTER_PLANNING_MODEL);
    setExecutionModel(config.models?.aliases?.fast || config.planning.default_execution_model || STARTER_EXECUTION_MODEL);
    setGenericDueDiligence(config.planning.generic_prompt_due_diligence);
    setHarness(config.harness.active || STARTER_HARNESS);
    // Defaults for a new project, whatever the open workspace uses.
    setTestStrategy('e2e_only');
    setWorkflowId('prism-e2e');
    setRunWithoutAsking(false);
    setSkills([...config.harness.skills]);
    setMcpServers([...config.harness.mcp_servers]);
  };

  /** What the person has typed or chosen, as the draft keeps it. */
  const currentDraft = () =>
    makeDraft({
      source,
      step_key: stepKey,
      project_name: projectName,
      workspace_root: workspaceRoot,
      workspace_root_touched: workspaceRootTouched,
      target_user: targetUser,
      core_workflows: coreWorkflows,
      constraints,
      run_how: runHow,
      planning_model: planningModel,
      execution_model: executionModel,
      harness,
      workflow_id: workflowId,
      test_strategy: testStrategy,
      run_without_asking: runWithoutAsking,
      ask_every_time: false,
      generic_due_diligence: genericDueDiligence,
    });

  useEffect(() => {
    if (!(open && initialConfig)) return;
    const startSource: WizardSource = importProp ? 'import' : (initialSource ?? 'new');
    resetForm(initialConfig, {
      source: startSource,
      root: startSource === 'import' ? (initialWorkspaceRoot ?? '') : initialWorkspaceRoot,
    });
    setDraftBanner(false);
    setComputerStatus({ checking: true, blocked: false });
    // The shortcuts skip the choice: a folder or a repository was already picked.
    setStep(startSource !== 'new' ? 1 : initialWorkspaceRoot ? 1 : 0);
    if (importProp && scanInitialFolder && initialWorkspaceRoot) void scanFolder(initialWorkspaceRoot);
    if (importProp || initialSource || initialWorkspaceRoot) return;
    // Plain "New project": pick up the draft that was kept, if there is one.
    let cancelled = false;
    void loadWizardDraft()
      .then(async (draft) => {
        if (cancelled || !draft) return;
        // A finished plan kept with the draft comes back with it: the wizard resumes on Review.
        const saved = draft.step_key === 'review' ? await loadWizardPlan().catch(() => null) : null;
        if (cancelled) return;
        const kept = isSavedPlan(saved) ? saved : null;
        setSource(draft.source);
        setProjectName(draft.project_name);
        setWorkspaceRoot(draft.workspace_root);
        setWorkspaceRootTouched(draft.workspace_root_touched);
        setTargetUser(draft.target_user);
        setCoreWorkflows(draft.core_workflows);
        setConstraints(draft.constraints);
        setRunHow(draft.run_how);
        setPlanningModel(draft.planning_model);
        setExecutionModel(draft.execution_model);
        setHarness(draft.harness);
        setWorkflowId(draft.workflow_id);
        setTestStrategy(draft.test_strategy as TestStrategy);
        setRunWithoutAsking(draft.run_without_asking);
        setGenericDueDiligence(draft.generic_due_diligence);
        if (kept) {
          setLivePlan(kept.plan);
          setPlanKey(kept.key);
          setPlanStatus('done');
          setCapChoice(kept.cap_choice);
          setCapAmount(kept.cap_amount);
          setGateText((kept.plan.qa_required_commands ?? []).join('\n'));
          setAppliedStackChange(kept.stack_change);
          setSuggestionsApplied(kept.suggestions_applied);
          startSuggestions(kept.plan);
        }
        const key = resumeKey(draft.source, draft.step_key, kept !== null);
        setStep(Math.max(0, WIZARD_PATHS[draft.source].indexOf(key)));
        setDraftBanner(true);
        if (draft.source !== 'new' && draft.workspace_root) void scanFolder(draft.workspace_root);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, importProp, initialConfig, initialWorkspaceRoot, initialSource]);

  const previewGateCommands = importMode
    ? gateText
        .split('\n')
        .map((line) => line.trim())
        .filter(Boolean)
    : (livePlan?.qa_required_commands ?? []);
  const previewGateKey = previewGateCommands.join('\n');
  // The review step's "Agents may run" line: how many project commands the plan allows.
  useEffect(() => {
    if (!open || (stepKey !== 'planning' && stepKey !== 'review')) return;
    let cancelled = false;
    if (!livePlan) return;
    void previewAgentPermissions(
      livePlan.dag,
      previewGateKey ? previewGateKey.split('\n') : [],
      runWithoutAsking,
      harness,
      workflowId === 'prism-tdd' ? 'tdd' : 'e2e_only',
    )
      .then((preview) => {
        if (!cancelled) setPermissionPreview(preview);
      })
      .catch(() => {
        if (!cancelled) setPermissionPreview(null);
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, stepKey, livePlan, previewGateKey, runWithoutAsking, harness, workflowId]);

  const toggleItem = (
    list: string[],
    setter: React.Dispatch<React.SetStateAction<string[]>>,
    item: string,
  ) => {
    setter(list.includes(item) ? list.filter((x) => x !== item) : [...list, item]);
  };

  const [stackChange, setStackChange] = useState('');
  const [stackChangeOpen, setStackChangeOpen] = useState(false);
  const [appliedStackChange, setAppliedStackChange] = useState('');
  const [prerequisites, setPrerequisites] = useState<PrerequisiteStatus[] | null>(null);

  // ---- Sharper answers (step 1) ----

  const answerFields: Record<string, { value: string; set: (v: string) => void }> = {
    target_user: { value: targetUser, set: setTargetUser },
    core_workflows: { value: coreWorkflows, set: setCoreWorkflows },
    constraints: { value: constraints, set: setConstraints },
  };
  const answerKey = (field: string, text: string) => `${field}:${text.trim()}`;
  const rewriteActive = isAnswersStep(stepKey) && rewriteIndex < rewriteQueue.length;

  /** Next on the first step: vague answers get a card each (at most 3 per session), then on. */
  const handleNext = async () => {
    if (!isAnswersStep(stepKey) || skipSuggestions || rewritesShown >= 3) {
      setStep((s) => s + 1);
      return;
    }
    const answers: VagueAnswer[] = Object.entries(answerFields)
      .map(([field, { value }]) => ({ field, text: value.trim() }))
      .filter((a) => a.text && !handledAnswers.includes(answerKey(a.field, a.text)));
    if (answers.length === 0) {
      setStep((s) => s + 1);
      return;
    }
    setCheckingAnswers(true);
    try {
      const found = await suggestRewrites(
        projectName.trim() || 'Untitled Project',
        answers,
        rewritesShown,
        currentWorkspaceRoot,
        // The wizard's own tool and planning model write the sharper wording.
        { harness, planningModel },
      );
      const usable = found.filter((f) => f.rewrites.length > 0).slice(0, 3 - rewritesShown);
      if (usable.length > 0) {
        setRewriteQueue(usable);
        setRewriteIndex(0);
        setRewritesShown((n) => n + usable.length);
        setHandledAnswers((list) => [...list, ...answers.map((a) => answerKey(a.field, a.text))]);
        return;
      }
    } catch {
      // A suggestion that cannot be made is simply not shown.
    } finally {
      setCheckingAnswers(false);
    }
    setStep((s) => s + 1);
  };

  /** The person chose to write an answer themselves: stay on this step afterwards. */
  const keptOwnWords = useRef(false);
  const nextRewrite = (goOn: boolean) => {
    if (!goOn) keptOwnWords.current = true;
    if (rewriteIndex + 1 < rewriteQueue.length) {
      setRewriteIndex((i) => i + 1);
      return;
    }
    setRewriteQueue([]);
    setRewriteIndex(0);
    const stay = keptOwnWords.current;
    keptOwnWords.current = false;
    if (!stay) setStep((s) => s + 1);
  };

  const chooseRewrite = (suggestion: RewriteSuggestion, chosen: string) => {
    const field = answerFields[suggestion.field];
    if (field) {
      field.set(chosen);
      setHandledAnswers((list) => [...list, answerKey(suggestion.field, chosen)]);
    }
    setClarifications((list) => [
      ...list.filter((c) => c.field !== suggestion.field),
      { field: suggestion.field, original: suggestion.original, chosen },
    ]);
    nextRewrite(true);
  };

  // ---- Questions and checks after the plan ("Tighten the plan" on the review step) ----

  const [suggestionsApplied, setSuggestionsApplied] = useState(false);

  /** What "Tighten the plan" holds for this plan: the cards are built, shown when the section is opened. */
  const startSuggestions = (plan: GeneratedProjectPlan) => {
    const proposals = plan.proposals;
    setAnsweredDecisions([]);
    setQuestionIndex(0);
    setCheckPage(0);
    setCheckRows(
      (proposals?.checks ?? []).slice(0, 5).map((c) => ({
        text: c.text,
        why: c.why,
        own: false,
        include: true,
        self: false,
      })),
    );
    setReviewPhase('idle');
  };

  const suggestionCount = (() => {
    const proposals = livePlan?.proposals;
    if (!proposals || skipSuggestions || suggestionsApplied) return 0;
    return proposals.questions.length + Math.min(5, proposals.checks.length);
  })();

  /** Opening "Tighten the plan" starts the cards: the questions first, then the checks. */
  const toggleTighten = () => {
    const open = !tightenOpen;
    setTightenOpen(open);
    if (open && reviewPhase === 'idle' && livePlan && !suggestionsApplied) {
      const hasQuestions = (livePlan.proposals?.questions.length ?? 0) > 0;
      setQuestionIndex(0);
      setCheckPage(0);
      setReviewPhase(hasQuestions ? 'questions' : checkRows.length > 0 ? 'checks' : 'idle');
    }
  };

  /** What the person confirmed goes into the specification and the tickets' criteria. */
  const finishSuggestions = async (decisions: EdgeDecision[], rows: CheckRow[]) => {
    const checks: SpecCheck[] = rows
      .filter((r) => r.include && r.text.trim())
      .map((r) => ({
        text: r.text.trim(),
        source: 'user-confirmed',
        user_will_verify: r.self,
      }));
    if (!livePlan || (checks.length === 0 && decisions.length === 0)) {
      setReviewPhase('idle');
      setSuggestionsApplied(true);
      return;
    }
    setReviewPhase('applying');
    try {
      // The wizard's own tool writes the answers in, not the open project's.
      const updated = await applyPlanDecisions(livePlan, { checks, decisions }, currentWorkspaceRoot, { harness });
      setLivePlan({ ...updated, proposals: livePlan.proposals });
    } catch (err) {
      // The answers are still kept with the project; the tickets simply were not rewritten.
      setApplyNote(err instanceof Error ? err.message : String(err));
      setLivePlan({
        ...livePlan,
        spec_record: {
          checks,
          decisions,
          clarifications: livePlan.spec_record?.clarifications ?? clarifications,
        },
      });
    } finally {
      setReviewPhase('idle');
      setSuggestionsApplied(true);
    }
  };

  const answerQuestion = (choice: string) => {
    const questions = livePlan?.proposals?.questions ?? [];
    const decisions = [
      ...answeredDecisions,
      { question: questions[questionIndex].question, choice, user_decided: true },
    ];
    setAnsweredDecisions(decisions);
    if (questionIndex + 1 < questions.length) {
      setQuestionIndex(questionIndex + 1);
    } else if (checkRows.length > 0) {
      setReviewPhase('checks');
    } else {
      void finishSuggestions(decisions, checkRows);
    }
  };

  const continueChecks = () => {
    const pages = Math.max(1, Math.ceil(checkRows.length / ITEMS_PER_CARD));
    if (checkPage + 1 < pages) {
      setCheckPage(checkPage + 1);
    } else {
      void finishSuggestions(answeredDecisions, checkRows);
    }
  };

  const reviewing = reviewPhase !== 'idle';

  /** What the planner is asked for, from what the person said and chose. */
  const planRequest = (stackInstruction?: string): GenerateProjectPlanRequest => {
    const instruction = (stackInstruction ?? appliedStackChange).trim();
    return {
      project_name: projectName.trim() || 'Untitled Project',
      target_user: targetUser.trim(),
      core_workflows: coreWorkflows.trim(),
      constraints: [
        constraints.trim(),
        importMode && runHow.trim() ? `How to run and verify it: ${runHow.trim()}` : '',
        instruction ? `Change requested to the stack: ${instruction}` : '',
      ]
        .filter(Boolean)
        .join('\n'),
      import_root: importMode ? workspaceRoot.trim() : null,
      import_paths: importMode ? onlyPaths : [],
      import_scope: importMode ? (scopeChoice?.id ?? null) : null,
      // The wizard's own tool and models plan, whatever project is open.
      harness,
      planning_model: planningModel,
      execution_model: executionModel,
      discovery_summary: wizardPlanningResponse?.summary ?? null,
      clarifications,
    };
  };

  /** Start planning (on arriving at the Planning step, "Start over", "Continue" and a changed technology). */
  const startPlanning = async (options?: { resume?: boolean; stackInstruction?: string }) => {
    if (!onGenerateProjectPlan) return;
    const request = planRequest(options?.stackInstruction);
    const mine = ++planRun.current;
    const t0 = Date.now();
    setPlanStatus('running');
    setPlanFailure(null);
    setTrack(EMPTY_WIZARD_TRACK);
    setStartedAt(t0);
    setNow(t0);
    setReviewPhase('idle');
    setSuggestionsApplied(false);
    setApplyNote(null);
    setPrerequisites(null);
    let unsubscribe: (() => void) | null = null;
    try {
      if (onSubscribePlanProgress) {
        unsubscribe = await onSubscribePlanProgress((event) => {
          if (planRun.current === mine) setTrack((tr) => trackWizardEvent(tr, event));
        });
      }
      const plan = await onGenerateProjectPlan(request, options?.resume ?? false);
      if (planRun.current !== mine) return;
      if (!plan) throw new Error('The planner did not return a plan.');
      setLivePlan(plan);
      setPlanKey(requestKey(request));
      setGateText((plan.qa_required_commands ?? []).join('\n'));
      startSuggestions(plan);
      setCapChoice('suggested');
      setCapAmount(plan.budget ? String(plan.budget.proposed_usd) : '');
      setAppliedStackChange(options?.stackInstruction?.trim() ?? appliedStackChange);
      setStackChangeOpen(false);
      setStackChange('');
      setTightenOpen(false);
      setPlanStatus('done');
      void checkPlanPrerequisites(plan, mine);
    } catch (err) {
      if (planRun.current !== mine) return;
      setPlanFailure(err instanceof Error ? err.message : String(err));
      setPlanStatus('failed');
    } finally {
      if (unsubscribe) unsubscribe();
    }
  };

  const checkPlanPrerequisites = async (plan: GeneratedProjectPlan, mine: number) => {
    if (onCheckPrerequisites && (plan.prerequisites ?? []).length > 0) {
      try {
        const found = await onCheckPrerequisites(plan.prerequisites ?? []);
        if (planRun.current === mine || mine === -1) setPrerequisites(found);
      } catch {
        setPrerequisites(null);
      }
    } else {
      setPrerequisites([]);
    }
  };

  /** Planning stops before its next planner call, nothing is written, and the wizard is back on How it's built. */
  const cancelPlanning = () => {
    planRun.current += 1;
    void cancelProjectPlan().catch(() => undefined);
    setPlanStatus('idle');
    setPlanFailure(null);
    setStep(steps.indexOf('setup'));
    onNotice?.('Planning cancelled. Nothing was created.');
  };

  // Planning starts on arriving at its step, unless the plan already answers this request.
  useEffect(() => {
    if (!open || stepKey !== 'planning') return;
    if (planStatus === 'running') return;
    if (livePlan && planKey === requestKey(planRequest())) {
      if (planStatus !== 'done') setPlanStatus('done');
      return;
    }
    if (planStatus === 'failed') return;
    void startPlanning();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, stepKey]);

  // Leaving the Planning step while it works (Back, the stepper) stops it; a failure is forgotten.
  useEffect(() => {
    if (stepKey === 'planning' || stepKey === 'review') return;
    if (planStatus === 'running') {
      planRun.current += 1;
      void cancelProjectPlan().catch(() => undefined);
    }
    if (planStatus === 'running' || planStatus === 'failed') setPlanStatus('idle');
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [stepKey]);

  // The timer ticks while planning runs.
  useEffect(() => {
    if (planStatus !== 'running') return;
    const id = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, [planStatus]);

  // The plan is ready: the primary button takes the focus.
  useEffect(() => {
    if (planStatus === 'done' && stepKey === 'planning') {
      document.querySelector<HTMLElement>('[data-testid="wizard-next-btn"]')?.focus();
    }
  }, [planStatus, stepKey]);

  // A plan that came back from the draft: its prerequisites are checked again on this computer.
  useEffect(() => {
    if (open && livePlan && prerequisites === null && planStatus === 'done') {
      void checkPlanPrerequisites(livePlan, -1);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, livePlan, planStatus]);

  const cap = capValue(capChoice, livePlan?.budget, capAmount);
  const handleConfirmCreate = async () => {
    if (!livePlan) return;
    if (cap === undefined) {
      document.querySelector<HTMLElement>('[data-testid="plan-budget-amount"]')?.focus();
      return;
    }
    setSubmitting(true);
    setCreateError(null);
    try {
      await onCreateProject({
        workspace_root: workspaceRoot.trim() || `${baseFolder}/${slugify(projectName)}`,
        project_id: livePlan.dag.project_id,
        project_name: livePlan.dag.project_name,
        harness,
        planning_model: planningModel,
        execution_model: executionModel,
        skills,
        mcp_servers: mcpServers,
        generic_prompt_due_diligence: genericDueDiligence,
        prd_markdown: livePlan.prd_markdown,
        dag: livePlan.dag,
        qa_required_commands: importMode
          ? gateText
              .split('\n')
              .map((line) => line.trim())
              .filter(Boolean)
          : (livePlan?.qa_required_commands ?? null),
        import: importMode,
        import_paths: importMode ? onlyPaths : [],
        import_scope: importMode ? (scopeChoice?.id ?? null) : null,
        launch_config: livePlan?.launch_config ?? null,
        test_strategy: workflowId === 'prism-tdd' ? 'tdd' : 'e2e_only',
        workflow: workflowId,
        run_without_asking: runWithoutAsking,
        e2e_vision_model: null,
        advisor_model: null,
        planning_calls: livePlan?.planning_calls ?? [],
        budget: livePlan?.budget ?? null,
        run_cap_usd: cap ?? null,
        spec_record: livePlan?.spec_record ?? null,
      }, { startBuilding: startAfterCreate });
      void clearWizardDraft().catch(() => undefined);
      onClose();
    } catch (err) {
      setCreateError(err instanceof Error ? err.message : String(err));
    } finally {
      setSubmitting(false);
    }
  };

  const helpSx = { fontSize: '12px', color: tokens.textMuted, mt: 0.25 };
  const cardSx = {
    p: 2,
    border: `1px solid ${tokens.border}`,
    borderRadius: '3px',
  };

  /** Ctrl+Enter in an answer: the same as Next, when Next is available. */
  const submitDescribe = () => {
    if (checkingAnswers || rewriteActive) return;
    void goOn();
  };

  const dirty = Boolean(
    projectName.trim() ||
      targetUser.trim() ||
      coreWorkflows.trim() ||
      constraints.trim() ||
      runHow.trim() ||
      livePlan ||
      (importMode && dossier),
  );

  /** A click on the choice cards: the stepper follows at once; what belongs to the old choice is dropped. */
  const chooseSource = (next: WizardSource) => {
    if (next === source) return;
    setSource(next);
    setDossier(null);
    resetScope();
    setScanError(null);
    setFolderNote(null);
    if (next === 'new') {
      setWorkspaceRoot(`${baseFolder}/${projectName.trim() ? slugify(projectName) : 'new-project'}`);
      setWorkspaceRootTouched(false);
    } else {
      setWorkspaceRoot('');
      setWorkspaceRootTouched(true);
    }
  };

  /** "Already have code?" on Describe, and the choice cards' shortcuts: carry on with another way of starting. */
  const startAnotherWay = (next: WizardSource) => {
    chooseSource(next);
    setStep(1);
  };

  /** A folder that already has files, chosen for a new project: read it as an existing project instead. */
  function switchToImport(path: string) {
    setSource('import');
    setWorkspaceRoot(path);
    setWorkspaceRootTouched(true);
    setFolderNote(null);
    setDossier(null);
    setStep(1);
    void scanFolder(path);
  }

  /** The repository was copied and is not a PRISM project: read it like a folder that was brought in. */
  const repositoryCopied = (path: string) => {
    setWorkspaceRoot(path);
    setWorkspaceRootTouched(true);
    setDossier(null);
    setStep(steps.indexOf('found'));
    void scanFolder(path);
  };

  /** The one primary action of the step the person is on. */
  const goOn = async () => {
    if (stepKey === 'describe' || stepKey === 'found') {
      const errors: { name?: string; target?: string; workflows?: string } = {};
      if (!projectName.trim()) errors.name = 'Give it a name.';
      else if (stepKey === 'describe' && requireGeneratedPlan && !targetUser.trim()) errors.target = 'Say who it is for.';
      else if (stepKey === 'describe' && requireGeneratedPlan && !coreWorkflows.trim()) errors.workflows = 'Say what people can do with it.';
      setFieldErrors(errors);
      if (errors.name) {
        document.querySelector<HTMLElement>('[data-testid="wizard-project-name"]')?.focus();
        return;
      }
      if (errors.target) return void focusField('wizard-q1-user');
      if (errors.workflows) return void focusField('wizard-q2-workflows');
    }
    await handleNext();
  };

  const requestClose = () => {
    if (dirty) setGuardOpen(true);
    else onClose();
  };
  const stopPlanning = () => {
    if (planStatus !== 'running') return;
    planRun.current += 1;
    void cancelProjectPlan().catch(() => undefined);
    setPlanStatus('idle');
  };
  const keepAndClose = async () => {
    // A plan still being written is stopped (nothing is created); a finished one is kept with the draft.
    stopPlanning();
    try {
      await saveWizardDraft(currentDraft());
      if (livePlan && planKey && stepKey === 'review') {
        const saved: SavedWizardPlan = {
          version: 1,
          key: planKey,
          plan: livePlan,
          cap_choice: capChoice,
          cap_amount: capAmount,
          stack_change: appliedStackChange,
          suggestions_applied: suggestionsApplied,
        };
        await saveWizardPlan(saved);
      }
    } catch {
      // A draft that cannot be written is simply not kept.
    }
    setGuardOpen(false);
    onClose();
  };
  const discardAndClose = async () => {
    stopPlanning();
    await clearWizardDraft().catch(() => undefined);
    setGuardOpen(false);
    onClose();
  };
  const startFresh = async () => {
    await clearWizardDraft().catch(() => undefined);
    if (initialConfig) resetForm(initialConfig, { source: 'new' });
    setStep(0);
    setDraftBanner(false);
  };

  const draftStrip = draftBanner && (
    <Box
      data-testid="wizard-draft-strip"
      sx={{ display: 'flex', alignItems: 'center', gap: 1, px: 2, py: 1, borderRadius: 1, bgcolor: tokens.selectionBg, border: `1px solid ${tokens.accent}` }}
    >
      <Typography sx={{ fontSize: '14px' }}>Continuing where you left off ·</Typography>
      <Button size="small" data-testid="wizard-start-fresh" onClick={() => void startFresh()}>
        Start fresh instead
      </Button>
    </Box>
  );

  const nameField = (
    <TextField
      label="What should we call it?"
      size="small"
      placeholder="e.g. Recipe Box"
      value={projectName}
      error={Boolean(fieldErrors.name)}
      helperText={fieldErrors.name}
      FormHelperTextProps={{ 'data-testid': 'wizard-project-name-error' } as object}
      onChange={(e) => {
        const val = e.target.value;
        setProjectName(val);
        setFieldErrors((f) => ({ ...f, name: undefined }));
        if (!importMode && !workspaceRootTouched) setWorkspaceRoot(`${baseFolder}/${slugify(val)}`);
      }}
      InputLabelProps={{ shrink: true }}
      inputProps={{ 'data-testid': 'wizard-project-name' }}
    />
  );

  const answerFieldsView = (
    <>
      {!importMode && (
        <MarkdownField
          label="Who is it for, and what problem does it solve?"
          placeholder="e.g. Home cooks who lose track of family recipes scattered across notes and screenshots"
          value={targetUser}
          onChange={(v) => {
            setTargetUser(v);
            setFieldErrors((f) => ({ ...f, target: undefined }));
          }}
          error={Boolean(fieldErrors.target)}
          helperText={fieldErrors.target}
          onSubmit={submitDescribe}
          testId="wizard-q1-user"
        />
      )}
      <MarkdownField
        label={
          importMode
            ? scopeChoice
              ? `What should PRISM do next in ${scopeChoice.display_name}?`
              : 'What do you want to change or add next?'
            : 'What should people be able to do with it?'
        }
        placeholder={
          importMode
            ? 'e.g. Let notes be tagged, and filter the list by tag'
            : 'e.g. Save a recipe, search recipes by ingredient, print a shopping list'
        }
        helperText={
          fieldErrors.workflows ??
          (importMode
            ? 'Only these changes are planned; what already works is left alone. Leave it empty and the planner proposes the next steps it can see in your documents.'
            : 'List the main things, separated by commas. Small or large: the plan is sized to match.')
        }
        error={Boolean(fieldErrors.workflows)}
        value={coreWorkflows}
        onChange={(v) => {
          setCoreWorkflows(v);
          setFieldErrors((f) => ({ ...f, workflows: undefined }));
        }}
        onSubmit={submitDescribe}
        testId="wizard-q2-workflows"
      />
      <MarkdownField
        label={importMode ? 'What must not break? (optional)' : 'Anything it must or must not do? (optional)'}
        minLines={2}
        placeholder={
          importMode ? 'e.g. Existing notes keep opening; saving stays instant' : 'e.g. Works without internet; no accounts or sign-in'
        }
        value={constraints}
        onChange={setConstraints}
        onSubmit={submitDescribe}
        testId="wizard-q3-constraints"
      />
      {importMode && (
        <TextField
          label="How do you run it and check that it works? (optional)"
          size="small"
          fullWidth
          placeholder={
            dossier?.commands.find((c) => c.role === 'launch')
              ? `e.g. ${dossier.commands.find((c) => c.role === 'launch')?.command}, then open the home page`
              : 'e.g. Start it, open the home page and add a note'
          }
          helperText="Skip it if the documents already say."
          value={runHow}
          onChange={(e) => setRunHow(e.target.value)}
          InputLabelProps={{ shrink: true }}
          FormHelperTextProps={{ sx: { fontSize: '12px', ml: 0 } }}
          inputProps={{ 'data-testid': 'wizard-import-run' }}
        />
      )}
            {onDispatchPlanningChat && (
              <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
                <Box sx={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
                  <Typography sx={{ fontSize: '13px', color: tokens.textMuted }}>
                    Optional: let the planner read your description and say what it understood.
                  </Typography>
                  <Button
                    size="small"
                    variant="outlined"
                    data-testid="wizard-dispatch-planning-btn"
                    disabled={planningDispatching}
                    onClick={async () => {
                      setPlanningDispatching(true);
                      setPlanningError(null);
                      try {
                        const res = await onDispatchPlanningChat(
                          importMode
                            ? `Import discovery for ${projectName}: wants=${coreWorkflows}; must not break=${constraints}; how to run and verify=${runHow}`
                            : `Discovery scoping for ${projectName}: user=${targetUser}; workflows=${coreWorkflows}; constraints=${constraints}`,
                          [],
                          'setup_wizard',
                          importMode ? workspaceRoot.trim() : undefined,
                          importMode ? onlyPaths : undefined,
                          importMode ? scopeChoice?.id : undefined,
                        );
                        setWizardPlanningResponse(res);
                      } catch (err) {
                        setPlanningError(
                          err instanceof Error ? err.message : String(err),
                        );
                      } finally {
                        setPlanningDispatching(false);
                      }
                    }}
                    sx={{ height: 28, flexShrink: 0 }}
                  >
                    {planningDispatching ? 'Asking…' : 'Check my description'}
                  </Button>
                </Box>
                {planningError && (
                  <Alert severity="error" sx={{ py: 0.5, fontSize: '13px' }}>
                    {planningError}
                  </Alert>
                )}
                {wizardPlanningResponse && (
                  <Box
                    data-testid="wizard-planning-response"
                    sx={{
                      p: 1.5,
                      borderRadius: '3px',
                      bgcolor: 'transparent',
                      border: `1px solid ${tokens.accent}`,
                    }}
                  >
                    <Typography sx={{ fontSize: '12px', fontWeight: 700, color: tokens.focusRing }}>
                      What the planner understood ({wizardPlanningResponse.model} via{' '}
                      {wizardPlanningResponse.harness})
                    </Typography>
                    <Box sx={{ fontSize: '13px', mt: 0.5 }}>
                      <MarkdownView source={wizardPlanningResponse.summary} variant="message" compact testId="wizard-planning-response-text" />
                    </Box>
                  </Box>
                )}
              </Box>
            )}
    </>
  );

  const describeView = (
    <Box data-testid="wizard-step-1" sx={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
      {draftStrip}
      {nameField}
      <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
        <Typography component="span" sx={{ fontSize: '14px', fontWeight: 600 }}>
          Where it will live
        </Typography>
        <Box sx={{ display: 'flex', gap: 1, alignItems: 'flex-start' }}>
          <TextField
            size="small"
            fullWidth
            value={workspaceRoot}
            helperText="A new folder is created here for the project."
            onChange={(e) => {
              setWorkspaceRootTouched(true);
              setWorkspaceRoot(e.target.value);
              setFolderNote(null);
            }}
            FormHelperTextProps={{ sx: { fontSize: '12px', ml: 0 } }}
            inputProps={{ 'data-testid': 'wizard-workspace-root', 'aria-label': 'Where it will live' }}
          />
          {chooseFolderButton}
        </Box>
      </Box>
      {folderNoteView}
      {answerFieldsView}
      <Typography data-testid="wizard-bring-in-line" sx={{ fontSize: '12px', color: tokens.textMuted }}>
        Already have code?{' '}
        <Box
          component="button"
          type="button"
          data-testid="wizard-link-import"
          onClick={() => startAnotherWay('import')}
          sx={{ border: 'none', bgcolor: 'transparent', color: tokens.focusRing, cursor: 'pointer', p: 0, font: 'inherit', textDecoration: 'underline' }}
        >
          Bring in a folder
        </Box>{' '}
        or{' '}
        <Box
          component="button"
          type="button"
          data-testid="wizard-link-github"
          onClick={() => startAnotherWay('github')}
          sx={{ border: 'none', bgcolor: 'transparent', color: tokens.focusRing, cursor: 'pointer', p: 0, font: 'inherit', textDecoration: 'underline' }}
        >
          start from GitHub
        </Box>
      </Typography>
    </Box>
  );

  /** Above the size PRISM plans whole, one of the two choices must be made before Continue. */
  const needsScopeChoice =
    importMode && scopeNeed?.needs_scope === true && !scopeChoice && !scopeAnyway && onlyPaths.length === 0;

  const scopeView = importMode && dossier && scopeNeed && (
    <Box data-testid="wizard-import-scope-area" sx={{ display: 'flex', flexDirection: 'column', gap: 1.5 }}>
      {scopeNeed.needs_scope && (
        <Box data-testid="wizard-import-big" sx={{ ...cardSx, display: 'flex', flexDirection: 'column', gap: 0.5 }}>
          <Typography sx={{ fontSize: '13px', fontWeight: 700 }}>This is a very large repository</Typography>
          <Typography sx={{ fontSize: '13px' }}>
            {scopeNeed.tracked_files.toLocaleString()} files. PRISM read the list of them straight from Git; nothing was opened or changed.
          </Typography>
        </Box>
      )}
      {scopeChoice ? (
        <Box
          data-testid="wizard-import-scope-card"
          sx={{ ...cardSx, display: 'flex', gap: 1.5, alignItems: 'flex-start', justifyContent: 'space-between', borderColor: STATUS_VAR.ok.border }}
        >
          <Box sx={{ minWidth: 0 }}>
            <Typography data-testid="wizard-import-scope-name" sx={{ fontSize: '13px', fontWeight: 700 }}>
              Scope: {scopeChoice.display_name}
            </Typography>
            <Typography data-testid="wizard-import-scope-facts" sx={{ fontSize: '13px' }}>
              May change <code>{scopeChoice.change.join(', ')}</code>
              {(scopeChoice.read ?? []).length > 0 ? ` · can read ${(scopeChoice.read ?? []).join(', ')}` : ''}
              {(scopeChoice.checks?.ticket ?? []).length > 0
                ? ` · ${(scopeChoice.checks?.ticket ?? []).length} check${(scopeChoice.checks?.ticket ?? []).length === 1 ? '' : 's'}`
                : ''}
            </Typography>
          </Box>
          <Button size="small" variant="outlined" data-testid="wizard-import-scope-change" onClick={() => setScopePickerOpen(true)} sx={{ flexShrink: 0 }}>
            Change…
          </Button>
        </Box>
      ) : scopeNeed.needs_scope ? (
        <Box
          data-testid="wizard-import-scope-gate"
          role="group"
          aria-label="A scope is needed"
          sx={{
            ...cardSx,
            display: 'flex',
            flexDirection: 'column',
            gap: 1,
            borderColor: STATUS_VAR.needsYou.border,
            bgcolor: STATUS_VAR.needsYou.bg,
          }}
        >
          <Typography sx={{ fontSize: '13px' }}>
            <strong>Choose the part PRISM should work in.</strong> This repository is too large to plan as a whole.
          </Typography>
          <Box sx={{ display: 'flex', gap: 2, alignItems: 'center', flexWrap: 'wrap' }}>
            <Button size="small" variant="contained" data-testid="wizard-import-scope-choose" onClick={() => setScopePickerOpen(true)}>
              Choose a scope…
            </Button>
            <Box
              component="button"
              type="button"
              data-testid="wizard-import-scope-anyway"
              aria-pressed={scopeAnyway}
              onClick={() => setScopeAnyway((v) => !v)}
              sx={{ border: 'none', bgcolor: 'transparent', color: tokens.focusRing, cursor: 'pointer', p: 0, font: 'inherit', textDecoration: 'underline' }}
            >
              {scopeAnyway ? 'Working on all of it. Choose a scope instead.' : 'Work on all of it anyway'}
            </Box>
          </Box>
          {scopeAnyway && (
            <Typography data-testid="wizard-import-scope-anyway-note" sx={{ fontSize: '12px' }}>
              PRISM reads only part of a repository this large, so the plan may miss parts of it, and planning costs more.
            </Typography>
          )}
        </Box>
      ) : (
        <Box>
          <Box
            component="button"
            type="button"
            data-testid="wizard-import-scope-optional"
            onClick={() => setScopePickerOpen(true)}
            sx={{ border: 'none', bgcolor: 'transparent', color: tokens.focusRing, cursor: 'pointer', p: 0, font: 'inherit', textDecoration: 'underline', fontSize: '13px' }}
          >
            Work in one part only…
          </Box>
        </Box>
      )}
    </Box>
  );

  const foundView = (
    <Box data-testid="wizard-step-1" sx={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
      {draftStrip}
                <Box sx={{ display: 'flex', gap: 1, alignItems: 'flex-start' }}>
                  <TextField
                    label="Project folder"
                    size="small"
                    fullWidth
                    placeholder="e.g. /home/me/projects/my-app"
                    value={workspaceRoot}
                    onChange={(e) => {
                      setWorkspaceRoot(e.target.value);
                      setDossier(null);
                      resetScope();
                      setScanError(null);
                      setFolderNote(null);
                    }}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') void scanFolder();
                    }}
                    InputLabelProps={{ shrink: true }}
                    inputProps={{ 'data-testid': 'wizard-workspace-root' }}
                  />
                  {chooseFolderButton}
                  <Button
                    size="small"
                    variant="contained"
                    data-testid="wizard-import-scan-btn"
                    disabled={scanning || !workspaceRoot.trim()}
                    onClick={() => void scanFolder()}
                    sx={{ height: 40, flexShrink: 0 }}
                  >
                    {scanning ? 'Reading…' : 'Look at the project'}
                  </Button>
                </Box>
                <TextField
                  label="Only look at these folders (optional)"
                  size="small"
                  fullWidth
                  multiline
                  minRows={1}
                  maxRows={4}
                  placeholder="e.g. drivers/net, arch/arm64 (one per line or comma separated; globs such as drivers/**/*.c work)"
                  helperText="For a very large project: leave it empty to look at everything. Press “Look at the project” again after changing it."
                  value={onlyPathsText}
                  onChange={(e) => {
                    setOnlyPathsText(e.target.value);
                    setDossier(null);
                  }}
                  InputLabelProps={{ shrink: true }}
                  inputProps={{ 'data-testid': 'wizard-import-paths' }}
                />
                {folderNoteView}
                {scanError && (
                  <Alert severity="error" data-testid="wizard-import-error" sx={{ py: 0.5, fontSize: '13px' }}>
                    {scanError}
                  </Alert>
                )}
                {dossier && (
                  <Box data-testid="wizard-import-found" sx={{ ...cardSx, display: 'flex', flexDirection: 'column', gap: 0.75 }}>
                    <Typography sx={{ fontSize: '13px', fontWeight: 700 }}>What we found</Typography>
                    <Typography data-testid="wizard-import-stack" sx={{ fontSize: '13px' }}>
                      <strong>{dossier.name}</strong> · {dossier.kind === 'unknown' ? 'kind not clear' : dossier.kind}
                      {dossier.stack.length > 0 ? ` · ${dossier.stack.join(', ')}` : ''}
                      {dossier.languages.length > 0
                        ? ` · ${dossier.languages
                            .slice(0, 3)
                            .map((l) => `${l.name} (${l.files} files)`)
                            .join(', ')}`
                        : ''}
                    </Typography>
                    <Typography data-testid="wizard-import-commands" sx={{ fontSize: '13px' }}>
                      {dossier.commands.filter((c) => c.role !== 'setup').length > 0
                        ? `Commands: ${dossier.commands
                            .filter((c) => c.role !== 'setup')
                            .map((c) => `${c.role}: ${c.command}`)
                            .join(' · ')}`
                        : 'No build or test commands found.'}
                    </Typography>
                    <Typography data-testid="wizard-import-tests" sx={{ fontSize: '13px' }}>
                      Tests: {dossier.tests.e2e_total} end-to-end spec{dossier.tests.e2e_total === 1 ? '' : 's'},{' '}
                      {dossier.tests.e2e_real} driving the real app
                      {dossier.tests.e2e_stand_in > 0
                        ? ` (${dossier.tests.e2e_stand_in} use a stand-in)`
                        : ''}
                      {dossier.tests.test_files > 0 ? ` · ${dossier.tests.test_files} test files in all` : ''}
                    </Typography>
                    {dossier.needs_e2e_harness && (
                      <Typography data-testid="wizard-import-harness-note" sx={{ fontSize: '13px', color: tokens.textMuted }}>
                        Nothing drives the real app yet, so the first step of the plan builds a test
                        that does. Later changes can then be checked the way you would check them.
                      </Typography>
                    )}
                    <Typography data-testid="wizard-import-scope" sx={{ fontSize: '13px' }}>
                      Read {(dossier.scanned_files ?? 0).toLocaleString()} of{' '}
                      {(dossier.total_files ?? 0).toLocaleString()} files
                      {(dossier.paths ?? []).length > 0 ? `, only in ${(dossier.paths ?? []).join(', ')}` : ''}.
                    </Typography>
                    {(dossier.left_out ?? []).length > 0 && (
                      <Alert severity="warning" data-testid="wizard-import-left-out" sx={{ py: 0.5, fontSize: '13px' }}>
                        {(dossier.left_out ?? []).reduce((n, l) => n + l.files, 0).toLocaleString()} files were left
                        out, so nothing below describes them:
                        <Box component="ul" sx={{ m: 0, pl: 2.5 }}>
                          {(dossier.left_out ?? []).map((l) => (
                            <li key={`${l.why}-${l.folder}`} data-testid={`wizard-import-left-out-${l.folder}`}>
                              {l.folder}: {l.files.toLocaleString()} ({l.why})
                            </li>
                          ))}
                        </Box>
                        {dossier.truncated
                          ? 'The project is bigger than the safety limit. Use “Only look at these folders” to choose the part you want to work on.'
                          : ''}
                      </Alert>
                    )}
                    {(dossier.case_collision_total ?? 0) > 0 && (
                      <Alert severity="warning" data-testid="wizard-import-case-collisions" sx={{ py: 0.5, fontSize: '13px' }}>
                        {dossier.case_collision_total} pair{dossier.case_collision_total === 1 ? '' : 's'} of files differ
                        only by letter case, which breaks on Windows and macOS: {(dossier.case_collisions ?? []).join('; ')}
                      </Alert>
                    )}
                    <Typography sx={helpSx}>
                      {dossier.docs.length} document{dossier.docs.length === 1 ? '' : 's'} read
                      {dossier.skipped_sensitive > 0
                        ? `; ${dossier.skipped_sensitive} file${dossier.skipped_sensitive === 1 ? '' : 's'} that may hold secrets left unread`
                        : ''}
                      .
                    </Typography>
                  </Box>
                )}
                {dossier && (
                  <DetectionCard
                    key={`${dossier.root}|${dossier.detection?.kind ?? ''}|${dossier.detection?.confidence ?? ''}`}
                    tokens={tokens}
                    detection={dossier.detection}
                    workflows={workflows}
                    workflowId={workflowId}
                    onWorkflow={chooseWorkflow}
                  />
                )}
                {scopeView}
                <TextField
                  label="What should we call it?"
                  size="small"
                  value={projectName}
                  onChange={(e) => setProjectName(e.target.value)}
                  InputLabelProps={{ shrink: true }}
                  inputProps={{ 'data-testid': 'wizard-project-name' }}
                />
      {answerFieldsView}
    </Box>
  );

  const planFailureView = planFailure !== null && {
    view: describeFailure(planFailure, track, harnessLabel(harness)),
    details: planFailure,
  };
  const planDone = planStatus === 'done' && livePlan !== null;
  const stages = wizardStages(track, planDone);
  const bar = wizardBar(track, planDone);

  const planningView = (
    <Box data-testid="wizard-step-3" sx={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
      <StepPlanning
        stages={stages}
        bar={bar}
        elapsed={formatClock(((planDone ? now || startedAt : now) - startedAt) / 1000)}
        done={planDone}
        failure={planFailureView || null}
        canResume={track.epics !== null}
        onCancel={cancelPlanning}
        onStartOver={() => void startPlanning()}
        onContinue={() => void startPlanning({ resume: true })}
      />
    </Box>
  );

  const tightenView = (
    <>
      {reviewPhase === 'questions' && livePlan?.proposals?.questions[questionIndex] && (
        <EdgeCaseCard
          key={`q-${questionIndex}`}
          tokens={tokens}
          question={livePlan.proposals.questions[questionIndex]}
          index={questionIndex}
          total={livePlan.proposals.questions.length}
          skipSuggestions={skipSuggestions}
          onSkipChange={changeSkipSuggestions}
          onChoose={answerQuestion}
        />
      )}
      {reviewPhase === 'checks' && (
        <ChecksCard
          key={`c-${checkPage}`}
          tokens={tokens}
          rows={checkRows}
          page={checkPage}
          skipSuggestions={skipSuggestions}
          onSkipChange={changeSkipSuggestions}
          onChange={setCheckRows}
          onContinue={continueChecks}
        />
      )}
      {reviewPhase === 'applying' && (
        <Box data-testid="wizard-suggestions-applying" sx={cardSx}>
          <Typography sx={{ fontSize: '13px' }}>Adding your answers to the plan…</Typography>
        </Box>
      )}
    </>
  );

  const stackView =
    livePlan && !importMode ? (
      <>
        <Typography sx={{ fontSize: '13px' }}>
          <Box
            component="button"
            type="button"
            data-testid="wizard-stack-change-btn"
            onClick={() => setStackChangeOpen((prev) => !prev)}
            sx={{ border: 'none', bgcolor: 'transparent', color: tokens.focusRing, cursor: 'pointer', fontSize: '13px', textDecoration: 'underline', p: 0, fontFamily: 'inherit' }}
          >
            Change the technology
          </Box>
        </Typography>
        {stackChangeOpen && (
          <Box data-testid="wizard-stack-change" sx={{ ...cardSx, display: 'flex', flexDirection: 'column', gap: 1 }}>
            <Typography sx={{ fontSize: '13px' }}>
              Say what it should be built with instead. The whole plan is written again with your instruction added to the
              constraints.
            </Typography>
            <Box sx={{ display: 'flex', gap: 1 }}>
              <TextField
                size="small"
                fullWidth
                placeholder="for example: use Electron instead"
                value={stackChange}
                onChange={(e) => setStackChange(e.target.value)}
                inputProps={{ 'data-testid': 'wizard-stack-change-input' }}
                sx={{ '& .MuiInputBase-root': { fontSize: '13px', height: 28 } }}
              />
              <Button
                size="small"
                variant="contained"
                data-testid="wizard-stack-change-apply"
                disabled={!stackChange.trim()}
                onClick={() => {
                  const instruction = stackChange.trim();
                  setStep(steps.indexOf('planning'));
                  void startPlanning({ stackInstruction: instruction });
                }}
                sx={{ height: 28, flexShrink: 0, fontSize: '12px' }}
              >
                Write the plan again
              </Button>
            </Box>
          </Box>
        )}
      </>
    ) : null;

  const gatesView =
    importMode && livePlan ? (
      <Box data-testid="wizard-import-gates-card" sx={{ ...cardSx, display: 'flex', flexDirection: 'column', gap: 0.75 }}>
        <Typography sx={{ fontSize: '13px', fontWeight: 700 }}>Checks that run before a change is merged</Typography>
        <Typography sx={helpSx}>
          These come from the project&rsquo;s own build files. Change them if you check the project differently; one command per line.
        </Typography>
        <TextField
          size="small"
          fullWidth
          multiline
          minRows={2}
          value={gateText}
          onChange={(e) => setGateText(e.target.value)}
          inputProps={{ 'data-testid': 'wizard-import-gates', style: { fontFamily: 'monospace', fontSize: '13px' } }}
        />
      </Box>
    ) : null;

  const reviewView = livePlan && (
    <Box data-testid="wizard-step-3" sx={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
      <StepReview
        plan={livePlan}
        projectName={projectName}
        importMode={importMode}
        harness={harness}
        planningModel={planningModel}
        executionModel={executionModel}
        permissionPreview={permissionPreview}
        capChoice={capChoice}
        capAmount={capAmount}
        capInvalid={cap === undefined}
        onCap={(choice, amount) => {
          setCapChoice(choice);
          setCapAmount(amount);
        }}
        prerequisites={prerequisites}
        suggestions={suggestionCount}
        tightenDone={suggestionsApplied && (livePlan.proposals?.questions.length ?? 0) + (livePlan.proposals?.checks.length ?? 0) > 0}
        tightenOpen={tightenOpen}
        onTightenToggle={toggleTighten}
        tighten={tightenView}
        stack={stackView}
        gates={gatesView}
        createError={createError}
        applyNote={reviewing ? null : applyNote}
      />
    </Box>
  );

  const busyNext = checkingAnswers || scanning;
  const primary = (() => {
    switch (stepKey) {
      case 'start':
        return { label: 'Continue', disabled: computerStatus.checking || computerStatus.blocked, busy: false, testId: 'wizard-next-btn', run: () => void goOn() };
      case 'describe':
        return { label: checkingAnswers ? 'Checking…' : 'Continue', disabled: checkingAnswers || rewriteActive, busy: false, testId: 'wizard-next-btn', run: () => void goOn() };
      case 'repo':
        return {
          label: githubState.cloning ? 'Copying…' : 'Copy it and continue',
          disabled: !githubState.canClone,
          busy: githubState.cloning,
          testId: 'github-clone-btn',
          run: () => githubSubmit.current?.(),
        };
      case 'found':
        return {
          label: checkingAnswers ? 'Checking…' : 'Continue',
          disabled: busyNext || rewriteActive || dossier === null || needsScopeChoice,
          busy: false,
          testId: 'wizard-next-btn',
          run: () => void goOn(),
        };
      case 'setup':
        return { label: 'Write the plan', disabled: false, busy: false, testId: 'wizard-next-btn', run: () => void goOn() };
      case 'planning':
        return {
          label: 'Review the plan',
          disabled: !planDone,
          busy: false,
          testId: 'wizard-next-btn',
          run: () => void goOn(),
        };
      default:
        return {
          label: importMode
            ? startAfterCreate
              ? 'Set up and start building'
              : 'Set up project'
            : startAfterCreate
              ? 'Create and start building'
              : 'Create project',
          disabled: !livePlan || reviewing || !projectName.trim() || cap === undefined,
          busy: submitting,
          testId: 'wizard-create-btn',
          run: () => void handleConfirmCreate(),
        };
    }
  })();

  return (
    <>
      <WizardFrame
        open={open}
        tokens={tokens}
        steps={steps}
        step={step}
        stepperLocked={githubState.cloning}
        onGoTo={setStep}
        onRequestClose={requestClose}
        footer={
          <>
            {stepKey === 'review' && (
              <FormControlLabel
                sx={{ m: 0, '& .MuiFormControlLabel-label': { fontSize: '12px' } }}
                control={
                  <Checkbox
                    size="small"
                    checked={!startAfterCreate}
                    disabled={submitting}
                    onChange={(e) => setStartAfterCreate(!e.target.checked)}
                    inputProps={{ 'data-testid': 'wizard-just-create-checkbox' } as React.InputHTMLAttributes<HTMLInputElement>}
                  />
                }
                label={importMode ? "Just set it up, I'll start later" : "Just create it, I'll start later"}
              />
            )}
            {step > 0 && (
              <Button
                size="small"
                variant="outlined"
                data-testid="wizard-back-btn"
                disabled={githubState.cloning || submitting}
                onClick={() => setStep((s) => (stepKey === 'review' ? Math.min(s - 1, steps.indexOf('setup')) : s - 1))}
              >
                Back
              </Button>
            )}
            <BusyButton
              variant="contained"
              data-testid={primary.testId}
              busy={primary.busy || (stepKey === 'review' && submitting)}
              busyLabel={stepKey === 'review' ? (startAfterCreate ? 'Creating and starting…' : 'Creating…') : primary.label}
              disabled={primary.disabled}
              onClick={primary.run}
            >
              {primary.label}
            </BusyButton>
          </>
        }
      >
        {rewriteActive && (
          <Box data-testid="wizard-step-1-card" sx={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
            <RewriteCard
              key={`${rewriteIndex}-${rewriteQueue[rewriteIndex].field}`}
              tokens={tokens}
              suggestion={rewriteQueue[rewriteIndex]}
              index={rewriteIndex}
              total={rewriteQueue.length}
              skipSuggestions={skipSuggestions}
              onSkipChange={changeSkipSuggestions}
              onChoose={(text) => chooseRewrite(rewriteQueue[rewriteIndex], text)}
              onKeep={() => nextRewrite(false)}
            />
          </Box>
        )}
        {stepKey === 'start' && (
          <>
            {draftStrip}
            <StartStep
              tokens={tokens}
              source={source}
              onChoose={chooseSource}
              onContinue={() => !computerStatus.checking && !computerStatus.blocked && void goOn()}
              workspaceRoot={currentWorkspaceRoot}
              onComputerStatus={setComputerStatus}
            />
          </>
        )}
        {stepKey === 'describe' && !rewriteActive && describeView}
        {stepKey === 'repo' && (
          <GithubStartPanel
            tokens={tokens}
            submitRef={githubSubmit}
            onState={setGithubState}
            onOpenExisting={(path) => onOpenExistingProject?.(path)}
            onImport={repositoryCopied}
          />
        )}
        {stepKey === 'found' && !rewriteActive && foundView}
        {stepKey === 'setup' && draftStrip}
        {stepKey === 'setup' && (
          <StepSetup
            tokens={tokens}
            currentWorkspaceRoot={currentWorkspaceRoot}
            planningModel={planningModel}
            executionModel={executionModel}
            harness={harness}
            onPlanningModel={setPlanningModel}
            onExecutionModel={setExecutionModel}
            onHarness={setHarness}
            runWithoutAsking={runWithoutAsking}
            onRunWithoutAsking={setRunWithoutAsking}
            workflows={workflows}
            workflowId={workflowId}
            onWorkflow={chooseWorkflow}
            testStrategy={testStrategy}
            onStrategy={chooseStrategy}
            skipSuggestions={skipSuggestions}
            onSkipSuggestions={changeSkipSuggestions}
            genericDueDiligence={genericDueDiligence}
            onDueDiligence={setGenericDueDiligence}
            skills={skills}
            mcpServers={mcpServers}
            onToggleSkill={(id) => toggleItem(skills, setSkills, id)}
            onToggleMcp={(id) => toggleItem(mcpServers, setMcpServers, id)}
          />
        )}
        {stepKey === 'planning' && planningView}
        {stepKey === 'review' && (
          <>
            {draftStrip}
            {reviewView}
          </>
        )}
      </WizardFrame>
      <ScopePicker
        open={scopePickerOpen}
        workspaceRoot={workspaceRoot.trim()}
        projectName={dossier?.name || projectName.trim() || 'this repository'}
        mode={scopeChoice ? 'edit' : 'new'}
        scopeId={scopeChoice?.id}
        onClose={() => setScopePickerOpen(false)}
        onUse={(saved) => {
          setScopePickerOpen(false);
          setScopeChoice(saved);
          setScopeAnyway(false);
          // The dossier the planner reads is the scope's own.
          void scanFolder(workspaceRoot.trim(), saved);
        }}
      />
      <CloseGuard
        open={open && guardOpen}
        onKeep={() => void keepAndClose()}
        onDiscard={() => void discardAndClose()}
        onBack={() => setGuardOpen(false)}
      />
    </>
  );
};
