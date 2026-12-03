import { MarkdownView } from '../markdown/MarkdownView';
import { PlanBudgetProposal } from './BudgetControls';
import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Alert, Box, Button, Checkbox, FormControlLabel, Typography, TextField } from '@mui/material';
import { MarkdownField, focusField } from '../markdown/MarkdownField';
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
  clearWizardDraft,
  defaultProjectsFolder,
  getWindowPrefs,
  inspectFolder,
  listWorkflows,
  loadWizardDraft,
  previewAgentPermissions,
  saveWizardDraft,
  scanImportFolder,
  setWindowPrefs,
  suggestRewrites,
} from '../api/prismClient';
import { canPickFolder, pickFolder } from '../api/folderPicker';
import { BusyButton } from './BusyButton';
import { GithubStartPanel } from './GithubStartPanel';
import {
  ChecksCard,
  EdgeCaseCard,
  ITEMS_PER_CARD,
  RewriteCard,
  type CheckRow,
} from './PlanSuggestionCards';
import { CloseGuard } from './wizard/CloseGuard';
import { StartStep } from './wizard/StartStep';
import { StepSetup } from './wizard/StepSetup';
import { WizardFrame } from './wizard/WizardFrame';
import {
  WIZARD_PATHS,
  isAnswersStep,
  makeDraft,
  resumeKey,
  type StepKey,
  type WizardSource,
} from './wizard/wizardModel';
import type { ComputerStatus } from './wizard/ComputerCheckCard';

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

  /** Every answer back to what a new project starts with. */
  const resetForm = (config: PrismConfig, from: { source: WizardSource; root?: string }) => {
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
    setSkills(config.harness.skills.length > 0 ? [...config.harness.skills] : ['prism-orchestrator-cli', 'grill-me']);
    setMcpServers(config.harness.mcp_servers.length > 0 ? [...config.harness.mcp_servers] : ['filesystem', 'git-audit']);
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
      .then((draft) => {
        if (cancelled || !draft) return;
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
        const key = resumeKey(draft.source, draft.step_key);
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
    if (!open || (stepKey !== 'planning' && stepKey !== 'review')) return;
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
  }, [open, stepKey, activeDag, previewGateKey, runWithoutAsking, harness, workflowId]);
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
  const keepAndClose = async () => {
    try {
      await saveWizardDraft(currentDraft());
    } catch {
      // A draft that cannot be written is simply not kept.
    }
    setGuardOpen(false);
    onClose();
  };
  const discardAndClose = async () => {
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
        label={importMode ? 'What do you want to change or add next?' : 'What should people be able to do with it?'}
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
      {answerFieldsView}
    </Box>
  );

  const reviewOnly = stepKey === 'review';
  const planView = (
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
            {reviewOnly && importMode && livePlan && (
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
      {reviewOnly && !reviewing && (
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
        </>
      )}
      {!reviewing && (
        <>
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
        </>
      )}
      {reviewOnly && !reviewing && (
        <>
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
                      <strong>{warning.subject}</strong>: <MarkdownView source={warning.message} variant="inline" />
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
              <MarkdownView source={activePrdMarkdown} variant="document" compact testId="wizard-prd-preview-text" />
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
                                <Box sx={{ fontSize: '13px', color: tokens.textMuted }}>
                                  <MarkdownView source={t.description} variant="message" compact testId={`wizard-slice-description-${t.id}`} />
                                </Box>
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
                                      <li key={idx}>
                                        <MarkdownView source={criterion} variant="inline" />
                                      </li>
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
        return { label: checkingAnswers ? 'Checking…' : 'Continue', disabled: busyNext || rewriteActive || dossier === null, busy: false, testId: 'wizard-next-btn', run: () => void goOn() };
      case 'setup':
        return { label: 'Write the plan', disabled: false, busy: false, testId: 'wizard-next-btn', run: () => void goOn() };
      case 'planning':
        return {
          label: 'Review the plan',
          disabled: generatingPlan || reviewing || (requireGeneratedPlan && livePlan === null),
          busy: false,
          testId: 'wizard-next-btn',
          run: () => void goOn(),
        };
      default:
        return { label: startAfterCreate ? 'Create and start building' : 'Create project', disabled: generatingPlan || reviewing || !projectName.trim() || !canCreate, busy: submitting, testId: 'wizard-create-btn', run: () => void handleConfirmCreate() };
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
            {stepKey === 'planning' && !canCreate && (
              <Typography data-testid="wizard-create-hint" sx={{ fontSize: '12px', color: tokens.textMuted }}>
                Build the plan first.
              </Typography>
            )}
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
                label="Just create it, I'll start later"
              />
            )}
            {step > 0 && (
              <Button
                size="small"
                variant="outlined"
                data-testid="wizard-back-btn"
                disabled={githubState.cloning || submitting}
                onClick={() => setStep((s) => s - 1)}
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
        {(stepKey === 'planning' || stepKey === 'review') && planView}
      </WizardFrame>
      <CloseGuard
        open={open && guardOpen}
        onKeep={() => void keepAndClose()}
        onDiscard={() => void discardAndClose()}
        onBack={() => setGuardOpen(false)}
      />
    </>
  );
};
