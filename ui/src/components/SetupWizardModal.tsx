import { PlanBudgetProposal } from './BudgetControls';
import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Alert,
  Box,
  Button,
  Checkbox,
  Dialog,
  DialogActions,
  DialogContent,
  DialogTitle,
  FormControlLabel,
  MenuItem,
  Select,
  Step,
  StepLabel,
  Stepper,
  Switch,
  TextField,
  Typography,
} from '@mui/material';
import AutoAwesomeOutlinedIcon from '@mui/icons-material/AutoAwesomeOutlined';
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
  TicketDag,
  Prerequisite,
  PrerequisiteStatus,
  ProjectDossier,
  RewriteSuggestion,
  SpecCheck,
  VagueAnswer,
  WorkflowSummary,
} from '../types/prism';
import {
  applyPlanDecisions,
  configuredFallbackModels,
  defaultProjectsFolder,
  getWindowPrefs,
  inspectFolder,
  listWorkflows,
  previewAgentPermissions,
  scanImportFolder,
  setWindowPrefs,
  suggestRewrites,
} from '../api/prismClient';
import { canPickFolder, pickFolder } from '../api/folderPicker';
import { BusyButton } from './BusyButton';
import { GithubStartPanel } from './GithubStartPanel';
import { WorkflowDiagram } from './WorkflowSettingsSection';
import {
  ChecksCard,
  EdgeCaseCard,
  ITEMS_PER_CARD,
  RewriteCard,
  SkipSuggestionsToggle,
  type CheckRow,
} from './PlanSuggestionCards';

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
  /** The folder chosen for a new project already has files: switch to importing it. */
  onImportInstead?: (workspaceRoot: string, options?: { scan?: boolean }) => void;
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
  ) => Promise<PlanningChatResponse | null>;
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

const HARNESS_OPTIONS = [
  'claude',
  'opencode',
  'pi',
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

const STEP_LABELS = ['Describe your app', 'Who builds it', 'Review the plan'];
const IMPORT_STEP_LABELS = ['Your project', 'Who builds it', 'Review the plan'];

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

export const SetupWizardModal: React.FC<SetupWizardModalProps> = ({
  open,
  importMode = false,
  tokens,
  initialConfig,
  effectiveModels = [],
  currentWorkspaceRoot,
  initialWorkspaceRoot,
  requireGeneratedPlan = false,
  onClose,
  onOpenExistingProject,
  onImportInstead,
  scanInitialFolder,
  initialSource,
  onCreateProject,
  onDispatchPlanningChat,
  onGenerateProjectPlan,
  onCheckPrerequisites,
  onSubscribePlanProgress,
}) => {
  const [baseFolder, setBaseFolder] = useState(() =>
    parentFolder(requireGeneratedPlan ? currentWorkspaceRoot : undefined),
  );
  const [step, setStep] = useState(0);
  /** Where a new project comes from: written from scratch, or copied from a GitHub repository. */
  const [source, setSource] = useState<'new' | 'github'>(initialSource ?? 'new');
  const [planningDispatching, setPlanningDispatching] = useState(false);
  const [planningError, setPlanningError] = useState<string | null>(null);
  const [wizardPlanningResponse, setWizardPlanningResponse] =
    useState<PlanningChatResponse | null>(null);
  const [generatingPlan, setGeneratingPlan] = useState(false);
  const [planProgress, setPlanProgress] = useState<string[]>([]);
  const [planError, setPlanError] = useState<string | null>(null);
  const [createError, setCreateError] = useState<string | null>(null);
  const [livePlan, setLivePlan] = useState<GeneratedProjectPlan | null>(null);
  /** The spending cap the person approved on the review step (-1 = unlimited). */
  const [approvedCap, setApprovedCap] = useState<number | null>(null);
  const [openSlices, setOpenSlices] = useState<Record<string, boolean>>({});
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
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [skills, setSkills] = useState<string[]>([
    'prism-orchestrator-cli',
    'grill-me',
    'to-spec',
    'to-tickets',
  ]);
  const [mcpServers, setMcpServers] = useState<string[]>([
    'filesystem',
    'git-audit',
    'playwright-e2e',
  ]);
  const [submitting, setSubmitting] = useState(false);
  // Unattended is the default: creating the project also starts the build.
  const [startAfterCreate, setStartAfterCreate] = useState(true);

  // Importing an existing project: what the scan of the folder found, how the person runs it,
  // and the checks PRISM will run before a change is merged (editable on the review step).
  const [dossier, setDossier] = useState<ProjectDossier | null>(null);
  const [scanning, setScanning] = useState(false);
  const [scanError, setScanError] = useState<string | null>(null);
  const [runHow, setRunHow] = useState('');
  const [gateText, setGateText] = useState('');
  const stepLabels = importMode ? IMPORT_STEP_LABELS : STEP_LABELS;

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
            {onImportInstead && (
              <Button
                size="small"
                data-testid="wizard-folder-import-instead"
                onClick={() => onImportInstead(folderNote.path)}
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

  const scanFolder = async (pathOverride?: string) => {
    const path = (pathOverride ?? workspaceRoot).trim();
    if (!path) return;
    setScanning(true);
    setScanError(null);
    setDossier(null);
    try {
      const found = await scanImportFolder(path);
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

  useEffect(() => {
    if (open && initialConfig) {
      setStep(0);
      setLivePlan(null);
      setPlanError(null);
      setCreateError(null);
      setPlanProgress([]);
      setOpenSlices({});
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
      setSource(initialSource ?? 'new');
      if (importMode) {
        setWorkspaceRoot(initialWorkspaceRoot ?? '');
        setWorkspaceRootTouched(true);
        if (scanInitialFolder && initialWorkspaceRoot) void scanFolder(initialWorkspaceRoot);
      } else if (initialWorkspaceRoot) {
        setWorkspaceRoot(initialWorkspaceRoot);
        setWorkspaceRootTouched(true);
      } else {
        setWorkspaceRootTouched(false);
      }
      setShowAdvanced(false);
      setPlanningModel(
        initialConfig.models?.aliases?.planning ||
          initialConfig.planning.default_model ||
          STARTER_PLANNING_MODEL,
      );
      setExecutionModel(
        initialConfig.models?.aliases?.fast ||
          initialConfig.planning.default_execution_model ||
          STARTER_EXECUTION_MODEL,
      );
      setGenericDueDiligence(initialConfig.planning.generic_prompt_due_diligence);
      setHarness(initialConfig.harness.active || STARTER_HARNESS);
      // Defaults for a new project, whatever the open workspace uses.
      setTestStrategy('e2e_only');
      setRunWithoutAsking(false);
      setSkills(
        initialConfig.harness.skills.length > 0
          ? [...initialConfig.harness.skills]
          : ['prism-orchestrator-cli', 'grill-me'],
      );
      setMcpServers(
        initialConfig.harness.mcp_servers.length > 0
          ? [...initialConfig.harness.mcp_servers]
          : ['filesystem', 'git-audit'],
      );
    }
  }, [open, importMode, initialConfig, initialWorkspaceRoot, initialSource]);

  const availableModels = useMemo(() => {
    if (effectiveModels.length > 0) {
      return [...effectiveModels];
    }
    const fromCfg = initialConfig ? configuredFallbackModels(initialConfig) : [];
    const base =
      fromCfg.length > 0
        ? fromCfg
        : [STARTER_PLANNING_MODEL, STARTER_EXECUTION_MODEL];
    return [...new Set(base)].sort();
  }, [effectiveModels, initialConfig]);

  // The core's model list already includes the project's own default models (policy applied).
  const modelChoices = availableModels;

  // Never swap the intended model for another one: a value that was not discovered stays
  // selected and is offered as an extra option (the harness is handed the name as is).
  const optionsWith = (value: string) =>
    value && !modelChoices.includes(value) ? [value, ...modelChoices] : modelChoices;
  const modelLabel = (m: string) =>
    modelChoices.includes(m) ? m : `${m} (not detected \u2014 will be passed as is)`;

  const workflowItems = useMemo(
    () =>
      coreWorkflows
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean),
    [coreWorkflows],
  );

  // Browser preview only: a placeholder outline so the screens can be shown without a planner.
  // The desktop app never creates a project from it (see `requireGeneratedPlan`).
  const placeholderDag = useMemo<TicketDag>(() => {
    const projectId = slugify(projectName);
    const execModel =
      initialConfig?.planning.default_execution_model ?? 'claude-haiku';
    const slice1Title = workflowItems[0]
      ? `Core ${workflowItems[0]}`
      : `${projectName} vertical slice bootstrap`;
    const slice2Title = workflowItems[1]
      ? `End-to-end ${workflowItems[1]}`
      : `${projectName} verification & export`;

    return {
      project_id: projectId,
      project_name: projectName.trim() || 'Untitled Project',
      architectural_layers: ['Core Domain', 'Persistence', 'UI / Viewport'],
      output_layers: ['UI / Viewport'],
      tickets: [
        {
          id: 'S01',
          title: slice1Title,
          description: `First thin vertical slice for ${projectName} targeting ${targetUser}.`,
          status: 'queued',
          depends_on: [],
          layers_impacted: ['Core Domain', 'UI / Viewport'],
          implementation_state: 'make_it_red',
          model_assignment: {
            model: execModel,
            rationale: 'Smallest-model-first initial vertical slice.',
            user_override: false,
            context_tokens: 16000,
          },
          worktree_branch: null,
          milestone_id: 'm1-mvp',
        },
        {
          id: 'S02',
          title: slice2Title,
          description: `Second vertical slice building on S01 under constraints: ${constraints}.`,
          status: 'queued',
          depends_on: ['S01'],
          layers_impacted: ['Persistence', 'UI / Viewport'],
          implementation_state: 'make_it_red',
          model_assignment: {
            model: planningModel,
            rationale: 'Selected planning model for integration slice.',
            user_override: false,
            context_tokens: 28000,
          },
          worktree_branch: null,
          milestone_id: 'm1-mvp',
        },
      ],
      milestones: [
        {
          id: 'm1-mvp',
          version: 'v0.1.0',
          label: 'Initial Vertical Release',
          required_tickets: ['S01', 'S02'],
          vision_e2e_passed: false,
          stable_git_tag: null,
          standup_review_artifact: null,
        },
      ],
    };
  }, [projectName, workflowItems, targetUser, constraints, planningModel, initialConfig]);

  const placeholderPrdMarkdown = useMemo(() => {
    const bulletWorkflows =
      workflowItems.length > 0
        ? workflowItems.map((w) => `- ${w}`).join('\n')
        : '- (not described yet)';
    return [
      `# PRD — ${projectName.trim() || 'Untitled Project'}`,
      '',
      '## Who it is for',
      targetUser.trim() || '(not described yet)',
      '',
      '## What people can do with it',
      bulletWorkflows,
      '',
      '## Must and must not',
      constraints.trim() || '(nothing stated)',
    ].join('\n');
  }, [projectName, targetUser, workflowItems, constraints]);

  const activeDag = livePlan?.dag ?? placeholderDag;
  const previewGateCommands = importMode
    ? gateText
        .split('\n')
        .map((line) => line.trim())
        .filter(Boolean)
    : (livePlan?.qa_required_commands ?? []);
  const previewGateKey = previewGateCommands.join('\n');
  // The review step's "Agents may run" line: how many project commands the plan allows.
  useEffect(() => {
    if (!open || step !== 2) return;
    let cancelled = false;
    void previewAgentPermissions(
      activeDag,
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
  }, [open, step, activeDag, previewGateKey, runWithoutAsking, harness, workflowId]);
  const activePrdMarkdown = livePlan?.prd_markdown ?? placeholderPrdMarkdown;
  const warnings = livePlan?.warnings ?? [];
  const briefReady = importMode ? dossier !== null : coreWorkflows.trim().length > 0;
  const canCreate = !requireGeneratedPlan || livePlan !== null;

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
  const rewriteActive = step === 0 && rewriteIndex < rewriteQueue.length;

  /** Next on the first step: vague answers get a card each (at most 3 per session), then on. */
  const handleNext = async () => {
    if (step !== 0 || skipSuggestions || rewritesShown >= 3) {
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

  // ---- Questions and checks after the plan (step 3) ----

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
    const hasQuestions = (proposals?.questions.length ?? 0) > 0;
    const hasChecks = (proposals?.checks.length ?? 0) > 0;
    setReviewPhase(
      skipSuggestions || !(hasQuestions || hasChecks)
        ? 'idle'
        : hasQuestions
          ? 'questions'
          : 'checks',
    );
  };

  /** What the person confirmed goes into the specification and the slices' criteria. */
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
      return;
    }
    setReviewPhase('applying');
    try {
      const updated = await applyPlanDecisions(livePlan, { checks, decisions }, currentWorkspaceRoot);
      setLivePlan({ ...updated, proposals: livePlan.proposals });
    } catch (err) {
      // The answers are still kept with the project; the slices simply were not rewritten.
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

  /** `stackInstruction` regenerates the whole plan with that instruction added to the constraints. */
  const handleGeneratePlan = async (options?: { resume?: boolean; stackInstruction?: string }) => {
    if (!onGenerateProjectPlan) return;
    const instruction = (options?.stackInstruction ?? appliedStackChange).trim();
    setGeneratingPlan(true);
    setPlanError(null);
    setReviewPhase('idle');
    setApplyNote(null);
    setPrerequisites(null);
    setPlanProgress(['Starting…']);
    let unsubscribe: (() => void) | null = null;
    try {
      if (onSubscribePlanProgress) {
        unsubscribe = await onSubscribePlanProgress((event) => {
          setPlanProgress((prev) => [...prev.slice(-5), event.message]);
        });
      }
      const plan = await onGenerateProjectPlan({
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
        planning_model: planningModel,
        execution_model: executionModel,
        discovery_summary: wizardPlanningResponse?.summary ?? null,
        clarifications,
      }, options?.resume ?? false);
      if (plan) {
        setLivePlan(plan);
        setGateText((plan.qa_required_commands ?? []).join('\n'));
        startSuggestions(plan);
        setApprovedCap(null);
        setOpenSlices({});
        setAppliedStackChange(instruction);
        setStackChangeOpen(false);
        setStackChange('');
        if (onCheckPrerequisites && (plan.prerequisites ?? []).length > 0) {
          try {
            setPrerequisites(await onCheckPrerequisites(plan.prerequisites ?? []));
          } catch {
            setPrerequisites(null);
          }
        } else {
          setPrerequisites([]);
        }
      }
    } catch (err) {
      setPlanError(err instanceof Error ? err.message : String(err));
    } finally {
      if (unsubscribe) unsubscribe();
      setGeneratingPlan(false);
    }
  };

  const handleConfirmCreate = async () => {
    setSubmitting(true);
    setCreateError(null);
    try {
      await onCreateProject({
        workspace_root: workspaceRoot.trim() || `${baseFolder}/${slugify(projectName)}`,
        project_id: activeDag.project_id,
        project_name: activeDag.project_name,
        harness,
        planning_model: planningModel,
        execution_model: executionModel,
        skills,
        mcp_servers: mcpServers,
        generic_prompt_due_diligence: genericDueDiligence,
        prd_markdown: activePrdMarkdown,
        dag: activeDag,
        qa_required_commands: importMode
          ? gateText
              .split('\n')
              .map((line) => line.trim())
              .filter(Boolean)
          : (livePlan?.qa_required_commands ?? null),
        import: importMode,
        launch_config: livePlan?.launch_config ?? null,
        test_strategy: workflowId === 'prism-tdd' ? 'tdd' : 'e2e_only',
        workflow: workflowId,
        run_without_asking: runWithoutAsking,
        e2e_vision_model: null,
        advisor_model: null,
        planning_calls: livePlan?.planning_calls ?? [],
        budget: livePlan?.budget ?? null,
        run_cap_usd: approvedCap,
        spec_record: livePlan?.spec_record ?? null,
      }, { startBuilding: startAfterCreate });
      onClose();
    } catch (err) {
      setCreateError(err instanceof Error ? err.message : String(err));
    } finally {
      setSubmitting(false);
    }
  };

  const helpSx = { fontSize: '12px', color: tokens.textMuted, mt: 0.25 };
  const cardSx = {
    p: 1.5,
    border: `1px solid ${tokens.border}`,
    borderRadius: '3px',
  };

  const modelSelect = (
    testId: string,
    value: string,
    onChange: (value: string) => void,
  ) => (
    <Select
      size="small"
      value={value}
      onChange={(e) => onChange(String(e.target.value))}
      data-testid={testId}
      sx={{ minWidth: 220, height: 30, fontSize: '13px' }}
    >
      {optionsWith(value).map((m) => (
        <MenuItem key={m} value={m} sx={{ fontSize: '13px' }}>
          {modelLabel(m)}
        </MenuItem>
      ))}
    </Select>
  );

  return (
    <Dialog
      open={open}
      onClose={onClose}
      maxWidth={false}
      PaperProps={{
        'data-testid': 'setup-wizard-modal',
        sx: {
          // Roomy on a 1920x1080 screen, still inside the 1024x640 minimum window.
          width: 'min(1040px, calc(100vw - 48px))',
          height: 'min(880px, calc(100vh - 32px))',
          maxHeight: 'calc(100vh - 32px)',
          m: 0,
          '& .MuiInputBase-root': { fontSize: '14px' },
          '& .MuiInputLabel-root': { fontSize: '14px' },
          '& .MuiFormHelperText-root': { fontSize: '12px' },
        },
      } as object}
    >
      <DialogTitle>
        {importMode
          ? 'Import an existing project'
          : source === 'github'
            ? 'Start from a GitHub repository'
            : 'Start a new project'}
      </DialogTitle>

      <Box
        data-testid="setup-wizard-stepper"
        sx={{
          px: 3,
          py: 1.5,
          borderBottom: `1px solid ${tokens.border}`,
        }}
      >
        <Stepper activeStep={step} alternativeLabel={false}>
          {stepLabels.map((label) => (
            <Step key={label}>
              <StepLabel
                sx={{
                  '& .MuiStepLabel-label': {
                    fontSize: '13px',
                    color: tokens.textPrimary,
                  },
                }}
              >
                {label}
              </StepLabel>
            </Step>
          ))}
        </Stepper>
      </Box>

      <DialogContent sx={{ flex: 1, minHeight: 0, overflowY: 'auto', py: 2.5, display: 'flex', flexDirection: 'column', gap: 2 }}>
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
        {step === 0 && !rewriteActive && (
          <Box data-testid="wizard-step-1" sx={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
            {!importMode && (
              <Box
                role="radiogroup"
                aria-label="Where the project comes from"
                data-testid="wizard-source-cards"
                sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', sm: 'repeat(3, 1fr)' }, gap: 1 }}
              >
                {(
                  [
                    ['new', 'Start something new', 'Describe an app and PRISM plans and builds it.'],
                    ['folder', 'Bring in a folder on this computer', 'Import a project you already have.'],
                    ['github', 'Start from a GitHub repository', 'Copy a repository here and carry on from it.'],
                  ] as const
                ).map(([id, title, hint]) => {
                  const selected = id === source;
                  return (
                    <Box
                      key={id}
                      role="radio"
                      aria-checked={selected}
                      tabIndex={0}
                      data-testid={`wizard-source-${id}`}
                      onClick={() => {
                        if (id === 'folder') onImportInstead?.('');
                        else setSource(id);
                      }}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter' || e.key === ' ') {
                          e.preventDefault();
                          (e.currentTarget as HTMLElement).click();
                        }
                      }}
                      sx={{
                        p: 1.5,
                        cursor: 'pointer',
                        border: `1px solid ${selected ? tokens.accent : tokens.border}`,
                        bgcolor: selected ? tokens.selectionBg : 'transparent',
                        borderRadius: '3px',
                        '&:hover': { bgcolor: tokens.hoverBg },
                        '&:focus-visible': { outline: `2px solid ${tokens.focusRing}`, outlineOffset: 1 },
                      }}
                    >
                      <Typography sx={{ fontSize: '13px', fontWeight: 700 }}>{title}</Typography>
                      <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>{hint}</Typography>
                    </Box>
                  );
                })}
              </Box>
            )}
            {!importMode && source === 'github' ? (
              <GithubStartPanel
                tokens={tokens}
                onOpenExisting={(path) => onOpenExistingProject?.(path)}
                onImport={(path) => onImportInstead?.(path, { scan: true })}
              />
            ) : importMode ? (
              <>
                <Typography sx={{ fontSize: '13px', color: tokens.textMuted }}>
                  Point PRISM at a project you already have. It reads the folder first (the
                  documents, the build files, the tests) and only asks what it could not work out
                  by itself. Nothing in your project is changed until you create it.
                </Typography>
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
                    <Typography sx={helpSx}>
                      {dossier.docs.length} document{dossier.docs.length === 1 ? '' : 's'} read
                      {dossier.skipped_sensitive > 0
                        ? `; ${dossier.skipped_sensitive} file${dossier.skipped_sensitive === 1 ? '' : 's'} that may hold secrets left unread`
                        : ''}
                      .
                    </Typography>
                  </Box>
                )}
                <TextField
                  label="What should we call it?"
                  size="small"
                  value={projectName}
                  onChange={(e) => setProjectName(e.target.value)}
                  InputLabelProps={{ shrink: true }}
                  inputProps={{ 'data-testid': 'wizard-project-name' }}
                />
              </>
            ) : (
              <>
            <Typography sx={{ fontSize: '13px', color: tokens.textMuted }}>
              Describe what you want in your own words. You do not need to know how it will be built:
              the planner chooses the technology and explains its choice before anything starts.
            </Typography>

            <Box sx={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 2 }}>
              <TextField
                label="What should we call it?"
                size="small"
                placeholder="e.g. Recipe Box"
                value={projectName}
                onChange={(e) => {
                  const val = e.target.value;
                  setProjectName(val);
                  if (!workspaceRootTouched) {
                    setWorkspaceRoot(`${baseFolder}/${slugify(val)}`);
                  }
                }}
                InputLabelProps={{ shrink: true }}
                inputProps={{ 'data-testid': 'wizard-project-name' }}
              />
              <Box sx={{ display: 'flex', gap: 1, alignItems: 'flex-start' }}>
                <TextField
                  label="Folder on this computer"
                  size="small"
                  fullWidth
                  value={workspaceRoot}
                  helperText="A new folder is created here for the project."
                  onChange={(e) => {
                    setWorkspaceRootTouched(true);
                    setWorkspaceRoot(e.target.value);
                    setFolderNote(null);
                  }}
                  InputLabelProps={{ shrink: true }}
                  FormHelperTextProps={{ sx: { fontSize: '12px', ml: 0 } }}
                  inputProps={{ 'data-testid': 'wizard-workspace-root' }}
                />
                {chooseFolderButton}
              </Box>
            </Box>
            {folderNoteView}

              </>
            )}

            {!importMode && (
            <TextField
              label="Who is it for, and what problem does it solve?"
              size="small"
              fullWidth
              multiline
              minRows={3}
              placeholder="e.g. Home cooks who lose track of family recipes scattered across notes and screenshots"
              value={targetUser}
              onChange={(e) => setTargetUser(e.target.value)}
              InputLabelProps={{ shrink: true }}
              inputProps={{ 'data-testid': 'wizard-q1-user' }}
            />
            )}

            <TextField
              label={
                importMode
                  ? 'What do you want to change or add next?'
                  : 'What should people be able to do with it?'
              }
              size="small"
              fullWidth
              multiline
              minRows={3}
              placeholder={
                importMode
                  ? 'e.g. Let notes be tagged, and filter the list by tag'
                  : 'e.g. Save a recipe, search recipes by ingredient, print a shopping list'
              }
              helperText={
                importMode
                  ? 'Only these changes are planned; what already works is left alone. Leave it empty and the planner proposes the next steps it can see in your documents.'
                  : 'List the main things, separated by commas. Small or large: the plan is sized to match.'
              }
              value={coreWorkflows}
              onChange={(e) => setCoreWorkflows(e.target.value)}
              InputLabelProps={{ shrink: true }}
              FormHelperTextProps={{ sx: { fontSize: '12px', ml: 0 } }}
              inputProps={{ 'data-testid': 'wizard-q2-workflows' }}
            />

            <TextField
              label={
                importMode
                  ? 'What must not break? (optional)'
                  : 'Anything it must or must not do? (optional)'
              }
              size="small"
              fullWidth
              placeholder={
                importMode
                  ? 'e.g. Existing notes keep opening; saving stays instant'
                  : 'e.g. Works without internet; no accounts or sign-in'
              }
              value={constraints}
              onChange={(e) => setConstraints(e.target.value)}
              InputLabelProps={{ shrink: true }}
              inputProps={{ 'data-testid': 'wizard-q3-constraints' }}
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

            <Box sx={{ ...cardSx, display: 'flex', flexDirection: 'column', gap: 1 }}>
              <FormControlLabel
                control={
                  <Switch
                    size="small"
                    checked={genericDueDiligence}
                    onChange={(e) => setGenericDueDiligence(e.target.checked)}
                    inputProps={{ 'data-testid': 'wizard-due-diligence-toggle' } as React.InputHTMLAttributes<HTMLInputElement>}
                  />
                }
                label={
                  <Typography sx={{ fontSize: '13px' }}>
                    Break big ideas into small steps before starting
                  </Typography>
                }
              />
              <Typography data-testid="wizard-due-diligence-notice" sx={helpSx}>
                A broad request (for example &ldquo;build an office suite&rdquo;) is first split into
                its parts, so every step stays small and checkable. Technical name: Generic Prompt
                Due Diligence.
              </Typography>

              <Box sx={{ display: 'flex', alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
                <Typography sx={{ fontSize: '13px' }}>Planned by</Typography>
                <Select
                  size="small"
                  value={planningModel}
                  onChange={(e) => setPlanningModel(String(e.target.value))}
                  data-testid="wizard-planning-model-select"
                  sx={{ minWidth: 200, height: 28, fontSize: '13px' }}
                >
                  {optionsWith(planningModel).map((m) => (
                    <MenuItem key={m} value={m} sx={{ fontSize: '13px' }}>
                      {modelLabel(m)}
                    </MenuItem>
                  ))}
                </Select>
                <Typography sx={helpSx}>
                  The stronger AI model. You can change it on the next step.
                </Typography>
              </Box>
            </Box>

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
                    <Typography sx={{ fontSize: '13px', mt: 0.5 }}>
                      {wizardPlanningResponse.summary}
                    </Typography>
                  </Box>
                )}
              </Box>
            )}

            <SkipSuggestionsToggle
              tokens={tokens}
              value={skipSuggestions}
              onChange={changeSkipSuggestions}
            />
          </Box>
        )}

        {step === 1 && (
          <Box data-testid="wizard-step-2" sx={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
            <Typography sx={{ fontSize: '13px', color: tokens.textMuted }}>
              Two AI models share the work. The stronger one plans and checks; the faster one does
              the building. The defaults are fine if you are not sure.
            </Typography>

            <Box sx={{ ...cardSx, display: 'grid', gridTemplateColumns: '1fr auto', gap: 1.5, alignItems: 'center' }}>
              <Box>
                <Typography sx={{ fontSize: '13px', fontWeight: 600 }}>
                  Stronger model: plans the work and reviews every step
                </Typography>
                <Typography sx={helpSx}>
                  Used less often, so it can be a more capable (and more expensive) model.
                </Typography>
              </Box>
              {modelSelect('wizard-strong-model-select', planningModel, setPlanningModel)}

              <Box>
                <Typography sx={{ fontSize: '13px', fontWeight: 600 }}>
                  Faster model: writes the code
                </Typography>
                <Typography sx={helpSx}>
                  Does most of the work, one small step at a time. A fast, inexpensive model fits.
                </Typography>
              </Box>
              {modelSelect('wizard-execution-model-select', executionModel, setExecutionModel)}

              <Box>
                <Typography sx={{ fontSize: '13px', fontWeight: 600 }}>
                  AI coding tool on this computer
                </Typography>
                <Typography sx={helpSx}>
                  The installed command-line assistant the models work through (technical name:
                  harness).
                </Typography>
              </Box>
              <Select
                size="small"
                value={harness}
                onChange={(e) => setHarness(String(e.target.value))}
                data-testid="wizard-harness-select"
                sx={{ minWidth: 220, height: 30, fontSize: '13px' }}
              >
                {HARNESS_OPTIONS.map((h) => (
                  <MenuItem key={h} value={h} sx={{ fontSize: '13px' }}>
                    {h}
                  </MenuItem>
                ))}
              </Select>
            </Box>

            <Box sx={cardSx} data-testid="wizard-workflow-card">
              <Typography sx={{ fontSize: '13px', fontWeight: 600 }}>
                How the work flows
              </Typography>
              <Typography sx={helpSx}>
                The steps each piece of work goes through before it is accepted. You can change this
                later in Settings.
              </Typography>
              <Select
                size="small"
                value={workflowId}
                onChange={(e) => chooseWorkflow(String(e.target.value))}
                data-testid="wizard-workflow-select"
                sx={{ minWidth: 320, height: 30, fontSize: '13px', mt: 1 }}
              >
                {(workflows.length > 0
                  ? workflows
                  : [{ id: 'prism-e2e', name: 'PRISM end-to-end' } as WorkflowSummary]
                ).map((w) => (
                  <MenuItem
                    key={w.id}
                    value={w.id}
                    data-testid={`wizard-workflow-option-${w.id}`}
                    sx={{ fontSize: '13px' }}
                  >
                    {w.name}
                    {w.id === 'prism-e2e' ? ' (default)' : ''}
                  </MenuItem>
                ))}
              </Select>
              {workflows.find((w) => w.id === workflowId) && (
                <Box sx={{ mt: 1 }}>
                  <Typography data-testid="wizard-workflow-description" sx={{ fontSize: '12px' }}>
                    {workflows.find((w) => w.id === workflowId)?.description}
                  </Typography>
                  <Typography sx={helpSx}>
                    Best for: {workflows.find((w) => w.id === workflowId)?.best_for}
                  </Typography>
                  <Box sx={{ mt: 1, maxWidth: 420 }}>
                    <WorkflowDiagram
                      workflow={workflows.find((w) => w.id === workflowId) as WorkflowSummary}
                      tokens={tokens}
                      testIdPrefix="wizard-workflow-diagram"
                    />
                  </Box>
                </Box>
              )}
            </Box>

            {(workflowId === 'prism-e2e' || workflowId === 'prism-tdd') && (
            <Box sx={cardSx} data-testid="wizard-test-strategy">
              <Typography sx={{ fontSize: '13px', fontWeight: 600, mb: 0.5 }}>
                How should the work be checked?
              </Typography>
              {(
                [
                  {
                    value: 'e2e_only' as TestStrategy,
                    label: 'Try each finished feature the way a person would use it (recommended)',
                    help: 'Technical name: end-to-end tests only.',
                  },
                  {
                    value: 'tdd' as TestStrategy,
                    label: 'Also write the checks before the code',
                    help: 'Slower and more thorough. Technical name: test-driven development.',
                  },
                ]
              ).map((option) => (
                <label
                  key={option.value}
                  style={{ display: 'flex', alignItems: 'flex-start', gap: 8, marginTop: 4, cursor: 'pointer' }}
                >
                  <input
                    type="radio"
                    name="wizard-test-strategy"
                    data-testid={`wizard-test-strategy-${option.value}`}
                    checked={testStrategy === option.value}
                    onChange={() => chooseStrategy(option.value)}
                    style={{ marginTop: 3 }}
                  />
                  <span>
                    <Typography component="span" sx={{ fontSize: '13px', display: 'block' }}>
                      {option.label}
                    </Typography>
                    <Typography component="span" sx={{ ...helpSx, display: 'block' }}>
                      {option.help}
                    </Typography>
                  </span>
                </label>
              ))}
            </Box>
            )}

            <Box
              sx={{ ...cardSx, borderColor: runWithoutAsking ? 'var(--prism-status-needs-you-fg)' : tokens.border }}
              data-testid="wizard-permission-card"
            >
              <FormControlLabel
                control={
                  <Switch
                    size="small"
                    checked={runWithoutAsking}
                    onChange={(e) => setRunWithoutAsking(e.target.checked)}
                    inputProps={{ 'data-testid': 'wizard-run-without-asking-toggle' } as React.InputHTMLAttributes<HTMLInputElement>}
                  />
                }
                label={
                  <Typography sx={{ fontSize: '13px', fontWeight: 600 }}>
                    Run without asking me for permission
                  </Typography>
                }
              />
              <Typography data-testid="wizard-permission-explanation" sx={{ fontSize: '13px', mt: 0.5 }}>
                {runWithoutAsking
                  ? 'On: the AI agents may run any command and change any file that you can on this computer, without stopping to ask. This is what lets the build run on its own. Only keep it on if that is acceptable for this computer, and never where passwords or work systems are within reach.'
                  : 'Off: the AI agents edit the project’s files and run the project’s own commands (its tests, build, format and lint, read-only git and local git commits). Any other command is refused and the build stops and asks you.'}
              </Typography>
              <Typography sx={helpSx}>
                Technical: sets <code>[permissions] mode</code> to{' '}
                <code>{runWithoutAsking ? 'allow_everything' : 'project_commands'}</code>. You can
                change it later in Settings (“What agents may run”).
              </Typography>
            </Box>

            <Box>
              <Button
                size="small"
                data-testid="wizard-advanced-toggle"
                aria-expanded={showAdvanced}
                onClick={() => setShowAdvanced((prev) => !prev)}
                sx={{ fontSize: '12px', height: 24 }}
              >
                {showAdvanced ? 'Hide advanced options' : 'Advanced options'}
              </Button>
              {showAdvanced && (
                <Box
                  data-testid="wizard-advanced"
                  sx={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 2, mt: 1 }}
                >
                  <Box sx={cardSx}>
                    <Typography sx={{ fontSize: '13px', fontWeight: 700, mb: 1 }}>
                      Extra instructions for the agents (skills)
                    </Typography>
                    {KNOWN_SKILLS.map((skill) => (
                      <FormControlLabel
                        key={skill}
                        sx={{ display: 'flex', m: 0 }}
                        control={
                          <Checkbox
                            size="small"
                            checked={skills.includes(skill)}
                            onChange={() => toggleItem(skills, setSkills, skill)}
                          />
                        }
                        label={<Typography sx={{ fontSize: '13px' }}>{skill}</Typography>}
                      />
                    ))}
                  </Box>
                  <Box sx={cardSx}>
                    <Typography sx={{ fontSize: '13px', fontWeight: 700, mb: 1 }}>
                      Extra tools for the agents (MCP servers)
                    </Typography>
                    {KNOWN_MCPS.map((mcp) => (
                      <FormControlLabel
                        key={mcp}
                        sx={{ display: 'flex', m: 0 }}
                        control={
                          <Checkbox
                            size="small"
                            checked={mcpServers.includes(mcp)}
                            onChange={() => toggleItem(mcpServers, setMcpServers, mcp)}
                          />
                        }
                        label={<Typography sx={{ fontSize: '13px' }}>{mcp}</Typography>}
                      />
                    ))}
                  </Box>
                </Box>
              )}
            </Box>
          </Box>
        )}

        {step === 2 && (
          <Box data-testid="wizard-step-3" sx={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
            <Box
              data-testid="wizard-ai-summary"
              sx={{
                p: 2,
                bgcolor: tokens.selectionBg,
                color: tokens.selectionFg,
                borderRadius: '3px',
                border: `1px solid ${tokens.accent}`,
                display: 'flex',
                flexDirection: 'column',
                gap: 1,
              }}
            >
              <Box sx={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 1 }}>
                <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
                  <AutoAwesomeOutlinedIcon sx={{ fontSize: 15 }} />
                  <Typography sx={{ fontSize: '13px', fontWeight: 700, color: 'inherit' }}>
                    {livePlan ? `The plan (written by ${livePlan.model})` : 'The plan'}
                  </Typography>
                </Box>
                {onGenerateProjectPlan && (
                  <BusyButton
                    size="small"
                    variant="contained"
                    data-testid="wizard-generate-spec-btn"
                    busy={generatingPlan}
                    busyLabel="Planning…"
                    disabled={requireGeneratedPlan && !briefReady}
                    onClick={() => void handleGeneratePlan()}
                    sx={{ height: 26, fontSize: '12px', flexShrink: 0 }}
                  >
                    {livePlan ? 'Build the plan again' : 'Build the plan'}
                  </BusyButton>
                )}
              </Box>
              <Typography sx={{ fontSize: '13px', color: 'inherit' }}>
                <strong>{activeDag.project_name}</strong> will be built with{' '}
                <strong>{harness}</strong>.
              </Typography>
              <Typography
                data-testid="wizard-model-summary"
                sx={{ fontSize: '13px', color: 'inherit' }}
              >
                Planned and reviewed by <strong>{planningModel}</strong> · Built by{' '}
                <strong>{executionModel}</strong>
              </Typography>
              {permissionPreview && (
                <Typography
                  data-testid="wizard-agents-may-run"
                  sx={{ fontSize: '13px', color: 'inherit' }}
                >
                  {permissionPreview.mode === 'allow_everything'
                    ? 'Agents may run: any command (change in Settings)'
                    : `Agents may run: ${permissionPreview.project_commands} project commands (change in Settings)`}
                </Typography>
              )}
              {livePlan?.stats && (
                <Typography data-testid="wizard-plan-structure" sx={{ fontSize: '13px', color: 'inherit' }}>
                  {livePlan.stats.skeleton} skeleton · {livePlan.stats.component} component ·{' '}
                  {livePlan.stats.integration} integration · {livePlan.stats.vertical} vertical ·
                  critical path <strong>{livePlan.stats.critical_path}</strong> ·{' '}
                  {livePlan.stats.waves} wave{livePlan.stats.waves === 1 ? '' : 's'} (widest{' '}
                  {livePlan.stats.max_wave_width}, average{' '}
                  {livePlan.stats.average_wave_width.toFixed(1)})
                </Typography>
              )}
              {livePlan ? (
                <Typography data-testid="wizard-plan-stats" sx={{ fontSize: '13px', color: 'inherit' }}>
                  <strong>{activeDag.milestones.length}</strong> milestone
                  {activeDag.milestones.length === 1 ? '' : 's'} ·{' '}
                  <strong>{activeDag.tickets.length}</strong> slice
                  {activeDag.tickets.length === 1 ? '' : 's'} ·{' '}
                  <strong>{warnings.length}</strong> warning{warnings.length === 1 ? '' : 's'}
                  {livePlan.stack ? ` · built with ${livePlan.stack}` : ''}
                  {livePlan.stack && !importMode && (
                    <>
                      {' '}
                      <Box
                        component="button"
                        type="button"
                        data-testid="wizard-stack-change-btn"
                        onClick={() => setStackChangeOpen((prev) => !prev)}
                        sx={{
                          border: 'none',
                          bgcolor: 'transparent',
                          color: tokens.focusRing,
                          cursor: 'pointer',
                          fontSize: '13px',
                          textDecoration: 'underline',
                          p: 0,
                        }}
                      >
                        Change
                      </Box>
                    </>
                  )}
                </Typography>
              ) : (
                <Typography data-testid="wizard-plan-pending" sx={{ fontSize: '13px', color: 'inherit' }}>
                  {requireGeneratedPlan
                    ? briefReady
                      ? 'Press “Build the plan”. The planner writes the specification and splits the work into small steps (slices). This can take a few minutes for a large project.'
                      : 'Go back to the first step and say what people should be able to do with it.'
                    : 'Preview outline. In the desktop app the planner writes the real plan here.'}
                </Typography>
              )}
            </Box>

            {importMode && livePlan && (
              <Box data-testid="wizard-import-gates-card" sx={{ ...cardSx, display: 'flex', flexDirection: 'column', gap: 0.75 }}>
                <Typography sx={{ fontSize: '13px', fontWeight: 700 }}>
                  Checks that run before a change is merged
                </Typography>
                <Typography sx={helpSx}>
                  These come from the project&rsquo;s own build files. Change them if you check the
                  project differently; one command per line.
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
            )}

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
                <Typography sx={{ fontSize: '13px' }}>
                  Adding your answers to the plan…
                </Typography>
              </Box>
            )}
            {applyNote && !reviewing && (
              <Alert severity="warning" data-testid="wizard-suggestions-note" sx={{ py: 0.5, fontSize: '13px' }}>
                Your answers are kept, but the planner could not write them into the steps: {applyNote}
              </Alert>
            )}

            {!reviewing && (
              <>
            {livePlan?.budget && (
              <PlanBudgetProposal
                tokens={tokens}
                proposal={livePlan.budget}
                approved={approvedCap}
                onApprove={setApprovedCap}
              />
            )}

            {stackChangeOpen && livePlan && (
              <Box data-testid="wizard-stack-change" sx={{ ...cardSx, display: 'flex', flexDirection: 'column', gap: 1 }}>
                <Typography sx={{ fontSize: '13px' }}>
                  Say what it should be built with instead. The whole plan is built again with
                  your instruction added to the constraints.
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
                    disabled={generatingPlan || !stackChange.trim()}
                    onClick={() => void handleGeneratePlan({ stackInstruction: stackChange })}
                    sx={{ height: 28, flexShrink: 0, fontSize: '12px' }}
                  >
                    Build the plan again
                  </Button>
                </Box>
              </Box>
            )}

            {livePlan && prerequisites && prerequisites.length > 0 && (
              <Box data-testid="wizard-prerequisites" sx={cardSx}>
                <Typography sx={{ fontSize: '13px', fontWeight: 700 }}>
                  What this project needs on your computer
                </Typography>
                {prerequisites.map((item) => (
                  <Typography
                    key={item.name}
                    data-testid={`wizard-prerequisite-${item.present ? 'ok' : 'missing'}`}
                    sx={{ fontSize: '13px', color: item.present ? 'inherit' : tokens.errorText }}
                  >
                    {item.present ? '✓' : '✗'} <strong>{item.name}</strong>
                    {item.present ? ' is installed.' : ` is not installed. ${item.install_hint}`}
                  </Typography>
                ))}
                {prerequisites.some((item) => !item.present) && (
                  <Typography data-testid="wizard-prerequisites-missing-note" sx={{ fontSize: '12px', color: tokens.textMuted }}>
                    You can create the project now: the steps that need a missing tool wait for
                    you, everything else is built meanwhile.
                  </Typography>
                )}
              </Box>
            )}

            {generatingPlan && (
              <Box data-testid="wizard-plan-progress" sx={cardSx}>
                {planProgress.map((line, idx) => (
                  <Typography
                    key={`${idx}-${line}`}
                    data-testid={idx === planProgress.length - 1 ? 'wizard-plan-progress-latest' : undefined}
                    sx={{
                      fontSize: '13px',
                      color: idx === planProgress.length - 1 ? tokens.textPrimary : tokens.textMuted,
                    }}
                  >
                    {idx === planProgress.length - 1 ? '▸ ' : '✓ '}
                    {line}
                  </Typography>
                ))}
              </Box>
            )}

            {planError && (
              <Alert severity="error" data-testid="wizard-plan-error" sx={{ py: 0.5, fontSize: '13px' }}>
                The plan could not be built: {planError}{' '}
                <Button
                  size="small"
                  data-testid="wizard-plan-continue"
                  disabled={generatingPlan}
                  onClick={() => void handleGeneratePlan({ resume: true })}
                  sx={{ height: 22, fontSize: '12px' }}
                >
                  Continue from what was finished
                </Button>
              </Alert>
            )}

            {warnings.length > 0 && (
              <Alert
                severity="warning"
                data-testid="wizard-plan-warnings"
                sx={{ py: 0.5, fontSize: '13px', '& .MuiAlert-message': { width: '100%' } }}
              >
                The planner could not fix {warnings.length} thing{warnings.length === 1 ? '' : 's'}{' '}
                automatically. You can still create the project, or build the plan again.
                <Box component="ul" sx={{ m: 0, mt: 0.5, pl: 2.5, maxHeight: 120, overflowY: 'auto' }}>
                  {warnings.map((warning, idx) => (
                    <li key={idx} data-testid={`wizard-plan-warning-${idx}`}>
                      <strong>{warning.subject}</strong>: {warning.message}
                    </li>
                  ))}
                </Box>
              </Alert>
            )}

            <Box
              data-testid="wizard-prd-preview"
              sx={{
                p: 2,
                maxHeight: 180,
                overflowY: 'auto',
                border: `1px solid ${tokens.border}`,
                borderRadius: '3px',
              }}
            >
              {activePrdMarkdown.split('\n').map((line, idx) => {
                if (line.startsWith('# ')) {
                  return (
                    <Typography key={idx} sx={{ fontSize: '15px', fontWeight: 700, mb: 1 }}>
                      {line.slice(2)}
                    </Typography>
                  );
                }
                if (line.startsWith('## ')) {
                  return (
                    <Typography
                      key={idx}
                      sx={{ fontSize: '13px', fontWeight: 700, mt: 1.25, mb: 0.5 }}
                    >
                      {line.slice(3)}
                    </Typography>
                  );
                }
                if (line.startsWith('- ')) {
                  return (
                    <Typography key={idx} sx={{ fontSize: '13px', pl: 1.5 }}>
                      • {line.slice(2)}
                    </Typography>
                  );
                }
                if (!line.trim()) return <Box key={idx} sx={{ height: 4 }} />;
                return (
                  <Typography key={idx} sx={{ fontSize: '13px', color: tokens.textMuted }}>
                    {line}
                  </Typography>
                );
              })}
            </Box>

            <Box>
              <Typography sx={{ fontSize: '13px', fontWeight: 700, mb: 0.5 }}>
                The steps ({activeDag.tickets.length} slice{activeDag.tickets.length === 1 ? '' : 's'})
              </Typography>
              <Typography sx={{ ...helpSx, mb: 1 }}>
                Click a step to see what &ldquo;done&rdquo; means for it.
              </Typography>
              <Box
                data-testid="wizard-slice-list"
                sx={{ display: 'flex', flexDirection: 'column', gap: 0.75, maxHeight: 240, overflowY: 'auto' }}
              >
                {activeDag.milestones.map((milestone) => (
                  <React.Fragment key={milestone.id}>
                    <Typography
                      data-testid={`wizard-milestone-${milestone.id}`}
                      sx={{ fontSize: '12px', fontWeight: 700, color: tokens.textMuted, mt: 0.5 }}
                    >
                      {milestone.version} — {milestone.label} ({milestone.required_tickets.length})
                    </Typography>
                    {activeDag.tickets
                      .filter((t) => t.milestone_id === milestone.id)
                      .map((t) => {
                        const isOpen = openSlices[t.id] ?? false;
                        const criteria = t.acceptance_criteria ?? [];
                        const paths = t.owned_paths ?? [];
                        return (
                          <Box
                            key={t.id}
                            data-testid={`wizard-slice-row-${t.id}`}
                            sx={{
                              px: 1.5,
                              py: 0.75,

                              border: `1px solid ${tokens.border}`,
                              borderRadius: '3px',
                            }}
                          >
                            <Box
                              component="button"
                              type="button"
                              data-testid={`wizard-slice-toggle-${t.id}`}
                              aria-expanded={isOpen}
                              onClick={() =>
                                setOpenSlices((prev) => ({ ...prev, [t.id]: !isOpen }))
                              }
                              sx={{
                                width: '100%',
                                display: 'flex',
                                alignItems: 'center',
                                gap: 1,
                                border: 'none',
                                bgcolor: 'transparent',
                                color: 'inherit',
                                cursor: 'pointer',
                                textAlign: 'left',
                                fontSize: '13px',
                                p: 0,
                              }}
                            >
                              <span>{isOpen ? '▾' : '▸'}</span>
                              <strong>{t.id}</strong>
                              <span style={{ flex: 1 }}>{t.title}</span>
                              <span style={{ color: tokens.textMuted, flexShrink: 0 }}>
                                {criteria.length} check{criteria.length === 1 ? '' : 's'}
                                {t.depends_on.length > 0 ? ` · after ${t.depends_on.join(', ')}` : ''}
                              </span>
                            </Box>
                            {isOpen && (
                              <Box
                                data-testid={`wizard-slice-criteria-${t.id}`}
                                sx={{ mt: 0.75, pl: 2.5, fontSize: '13px' }}
                              >
                                <Typography sx={{ fontSize: '13px', color: tokens.textMuted }}>
                                  {t.description}
                                </Typography>
                                <Typography sx={{ fontSize: '13px', fontWeight: 600, mt: 0.5 }}>
                                  Done when
                                </Typography>
                                {criteria.length === 0 ? (
                                  <Typography sx={{ fontSize: '13px', color: tokens.textMuted }}>
                                    No checks listed.
                                  </Typography>
                                ) : (
                                  <Box component="ol" sx={{ m: 0, pl: 2.5 }}>
                                    {criteria.map((criterion, idx) => (
                                      <li key={idx}>{criterion}</li>
                                    ))}
                                  </Box>
                                )}
                                {paths.length > 0 && (
                                  <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mt: 0.5 }}>
                                    Files: {paths.join(', ')}
                                  </Typography>
                                )}
                                <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                                  Built by {t.model_assignment.model} · touches{' '}
                                  {t.layers_impacted.join(', ')}
                                </Typography>
                              </Box>
                            )}
                          </Box>
                        );
                      })}
                  </React.Fragment>
                ))}
              </Box>
            </Box>

            {createError && (
              <Alert severity="error" data-testid="wizard-create-error" sx={{ py: 0.5, fontSize: '13px' }}>
                The project could not be created: {createError}
              </Alert>
            )}
              </>
            )}
          </Box>
        )}
      </DialogContent>

      <DialogActions sx={{ justifyContent: 'space-between' }}>
        <Button onClick={onClose} size="small">
          Cancel
        </Button>
        <Box sx={{ display: 'flex', gap: 1, alignItems: 'center' }}>
          {step === stepLabels.length - 1 && !canCreate && (
            <Typography data-testid="wizard-create-hint" sx={{ fontSize: '12px', color: tokens.textMuted }}>
              Build the plan first.
            </Typography>
          )}
          {step === stepLabels.length - 1 && (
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
              label="Just create it, I'll start later"
            />
          )}
          {step > 0 && (
            <Button
              size="small"
              variant="outlined"
              data-testid="wizard-back-btn"
              onClick={() => setStep((s) => s - 1)}
            >
              Back
            </Button>
          )}
          {step === 0 && !importMode && source === 'github' ? null : step < stepLabels.length - 1 ? (
            <Button
              size="small"
              variant="contained"
              data-testid="wizard-next-btn"
              disabled={
                !projectName.trim() ||
                checkingAnswers ||
                rewriteActive ||
                (importMode && dossier === null)
              }
              onClick={() => void handleNext()}
            >
              {checkingAnswers ? 'Checking…' : 'Next'}
            </Button>
          ) : (
            <BusyButton
              size="small"
              variant="contained"
              data-testid="wizard-create-btn"
              busy={submitting}
              busyLabel={startAfterCreate ? 'Creating and starting…' : 'Creating…'}
              disabled={generatingPlan || reviewing || !projectName.trim() || !canCreate}
              onClick={() => void handleConfirmCreate()}
            >
              {startAfterCreate ? 'Create and start building' : 'Create project'}
            </BusyButton>
          )}
        </Box>
      </DialogActions>
    </Dialog>
  );
};
