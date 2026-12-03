import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Box,
  Button,
  Chip,
  CircularProgress,
  CssBaseline,
  Dialog,
  DialogActions,
  DialogContent,
  DialogTitle,
  ThemeProvider,
  Typography,
} from '@mui/material';
import {
  assignTicket,
  checkModelEndpoint,
  createProjectWorkspace,
  dispatchPlanningChat,
  generateProjectPlan,
  getGitStatusAndDiff,
  generateStandupReview,
  getRunState,
  getWorkspaceActivity,
  isDesktopRuntime,
  launchWorkspaceApp,
  listAgentSpecs,
  listAvailableModels,
  listOpenWorkspaces,
  listWorkspaceFiles,
  listWorkspaces,
  loadDagWorkspace,
  loadFullConfig,
  onPlanProgress,
  openWorkspace,
  overrideTicketModel,
  pauseExecutionRun,
  stopExecutionRun,
  getRunControlStatus,
  postBoardComment,
  overrideDecision,
  queueTicketFeedback,
  readWorkspaceFile,
  resolveEscalation,
  resolveMilestone,
  saveAgentSpec,
  saveFullConfig,
  setLaunchMode,
  startExecutionRun,
  submitTicket,
  decideTicketGate,
  checkPrerequisites,
  updateStandupReviewConfig,
  writeWorkspaceFile,
} from './api/prismClient';
import { createFacetTheme, FACET_TOKENS, resolveThemeMode } from './theme/facetTheme';
import type {
  AgentSpecFile,
  ControlResult,
  CreateProjectRequest,
  GeneratedProjectPlan,
  GenerateProjectPlanRequest,
  GitDiffReport,
  LaunchMode,
  LaunchResult,
  ModelCatalog,
  PlanningChatResponse,
  PrismConfig,
  ReleaseMilestone,
  RunControlStatus,
  RunState,
  StandupReviewConfig,
  ThemeMode,
  ViewTabId,
  WorkspaceActivity,
  WorkspaceFileContent,
  WorkspaceFileEntry,
  WorkspaceSnapshot,
  WorkspaceSummary,
} from './types/prism';
import { TitleBar } from './components/TitleBar';
import { ViewTabsBar } from './components/ViewTabsBar';
import { CommandBar } from './components/CommandBar';
import { StatusBar } from './components/StatusBar';
import { ActivityBar } from './components/ActivityBar';
import { SidePanel } from './components/SidePanel';
import { CommandPalette } from './components/CommandPalette';
import { KanbanView } from './components/KanbanView';
import { GanttView } from './components/GanttView';
import { MatrixView } from './components/MatrixView';
import { PrdView } from './components/PrdView';
import { InspectorPanel } from './components/InspectorPanel';
import { HomeHubView } from './components/HomeHubView';
import { SetupWizardModal } from './components/SetupWizardModal';
import {
  EmptyWorkspaceState,
  WorkspaceErrorNotice,
  folderFromDagError,
  isMissingProjectError,
} from './components/WorkspaceProblem';
import { STARTER_HARNESS } from './api/starterDefaults';
import { SettingsView } from './components/SettingsView';
import { EngineeringDrawer } from './components/EngineeringDrawer';
import { CodeEditorView } from './components/CodeEditorView';
import { BoardView } from './components/BoardView';
import { RunControls } from './components/RunControls';
import { RunStatusBanner } from './components/RunStatusBanner';
import { UsagePanel } from './components/UsagePanel';
import { COST_TRACKING_EVENT } from './components/BudgetControls';
import { costUsd, formatCost, formatTokens, sumUsage, totalTokens } from './utils/format';

/** The model list is looked up again in the background when its cache is older than a day. */
const MODEL_CACHE_MAX_AGE_SECS = 24 * 60 * 60;
/** The git report is several git processes; while its view is open it is read this often. */
const GIT_REPORT_INTERVAL_MS = 10_000;

export const App: React.FC = () => {
  const [snapshot, setSnapshot] = useState<WorkspaceSnapshot | null>(null);
  const [fullConfig, setFullConfig] = useState<PrismConfig | null>(null);
  // Cost tracking and limits: from `[budget] enabled`, and at once when Settings switches it.
  const [costOverride, setCostOverride] = useState<boolean | null>(null);
  const costEnabled = costOverride ?? fullConfig?.budget?.enabled !== false;
  useEffect(() => {
    setCostOverride(null);
  }, [fullConfig]);
  useEffect(() => {
    const onSwitch = (e: Event) => setCostOverride(Boolean((e as CustomEvent<boolean>).detail));
    window.addEventListener(COST_TRACKING_EVENT, onSwitch);
    return () => window.removeEventListener(COST_TRACKING_EVENT, onSwitch);
  }, []);
  const [modelCatalog, setModelCatalog] = useState<ModelCatalog | null>(null);
  const [allWorkspaces, setAllWorkspaces] = useState<WorkspaceSummary[]>([]);
  const [openWorkspaces, setOpenWorkspaces] = useState<WorkspaceSummary[]>([]);
  const [agentSpecs, setAgentSpecs] = useState<AgentSpecFile[]>([]);
  const [workspaceFiles, setWorkspaceFiles] = useState<WorkspaceFileEntry[]>([]);
  const [openFileTabs, setOpenFileTabs] = useState<string[]>([]);
  const [openFileContents, setOpenFileContents] = useState<
    Record<string, WorkspaceFileContent>
  >({});
  const [gitReport, setGitReport] = useState<GitDiffReport | null>(null);
  const [runState, setRunState] = useState<RunState | null>(null);
  const [activity, setActivity] = useState<WorkspaceActivity | null>(null);
  const [usageOpen, setUsageOpen] = useState<boolean>(false);
  // A change the active run was asked to make but has not applied yet.
  const [requestNotice, setRequestNotice] = useState<string | null>(null);
  // True while the Engineering Drawer shows its git view: the only place the git report is read.
  const [gitViewOpen, setGitViewOpen] = useState<boolean>(false);
  const [controlStatus, setControlStatus] = useState<RunControlStatus | null>(null);
  const [launchingApp, setLaunchingApp] = useState<boolean>(false);
  const [lastLaunchResult, setLastLaunchResult] = useState<LaunchResult | null>(
    null,
  );
  const [lastPlanningResponse, setLastPlanningResponse] =
    useState<PlanningChatResponse | null>(null);

  const [error, setError] = useState<string | null>(null);
  // The folder the user last tried to open, so an empty folder can be named and pre-filled.
  const [attemptedRoot, setAttemptedRoot] = useState<string | null>(null);
  const [themeSetting, setThemeSetting] = useState<ThemeMode>('dark');
  const [prefersDark, setPrefersDark] = useState<boolean>(
    () => window.matchMedia?.('(prefers-color-scheme: dark)').matches ?? true,
  );
  // `system` follows the operating system live; light and dark are what the shell and children see.
  const themeMode = resolveThemeMode(themeSetting, prefersDark);
  const [activeTab, setActiveTab] = useState<ViewTabId>('kanban');
  const [sidePanelOpen, setSidePanelOpen] = useState<boolean>(true);
  const [selectedTicketId, setSelectedTicketId] = useState<string | null>(null);
  const [paletteOpen, setPaletteOpen] = useState<boolean>(false);
  const [homeHubOpen, setHomeHubOpen] = useState<boolean>(false);
  const [wizardOpen, setWizardOpen] = useState<boolean>(false);
  /** The wizard brings an existing folder into PRISM instead of starting a new project. */
  const [wizardImport, setWizardImport] = useState<boolean>(false);
  const [settingsOpen, setSettingsOpen] = useState<boolean>(false);
  const [drawerOpen, setDrawerOpen] = useState<boolean>(false);
  const [reviewMilestone, setReviewMilestone] = useState<ReleaseMilestone | null>(
    null,
  );

  const missingProject = error !== null && isMissingProjectError(error);
  const missingFolder = error ? (folderFromDagError(error) ?? attemptedRoot) : null;

  const tokens = FACET_TOKENS[themeMode];
  const muiTheme = useMemo(() => createFacetTheme(themeMode), [themeMode]);

  // The background model probe: workspaces being probed, workspaces already tried this session,
  // and the workspace on screen (so a late answer for another one is dropped).
  const modelProbeInFlight = useRef(new Set<string>());
  const modelProbeTried = useRef(new Set<string>());
  const shownRoot = useRef<string | undefined>(undefined);

  const snapshotRoot = snapshot?.workspace_root;
  useEffect(() => {
    shownRoot.current = snapshotRoot;
  }, [snapshotRoot]);

  const hydrateWorkspaceExtras = useCallback(async (workspaceRoot?: string, probeModels = true) => {
    // Only what the board needs. The git report waits for the Engineering Drawer, and the model
    // list is what is already known (the cache or the configuration): looking for new models
    // runs in the background below and never holds the board back.
    const [cfg, allWs, openWs, specs, files, catalog, liveRun, liveActivity] = await Promise.all([
      loadFullConfig(workspaceRoot),
      listWorkspaces(),
      listOpenWorkspaces(),
      listAgentSpecs(workspaceRoot),
      listWorkspaceFiles(workspaceRoot),
      listAvailableModels(false, workspaceRoot, undefined, true).catch(() => null),
      getRunState(workspaceRoot).catch(() => null),
      getWorkspaceActivity(workspaceRoot).catch(() => null),
    ]);
    setFullConfig(cfg);
    setAllWorkspaces(allWs);
    setOpenWorkspaces(openWs);
    setAgentSpecs(specs);
    setWorkspaceFiles(files);
    setModelCatalog(catalog);
    setRunState(liveRun);
    setActivity(liveActivity);
    const stale =
      catalog !== null &&
      (!catalog.from_cache ||
        Date.now() / 1000 - catalog.updated_at_epoch_secs > MODEL_CACHE_MAX_AGE_SECS);
    // Once per workspace per session, one at a time, and only if that workspace is still the one
    // shown when the answer arrives.
    const probeKey = workspaceRoot ?? '';
    if (
      stale &&
      probeModels &&
      isDesktopRuntime() &&
      !modelProbeInFlight.current.has(probeKey) &&
      !modelProbeTried.current.has(probeKey)
    ) {
      modelProbeTried.current.add(probeKey);
      modelProbeInFlight.current.add(probeKey);
      void listAvailableModels(true, workspaceRoot)
        .then((fresh) => {
          const shown = shownRoot.current;
          // Dropped when another workspace has been opened since.
          if (!shown || !workspaceRoot || workspaceRoot === shown) setModelCatalog(fresh);
        })
        .catch(() => undefined)
        .finally(() => modelProbeInFlight.current.delete(probeKey));
    }
  }, []);

  const refreshWorkspace = useCallback(async () => {
    try {
      const data = await loadDagWorkspace();
      setSnapshot(data);
      await hydrateWorkspaceExtras(data.workspace_root);
      setError(null);
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      setError(message);
      // A folder with no project still has a starter configuration the wizard can use.
      const folder = folderFromDagError(message);
      if (isMissingProjectError(message)) {
        setAttemptedRoot(folder);
        await hydrateWorkspaceExtras(folder ?? undefined, false).catch(() => undefined);
      }
    }
  }, [hydrateWorkspaceExtras]);

  useEffect(() => {
    void refreshWorkspace();
  }, [refreshWorkspace]);

  // "Starting" is reported by the backend until the runner holds the run lock.
  const runStarting = activity?.starting === true;
  const runActive =
    (activity?.active_run_pid ?? null) !== null || runStarting || runState?.status === 'running';

  // Desktop app: keep watching the workspace. The run may be driven from here or from `prism run`
  // in a terminal, and tickets, dependencies and board entries change while it is active, so the
  // DAG, run state and board are re-read on every tick instead of being cached.
  useEffect(() => {
    const root = snapshot?.workspace_root;
    if (!root || !isDesktopRuntime()) return;
    let cancelled = false;
    // A tick that is still waiting for the backend is not stacked on by the next one.
    let inFlight = false;
    const tick = () => {
      if (inFlight) return;
      inFlight = true;
      const calls = [
        getWorkspaceActivity(root)
          .then((next) => {
            if (cancelled) return;
            setActivity(next);
            if (next.pending_requests === 0) {
              setRequestNotice((prev) => (prev && next.active_run_pid === null ? null : prev));
            }
          })
          .catch(() => undefined),
        getRunState(root)
          .then((next) => !cancelled && setRunState(next))
          .catch(() => undefined),
        loadDagWorkspace(undefined, root)
          .then((snap) => !cancelled && setSnapshot(snap))
          .catch(() => undefined),
      ];
      void Promise.all(calls).finally(() => {
        inFlight = false;
      });
    };
    const timer = window.setInterval(tick, runActive ? 1500 : 4000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [runActive, snapshot?.workspace_root]);

  // The file list changes when the run does: refresh it on run events (at most every 2 s), not on
  // a timer.
  const runEventMark = `${runState?.events?.length ?? 0}:${runState?.updated_at_epoch_secs ?? 0}`;
  const lastFilesRefresh = useRef<{ mark: string; at: number }>({ mark: runEventMark, at: 0 });
  useEffect(() => {
    const root = snapshot?.workspace_root;
    if (!root || !isDesktopRuntime() || !runActive) return;
    if (lastFilesRefresh.current.mark === runEventMark) return;
    const wait = Math.max(0, lastFilesRefresh.current.at + 2000 - Date.now());
    let cancelled = false;
    const timer = window.setTimeout(() => {
      lastFilesRefresh.current = { mark: runEventMark, at: Date.now() };
      void listWorkspaceFiles(root)
        .then((files) => !cancelled && setWorkspaceFiles(files))
        .catch(() => undefined);
    }, wait);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [runEventMark, runActive, snapshot?.workspace_root]);

  useEffect(() => {
    const query = window.matchMedia?.('(prefers-color-scheme: dark)');
    if (!query) return undefined;
    const onChange = (e: MediaQueryListEvent) => setPrefersDark(e.matches);
    query.addEventListener('change', onChange);
    return () => query.removeEventListener('change', onChange);
  }, []);

  // Sync CSS focus ring variable for non-MUI native elements
  useEffect(() => {
    document.documentElement.style.setProperty(
      '--facet-focus-ring',
      tokens.focusRing,
    );
  }, [tokens.focusRing]);

  // Global keyboard shortcuts: Ctrl+P (primary) / Ctrl+K (mirrored backup), Ctrl+B (side panel), Esc
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();

      if (mod && (key === 'p' || key === 'k')) {
        e.preventDefault();
        setPaletteOpen((prev) => !prev);
      } else if (mod && key === 'b') {
        e.preventDefault();
        setSidePanelOpen((prev) => !prev);
      } else if (e.key === 'Escape') {
        if (paletteOpen) {
          setPaletteOpen(false);
        } else if (reviewMilestone !== null) {
          setReviewMilestone(null);
        } else if (wizardOpen) {
          setWizardOpen(false);
        } else if (settingsOpen) {
          setSettingsOpen(false);
        } else if (homeHubOpen) {
          setHomeHubOpen(false);
        } else if (selectedTicketId !== null) {
          setSelectedTicketId(null);
        }
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    paletteOpen,
    reviewMilestone,
    wizardOpen,
    settingsOpen,
    homeHubOpen,
    selectedTicketId,
  ]);

  const handleSelectTab = useCallback((tab: ViewTabId) => {
    setHomeHubOpen(false);
    setSettingsOpen(false);
    setActiveTab(tab);
  }, []);

  const handleToggleTheme = useCallback(() => {
    setThemeSetting(themeMode === 'dark' ? 'light' : 'dark');
  }, [themeMode]);

  const handleSwitchWorkspace = useCallback(
    async (workspaceRoot: string) => {
      setAttemptedRoot(workspaceRoot);
      try {
        const nextSnap = await openWorkspace(workspaceRoot);
        setSnapshot(nextSnap);
        setSelectedTicketId(null);
        setOpenFileTabs([]);
        setOpenFileContents({});
        setActiveTab('kanban');
        setHomeHubOpen(false);
        setSettingsOpen(false);
        await hydrateWorkspaceExtras(nextSnap.workspace_root);
        setError(null);
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err);
        setError(message);
        // Leave the folder picker so the explanation is what the person sees.
        setHomeHubOpen(false);
        setSettingsOpen(false);
        if (isMissingProjectError(message)) {
          await hydrateWorkspaceExtras(workspaceRoot, false).catch(() => undefined);
        }
      }
    },
    [hydrateWorkspaceExtras],
  );

  /** Start (or resume) the run of one workspace and show "starting" at once. */
  const startRunAt = useCallback(async (root?: string) => {
    try {
      const result = await startExecutionRun(2, root);
      setRunState(result.state);
      if (result.already_running) {
        setRequestNotice(result.message);
      } else {
        setRequestNotice(null);
        // The backend now reports "starting"; show it without waiting for the next tick.
        const live = await getWorkspaceActivity(root).catch(() => null);
        if (live) setActivity(live);
      }
      const updatedSnap = await loadDagWorkspace(undefined, root);
      setSnapshot(updatedSnap);
      setError(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const handleStartOrResumeRun = useCallback(
    () => startRunAt(snapshot?.workspace_root),
    [startRunAt, snapshot?.workspace_root],
  );

  const handleCreateProject = useCallback(
    async (request: CreateProjectRequest, options: { startBuilding: boolean }) => {
      const nextSnap = await createProjectWorkspace(request);
      setSnapshot(nextSnap);
      setError(null);
      setAttemptedRoot(null);
      setLastPlanningResponse(null);
      setLastLaunchResult(null);
      setSelectedTicketId(null);
      setOpenFileTabs([]);
      setOpenFileContents({});
      setActiveTab('kanban');
      setHomeHubOpen(false);
      setSettingsOpen(false);
      await hydrateWorkspaceExtras(nextSnap.workspace_root);
      // Unattended is the default: the build starts as soon as the project exists.
      if (options.startBuilding) {
        await startRunAt(nextSnap.workspace_root);
      }
    },
    [hydrateWorkspaceExtras, startRunAt],
  );

  const handleOpenFileInEditor = useCallback(
    async (relativePath: string) => {
      try {
        const fileData = await readWorkspaceFile(
          relativePath,
          snapshot?.workspace_root,
        );
        setOpenFileContents((prev) => ({ ...prev, [relativePath]: fileData }));
        setOpenFileTabs((prev) =>
          prev.includes(relativePath) ? prev : [...prev, relativePath],
        );
        setHomeHubOpen(false);
        setSettingsOpen(false);
        setActiveTab(`file:${relativePath}`);
      } catch (err) {
        setError(err instanceof Error ? err.message : String(err));
      }
    },
    [snapshot?.workspace_root],
  );

  const handleSaveWorkspaceFile = useCallback(
    async (relativePath: string, content: string) => {
      try {
        const updated = await writeWorkspaceFile(
          relativePath,
          content,
          snapshot?.workspace_root,
        );
        setOpenFileContents((prev) => ({ ...prev, [relativePath]: updated }));
        const diff = await getGitStatusAndDiff(snapshot?.workspace_root);
        setGitReport(diff);
      } catch (err) {
        setError(err instanceof Error ? err.message : String(err));
      }
    },
    [snapshot?.workspace_root],
  );

  const handleGenerateStandupReview = useCallback(
    async (milestoneId: string) => {
      const report = await generateStandupReview(
        milestoneId,
        undefined,
        snapshot?.workspace_root,
      );
      const nextSnap = await loadDagWorkspace(undefined, snapshot?.workspace_root);
      setSnapshot(nextSnap);
      return report;
    },
    [snapshot?.workspace_root],
  );

  const handleCloseFileTab = useCallback(
    (relativePath: string) => {
      setOpenFileTabs((prev) => prev.filter((p) => p !== relativePath));
      setActiveTab((prev) => (prev === `file:${relativePath}` ? 'kanban' : prev));
    },
    [],
  );

  const handleChangeLaunchMode = useCallback(
    async (mode: LaunchMode) => {
      const updated = await setLaunchMode(mode, snapshot?.workspace_root);
      setSnapshot((prev) => (prev ? { ...prev, launch_mode: updated } : prev));
    },
    [snapshot?.workspace_root],
  );

  const handleLaunchApp = useCallback(
    async (mode: LaunchMode) => {
      setLaunchingApp(true);
      try {
        const result = await launchWorkspaceApp(mode, snapshot?.workspace_root);
        setLastLaunchResult(result);
        setSnapshot((prev) => (prev ? { ...prev, launch_mode: result.mode } : prev));
        const liveRun = await getRunState(snapshot?.workspace_root).catch(() => null);
        if (liveRun) setRunState(liveRun);
      } catch (err) {
        setLastLaunchResult({
          mode,
          git_ref: mode === 'stable' ? snapshot?.active_stable_tag ?? 'untagged' : 'HEAD',
          checkout_path: snapshot?.workspace_root ?? '.',
          command_line: '.prism/launch.json',
          exit_code: 1,
          ok: false,
          stdout: '',
          stderr: err instanceof Error ? err.message : String(err),
          message: err instanceof Error ? err.message : String(err),
        });
      } finally {
        setLaunchingApp(false);
      }
    },
    [snapshot?.workspace_root, snapshot?.active_stable_tag],
  );

  /** After a control request: show what is true now, and say so when it is only requested. */
  const afterControl = useCallback(
    async (result: ControlResult): Promise<ControlResult> => {
      setRunState(result.state);
      setRequestNotice(result.applied ? null : result.message);
      const root = snapshot?.workspace_root;
      const [snap, liveActivity] = await Promise.all([
        loadDagWorkspace(undefined, root).catch(() => null),
        getWorkspaceActivity(root).catch(() => null),
      ]);
      if (snap) setSnapshot(snap);
      if (liveActivity) setActivity(liveActivity);
      return result;
    },
    [snapshot?.workspace_root],
  );

  /** Stop now (after the confirmation dialog): agents die, steps in flight are requeued. */
  const handleStopRun = useCallback(async () => {
    try {
      const result = await stopExecutionRun(snapshot?.workspace_root);
      setRunState(result.state);
      setRequestNotice(result.message);
      setError(null);
      const root = snapshot?.workspace_root;
      const [snap, status] = await Promise.all([
        loadDagWorkspace(undefined, root).catch(() => null),
        getRunControlStatus(root).catch(() => null),
      ]);
      if (snap) setSnapshot(snap);
      if (status) setControlStatus(status);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }, [snapshot?.workspace_root]);

  // The run's phase and who is working, for runs started here and from the `prism` command.
  useEffect(() => {
    const root = snapshot?.workspace_root;
    if (!root) return;
    let cancelled = false;
    void getRunControlStatus(root)
      .then((next) => !cancelled && setControlStatus(next))
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [snapshot?.workspace_root, runState, activity]);

  const handlePauseRun = useCallback(async () => {
    try {
      await afterControl(await pauseExecutionRun(snapshot?.workspace_root));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }, [snapshot?.workspace_root, afterControl]);

  const handleResolveEscalation = useCallback(
    async (ticketId: string, resolutionNote: string) =>
      afterControl(
        await resolveEscalation(ticketId, resolutionNote, undefined, snapshot?.workspace_root),
      ),
    [snapshot?.workspace_root, afterControl],
  );

  const handleResolveMilestone = useCallback(
    async (milestoneId: string, resolutionNote: string) =>
      afterControl(await resolveMilestone(milestoneId, resolutionNote, snapshot?.workspace_root)),
    [snapshot?.workspace_root, afterControl],
  );

  const handleAssignTicket = useCallback(
    async (ticketId: string, model: string | null) =>
      afterControl(await assignTicket(ticketId, model, snapshot?.workspace_root)),
    [snapshot?.workspace_root, afterControl],
  );

  const handleSubmitTicket = useCallback(
    async (ticketId: string, summary: string) =>
      afterControl(await submitTicket(ticketId, summary, snapshot?.workspace_root)),
    [snapshot?.workspace_root, afterControl],
  );

  const handleDecideGate = useCallback(
    async (ticketId: string, approved: boolean, note: string) =>
      afterControl(await decideTicketGate(ticketId, approved, note, snapshot?.workspace_root)),
    [snapshot?.workspace_root, afterControl],
  );

  const handlePostBoardComment = useCallback(
    async (subject: string, body: string) =>
      afterControl(await postBoardComment(subject, body, snapshot?.workspace_root)),
    [snapshot?.workspace_root, afterControl],
  );

  const handleOverrideDecision = useCallback(
    async (decisionId: string, choice: string) =>
      afterControl(await overrideDecision(decisionId, choice, snapshot?.workspace_root)),
    [snapshot?.workspace_root, afterControl],
  );

  const handleDispatchPlanningChat = useCallback(
    async (
      prompt: string,
      ticketIds?: string[],
      contextKind?: string,
      importDir?: string,
    ): Promise<PlanningChatResponse | null> => {
      const res = await dispatchPlanningChat(
        prompt,
        ticketIds,
        contextKind,
        snapshot?.workspace_root,
        importDir,
      );
      setLastPlanningResponse(res);
      setSnapshot((prev) =>
        prev ? { ...prev, feedback_queue: res.updated_queue } : prev,
      );
      const liveRun = await getRunState(snapshot?.workspace_root).catch(() => null);
      if (liveRun) setRunState(liveRun);
      return res;
    },
    [snapshot?.workspace_root],
  );

  const handleGenerateProjectPlan = useCallback(
    async (
      request: GenerateProjectPlanRequest,
      resume = false,
    ): Promise<GeneratedProjectPlan | null> => {
      return generateProjectPlan(request, snapshot?.workspace_root, resume);
    },
    [snapshot?.workspace_root],
  );

  const handleOverrideModel = useCallback(
    async (ticketId: string, model: string) => {
      const updated = await overrideTicketModel(
        ticketId,
        model,
        undefined,
        snapshot?.workspace_root,
      );
      setSnapshot(updated);
    },
    [snapshot?.workspace_root],
  );

  const handleQueueFeedback = useCallback(
    async (ticketId: string, message: string, source: string) => {
      const queue = await queueTicketFeedback(
        ticketId,
        message,
        source,
        snapshot?.workspace_root,
      );
      setSnapshot((prev) => (prev ? { ...prev, feedback_queue: queue } : prev));
    },
    [snapshot?.workspace_root],
  );

  const handleSaveStandupConfig = useCallback(
    async (nextConfig: StandupReviewConfig) => {
      const updated = await updateStandupReviewConfig(
        nextConfig,
        snapshot?.workspace_root,
      );
      setSnapshot(updated);
      const reloadedFull = await loadFullConfig(updated.workspace_root);
      setFullConfig(reloadedFull);
    },
    [snapshot?.workspace_root],
  );

  const handleSaveFullConfig = useCallback(
    async (nextConfig: PrismConfig) => {
      const updated = await saveFullConfig(nextConfig, snapshot?.workspace_root);
      setSnapshot(updated);
      const [reloadedFull, allWs, openWs, catalog] = await Promise.all([
        loadFullConfig(updated.workspace_root),
        listWorkspaces(),
        listOpenWorkspaces(),
        listAvailableModels(false, updated.workspace_root).catch(() => null),
      ]);
      setFullConfig(reloadedFull);
      setAllWorkspaces(allWs);
      setOpenWorkspaces(openWs);
      setModelCatalog(catalog);
    },
    [snapshot?.workspace_root],
  );

  const handleRefreshModels = useCallback(
    async (harnessOverride?: string): Promise<ModelCatalog | null> => {
      try {
        const catalog = await listAvailableModels(
          true,
          snapshot?.workspace_root,
          harnessOverride,
        );
        setModelCatalog(catalog);
        setSnapshot((prev) =>
          prev
            ? {
                ...prev,
                config: {
                  ...prev.config,
                  available_models: catalog.effective_models,
                  model_aliases: catalog.aliases,
                  models_verified: catalog.verified,
                  models_from_cache: catalog.from_cache,
                  models_updated_at_epoch_secs: catalog.updated_at_epoch_secs,
                  model_probe_warnings: catalog.warnings,
                },
              }
            : prev,
        );
        return catalog;
      } catch (err) {
        setError(err instanceof Error ? err.message : String(err));
        return null;
      }
    },
    [snapshot?.workspace_root],
  );

  const handleCheckModelEndpoint = useCallback(
    async (model: string) => checkModelEndpoint(model, snapshot?.workspace_root),
    [snapshot?.workspace_root],
  );

  const handleSaveAgentSpec = useCallback(
    async (relativePath: string, content: string) => {
      await saveAgentSpec(relativePath, content, snapshot?.workspace_root);
      const specs = await listAgentSpecs(snapshot?.workspace_root);
      setAgentSpecs(specs);
    },
    [snapshot?.workspace_root],
  );

  const handleRefreshGit = useCallback(async () => {
    const report = await getGitStatusAndDiff(snapshot?.workspace_root).catch(
      () => null,
    );
    setGitReport(report);
  }, [snapshot?.workspace_root]);

  // The git report is read while the drawer's git view is open: when it opens, then at most every
  // 10 s (each report is several git processes).
  useEffect(() => {
    if (!drawerOpen || !gitViewOpen) return;
    void handleRefreshGit();
    if (!isDesktopRuntime()) return;
    const timer = window.setInterval(() => void handleRefreshGit(), GIT_REPORT_INTERVAL_MS);
    return () => window.clearInterval(timer);
  }, [drawerOpen, gitViewOpen, handleRefreshGit]);

  const selectedTicket = useMemo(() => {
    if (!snapshot || !selectedTicketId) return null;
    return snapshot.dag.tickets.find((t) => t.id === selectedTicketId) ?? null;
  }, [snapshot, selectedTicketId]);

  const usageSummary = useMemo(() => {
    const total = sumUsage(activity?.usage_by_model);
    const tokensUsed = totalTokens(total);
    if (tokensUsed === 0) return 'No usage yet';
    return costEnabled
      ? `${formatCost(costUsd(total))} · ${formatTokens(tokensUsed)} tokens`
      : `${formatTokens(tokensUsed)} tokens`;
  }, [activity, costEnabled]);

  const activeFileContent = useMemo(() => {
    if (!activeTab.startsWith('file:')) return null;
    const relPath = activeTab.slice('file:'.length);
    return openFileContents[relPath] ?? null;
  }, [activeTab, openFileContents]);

  return (
    <ThemeProvider theme={muiTheme}>
      <CssBaseline />
      <Box
        data-testid="facet-shell"
        data-theme-mode={themeMode}
        sx={{
          width: '100vw',
          height: '100vh',
          display: 'flex',
          flexDirection: 'column',
          overflow: 'hidden',
          bgcolor: tokens.contentBg,
          color: tokens.textPrimary,
        }}
      >
        {/* Top Vertical Chrome: TitleBar (28px) + ViewTabsBar (22px) + CommandBar (48px) = 98px */}
        <TitleBar
          tokens={tokens}
          projectName={
            missingProject
              ? 'no project open'
              : (snapshot?.dag.project_name ?? (error ? 'no project open' : ''))
          }
          themeMode={themeMode}
          launchMode={snapshot?.launch_mode ?? 'stable'}
          activeStableTag={snapshot?.active_stable_tag ?? null}
          launching={launchingApp}
          lastLaunchResult={lastLaunchResult}
          onOpenPalette={() => setPaletteOpen(true)}
          onToggleTheme={handleToggleTheme}
          onChangeLaunchMode={handleChangeLaunchMode}
          onLaunchApp={(mode) => void handleLaunchApp(mode)}
        />

        <ViewTabsBar
          tokens={tokens}
          activeTab={activeTab}
          openFileTabs={openFileTabs}
          onSelectTab={handleSelectTab}
          onCloseFileTab={handleCloseFileTab}
        />

        <CommandBar
          tokens={tokens}
          activeTab={activeTab}
          sidePanelOpen={sidePanelOpen}
          hasSelection={selectedTicket !== null}
          onReloadDag={() => void refreshWorkspace()}
          onToggleSidePanel={() => setSidePanelOpen((prev) => !prev)}
          onSelectTab={handleSelectTab}
          onOpenPalette={() => setPaletteOpen(true)}
          onToggleTheme={handleToggleTheme}
          onClearSelection={() => setSelectedTicketId(null)}
        />

        {/* Middle Body: Activity Bar (44px) + Side Panel (232-252px) + Main Content (+ Optional Drawer) + On-Demand Inspector */}
        <Box
          sx={{
            flex: 1,
            minHeight: 0,
            display: 'flex',
            overflow: 'hidden',
          }}
        >
          <ActivityBar
            tokens={tokens}
            homeHubOpen={homeHubOpen}
            sidePanelOpen={sidePanelOpen}
            settingsOpen={settingsOpen}
            onOpenHomeHub={() => {
              setSettingsOpen(false);
              setHomeHubOpen((prev) => !prev);
            }}
            onToggleSidePanel={() => setSidePanelOpen((prev) => !prev)}
            onOpenPalette={() => setPaletteOpen(true)}
            onFocusGantt={() => handleSelectTab('gantt')}
            onOpenSettings={() => {
              setHomeHubOpen(false);
              setSettingsOpen(true);
            }}
          />

          {sidePanelOpen && snapshot && (
            <SidePanel
              tokens={tokens}
              dag={snapshot.dag}
              waves={snapshot.waves}
              openWorkspaces={openWorkspaces}
              activeWorkspaceRoot={snapshot.workspace_root}
              workspaceFiles={workspaceFiles}
              selectedTicketId={selectedTicketId}
              onSelectTicket={(id) => {
                setHomeHubOpen(false);
                setSettingsOpen(false);
                setSelectedTicketId(id);
              }}
              onSelectTab={handleSelectTab}
              onSwitchWorkspace={(root) => void handleSwitchWorkspace(root)}
              onOpenFileInEditor={(relPath) => void handleOpenFileInEditor(relPath)}
            />
          )}

          <Box
            sx={{
              flex: 1,
              minWidth: 0,
              height: '100%',
              display: 'flex',
              flexDirection: 'column',
              overflow: 'hidden',
            }}
          >
            <Box
              component="main"
              data-testid="facet-main-content"
              sx={{
                flex: 1,
                minHeight: 0,
                overflow: 'hidden',
                bgcolor: tokens.contentBg,
                display: 'flex',
                flexDirection: 'column',
              }}
            >
              {error && !missingProject && (
                <WorkspaceErrorNotice tokens={tokens} message={error} />
              )}

              {lastLaunchResult && (
                <Box
                  data-testid="launch-output-banner"
                  sx={{
                    px: 2,
                    py: 0.75,
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'space-between',
                    gap: 2,
                    bgcolor: lastLaunchResult.ok
                      ? 'rgba(78, 201, 176, 0.12)'
                      : 'rgba(241, 76, 76, 0.14)',
                    borderBottom: `1px solid ${tokens.border}`,
                    fontSize: '12px',
                  }}
                >
                  <Typography sx={{ fontSize: '12px' }}>
                    <strong>{lastLaunchResult.mode.toUpperCase()}</strong> (
                    {lastLaunchResult.git_ref}):{' '}
                    {lastLaunchResult.stdout || lastLaunchResult.message}
                  </Typography>
                  <Button
                    size="small"
                    onClick={() => setLastLaunchResult(null)}
                    sx={{ height: 22, minWidth: 48, fontSize: '12px' }}
                  >
                    Dismiss
                  </Button>
                </Box>
              )}

              {snapshot && !settingsOpen && !homeHubOpen && (
                <RunControls
                  tokens={tokens}
                  status={controlStatus}
                  onPause={handlePauseRun}
                  onStop={handleStopRun}
                  onResume={handleStartOrResumeRun}
                />
              )}

              {snapshot && !settingsOpen && !homeHubOpen && (
                <RunStatusBanner
                  tokens={tokens}
                  runState={runState}
                  runActive={runActive}
                  pendingRequests={activity?.pending_requests ?? 0}
                  tickets={snapshot.dag.tickets}
                  milestones={snapshot.dag.milestones ?? []}
                  costEnabled={costEnabled}
                  requestNotice={requestNotice}
                  onDismissNotice={() => setRequestNotice(null)}
                  onSelectTicket={(id) => setSelectedTicketId(id)}
                  onResolveTicket={handleResolveEscalation}
                  onResolveMilestone={handleResolveMilestone}
                  onPermissionsChanged={() => void refreshWorkspace()}
                />
              )}

              {settingsOpen && fullConfig ? (
                <SettingsView
                  tokens={tokens}
                  themeMode={themeMode}
                  workspaceRoot={snapshot?.workspace_root ?? ''}
                  config={fullConfig}
                  modelCatalog={modelCatalog}
                  agentSpecs={agentSpecs}
                  onSaveFullConfig={handleSaveFullConfig}
                  onSaveStandupConfig={handleSaveStandupConfig}
                  onGenerateStandupReview={handleGenerateStandupReview}
                  milestones={snapshot?.dag.milestones ?? []}
                  onSaveAgentSpec={handleSaveAgentSpec}
                  onRefreshModels={handleRefreshModels}
                  onCheckModelEndpoint={handleCheckModelEndpoint}
                  onToggleTheme={handleToggleTheme}
                  onClose={() => setSettingsOpen(false)}
                />
              ) : homeHubOpen ? (
                <HomeHubView
                  tokens={tokens}
                  workspaces={allWorkspaces}
                  onOpenWizard={() => {
                    setWizardImport(false);
                    setWizardOpen(true);
                  }}
                  onOpenImport={() => {
                    setWizardImport(true);
                    setWizardOpen(true);
                  }}
                  onOpenWorkspace={(root) => void handleSwitchWorkspace(root)}
                  onCloseHome={() => setHomeHubOpen(false)}
                />
              ) : missingProject ? (
                <EmptyWorkspaceState
                  tokens={tokens}
                  folder={missingFolder}
                  onStartProject={() => {
                    setWizardImport(false);
                    setWizardOpen(true);
                  }}
                  onOpenFolder={() => setHomeHubOpen(true)}
                />
              ) : !snapshot && error === null ? (
                <Box
                  data-testid="app-loading"
                  role="status"
                  aria-live="polite"
                  sx={{
                    flex: 1,
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'center',
                    gap: 1.5,
                    color: tokens.textMuted,
                  }}
                >
                  <CircularProgress size={20} thickness={4} color="inherit" />
                  <Typography sx={{ fontSize: '13px', color: 'inherit' }}>
                    Loading your project…
                  </Typography>
                </Box>
              ) : (
                <>
                  {snapshot && activeTab === 'kanban' && (
                    <KanbanView
                      tokens={tokens}
                      tickets={snapshot.dag.tickets}
                      milestones={snapshot?.dag.milestones ?? []}
                      readyTicketIds={snapshot.ready_ticket_ids}
                      selectedTicketId={selectedTicketId}
                      feedbackQueue={snapshot.feedback_queue}
                      lastPlanningResponse={lastPlanningResponse}
                      availableModels={snapshot.config.available_models}
                      boardEntries={activity?.board ?? []}
                      runState={runState}
                      onAssignTicket={isDesktopRuntime() ? handleAssignTicket : undefined}
                      onSelectTicket={(id) => setSelectedTicketId(id)}
                      onQueueFeedback={(id, msg, src) =>
                        void handleQueueFeedback(id, msg, src)
                      }
                      onSendAllFeedback={async () => {
                        await handleDispatchPlanningChat(
                          'Process all queued Kanban planning feedback items',
                          [],
                          'kanban_feedback',
                        );
                      }}
                    />
                  )}

                  {snapshot && activeTab === 'board' && (
                    <BoardView
                      tokens={tokens}
                      entries={activity?.board ?? []}
                      tickets={snapshot.dag.tickets}
                      milestones={snapshot.dag.milestones ?? []}
                      runActive={runActive}
                      onPostComment={handlePostBoardComment}
                      onOverrideDecision={handleOverrideDecision}
                      onSelectTicket={(id) => setSelectedTicketId(id)}
                    />
                  )}

                  {snapshot && activeTab === 'gantt' && (
                    <GanttView
                      tokens={tokens}
                      tickets={snapshot.dag.tickets}
                      waves={snapshot.waves}
                      milestones={snapshot?.dag.milestones ?? []}
                      selectedTicketId={selectedTicketId}
                      onSelectTicket={(id) => setSelectedTicketId(id)}
                      onWatchReview={(milestone) => setReviewMilestone(milestone)}
                    />
                  )}

                  {snapshot && activeTab === 'matrix' && (
                    <MatrixView
                      tokens={tokens}
                      dag={snapshot.dag}
                      waves={snapshot.waves}
                      selectedTicketId={selectedTicketId}
                      onSelectTicket={(id) => setSelectedTicketId(id)}
                      onWatchReview={(milestone) => setReviewMilestone(milestone)}
                    />
                  )}

                  {snapshot && activeTab === 'prd' && (
                    <PrdView
                      tokens={tokens}
                      dag={snapshot.dag}
                      onSelectTicket={(id) => setSelectedTicketId(id)}
                    />
                  )}

                  {activeFileContent && (
                    <CodeEditorView
                      tokens={tokens}
                      themeMode={themeMode}
                      file={activeFileContent}
                      onSaveFile={handleSaveWorkspaceFile}
                    />
                  )}
                </>
              )}
            </Box>

            {/* Discoverable Engineering Drawer: hidden by default, toggled from Status Bar or Ctrl+P/Ctrl+K */}
            {drawerOpen && snapshot && (
              <EngineeringDrawer
                tokens={tokens}
                tickets={snapshot.dag.tickets}
                contextLimits={snapshot.config.context_limits}
                gitReport={gitReport}
                activeHarness={snapshot.config.active_harness}
                runState={runState}
                lastLaunchResult={lastLaunchResult}
                onRefreshGit={() => void handleRefreshGit()}
                onGitViewChange={setGitViewOpen}
                onClose={() => setDrawerOpen(false)}
              />
            )}
          </Box>

          {/* On-demand Right Inspector: strictly hidden when nothing is selected */}
          {selectedTicket && snapshot && !homeHubOpen && !settingsOpen && (
            <InspectorPanel
              tokens={tokens}
              ticket={selectedTicket}
              availableModels={snapshot.config.available_models}
              modelAliases={snapshot.config.model_aliases}
              modelsVerified={snapshot.config.models_verified}
              contextLimits={snapshot.config.context_limits}
              feedbackQueue={snapshot.feedback_queue}
              escalation={runState?.tickets[selectedTicket.id]?.escalation ?? null}
              lastPlanningResponse={lastPlanningResponse}
              onClose={() => setSelectedTicketId(null)}
              onOverrideModel={(id, model) => handleOverrideModel(id, model)}
              onRefreshModels={async () => {
                await handleRefreshModels();
              }}
              onQueueFeedback={(id, msg, src) =>
                void handleQueueFeedback(id, msg, src)
              }
              onResolveEscalation={handleResolveEscalation}
              onDispatchPlanningChat={handleDispatchPlanningChat}
              boardEntries={activity?.board ?? []}
              ticketUsage={activity?.by_ticket[selectedTicket.id] ?? null}
              ticketRunState={runState?.tickets[selectedTicket.id] ?? null}
              workspaceRoot={snapshot.workspace_root}
              onSubmitTicket={handleSubmitTicket}
              onDecideGate={handleDecideGate}
            />
          )}
        </Box>

        {/* Bottom Vertical Chrome: Accent Status Bar (22px) -> Total = 28 + 22 + 48 + 22 = 120px */}
        <StatusBar
          tokens={tokens}
          activeHarness={
            (missingProject ? fullConfig?.harness.active : snapshot?.config.active_harness) ??
            fullConfig?.harness.active ??
            STARTER_HARNESS
          }
          waveCount={snapshot?.waves.length ?? 0}
          readyCount={snapshot?.ready_ticket_ids.length ?? 0}
          ticketCount={snapshot?.dag.tickets.length ?? 0}
          launchMode={snapshot?.launch_mode ?? 'stable'}
          activeStableTag={snapshot?.active_stable_tag ?? null}
          themeMode={themeMode}
          drawerOpen={drawerOpen}
          onToggleDrawer={() => setDrawerOpen((prev) => !prev)}
          usageSummary={usageSummary}
          onOpenUsage={() => setUsageOpen(true)}
        />

        <UsagePanel
          open={usageOpen}
          tokens={tokens}
          activity={activity}
          costEnabled={costEnabled}
          onClose={() => setUsageOpen(false)}
        />

        {/* Command / Search Palette (Ctrl+P primary / Ctrl+K mirrored backup) */}
        <CommandPalette
          open={paletteOpen}
          tokens={tokens}
          tickets={snapshot?.dag.tickets ?? []}
          workspaces={allWorkspaces}
          onClose={() => setPaletteOpen(false)}
          onSelectTab={handleSelectTab}
          onSelectTicket={(id) => {
            setHomeHubOpen(false);
            setSettingsOpen(false);
            setSelectedTicketId(id);
          }}
          onOpenHomeHub={() => {
            setSettingsOpen(false);
            setHomeHubOpen(true);
          }}
          onOpenWizard={() => {
            setWizardImport(false);
            setWizardOpen(true);
          }}
          onOpenSettings={() => {
            setHomeHubOpen(false);
            setSettingsOpen(true);
          }}
          onRefreshModels={() => void handleRefreshModels()}
          onToggleEngineeringDrawer={() => setDrawerOpen((prev) => !prev)}
          onSwitchWorkspace={(root) => void handleSwitchWorkspace(root)}
          onToggleTheme={handleToggleTheme}
          onToggleSidePanel={() => setSidePanelOpen((prev) => !prev)}
          onChangeLaunchMode={(mode) => void handleChangeLaunchMode(mode)}
        />

        {/* Unified New Project Setup Wizard Modal */}
        <SetupWizardModal
          open={wizardOpen}
          importMode={wizardImport}
          tokens={tokens}
          initialConfig={fullConfig}
          effectiveModels={
            (missingProject ? modelCatalog?.effective_models : snapshot?.config.available_models) ?? []
          }
          currentWorkspaceRoot={snapshot?.workspace_root}
          initialWorkspaceRoot={missingProject ? (missingFolder ?? undefined) : undefined}
          requireGeneratedPlan={isDesktopRuntime()}
          onSubscribePlanProgress={onPlanProgress}
          onClose={() => setWizardOpen(false)}
          onCreateProject={handleCreateProject}
          onDispatchPlanningChat={handleDispatchPlanningChat}
          onGenerateProjectPlan={handleGenerateProjectPlan}
          onCheckPrerequisites={(items) => checkPrerequisites(items, snapshot?.workspace_root)}
        />

        {/* Stand-Up Review Reel Preview Dialog (Slice 5 preserved) */}
        <Dialog
          open={reviewMilestone !== null}
          onClose={() => setReviewMilestone(null)}
          maxWidth="sm"
          fullWidth
          PaperProps={{ 'data-testid': 'standup-review-dialog' } as object}
        >
          <DialogTitle>
            Stand-Up Review Reel — {reviewMilestone?.version} {reviewMilestone?.label}
          </DialogTitle>
          <DialogContent sx={{ display: 'flex', flexDirection: 'column', gap: 1.5 }}>
            <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
              Artifact:{' '}
              <strong style={{ color: tokens.textPrimary }}>
                {reviewMilestone?.standup_review_artifact}
              </strong>
            </Typography>
            <Box sx={{ display: 'flex', alignItems: 'center', gap: 0.75, flexWrap: 'wrap' }}>
              <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                Covered slices:
              </Typography>
              {reviewMilestone?.required_tickets.map((ticketId) => (
                <Chip
                  key={ticketId}
                  label={ticketId}
                  size="small"
                  sx={{
                    height: 20,
                    fontSize: '12px',
                    fontWeight: 600,
                    bgcolor: tokens.contentBg,
                    color: tokens.textPrimary,
                    border: `1px solid ${tokens.border}`,
                  }}
                />
              ))}
            </Box>
            <Box
              sx={{
                p: 2,
                borderRadius: '3px',
                border: `1px solid ${tokens.border}`,
                bgcolor: tokens.contentBg,
              }}
            >
              <Typography sx={{ fontSize: '12px', mb: 1 }}>
                Generated with Playwright capture +{' '}
                <strong>{snapshot?.config.standup_review.tts_engine ?? 'kokoro'}</strong>{' '}
                narration ({snapshot?.config.standup_review.tts_voice ?? 'af_heart'}).
              </Typography>
              <Typography
                component="code"
                sx={{ fontSize: '12px', color: tokens.focusRing, display: 'block' }}
              >
                prism review generate {reviewMilestone?.id}
              </Typography>
            </Box>
          </DialogContent>
          <DialogActions>
            <Button onClick={() => setReviewMilestone(null)}>Close</Button>
          </DialogActions>
        </Dialog>
      </Box>
    </ThemeProvider>
  );
};
