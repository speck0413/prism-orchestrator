import { OpenFileContext } from './markdown/openFileContext';
import { plainText } from './markdown/plainText';
import React, { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import {
  Box,
  Button,
  Chip,
  Alert,
  CssBaseline,
  Snackbar,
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
  repoScopeNeed,
  generateProjectPlan,
  getGitStatusAndDiff,
  generateStandupReview,
  getRunState,
  getWorkspaceActivity,
  forgetRecentProject,
  detectHarnesses,
  inspectFolder,
  isDesktopRuntime,
  listYourProjects,
  reopenLastProject,
  revealProjectFolder,
  previewCanAssign,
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
  attentionAlert,
  getBudget,
  getWindowPrefs,
  previewPollMs,
  postBoardComment,
  overrideDecision,
  queueTicketFeedback,
  readWorkspaceFile,
  readWorkspaceImage,
  resolveEscalation,
  resolveMilestone,
  saveFullConfig,
  setLaunchMode,
  startExecutionRun,
  submitTicket,
  decideTicketGate,
  checkPrerequisites,
  writeWorkspaceFile,
} from './api/prismClient';
import { canPickFolder, pickFolder } from './api/folderPicker';
import { createFacetTheme, FACET_TOKENS, resolveThemeMode } from './theme/facetTheme';
import type {
  BudgetView,
  HarnessInfo,
  ProjectCard,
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
  ThemeMode,
  ViewTabId,
  WorkspaceActivity,
  WorkspaceFileContent,
  WorkspaceFileEntry,
  WorkspaceSnapshot,
  WorkspaceSummary,
} from './types/prism';
import { StatusBar } from './components/StatusBar';
import { Ribbon } from './components/shell/Ribbon';
import { FileTabStrip } from './components/shell/FileTabStrip';
import { NoteDialog, type NoteDialogRequest } from './components/shell/NoteDialog';
import {
  buildCommands,
  matchesShortcut,
  type CommandActions,
  type CommandContext,
  type RibbonTabId,
  type SettingsSection,
} from './components/shell/commands';
import { InlineError } from './components/common/InlineError';
import { LoadingState } from './components/common/LoadingState';
import { useActionError } from './hooks/useActionError';
import { errorWords, type ErrorWords } from './utils/errorWords';
import { SidePanel } from './components/SidePanel';
import { CommandPalette } from './components/CommandPalette';
import { KanbanBoard } from './components/board/KanbanBoard';
import { cardView } from './components/board/cardState';
import { GanttView } from './components/GanttView';
import { MatrixView } from './components/MatrixView';
import { SpecificationView, starterSpec } from './components/SpecificationView';
import { InspectorPanel } from './components/InspectorPanel';
import { invalidateModelCatalog } from './components/models/useModelCatalog';
import { HomeHubView } from './components/HomeHubView';
import { SetupWizardModal } from './components/SetupWizardModal';
import {
  EmptyWorkspaceState,
  WorkspaceErrorNotice,
  folderFromDagError,
  isMissingProjectError,
} from './components/WorkspaceProblem';
import { STARTER_HARNESS } from './api/starterDefaults';
import { SettingsView, SETTINGS_COMMAND_EVENT, SETTINGS_STATE_EVENT } from './components/SettingsView';
import { SETTINGS_DIRTY_KEY, saveSettingsPage } from './components/settings/settingsSave';
import { OPEN_SETTINGS_EVENT, requestSettingsSection } from './components/settings/settingsSections';
import { EngineeringDrawer } from './components/EngineeringDrawer';
import { FILE_SAVE_EVENT, isDocumentFile } from './editor/events';
import { shellShouldIgnore } from './editor/scope';
import { getActiveDoc, runDocOp, subscribeActiveDoc } from './editor/activeEditor';
import { saveFileEditor } from './editor/fileEditors';
import type { DocStatus } from './editor/MarkdownFileEditor';

// Each editor is its own chunk, fetched only when a file of its kind is opened.
const CodeEditorView = lazy(() =>
  import('./components/CodeEditorView').then((m) => ({ default: m.CodeEditorView })),
);
const MarkdownFileEditor = lazy(() => import('./editor/MarkdownFileEditor'));
import { BoardView } from './components/BoardView';
import { RunHeader, type RunHeaderCost } from './components/shell/RunHeader';
import { AddWizard, type AddedInfo } from './components/increment/AddWizard';
import { ScopeMenu } from './components/scope/ScopeMenu';
import { ScopePicker } from './components/scope/ScopePicker';
import { useScopes } from './components/scope/useScopes';
import {
  countRequests,
  runHeadline,
  type ParkedStep,
  type PrimaryId,
} from './components/shell/runHeadline';
import {
  activeUsageWaits,
  computeAttention,
  isSpendCapReached,
} from './components/shell/runAttention';
import { NeedsYouPanel } from './components/panels/NeedsYouPanel';
import { buildNeedsRequests } from './components/panels/needsYouModel';
import { AttentionGate } from './utils/attentionAlert';
import { WINDOW_PREFS_EVENT } from './components/WindowSettingsSection';
import { UsagePanel } from './components/UsagePanel';
import { COST_TRACKING_EVENT } from './components/BudgetControls';
import {
  costUsd,
  formatCost,
  formatResumeTime,
  formatTokens,
  sumUsage,
  totalTokens,
} from './utils/format';
import { harnessWords, stepWords } from './utils/words';

/** The model list is looked up again in the background when its cache is older than a day. */
const MODEL_CACHE_MAX_AGE_SECS = 24 * 60 * 60;
const VIEW_LABEL: Record<string, string> = {
  kanban: 'Board',
  board: 'Activity',
  gantt: 'Timeline',
  matrix: 'Coverage',
  prd: 'Specification',
};

/** The git report is several git processes; while its view is open it is read this often. */
const GIT_REPORT_INTERVAL_MS = 10_000;

/** The full path of a project file on this computer, written with the separators the project folder uses. */
function absoluteFilePath(root: string | undefined, relativePath: string): string | undefined {
  if (!root) return undefined;
  const sep = root.includes('\\') ? '\\' : '/';
  return `${root.replace(/[\\/]+$/, '')}${sep}${relativePath.split('/').join(sep)}`;
}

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
  /** The cards on Your projects; null until they have been read. */
  const [yourProjects, setYourProjects] = useState<ProjectCard[] | null>(null);
  const [agentSpecs, setAgentSpecs] = useState<AgentSpecFile[]>([]);
  const [workspaceFiles, setWorkspaceFiles] = useState<WorkspaceFileEntry[]>([]);
  const [openFileTabs, setOpenFileTabs] = useState<string[]>([]);
  const [openFileContents, setOpenFileContents] = useState<
    Record<string, WorkspaceFileContent>
  >({});
  // Open documents with unsaved edits, the status-bar facts of the document showing, and the "Save your changes?" ask.
  const [dirtyPaths, setDirtyPaths] = useState<string[]>([]);
  const dirtyPathsRef = useRef<string[]>([]);
  dirtyPathsRef.current = dirtyPaths;
  const [docStatus, setDocStatus] = useState<DocStatus | null>(null);
  /** The document editor the File and Format tabs act on (null when no document is showing). */
  const activeDoc = useSyncExternalStore(subscribeActiveDoc, getActiveDoc);
  /** Files the person chose to see in the code editor instead of the document editor. */
  const [codeFiles, setCodeFiles] = useState<string[]>([]);
  const stayResolvers = useRef<Array<() => void>>([]);
  const [leaveRequest, setLeaveRequest] = useState<{
    paths: string[];
    proceed: () => void;
  } | null>(null);
  const handleDirtyChange = useCallback((path: string, dirty: boolean) => {
    setDirtyPaths((prev) =>
      dirty ? (prev.includes(path) ? prev : [...prev, path]) : prev.filter((p) => p !== path),
    );
  }, []);
  /** Run `proceed` now, or after the person has dealt with unsaved edits in any of `paths`. */
  const requestLeave = useCallback((paths: string[], proceed: () => void) => {
    const dirty = paths.filter((p) => dirtyPathsRef.current.includes(p));
    if (dirty.length === 0) proceed();
    else setLeaveRequest({ paths: dirty, proceed });
  }, []);
  /** Leaving Settings with unsaved changes asks Save / Discard / Stay first (the same ask as a document's). */
  const leaveSettings = useCallback(
    (proceed: () => void) => requestLeave([SETTINGS_DIRTY_KEY], proceed),
    [requestLeave],
  );
  const [gitReport, setGitReport] = useState<GitDiffReport | null>(null);
  const [runState, setRunState] = useState<RunState | null>(null);
  const [activity, setActivity] = useState<WorkspaceActivity | null>(null);
  const [usageOpen, setUsageOpen] = useState<boolean>(false);
  // A folder chosen with the folder dialog that needs a decision (import it, start a project in it).
  const [folderOffer, setFolderOffer] = useState<{
    path: string;
    kind: 'import' | 'new' | 'problem';
    message: string;
    /** The failure itself, when the folder could not be looked at: shown as the inline error. */
    failure?: ErrorWords;
  } | null>(null);
  const [folderToast, setFolderToast] = useState<string | null>(null);
  // "Add features": the dialog, planning that carries on while it is closed, and the work that was
  // added but has not started (or waits for the build's next safe point).
  const [addOpen, setAddOpen] = useState(false);
  // Scopes: the menu (tab row or status bar), the picker, and a scope to preselect in "Add features".
  const [scopeMenuAnchor, setScopeMenuAnchor] = useState<HTMLElement | null>(null);
  const [scopePicker, setScopePicker] = useState<{ mode: 'new' | 'edit'; id?: string; forAdd?: boolean } | null>(null);
  const [addScopeRequest, setAddScopeRequest] = useState<{ id: string; n: number } | null>(null);
  const [tooLarge, setTooLarge] = useState(false);
  const [addPlanning, setAddPlanning] = useState<{ startedAt: number; root: string; project: string } | null>(null);
  const [addNotice, setAddNotice] = useState<string | null>(null);
  const [addedWork, setAddedWork] = useState<{
    root: string;
    version: string;
    tickets: string[];
    earlier: number;
  } | null>(null);
  const [queuedWork, setQueuedWork] = useState<{ root: string; tickets: string[] } | null>(null);
  const [wizardRoot, setWizardRoot] = useState<string | null>(null);
  // The wizard opened on a folder that was just copied: it reads the folder without being asked.
  const [wizardScan, setWizardScan] = useState(false);
  // Tools the open project needs that this computer lacks (a notice, never a blocker).
  const [missingTools, setMissingTools] = useState<string | null>(null);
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

  // Why the project on screen could not be opened (the damaged-project state), when it could not.
  const [openError, setOpenError] = useState<string | null>(null);
  // The folder being opened, while PRISM reads it.
  const [openingRoot, setOpeningRoot] = useState<string | null>(null);
  // Failures of actions with no place of their own, kept by scope and shown under the run header.
  const actionErrors = useActionError();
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
  const [wizardSource, setWizardSource] = useState<'github' | undefined>(undefined);
  const [settingsOpen, setSettingsOpen] = useState<boolean>(false);
  const [drawerOpen, setDrawerOpen] = useState<boolean>(false);
  const [reviewMilestone, setReviewMilestone] = useState<ReleaseMilestone | null>(
    null,
  );
  // Ribbon state: the chosen tab (Settings is derived from `settingsOpen`), collapse, and the
  // one-shot requests the commands send to the views they open.
  const [ribbonTab, setRibbonTab] = useState<RibbonTabId>('home');
  const [ribbonCollapsed, setRibbonCollapsed] = useState<boolean>(false);
  const [detailsOpen, setDetailsOpen] = useState<boolean>(true);
  const [showReplaced, setShowReplaced] = useState<boolean>(false);
  const [drawerRequest, setDrawerRequest] = useState<{ tab: 'git' | 'audit'; n: number } | null>(null);
  // The Needs-you panel: open or not, and the request a card's "Answer" asked to see.
  const [needsOpen, setNeedsOpen] = useState<boolean>(false);
  const [needsHighlight, setNeedsHighlight] = useState<{ key: string | null; ticketId: string | null; n: number } | null>(null);
  const needsOpenerRef = useRef<HTMLElement | null>(null);
  const needsPrevCount = useRef<number>(0);
  // Polls in a row that could not read the project; three of them make the header say so.
  const [failedPolls, setFailedPolls] = useState<number>(0);
  const [budget, setBudget] = useState<BudgetView | null>(null);
  // Seconds since the epoch, moved on every 30 s so elapsed times stay current.
  const [clockSecs, setClockSecs] = useState<number>(() => Math.floor(Date.now() / 1000));
  const [stopToken, setStopToken] = useState<number>(0);
  const [scrollRequest, setScrollRequest] = useState<{ testid: string; n: number } | null>(null);
  const [noteRequest, setNoteRequest] = useState<NoteDialogRequest | null>(null);
  const [activitySubject, setActivitySubject] = useState<{ subject: string; n: number } | null>(null);
  const [settingsDirty, setSettingsDirty] = useState<boolean>(false);
  // The last real view, so closing a file (or its tab strip's first tab) comes back to it.
  const lastViewRef = useRef<ViewTabId>('kanban');
  // The specification: the project's real file (`planning.spec_path`), shown by the Specification view with the plan rail.
  const specPath = (fullConfig?.planning.spec_path ?? 'docs/PRD.md').replace(/^\.\//, '');
  const [specMissing, setSpecMissing] = useState(false);
  const [specCreating, setSpecCreating] = useState(false);
  const [specRequest, setSpecRequest] = useState<{ mode: 'read' | 'live'; n: number } | null>(null);

  const missingProject = openError !== null && isMissingProjectError(openError);
  const missingFolder = openError ? (folderFromDagError(openError) ?? attemptedRoot) : null;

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
      setOpenError(null);
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      setOpenError(message);
      // A project that cannot be read is not shown from an older reading of it.
      setSnapshot(null);
      // A folder with no project still has a starter configuration the wizard can use.
      const folder = folderFromDagError(message);
      if (isMissingProjectError(message)) {
        // The app started in a folder that is not a project: carry on with the project that was
        // open last time, when its folder is still there.
        try {
          const last = await reopenLastProject();
          if (last) {
            setSnapshot(last);
            setOpenError(null);
            await hydrateWorkspaceExtras(last.workspace_root);
            return;
          }
        } catch {
          // Nothing to reopen: the empty-folder state below is right.
        }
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
    const previewMs = previewPollMs();
    if (!root || !(isDesktopRuntime() || previewMs !== null)) return;
    let cancelled = false;
    // A tick that is still waiting for the backend is not stacked on by the next one.
    let inFlight = false;
    const tick = () => {
      if (inFlight) return;
      inFlight = true;
      let failed = 0;
      const calls = [
        getWorkspaceActivity(root)
          .then((next) => {
            if (cancelled) return;
            setActivity(next);
            if (next.pending_requests === 0) {
              setRequestNotice((prev) => (prev && next.active_run_pid === null ? null : prev));
            }
          })
          .catch(() => {
            failed += 1;
          }),
        getRunState(root)
          .then((next) => !cancelled && setRunState(next))
          .catch(() => {
            failed += 1;
          }),
        loadDagWorkspace(undefined, root)
          .then((snap) => !cancelled && setSnapshot(snap))
          .catch(() => {
            failed += 1;
          }),
      ];
      void Promise.all(calls).finally(() => {
        inFlight = false;
        // A poll counts as failed when nothing could be read; one good read resets the count.
        if (!cancelled) setFailedPolls((n) => (failed >= calls.length ? n + 1 : 0));
      });
    };
    const timer = window.setInterval(tick, previewMs ?? (runActive ? 1500 : 4000));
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

  // Global keyboard shortcuts: Ctrl+P / Ctrl+K (palette) and Esc here; every other shortcut comes
  // from the command registry (see the effect after `commands` below).
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (shellShouldIgnore(e)) return;
      const mod = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();

      if (mod && (key === 'p' || key === 'k')) {
        e.preventDefault();
        setPaletteOpen((prev) => !prev);
      } else if (e.key === 'Escape') {
        if (paletteOpen) {
          setPaletteOpen(false);
        } else if (reviewMilestone !== null) {
          setReviewMilestone(null);
        } else if (wizardOpen) {
          setWizardOpen(false);
        } else if (settingsOpen) {
          leaveSettings(() => setSettingsOpen(false));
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
    leaveSettings,
  ]);

  const handleSelectTab = useCallback(
    (tab: ViewTabId) =>
      leaveSettings(() => {
        setHomeHubOpen(false);
        setSettingsOpen(false);
        setActiveTab(tab);
        if (!tab.startsWith('file:')) lastViewRef.current = tab;
      }),
    [leaveSettings],
  );

  /** Select a ticket: its Details panel opens, and the Ticket tab appears (it never steals focus). */
  const selectTicket = useCallback((id: string | null) => {
    setSelectedTicketId(id);
    if (id !== null) {
      setDetailsOpen(true);
      // The ticket's Details take the right-hand slot from the Needs-you panel.
      setNeedsOpen(false);
    }
  }, []);

  /** Open the Needs-you panel (optionally at one ticket's request); it remembers who opened it. */
  const openNeedsYou = useCallback(
    (ticketId: string | null = null) => {
      const active = document.activeElement;
      leaveSettings(() => {
        setSettingsOpen(false);
        setHomeHubOpen(false);
        if (active instanceof HTMLElement && active !== document.body) needsOpenerRef.current = active;
        setNeedsOpen(true);
        setNeedsHighlight((prev) => (ticketId ? { key: null, ticketId, n: (prev?.n ?? 0) + 1 } : prev));
      });
    },
    [leaveSettings],
  );

  const closeNeedsYou = useCallback(() => {
    setNeedsOpen(false);
    const opener = needsOpenerRef.current;
    needsOpenerRef.current = null;
    if (opener && document.contains(opener)) window.setTimeout(() => opener.focus(), 0);
  }, []);

  const handleToggleTheme = useCallback(() => {
    setThemeSetting(themeMode === 'dark' ? 'light' : 'dark');
  }, [themeMode]);

  const switchWorkspaceNow = useCallback(
    async (workspaceRoot: string) => {
      setAttemptedRoot(workspaceRoot);
      setOpeningRoot(workspaceRoot);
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
        setOpenError(null);
        actionErrors.clearAll();
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err);
        setOpenError(message);
        // The old project is not left on screen under the explanation.
        setSnapshot(null);
        setSelectedTicketId(null);
        // Leave the folder picker so the explanation is what the person sees.
        setHomeHubOpen(false);
        setSettingsOpen(false);
        if (isMissingProjectError(message)) {
          await hydrateWorkspaceExtras(workspaceRoot, false).catch(() => undefined);
        }
      } finally {
        setOpeningRoot(null);
      }
    },
    [hydrateWorkspaceExtras, actionErrors.clearAll],
  );
  /** Switching project drops the open files, so unsaved edits are asked about first. */
  /** Read the cards on Your projects (each project's status comes from its own plan). */
  const reloadYourProjects = useCallback(async () => {
    try {
      setYourProjects(await listYourProjects());
    } catch {
      setYourProjects([]);
    }
  }, []);
  useEffect(() => {
    if (homeHubOpen) void reloadYourProjects();
  }, [homeHubOpen, reloadYourProjects]);

  const handleForgetProject = useCallback(
    async (path: string) => {
      await forgetRecentProject(path);
      await reloadYourProjects();
    },
    [reloadYourProjects],
  );

  const handleSwitchWorkspace = useCallback(
    (workspaceRoot: string) =>
      new Promise<void>((resolve) => {
        const open = [...openFileTabs, specPath, SETTINGS_DIRTY_KEY];
        requestLeave(
          open,
          () => void switchWorkspaceNow(workspaceRoot).finally(resolve),
        );
        // A "Stay" answer ends the request without switching.
        if (open.some((p) => dirtyPathsRef.current.includes(p))) stayResolvers.current.push(resolve);
      }),
    [openFileTabs, specPath, requestLeave, switchWorkspaceNow],
  );

  /** A folder was chosen to open: a PRISM project opens as it is, anything else gets a decision. */
  const openChosenFolder = useCallback(
    async (path: string) => {
      let info;
      try {
        info = await inspectFolder(path);
      } catch (err) {
        setFolderOffer({ path, kind: 'problem', message: '', failure: errorWords(err, 'looking at that folder') });
        return;
      }
      if (info.format_problem) {
        setFolderOffer({ path, kind: 'problem', message: info.format_problem });
        return;
      }
      if (info.is_prism_project) {
        await handleSwitchWorkspace(path);
        if (info.prism_summary) {
          const { name, tickets_done, tickets_total } = info.prism_summary;
          setFolderToast(
            `Found an existing PRISM project: ${name}, ${tickets_done} of ${tickets_total} tickets done`,
          );
        }
        // What this computer lacks for the project: checked in the background, shown as a notice.
        void checkPrerequisites(null, path)
          .then((items) => {
            const missing = items.filter((i) => !i.present).map((i) => i.name);
            setMissingTools(missing.length > 0 ? missing.join(', ') : null);
          })
          .catch(() => undefined);
        return;
      }
      if (!info.exists) {
        setFolderOffer({ path, kind: 'problem', message: `${path} does not exist.` });
      } else if (!info.writable) {
        setFolderOffer({
          path,
          kind: 'problem',
          message: info.problem ?? `PRISM cannot write to ${path}.`,
        });
      } else if (info.is_git_repo || !info.empty) {
        setFolderOffer({
          path,
          kind: 'import',
          message: `${path} is not a PRISM project yet. Import it to plan and build on what is there; nothing is changed until you create the project.`,
        });
      } else {
        setFolderOffer({
          path,
          kind: 'new',
          message: `${path} is empty. Start a new project in it?`,
        });
      }
    },
    [handleSwitchWorkspace],
  );

  /** Open the folder dialog and act on the folder chosen. Without a dialog (browser preview), `fallback` runs. */
  const pickAndOpenFolder = useCallback(
    async (fallback?: () => void) => {
      if (!canPickFolder()) {
        fallback?.();
        return;
      }
      try {
        const path = await pickFolder({ title: 'Open a project folder' });
        if (path) await openChosenFolder(path);
      } catch (err) {
        setFolderOffer({ path: '', kind: 'problem', message: '', failure: errorWords(err, 'choosing a folder') });
      }
    },
    [openChosenFolder],
  );

  /** A project moved: pick where it is now, take the old entry off the list and open it from there. */
  const handleRelocateProject = useCallback(
    async (oldPath: string, name: string) => {
      const path = await pickFolder({ title: `Where is ${name} now?` });
      if (!path) return;
      await forgetRecentProject(oldPath);
      await openChosenFolder(path);
      await reloadYourProjects();
    },
    [openChosenFolder, reloadYourProjects],
  );

  /** Start (or resume) the run of one workspace and show "starting" at once. */
  const startRunAt = useCallback(async (root?: string): Promise<boolean> => {
    try {
      const result = await startExecutionRun(2, root);
      setRunState(result.state);
      if (result.already_running) {
        setRequestNotice(plainText(result.message));
      } else {
        setRequestNotice(null);
        // The backend now reports "starting"; show it without waiting for the next tick.
        const live = await getWorkspaceActivity(root).catch(() => null);
        if (live) setActivity(live);
      }
      const updatedSnap = await loadDagWorkspace(undefined, root);
      setSnapshot(updatedSnap);
      actionErrors.clear('run');
      return true;
    } catch (err) {
      actionErrors.report('run', err, 'starting the build');
      return false;
    }
  }, [actionErrors.clear, actionErrors.report]);

  const handleStartOrResumeRun = useCallback(
    () => startRunAt(snapshot?.workspace_root),
    [startRunAt, snapshot?.workspace_root],
  );

  const handleCreateProject = useCallback(
    async (request: CreateProjectRequest, options: { startBuilding: boolean }) => {
      const nextSnap = await createProjectWorkspace(request);
      setSnapshot(nextSnap);
      setAttemptedRoot(null);
      setOpenError(null);
      actionErrors.clearAll();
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
    [hydrateWorkspaceExtras, startRunAt, actionErrors.clearAll],
  );

  const openFileNow = useCallback(
    async (relativePath: string) => {
      // The specification is one editor, whoever opens it: the Specification view shows it.
      if (relativePath.replace(/^\.\//, '') === specPath) {
        setHomeHubOpen(false);
        setSettingsOpen(false);
        setActiveTab('prd');
        lastViewRef.current = 'prd';
        return;
      }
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
        if (!activeTab.startsWith('file:')) lastViewRef.current = activeTab;
        setActiveTab(`file:${relativePath}`);
        actionErrors.clear('file-open');
      } catch (err) {
        actionErrors.report('file-open', err, `opening ${relativePath}`);
      }
    },
    [snapshot?.workspace_root, activeTab, specPath, actionErrors.clear, actionErrors.report],
  );
  const handleOpenFileInEditor = useCallback(
    (relativePath: string) =>
      new Promise<void>((resolve) => {
        requestLeave([SETTINGS_DIRTY_KEY], () => void openFileNow(relativePath).finally(resolve));
        if (dirtyPathsRef.current.includes(SETTINGS_DIRTY_KEY)) stayResolvers.current.push(resolve);
      }),
    [requestLeave, openFileNow],
  );

  /** Plan › Read and Plan › Edit…: the Specification view, in Reading or in Live preview. */
  const openSpec = useCallback(
    (how: 'read' | 'edit') =>
      leaveSettings(() => {
        setHomeHubOpen(false);
        setSettingsOpen(false);
        setActiveTab('prd');
        lastViewRef.current = 'prd';
        setSpecRequest((prev) => ({ mode: how === 'read' ? 'read' : 'live', n: (prev?.n ?? 0) + 1 }));
        if (how === 'edit') setRibbonTab('format');
      }),
    [leaveSettings],
  );

  // The Specification view reads the file when it is first shown (or again while it is missing).
  const specLoaded = openFileContents[specPath] !== undefined;
  const specWorkspace = snapshot?.workspace_root;
  useEffect(() => {
    setSpecMissing(false);
  }, [specWorkspace, specPath]);
  useEffect(() => {
    if (activeTab !== 'prd' || !specWorkspace || specLoaded) return undefined;
    let stopped = false;
    const read = () =>
      readWorkspaceFile(specPath, specWorkspace).then(
        (file) => {
          if (stopped) return;
          setOpenFileContents((prev) => ({ ...prev, [specPath]: file }));
          setSpecMissing(false);
        },
        () => {
          if (!stopped) setSpecMissing(true);
        },
      );
    void read();
    return () => {
      stopped = true;
    };
  }, [activeTab, specWorkspace, specPath, specLoaded]);
  const handleCreateSpec = useCallback(async () => {
    if (!snapshot) return;
    setSpecCreating(true);
    try {
      const file = await writeWorkspaceFile(specPath, starterSpec(snapshot.dag), snapshot.workspace_root);
      setOpenFileContents((prev) => ({ ...prev, [specPath]: file }));
      setSpecMissing(false);
      setSpecRequest((prev) => ({ mode: 'live', n: (prev?.n ?? 0) + 1 }));
      actionErrors.clear('spec-create');
      void getGitStatusAndDiff(snapshot.workspace_root).then(setGitReport, () => undefined);
    } catch (err) {
      actionErrors.report('spec-create', err, 'writing the specification');
    } finally {
      setSpecCreating(false);
    }
  }, [snapshot, specPath, actionErrors.clear, actionErrors.report]);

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
        actionErrors.clear('file-save');
        return true;
      } catch (err) {
        actionErrors.report('file-save', err, `saving ${relativePath}`);
        return false;
      }
    },
    [snapshot?.workspace_root, actionErrors.clear, actionErrors.report],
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

  const closeFileTabNow = useCallback((relativePath: string) => {
    setOpenFileTabs((prev) => prev.filter((p) => p !== relativePath));
    setCodeFiles((prev) => prev.filter((p) => p !== relativePath));
    setActiveTab((prev) => (prev === `file:${relativePath}` ? lastViewRef.current : prev));
  }, []);
  /** Closing a tab with unsaved edits asks first. */
  const handleCloseFileTab = useCallback(
    (relativePath: string) => requestLeave([relativePath], () => closeFileTabNow(relativePath)),
    [requestLeave, closeFileTabNow],
  );
  // Leaving the window with unsaved edits asks too.
  useEffect(() => {
    if (dirtyPaths.length === 0) return undefined;
    const onBeforeUnload = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue = '';
    };
    window.addEventListener('beforeunload', onBeforeUnload);
    return () => window.removeEventListener('beforeunload', onBeforeUnload);
  }, [dirtyPaths.length]);
  const stayOnUnsaved = useCallback(() => {
    setLeaveRequest(null);
    stayResolvers.current.splice(0).forEach((resolve) => resolve());
  }, []);
  const leaveWithoutSaving = useCallback(() => {
    const request = leaveRequest;
    setLeaveRequest(null);
    stayResolvers.current = [];
    request?.proceed();
  }, [leaveRequest]);
  const saveThenLeave = useCallback(async () => {
    const request = leaveRequest;
    if (!request) return;
    for (const path of request.paths) {
      const saved = path === SETTINGS_DIRTY_KEY ? await saveSettingsPage() : await saveFileEditor(path);
      if (!saved) return; // a conflict or a failed write: stay, the editor explains
    }
    setLeaveRequest(null);
    stayResolvers.current = [];
    request.proceed();
  }, [leaveRequest]);
  const handleReadDisk = useCallback(
    (relativePath: string) =>
      readWorkspaceFile(relativePath, snapshot?.workspace_root).catch(() => null),
    [snapshot?.workspace_root],
  );

  const handleReadImage = useCallback(
    (relativePath: string) => readWorkspaceImage(relativePath, snapshot?.workspace_root),
    [snapshot?.workspace_root],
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
      setRequestNotice(result.applied ? null : plainText(result.message));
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
      setRequestNotice(plainText(result.message));
      actionErrors.clear('run');
      const root = snapshot?.workspace_root;
      const [snap, status] = await Promise.all([
        loadDagWorkspace(undefined, root).catch(() => null),
        getRunControlStatus(root).catch(() => null),
      ]);
      if (snap) setSnapshot(snap);
      if (status) setControlStatus(status);
    } catch (err) {
      actionErrors.report('run', err, 'stopping the build');
    }
  }, [snapshot?.workspace_root, actionErrors.clear, actionErrors.report]);

  // The run's phase and who is working, for runs started here and from the `prism` command.
  useEffect(() => {
    const root = snapshot?.workspace_root;
    if (!root) return;
    let cancelled = false;
    void getRunControlStatus(root)
      .then((next) => !cancelled && setControlStatus(next))
      .catch(() => undefined);
    void getBudget(root)
      .then((next) => !cancelled && setBudget(next))
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [snapshot?.workspace_root, runState, activity]);

  // Usage and cost reads the budget afresh when it opens, so a cap saved a moment ago shows at once.
  useEffect(() => {
    const root = snapshot?.workspace_root;
    if (!usageOpen || !root) return;
    let cancelled = false;
    void getBudget(root)
      .then((next) => !cancelled && setBudget(next))
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [usageOpen, snapshot?.workspace_root]);

  useEffect(() => {
    const timer = window.setInterval(() => setClockSecs(Math.floor(Date.now() / 1000)), 30_000);
    return () => window.clearInterval(timer);
  }, []);

  const handlePauseRun = useCallback(async (): Promise<boolean> => {
    try {
      await afterControl(await pauseExecutionRun(snapshot?.workspace_root));
      actionErrors.clear('run');
      return true;
    } catch (err) {
      actionErrors.report('run', err, 'pausing the build');
      return false;
    }
  }, [snapshot?.workspace_root, afterControl, actionErrors.clear, actionErrors.report]);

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
      importPaths?: string[],
      importScope?: string,
    ): Promise<PlanningChatResponse | null> => {
      const res = await dispatchPlanningChat(
        prompt,
        ticketIds,
        contextKind,
        snapshot?.workspace_root,
        importDir,
        importPaths,
        importScope,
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

  const handleSaveFullConfig = useCallback(
    async (nextConfig: PrismConfig) => {
      const updated = await saveFullConfig(nextConfig, snapshot?.workspace_root);
      invalidateModelCatalog();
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
      // A failure is thrown to whoever asked, who shows it next to their own button.
      const catalog = await listAvailableModels(
        true,
        snapshot?.workspace_root,
        harnessOverride,
      );
      setModelCatalog(catalog);
      invalidateModelCatalog();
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
      actionErrors.clear('models');
      return catalog;
    },
    [snapshot?.workspace_root, actionErrors.clear],
  );

  const handleCheckModelEndpoint = useCallback(
    async (model: string) => checkModelEndpoint(model, snapshot?.workspace_root),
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

  // What the selected ticket is doing, in the words its board card uses.
  const selectedNow = useMemo(
    () =>
      selectedTicket && snapshot
        ? cardView({
            ticket: selectedTicket,
            tickets: snapshot.dag.tickets,
            runState,
            working: controlStatus?.working ?? [],
            phase: controlStatus?.phase ?? null,
            ready: snapshot.ready_ticket_ids.includes(selectedTicket.id),
            nowSecs: clockSecs,
          })
        : null,
    [selectedTicket, snapshot, runState, controlStatus, clockSecs],
  );

  // The AI tool the status bar names: whether it was found and which version (read from the
  // backend's cached detection, never by starting a model).
  const statusHarness =
    (missingProject ? fullConfig?.harness.active : snapshot?.config.active_harness) ??
    fullConfig?.harness.active ??
    STARTER_HARNESS;
  const [statusTool, setStatusTool] = useState<HarnessInfo | null>(null);
  const statusRoot = snapshot?.workspace_root;
  useEffect(() => {
    let live = true;
    detectHarnesses(false, statusRoot)
      .then((tools) => {
        if (!live) return;
        const wanted = harnessWords(statusHarness);
        setStatusTool(
          tools.find((t) => t.name === statusHarness || t.display_name === wanted || harnessWords(t.name) === wanted) ?? null,
        );
      })
      .catch(() => live && setStatusTool(null));
    return () => {
      live = false;
    };
  }, [statusHarness, statusRoot]);

  const usageSummary = useMemo(() => {
    const total = sumUsage(activity?.usage_by_model);
    const tokensUsed = totalTokens(total);
    if (tokensUsed === 0) return 'No usage yet';
    return costEnabled
      ? `${formatCost(costUsd(total))} · ${formatTokens(tokensUsed)} tokens`
      : `${formatTokens(tokensUsed)} tokens`;
  }, [activity, costEnabled]);

  // ---- The command registry: one list for the ribbon, the palette and the shortcuts ----
  const projectName = missingProject
    ? 'No project open'
    : (snapshot?.dag.project_name ?? (openError ? 'No project open' : 'PRISM'));
  const activeFilePath = activeTab.startsWith('file:') ? activeTab.slice('file:'.length) : null;
  // The Format tab shows while a document can be edited: its tab is showing, and it is in Source or Live preview.
  // The document the File and Format tabs act on: a file tab, or the specification while its view shows.
  const docPath = activeFilePath ?? (activeTab === 'prd' && specLoaded ? specPath : null);
  const formatAvailable = !settingsOpen && !homeHubOpen && activeDoc !== null && activeDoc.path === docPath && activeDoc.mode !== 'read';
  const effectiveRibbonTab: RibbonTabId = settingsOpen
    ? 'settings'
    : ribbonTab === 'ticket' && !selectedTicket
      ? 'home'
      : ribbonTab === 'file' && !docPath
        ? 'home'
        : ribbonTab === 'format' && !formatAvailable
          ? docPath
            ? 'file'
            : 'home'
          : ribbonTab;
  // Opening a document in Source or Live preview selects the Format tab (design spec M, batch M6/M7).
  const autoFormatFor = useRef<string | null>(null);
  useEffect(() => {
    if (!activeDoc || activeDoc.path !== docPath || settingsOpen || homeHubOpen) {
      autoFormatFor.current = null;
      return;
    }
    if (autoFormatFor.current === activeDoc.path) return;
    autoFormatFor.current = activeDoc.path;
    if (activeDoc.mode !== 'read') setRibbonTab('format');
  }, [activeDoc, docPath, settingsOpen, homeHubOpen]);
  const recentProjects = useMemo(
    () => [...allWorkspaces].sort((a, b) => b.last_modified_epoch_secs - a.last_modified_epoch_secs),
    [allWorkspaces],
  );
  const ticketRun = selectedTicket ? (runState?.tickets[selectedTicket.id] ?? null) : null;
  const worktreePath = ticketRun?.worktree_path
    ? ticketRun.worktree_path.startsWith('/')
      ? ticketRun.worktree_path
      : `${snapshot?.workspace_root ?? ''}/${ticketRun.worktree_path}`
    : null;
  const queuedNotes = (snapshot?.feedback_queue ?? []).filter((item) => item.status === 'queued').length;
  const replacedCount = (snapshot?.dag.tickets ?? []).filter((t) => t.status === 'superseded').length;

  const scrollToTestId = useCallback((testid: string) => {
    setScrollRequest((prev) => ({ testid, n: (prev?.n ?? 0) + 1 }));
  }, []);
  useEffect(() => {
    if (!scrollRequest) return undefined;
    // The target may be on a page that only just opened: look again once it has rendered.
    const timer = window.setTimeout(() => {
      document
        .querySelector<HTMLElement>(`[data-testid="${scrollRequest.testid}"]`)
        ?.scrollIntoView?.({ block: 'start', behavior: 'smooth' });
    }, 80);
    return () => window.clearTimeout(timer);
  }, [scrollRequest]);

  useEffect(() => {
    const onState = (e: Event) => {
      const dirty = Boolean((e as CustomEvent<{ dirty: boolean }>).detail?.dirty);
      setSettingsDirty(dirty);
      handleDirtyChange(SETTINGS_DIRTY_KEY, dirty);
    };
    window.addEventListener(SETTINGS_STATE_EVENT, onState);
    return () => window.removeEventListener(SETTINGS_STATE_EVENT, onState);
  }, [handleDirtyChange]);

  const openProjects = useCallback(
    () =>
      leaveSettings(() => {
        setSettingsOpen(false);
        setHomeHubOpen((prev) => !prev);
      }),
    [leaveSettings],
  );
  const openWizard = useCallback(
    (importMode: boolean) =>
      leaveSettings(() => {
        setSettingsOpen(false);
        setWizardImport(importMode);
        setWizardSource(undefined);
        setWizardOpen(true);
      }),
    [leaveSettings],
  );
  const openGithubWizard = useCallback(
    () =>
      leaveSettings(() => {
        setSettingsOpen(false);
        setWizardImport(false);
        setWizardSource('github');
        setWizardRoot(null);
        setWizardOpen(true);
      }),
    [leaveSettings],
  );
  const openAddFeatures = useCallback(
    () =>
      leaveSettings(() => {
        setHomeHubOpen(false);
        setSettingsOpen(false);
        setAddOpen(true);
      }),
    [leaveSettings],
  );
  const openAddFeaturesFor = useCallback(
    async (root: string) => {
      if (root !== snapshot?.workspace_root) await handleSwitchWorkspace(root);
      openAddFeatures();
    },
    [snapshot?.workspace_root, handleSwitchWorkspace, openAddFeatures],
  );
  const handleAdded = useCallback(
    async (info: AddedInfo) => {
      const root = snapshot?.workspace_root ?? '';
      setAddOpen(false);
      setHomeHubOpen(false);
      setSettingsOpen(false);
      setActiveTab('kanban');
      setAddNotice(plainText(info.toast));
      if (info.mode === 'queued') setQueuedWork({ root, tickets: info.tickets });
      else if (!info.runStarted) {
        setAddedWork({ root, version: info.version, tickets: info.tickets, earlier: info.earlier });
      } else {
        setAddedWork(null);
      }
      await refreshWorkspace();
      void getBudget(root)
        .then(setBudget)
        .catch(() => undefined);
    },
    [snapshot?.workspace_root, refreshWorkspace],
  );
  // Work waiting for the build's next safe point is no longer waiting once its tickets are in the plan.
  useEffect(() => {
    if (!queuedWork) return;
    const ids = new Set((snapshot?.dag.tickets ?? []).map((t) => t.id));
    if (queuedWork.root !== snapshot?.workspace_root || queuedWork.tickets.every((id) => ids.has(id))) {
      setQueuedWork(null);
    }
  }, [queuedWork, snapshot]);
  const openSettings = useCallback((section?: SettingsSection) => {
    setHomeHubOpen(false);
    setSettingsOpen(true);
    if (section) requestSettingsSection(section);
  }, []);
  // A link elsewhere in the app ("Change it in Settings") asks for Settings at a section.
  useEffect(() => {
    const onOpen = (e: Event) => openSettings((e as CustomEvent<SettingsSection>).detail);
    window.addEventListener(OPEN_SETTINGS_EVENT, onOpen);
    return () => window.removeEventListener(OPEN_SETTINGS_EVENT, onOpen);
  }, [openSettings]);
  const reportError = useCallback(
    (err: unknown) => actionErrors.report('ticket', err, 'doing that for the ticket'),
    [actionErrors.report],
  );

  const scopes = useScopes(
    snapshot?.workspace_root ?? null,
    snapshot
      ? `${snapshot.dag.tickets.length}/${snapshot.dag.tickets.filter((t) => t.status === 'verified').length}/${snapshot.dag.tickets.filter((t) => t.status === 'in_progress' || t.status === 'in_qa').length}`
      : '',
  );
  const scopeRoot = snapshot?.workspace_root;
  useEffect(() => {
    setTooLarge(false);
    if (!scopeRoot) return undefined;
    let live = true;
    void repoScopeNeed(scopeRoot)
      .then((need) => live && setTooLarge(need.needs_scope))
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [scopeRoot]);
  const openAddFeaturesInScope = useCallback(
    (id: string) => {
      setAddScopeRequest({ id, n: Date.now() });
      openAddFeatures();
    },
    [openAddFeatures],
  );

  const actions: CommandActions = {
    newScope: () => setScopePicker({ mode: 'new' }),
    editScope: (id) => setScopePicker({ mode: 'edit', id }),
    showScope: (id) => scopes.setShown(id),
    toggleScope: (id, on) => void scopes.toggle(id, on),
    addFeaturesInScope: openAddFeaturesInScope,
    selectView: handleSelectTab,
    openProjects,
    pickFolder: () => void pickAndOpenFolder(openProjects),
    openWizard,
    openGithub: openGithubWizard,
    addFeatures: openAddFeatures,
    openSettings,
    openFile: (path) => void handleOpenFileInEditor(path),
    openSpec,
    closeFile: handleCloseFileTab,
    saveFile: () => window.dispatchEvent(new CustomEvent(FILE_SAVE_EVENT)),
    doc: (op) => void runDocOp(op),
    switchProject: (root) => void handleSwitchWorkspace(root),
    reloadPlan: () => void refreshWorkspace(),
    refreshModels: () => {
      void handleRefreshModels().catch((err) => actionErrors.report('models', err, 'refreshing the model list'));
    },
    launchApp: (mode) => {
      void (async () => {
        await handleChangeLaunchMode(mode).catch(() => undefined);
        await handleLaunchApp(mode);
      })();
    },
    toggleSidePanel: () => setSidePanelOpen((prev) => !prev),
    toggleDetails: () => setDetailsOpen((prev) => !prev),
    showDetails: (section) => {
      setDetailsOpen(true);
      if (section) scrollToTestId(section);
    },
    toggleDrawer: () => setDrawerOpen((prev) => !prev),
    openDrawer: (tab) => {
      setDrawerOpen(true);
      setDrawerRequest((prev) => ({ tab, n: (prev?.n ?? 0) + 1 }));
    },
    toggleReplaced: () => setShowReplaced((prev) => !prev),
    toggleTheme: handleToggleTheme,
    toggleRibbon: () => setRibbonCollapsed((prev) => !prev),
    openPalette: () => setPaletteOpen(true),
    showNeedsYou: () => openNeedsYou(),
    openUsage: () => setUsageOpen(true),
    addNote: (ticketId) => setNoteRequest({ kind: 'planner-note', ticketId }),
    sendNotes: () => {
      void handleDispatchPlanningChat(
        'Process all queued Kanban planning feedback items',
        [],
        'kanban_feedback',
      ).catch(reportError);
    },
    watchReview: setReviewMilestone,
    approve: () => {
      if (selectedTicket) void handleDecideGate(selectedTicket.id, true, '').catch(reportError);
    },
    sendBack: () => {
      if (selectedTicket) setNoteRequest({ kind: 'send-back', ticketId: selectedTicket.id });
    },
    unblock: () => {
      if (selectedTicket) {
        void handleResolveEscalation(selectedTicket.id, 'Unblocked and retried by a person.').catch(reportError);
      }
    },
    doItMyself: () => {
      if (selectedTicket) void handleAssignTicket(selectedTicket.id, null).catch(reportError);
    },
    copyWorktree: () => {
      if (worktreePath) void navigator.clipboard?.writeText(worktreePath).catch(() => undefined);
    },
    clearSelection: () => setSelectedTicketId(null),
    postNote: () => {
      handleSelectTab('board');
      window.setTimeout(
        () => document.querySelector<HTMLElement>('[data-testid="board-comment-input"]')?.focus(),
        120,
      );
    },
    settingsCommand: (kind) => window.dispatchEvent(new CustomEvent(SETTINGS_COMMAND_EVENT, { detail: kind })),
    startRun: () => void handleStartOrResumeRun(),
    pauseRun: () => void handlePauseRun(),
    stopRun: () =>
      leaveSettings(() => {
        setSettingsOpen(false);
        setHomeHubOpen(false);
        window.setTimeout(() => setStopToken((n) => n + 1), 50);
      }),
  };

  // What waits for a person, worked out here (always mounted) so the header, the bell, the
  // window title and the details list can never disagree, whatever view is open.
  const attention = useMemo(
    () =>
      computeAttention(snapshot?.dag.tickets ?? [], snapshot?.dag.milestones ?? [], runState),
    [snapshot, runState],
  );
  const spendCapReached = isSpendCapReached(runState, runActive, costEnabled);
  const pendingBudgetRequests = useMemo(
    () => (costEnabled ? (budget?.requests ?? []) : []),
    [costEnabled, budget],
  );
  const needsCount = useMemo(
    () =>
      countRequests(
        [
          ...attention.needsYou.map((i) => i.subject),
          ...attention.waiting.map((t) => t.id),
          ...(spendCapReached ? ['spend-cap'] : []),
          ...pendingBudgetRequests.map((r) => `budget:${r.id}`),
          ...Object.keys(runState?.pack_alerts ?? {}).map((p) => `pack:${p}`),
        ],
        controlStatus,
      ),
    [attention, spendCapReached, pendingBudgetRequests, controlStatus, runState],
  );

  // The Needs-you panel lists the same requests the header counts.
  const needsRequests = useMemo(
    () =>
      buildNeedsRequests({
        attention,
        runState,
        status: controlStatus,
        spendCapReached,
        spentText: budget
          ? `Spent $${budget.spent_usd.toFixed(2)}${budget.cap_usd !== null ? ` of $${budget.cap_usd}` : ''}. Nothing new starts until the cap is raised.`
          : 'Nothing new starts until the cap is raised.',
        budgetRequests: pendingBudgetRequests,
        tickets: snapshot?.dag.tickets ?? [],
      }),
    [attention, runState, controlStatus, spendCapReached, budget, pendingBudgetRequests, snapshot],
  );

  // When the last request is answered the panel closes and the header goes back to the build.
  useEffect(() => {
    if (needsPrevCount.current > 0 && needsCount === 0) closeNeedsYou();
    needsPrevCount.current = needsCount;
  }, [needsCount, closeNeedsYou]);

  // Added work that nobody has started yet: its tickets are all still waiting. The in-session marker
  // is used when there is one; after a restart the plan says it: the newest milestone's tickets are
  // all queued while every ticket outside it is done.
  const newWorkForHeader = useMemo(() => {
    const live = snapshot?.dag.tickets ?? [];
    if (addedWork && addedWork.root === snapshot?.workspace_root) {
      const mine = live.filter((t) => addedWork.tickets.includes(t.id));
      if (mine.length === 0 || mine.some((t) => t.status !== 'queued')) return null;
      return { count: mine.length, version: addedWork.version, earlier: addedWork.earlier };
    }
    const milestones = snapshot?.dag.milestones ?? [];
    const newest = milestones[milestones.length - 1];
    if (!newest || milestones.length < 2) return null;
    const mine = live.filter((t) => newest.required_tickets.includes(t.id));
    const others = live.filter((t) => !newest.required_tickets.includes(t.id) && t.status !== 'superseded');
    if (mine.length === 0 || mine.some((t) => t.status !== 'queued')) return null;
    if (others.length === 0 || others.some((t) => t.status !== 'verified')) return null;
    return { count: mine.length, version: newest.version, earlier: others.length };
  }, [addedWork, snapshot]);

  const headline = useMemo(() => {
    const tickets = snapshot?.dag.tickets ?? [];
    const first = attention.needsYou[0];
    const firstWaiting = attention.waiting[0];
    const firstRequest = first
      ? `${first.label.split(' — ')[0]} ${first.reason}`
      : firstWaiting
        ? `${firstWaiting.id} is waiting for you: ${firstWaiting.title}`
        : spendCapReached
          ? `The spending cap was reached${budget ? `: $${budget.spent_usd.toFixed(2)} spent` : ''}.`
          : pendingBudgetRequests[0]
            ? `An agent asks for a higher spending cap: ${pendingBudgetRequests[0].reason}`
            : null;
    const waits = activeUsageWaits(runState);
    const earliest = waits
      .map((w) => w.resume_at_epoch_secs ?? null)
      .filter((t): t is number => t !== null)
      .sort((a, b) => a - b)[0];
    const harness = waits[0]?.pair.harness;
    const parked: ParkedStep[] = tickets
      .filter((t) => t.status === 'in_progress' || t.status === 'in_qa')
      .map((t) => ({ ticket_id: t.id, state_id: t.implementation_state }));
    return runHeadline({
      status: controlStatus,
      requests: needsCount,
      firstRequest,
      usageWaiting:
        waits.length > 0
          ? {
              who: harness === 'claude' || !harness ? 'Claude Code' : harness,
              resumeText: formatResumeTime(earliest),
            }
          : null,
      starting: runStarting,
      failedPolls,
      done: tickets.filter((t) => t.status === 'verified').length,
      total: tickets.filter((t) => t.status !== 'superseded').length,
      nowSecs: clockSecs,
      parked,
      checkedVersion: snapshot?.active_stable_tag
        ? snapshot.active_stable_tag.replace(/^prism-stable-/, '')
        : null,
      newWork: newWorkForHeader,
      lastKnown:
        controlStatus && controlStatus.working.length > 0
          ? controlStatus.working
              .map((w) => `${w.ticket_id} ${stepWords(w.state_id)}`)
              .join(' · ')
          : null,
    });
  }, [
    snapshot,
    attention,
    runState,
    controlStatus,
    needsCount,
    runStarting,
    failedPolls,
    clockSecs,
    spendCapReached,
    pendingBudgetRequests,
    budget,
    newWorkForHeader,
  ]);

  // Attention outside the window: the taskbar flashes and a notification appears when the build
  // needs the person or finishes while PRISM is not focused (the rules live in AttentionGate).
  const alertGate = useRef(new AttentionGate());
  const alertsEnabled = useRef(true);
  useEffect(() => {
    void getWindowPrefs()
      .then((prefs) => {
        alertsEnabled.current = prefs.attention_alerts !== false;
      })
      .catch(() => undefined);
    const onPrefs = (e: Event) => {
      alertsEnabled.current = (e as CustomEvent<{ attention_alerts?: boolean }>).detail?.attention_alerts !== false;
    };
    window.addEventListener(WINDOW_PREFS_EVENT, onPrefs);
    return () => window.removeEventListener(WINDOW_PREFS_EVENT, onPrefs);
  }, []);
  useEffect(() => {
    if (!snapshot) return;
    const preview = (window as unknown as { __PRISM_PREVIEW_FOCUSED?: boolean }).__PRISM_PREVIEW_FOCUSED;
    const alert = alertGate.current.observe(
      {
        state: headline.state,
        requests: needsCount,
        focused: preview ?? document.hasFocus(),
        enabled: alertsEnabled.current,
        now: Date.now(),
      },
      plainText(needsRequests[0]?.question) || null,
    );
    if (alert) void attentionAlert(alert.title, alert.body, true).catch(() => undefined);
  }, [snapshot, headline.state, needsCount, needsRequests]);

  // The window title carries the number of requests, so it shows in the taskbar.
  const windowTitle = `${needsCount > 0 ? `(${needsCount}) Needs you — ` : ''}${
    snapshot?.dag.project_name ? `${snapshot.dag.project_name} — ` : ''
  }PRISM`;
  useEffect(() => {
    document.title = windowTitle;
  }, [windowTitle]);

  const headerCost: RunHeaderCost | null = snapshot
    ? {
        spentUsd: budget?.spent_usd ?? costUsd(sumUsage(activity?.usage_by_model)),
        capUsd: budget?.cap_usd ?? null,
        enabled: costEnabled,
        tokensText: usageSummary,
      }
    : null;

  /** The header's one primary button: what it does depends on the state it shows. */
  const handleHeaderPrimary = async (id: PrimaryId): Promise<void | boolean> => {
    if (id === 'pause') return handlePauseRun();
    if (id === 'start' || id === 'resume') return handleStartOrResumeRun();
    if (id === 'retry') {
      setFailedPolls(0);
      await refreshWorkspace();
      return;
    }
    if (id === 'review') {
      openNeedsYou();
      return;
    }
    if (id === 'open-app') {
      void handleLaunchApp(snapshot?.active_stable_tag ? 'stable' : 'experimental');
    }
    if (id === 'add-features') openAddFeatures();
  };

  const commandContext: CommandContext = {
    hasProject: snapshot !== null,
    activeView: activeTab,
    settingsOpen,
    projectsOpen: homeHubOpen,
    sidePanelOpen,
    detailsOpen,
    drawerOpen,
    showReplaced,
    replacedCount,
    ribbonCollapsed,
    themeSetting,
    themeResolved: themeMode,
    selectedTicket,
    ticketRun,
    worktreePath,
    canAssign: isDesktopRuntime() || previewCanAssign(),
    needsCount,
    queuedNotes,
    milestones: snapshot?.dag.milestones ?? [],
    recentProjects,
    activeRoot: snapshot?.workspace_root ?? null,
    launchTag: snapshot?.active_stable_tag ?? null,
    launching: launchingApp,
    settingsDirty,
    activeFile: docPath,
    runPhase: controlStatus?.phase ?? null,
    doc: !settingsOpen && !homeHubOpen && activeDoc !== null && activeDoc.path === docPath ? activeDoc : null,
    addFeaturesBlocked:
      addPlanning && addPlanning.root !== snapshot?.workspace_root
        ? 'PRISM is already planning an addition to another project. Open it first.'
        : null,
    scopes: scopes.scopes.map((x) => ({ id: x.id, name: x.display_name, enabled: x.enabled !== false })),
    shownScope: scopes.shown,
    a: actions,
  };
  const commands = buildCommands(commandContext);

  const commandsRef = useRef(commands);
  commandsRef.current = commands;
  useEffect(() => {
    // Shortcuts come from the registry. Ctrl+K / Ctrl+P and Esc are handled above; Ctrl+S belongs
    // to the editor itself.
    const skip = new Set(['open-palette', 'clear-selection', 'file-save']);
    // Format and File commands have their shortcuts inside the editor (it takes the key first); their labels only show the keys.
    const onKeyDown = (e: KeyboardEvent) => {
      if (shellShouldIgnore(e)) return;
      // The Project panel is always on Ctrl+Alt+B (Ctrl+B is Bold inside a document).
      if ((e.ctrlKey || e.metaKey) && e.altKey && !e.shiftKey && e.code === 'KeyB') {
        const panel = commandsRef.current.find((c) => c.id === 'toggle-sidebar');
        if (panel?.enabled) {
          e.preventDefault();
          panel.run();
        }
        return;
      }
      for (const c of commandsRef.current) {
        if (!c.shortcut || skip.has(c.id) || !c.enabled) continue;
        if (c.category === 'Format' || c.id.startsWith('doc-')) continue;
        if (matchesShortcut(e, c.shortcut)) {
          e.preventDefault();
          c.run();
          return;
        }
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  /** A ribbon tab was chosen: Settings swaps the main area, any other returns to the last view. */
  const handleRibbonTab = useCallback(
    (tab: RibbonTabId) => {
      if (tab === 'settings') {
        setHomeHubOpen(false);
        setSettingsOpen(true);
        return;
      }
      if (settingsOpen) {
        leaveSettings(() => {
          setSettingsOpen(false);
          setRibbonTab(tab);
        });
        return;
      }
      if (tab !== ribbonTab) setHomeHubOpen(false);
      setRibbonTab(tab);
    },
    [settingsOpen, ribbonTab, leaveSettings],
  );

  const openProjectFile = useCallback((path: string) => void handleOpenFileInEditor(path), [handleOpenFileInEditor]);

  return (
    <ThemeProvider theme={muiTheme}>
      <OpenFileContext.Provider value={openProjectFile}>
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
        <Ribbon
          commands={commands}
          tab={effectiveRibbonTab}
          ticketId={selectedTicket?.id ?? null}
          hasFile={docPath !== null}
          hasFormat={formatAvailable}
          editorFocused={formatAvailable && activeDoc.focused}
          collapsed={ribbonCollapsed}
          projectName={projectName}
          recentProjects={recentProjects}
          activeRoot={snapshot?.workspace_root ?? null}
          onSelectTab={handleRibbonTab}
          onSwitchProject={(root) => void handleSwitchWorkspace(root)}
          onOpenProjects={openProjects}
          onNewProject={() => openWizard(false)}
          scopeSwitcher={
            snapshot && scopes.scopes.length > 0
              ? { label: `Scope: ${scopes.shownScope ? scopes.shownScope.display_name : 'All scopes'}` }
              : null
          }
          onOpenScopes={setScopeMenuAnchor}
        />

        {/* Middle Body: Side Panel (232-252px) + Main Content (+ Optional Drawer) + On-Demand Details */}
        <Box
          sx={{
            flex: 1,
            minHeight: 0,
            display: 'flex',
            overflow: 'hidden',
          }}
        >
          {sidePanelOpen && snapshot && (
            <SidePanel
              tokens={tokens}
              dag={snapshot.dag}
              openWorkspaces={openWorkspaces}
              activeWorkspaceRoot={snapshot.workspace_root}
              workspaceFiles={workspaceFiles}
              selectedTicketId={selectedTicketId}
              onSelectTicket={(id) =>
                leaveSettings(() => {
                  setHomeHubOpen(false);
                  setSettingsOpen(false);
                  selectTicket(id);
                })
              }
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
            {!settingsOpen && !homeHubOpen && (
              <FileTabStrip
                activeTab={activeTab}
                viewLabel={VIEW_LABEL[lastViewRef.current] ?? 'Board'}
                viewTab={lastViewRef.current}
                openFileTabs={openFileTabs}
                onSelectTab={handleSelectTab}
                onCloseFileTab={handleCloseFileTab}
              />
            )}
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
                <RunHeader
                  headline={headline}
                  cost={headerCost}
                  working={controlStatus?.working ?? []}
                  onPrimary={handleHeaderPrimary}
                  onSecondary={(id) => {
                    if (id === 'pause') void handlePauseRun();
                    else if (id === 'open-app')
                      void handleLaunchApp(snapshot?.active_stable_tag ? 'stable' : 'experimental');
                    else actions.openSettings('ai');
                  }}
                  onMenu={(id) => {
                    if (id === 'usage') setUsageOpen(true);
                    else if (id === 'cap') actions.openSettings('spending');
                    else if (id === 'add-features') openAddFeatures();
                    else void handlePauseRun();
                  }}
                  onStop={handleStopRun}
                  stopRequestToken={stopToken}
                />
              )}

              {Object.keys(actionErrors.errors).some((k) => k !== 'spec-create') && (
                <Box data-testid="action-errors" sx={{ display: 'flex', flexDirection: 'column', gap: 1, px: 2, pt: 1 }}>
                  {Object.entries(actionErrors.errors).filter(([scope]) => scope !== 'spec-create').map(([scope, words]) => (
                    <InlineError
                      key={scope}
                      testId={`action-error-${scope}`}
                      words={words}
                      onDismiss={() => actionErrors.clear(scope)}
                    />
                  ))}
                </Box>
              )}

              {openingRoot !== null ? (
                <LoadingState testId="project-opening" text={`Opening ${openingRoot}…`} />
              ) : settingsOpen && fullConfig ? (
                <SettingsView
                  tokens={tokens}
                  themeSetting={themeSetting}
                  workspaceRoot={snapshot?.workspace_root ?? ''}
                  config={fullConfig}
                  modelCatalog={modelCatalog}
                  agentSpecs={agentSpecs}
                  onSaveFullConfig={handleSaveFullConfig}
                  onGenerateStandupReview={handleGenerateStandupReview}
                  milestones={snapshot?.dag.milestones ?? []}
                  onRefreshModels={handleRefreshModels}
                  onCheckModelEndpoint={handleCheckModelEndpoint}
                  onSetTheme={setThemeSetting}
                  onClose={() => leaveSettings(() => setSettingsOpen(false))}
                />
              ) : homeHubOpen ? (
                <HomeHubView
                  tokens={tokens}
                  projects={yourProjects}
                  liveStatus={
                    snapshot ? { root: snapshot.workspace_root, word: headline.word, tone: headline.tone } : null
                  }
                  onOpenWizard={() => {
                    setWizardImport(false);
                    setWizardOpen(true);
                  }}
                  onOpenImport={() => {
                    setWizardImport(true);
                    setWizardOpen(true);
                  }}
                  onOpenGithub={openGithubWizard}
                  onOpenWorkspace={(root) => void handleSwitchWorkspace(root)}
                  onAddFeatures={(root) => void openAddFeaturesFor(root)}
                  addFeaturesBlocked={
                    addPlanning && addPlanning.root !== snapshot?.workspace_root
                      ? 'PRISM is already planning an addition to another project.'
                      : null
                  }
                  onPickFolder={canPickFolder() ? () => pickAndOpenFolder() : undefined}
                  onForget={handleForgetProject}
                  onRelocate={canPickFolder() ? handleRelocateProject : undefined}
                  onShowInFolder={revealProjectFolder}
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
              ) : openError !== null ? (
                <WorkspaceErrorNotice
                  tokens={tokens}
                  message={openError}
                  onOpenFolder={() => setHomeHubOpen(true)}
                  onTryAgain={() => void refreshWorkspace()}
                />
              ) : !snapshot ? (
                <LoadingState testId="app-loading" text="Loading your project…" />
              ) : (
                <>
                  {snapshot && activeTab === 'kanban' && (
                    <KanbanBoard
                      tickets={snapshot.dag.tickets}
                      milestones={snapshot?.dag.milestones ?? []}
                      readyTicketIds={snapshot.ready_ticket_ids}
                      selectedTicketId={selectedTicketId}
                      feedbackQueue={snapshot.feedback_queue}
                      lastPlanningResponse={lastPlanningResponse}
                      workspaceRoot={snapshot.workspace_root}
                      availableModels={snapshot.config.available_models}
                      boardEntries={activity?.board ?? []}
                      runState={runState}
                      working={controlStatus?.working ?? []}
                      phase={controlStatus?.phase ?? null}
                      nowSecs={clockSecs}
                      onAssignTicket={isDesktopRuntime() || previewCanAssign() ? handleAssignTicket : undefined}
                      projectHarness={snapshot.config.active_harness}
                      showSuperseded={showReplaced}
                      onToggleSuperseded={() => setShowReplaced((prev) => !prev)}
                      onSelectTicket={selectTicket}
                      onPlanMore={openAddFeatures}
                      scopes={scopes}
                      onNewScope={() => setScopePicker({ mode: 'new' })}
                      onEditScope={(id) => setScopePicker({ mode: 'edit', id })}
                      onAnswer={(id) => openNeedsYou(id)}
                      onShowInActivity={(id) => {
                        setActivitySubject({ subject: id, n: Date.now() });
                        handleSelectTab('board');
                      }}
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
                      onSelectTicket={selectTicket}
                      subjectRequest={activitySubject}
                    />
                  )}

                  {snapshot && activeTab === 'gantt' && (
                    <GanttView
                      tokens={tokens}
                      tickets={snapshot.dag.tickets}
                      waves={snapshot.waves}
                      milestones={snapshot?.dag.milestones ?? []}
                      selectedTicketId={selectedTicketId}
                      onSelectTicket={selectTicket}
                      onWatchReview={(milestone) => setReviewMilestone(milestone)}
                      onBackToBoard={() => handleSelectTab('kanban')}
                    />
                  )}

                  {snapshot && activeTab === 'matrix' && (
                    <MatrixView
                      tokens={tokens}
                      dag={snapshot.dag}
                      waves={snapshot.waves}
                      selectedTicketId={selectedTicketId}
                      onSelectTicket={selectTicket}
                      onWatchReview={(milestone) => setReviewMilestone(milestone)}
                      onBackToBoard={() => handleSelectTab('kanban')}
                    />
                  )}

                </>
              )}

              {/* The Specification view: the real specification file in the editor, with the plan rail. It stays mounted like the documents. */}
              {snapshot && (
                <SpecificationView
                  active={activeTab === 'prd' && !settingsOpen && !homeHubOpen}
                  specPath={specPath}
                  dag={snapshot.dag}
                  selectedTicketId={selectedTicketId}
                  onSelectTicket={selectTicket}
                  missing={specMissing && !specLoaded}
                  loading={!specLoaded && !specMissing}
                  creating={specCreating}
                  onCreate={() => void handleCreateSpec()}
                  createError={actionErrors.errors['spec-create'] ?? null}
                  onDismissCreateError={() => actionErrors.clear('spec-create')}
                  running={runActive}
                >
                  {openFileContents[specPath] && (
                    <Suspense fallback={null}>
                      <MarkdownFileEditor
                        file={openFileContents[specPath]}
                        active={activeTab === 'prd' && !settingsOpen && !homeHubOpen}
                        outline
                        modeRequest={specRequest}
                        onSave={handleSaveWorkspaceFile}
                        readDisk={handleReadDisk}
                        readImage={handleReadImage}
                        projectFiles={workspaceFiles.map((f) => f.relative_path)}
                        absolutePath={absoluteFilePath(snapshot.workspace_root, specPath)}
                        onOpenAsCode={() => undefined}
                        onDirtyChange={handleDirtyChange}
                        onStatus={setDocStatus}
                      />
                    </Suspense>
                  )}
                </SpecificationView>
              )}

              {/* Code files stay mounted while another tab shows, so their unsaved edits survive. */}
              {openFileTabs.map((relPath) => {
                const file = openFileContents[relPath];
                if (!file || (isDocumentFile(file) && !codeFiles.includes(relPath))) return null;
                const showing = activeTab === `file:${relPath}` && !settingsOpen && !homeHubOpen;
                return (
                  <Box key={relPath} sx={{ height: '100%', display: showing ? 'block' : 'none' }}>
                    <Suspense fallback={null}>
                      <CodeEditorView
                        tokens={tokens}
                        themeMode={themeMode}
                        file={file}
                        onSaveFile={handleSaveWorkspaceFile}
                        active={showing}
                        onDirtyChange={handleDirtyChange}
                      />
                    </Suspense>
                  </Box>
                );
              })}

              {/* Documents stay mounted while another tab or Settings shows, so their unsaved edits survive. */}
              {openFileTabs.map((relPath) => {
                const file = openFileContents[relPath];
                if (!file || !isDocumentFile(file) || codeFiles.includes(relPath)) return null;
                return (
                  <Suspense key={relPath} fallback={null}>
                    <MarkdownFileEditor
                      file={file}
                      active={activeTab === `file:${relPath}` && !settingsOpen && !homeHubOpen}
                      onSave={handleSaveWorkspaceFile}
                      readDisk={handleReadDisk}
                      readImage={handleReadImage}
                      projectFiles={workspaceFiles.map((f) => f.relative_path)}
                      absolutePath={absoluteFilePath(snapshot?.workspace_root, relPath)}
                      onOpenAsCode={(path) => setCodeFiles((prev) => (prev.includes(path) ? prev : [...prev, path]))}
                      onDirtyChange={handleDirtyChange}
                      onStatus={setDocStatus}
                    />
                  </Suspense>
                );
              })}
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
                requestedTab={drawerRequest}
                onClose={() => setDrawerOpen(false)}
              />
            )}
          </Box>

          {/* The Needs-you panel takes the right-hand slot while it is open. */}
          {needsOpen && snapshot && !homeHubOpen && !settingsOpen && (
            <NeedsYouPanel
              tokens={tokens}
              requests={needsRequests}
              runState={runState}
              runActive={runActive}
              tickets={snapshot.dag.tickets}
              milestones={snapshot.dag.milestones ?? []}
              budget={budget}
              highlight={needsHighlight}
              onClose={closeNeedsYou}
              onOpenTicket={selectTicket}
              onResolveTicket={handleResolveEscalation}
              onResolveMilestone={handleResolveMilestone}
              onDecideGate={handleDecideGate}
              onChanged={(next) => {
                if (next) setBudget(next);
                void refreshWorkspace();
              }}
              onOpenSpending={() => actions.openSettings('spending')}
            />
          )}

          {/* On-demand Right Inspector: strictly hidden when nothing is selected */}
          {!needsOpen && selectedTicket && selectedNow && detailsOpen && snapshot && !homeHubOpen && !settingsOpen && (
            <InspectorPanel
              scope={selectedTicket.scope ? (scopes.scopes.find((x) => x.id === selectedTicket.scope) ?? null) : null}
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
              onResolveMilestone={handleResolveMilestone}
              now={selectedNow}
              requests={needsRequests}
              budget={budget}
              reveal={scrollRequest}
              onRequestsChanged={(next) => {
                if (next) setBudget(next);
                void refreshWorkspace();
              }}
              onOpenSpending={() => actions.openSettings('spending')}
              onDispatchPlanningChat={handleDispatchPlanningChat}
              boardEntries={activity?.board ?? []}
              ticketUsage={activity?.by_ticket[selectedTicket.id] ?? null}
              ticketRunState={runState?.tickets[selectedTicket.id] ?? null}
              workspaceRoot={snapshot.workspace_root}
              projectHarness={snapshot.config.active_harness}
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
          toolVersion={statusTool?.version ?? null}
          toolFound={statusTool ? statusTool.found : null}
          ticketCount={snapshot?.dag.tickets.length ?? 0}
          milestoneCount={snapshot?.dag.milestones.length ?? 0}
          launchMode={snapshot?.launch_mode ?? 'stable'}
          activeStableTag={snapshot?.active_stable_tag ?? null}
          drawerOpen={drawerOpen}
          onToggleDrawer={() => setDrawerOpen((prev) => !prev)}
          usageSummary={usageSummary}
          onOpenUsage={() => setUsageOpen(true)}
          planning={
            addPlanning && !addOpen
              ? { startedAt: addPlanning.startedAt, project: addPlanning.project }
              : null
          }
          onOpenPlanning={openAddFeatures}
          waitingToJoin={queuedWork?.root === snapshot?.workspace_root ? (queuedWork?.tickets.length ?? 0) : 0}
          needsCount={snapshot ? needsCount : 0}
          onOpenNeeds={() => openNeedsYou()}
          doc={docStatus}
          scopeText={
            snapshot && scopes.scopes.length > 0
              ? scopes.shownScope
                ? scopes.shownScope.display_name
                : `All scopes · ${scopes.scopes.length}`
              : null
          }
          onOpenScopes={setScopeMenuAnchor}
        />

        <UsagePanel
          open={usageOpen}
          tokens={tokens}
          activity={activity}
          costEnabled={costEnabled}
          spentUsd={budget?.spent_usd ?? null}
          capUsd={budget?.cap_usd ?? null}
          onClose={() => setUsageOpen(false)}
        />

        {/* Command / Search Palette (Ctrl+P primary / Ctrl+K mirrored backup) */}
        <CommandPalette
          open={paletteOpen}
          tokens={tokens}
          commands={commands}
          tickets={snapshot?.dag.tickets ?? []}
          workspaces={allWorkspaces}
          onClose={() => setPaletteOpen(false)}
          onSelectTicket={(id) =>
            leaveSettings(() => {
              setHomeHubOpen(false);
              setSettingsOpen(false);
              selectTicket(id);
            })
          }
          onSwitchWorkspace={(root) => void handleSwitchWorkspace(root)}
        />

        <NoteDialog
          request={noteRequest}
          tickets={snapshot?.dag.tickets ?? []}
          onClose={() => setNoteRequest(null)}
          onSubmit={async (request, ticketId, note) => {
            if (request.kind === 'send-back') {
              await handleDecideGate(ticketId, false, note);
            } else {
              await handleQueueFeedback(ticketId, note, 'ribbon');
            }
          }}
        />

        {/* Unified New Project Setup Wizard Modal */}
        <SetupWizardModal
          open={wizardOpen}
          importMode={wizardImport}
          initialSource={wizardSource}
          tokens={tokens}
          initialConfig={fullConfig}
          effectiveModels={
            (missingProject ? modelCatalog?.effective_models : snapshot?.config.available_models) ?? []
          }
          currentWorkspaceRoot={snapshot?.workspace_root}
          initialWorkspaceRoot={wizardRoot ?? (missingProject ? (missingFolder ?? undefined) : undefined)}
          requireGeneratedPlan={isDesktopRuntime()}
          onSubscribePlanProgress={onPlanProgress}
          scanInitialFolder={wizardScan}
          onClose={() => {
            setWizardOpen(false);
            setWizardRoot(null);
            setWizardScan(false);
            setWizardSource(undefined);
          }}
          onOpenExistingProject={(root) => {
            setWizardOpen(false);
            setWizardRoot(null);
            void openChosenFolder(root);
          }}
          onCreateProject={handleCreateProject}
          onDispatchPlanningChat={handleDispatchPlanningChat}
          onGenerateProjectPlan={handleGenerateProjectPlan}
          onNotice={setAddNotice}
          onCheckPrerequisites={(items) => checkPrerequisites(items, snapshot?.workspace_root)}
        />

        <Dialog
          open={leaveRequest !== null}
          onClose={() => stayOnUnsaved()}
          maxWidth="xs"
          fullWidth
          PaperProps={{ 'data-testid': 'unsaved-dialog' } as object}
        >
          <DialogTitle>
            Save your changes to{' '}
            {leaveRequest
              ? leaveRequest.paths.length === 1
                ? leaveRequest.paths[0] === SETTINGS_DIRTY_KEY
                  ? 'Settings'
                  : (leaveRequest.paths[0].split('/').pop() ?? leaveRequest.paths[0])
                : `${leaveRequest.paths.length} files`
              : ''}
            ?
          </DialogTitle>
          <DialogContent>
            <Typography sx={{ fontSize: '13px' }}>
              The changes are not saved yet. Discarding them cannot be undone.
            </Typography>
          </DialogContent>
          <DialogActions>
            <Button size="small" data-testid="unsaved-stay" onClick={() => stayOnUnsaved()}>
              Stay
            </Button>
            <Button size="small" color="error" data-testid="unsaved-discard" onClick={() => leaveWithoutSaving()}>
              Discard
            </Button>
            <Button size="small" variant="contained" data-testid="unsaved-save" onClick={() => void saveThenLeave()}>
              Save
            </Button>
          </DialogActions>
        </Dialog>

        <Dialog
          open={folderOffer !== null}
          onClose={() => setFolderOffer(null)}
          maxWidth="xs"
          fullWidth
          PaperProps={{ 'data-testid': 'folder-offer-dialog' } as object}
        >
          <DialogTitle>
            {folderOffer?.kind === 'problem' ? 'This folder cannot be used' : 'Open a folder'}
          </DialogTitle>
          <DialogContent>
            {folderOffer?.failure ? (
              <InlineError
                testId="folder-open-error"
                words={folderOffer.failure}
                actions={[{ label: 'Choose another folder', onClick: () => { setFolderOffer(null); void pickAndOpenFolder(() => setHomeHubOpen(true)); }, testId: 'folder-open-error-choose' }]}
              />
            ) : (
              <Typography data-testid="folder-offer-message" sx={{ fontSize: '13px' }}>
                {folderOffer?.message}
              </Typography>
            )}
          </DialogContent>
          <DialogActions>
            <Button
              size="small"
              data-testid="folder-offer-cancel"
              onClick={() => setFolderOffer(null)}
            >
              {folderOffer?.kind === 'problem' ? 'Close' : 'Cancel'}
            </Button>
            {folderOffer && folderOffer.kind !== 'problem' && (
              <Button
                size="small"
                variant="contained"
                data-testid="folder-offer-accept"
                onClick={() => {
                  const offer = folderOffer;
                  setFolderOffer(null);
                  setWizardImport(offer.kind === 'import');
                  setWizardScan(false);
                  setWizardRoot(offer.path);
                  setWizardOpen(true);
                }}
              >
                {folderOffer.kind === 'import' ? 'Import it' : 'Start a new project here'}
              </Button>
            )}
          </DialogActions>
        </Dialog>
        {snapshot && (
          <ScopeMenu
            anchor={scopeMenuAnchor}
            scopes={scopes}
            ticketCount={snapshot.dag.tickets.filter((t) => t.status !== 'superseded').length}
            onClose={() => setScopeMenuAnchor(null)}
            onNew={() => setScopePicker({ mode: 'new' })}
            onEdit={(id) => setScopePicker({ mode: 'edit', id })}
            onAddFeatures={openAddFeaturesInScope}
          />
        )}
        {snapshot && (
          <ScopePicker
            open={scopePicker !== null}
            workspaceRoot={snapshot.workspace_root}
            projectName={snapshot.dag.project_name}
            mode={scopePicker?.mode ?? 'new'}
            scopeId={scopePicker?.id}
            onChanged={() => void scopes.reload()}
            onClose={() => setScopePicker(null)}
            onUse={(saved, notes) => {
              const forAdd = scopePicker?.forAdd === true;
              setScopePicker(null);
              void scopes.reload().then(() => {
                if (forAdd) setAddScopeRequest({ id: saved.id, n: Date.now() });
              });
              setAddNotice(`Scope "${saved.display_name}" is saved.${notes.length > 0 ? ` ${notes[0]}` : ''}`);
            }}
          />
        )}
        {snapshot && (
          <AddWizard
            scopes={scopes.scopes}
            tooLarge={tooLarge}
            scopeRequest={addScopeRequest}
            onNewScope={() => setScopePicker({ mode: 'new', forAdd: true })}
            open={addOpen}
            onClose={() => setAddOpen(false)}
            root={snapshot.workspace_root}
            project={snapshot.dag.project_name}
            dag={snapshot.dag}
            phase={controlStatus?.phase ?? null}
            checkedVersion={
              snapshot.active_stable_tag ? snapshot.active_stable_tag.replace(/^prism-stable-/, '') : null
            }
            feedbackQueue={snapshot.feedback_queue}
            models={snapshot.config.available_models}
            defaultPlanning={snapshot.config.default_planning_model}
            defaultExecution={snapshot.config.default_execution_model}
            budget={budget}
            specPath={fullConfig?.planning.spec_path ?? 'docs/PRD.md'}
            onApplied={(info) => void handleAdded(info)}
            onPlanningChange={(planning) =>
              setAddPlanning(
                planning
                  ? { startedAt: planning.startedAt, root: snapshot.workspace_root, project: snapshot.dag.project_name }
                  : null,
              )
            }
            onNotice={setAddNotice}
            onOpenSpending={() => {
              setAddOpen(false);
              openSettings('spending');
            }}
          />
        )}
        <Snackbar
          open={addNotice !== null}
          autoHideDuration={8000}
          onClose={(_, reason) => {
            if (reason !== 'clickaway') setAddNotice(null);
          }}
          anchorOrigin={{ vertical: 'bottom', horizontal: 'center' }}
        >
          <Alert
            severity="success"
            variant="outlined"
            onClose={() => setAddNotice(null)}
            data-testid="add-toast"
            sx={{ fontSize: '13px', bgcolor: tokens.panelBg }}
          >
            {addNotice}
          </Alert>
        </Snackbar>
        <Snackbar
          open={requestNotice !== null}
          autoHideDuration={10000}
          onClose={(_, reason) => {
            if (reason !== 'clickaway') setRequestNotice(null);
          }}
          anchorOrigin={{ vertical: 'bottom', horizontal: 'center' }}
        >
          <Alert
            severity="success"
            variant="outlined"
            onClose={() => setRequestNotice(null)}
            data-testid="run-request-notice"
            slotProps={{ closeButton: { 'data-testid': 'run-request-notice-dismiss' } as object }}
            sx={{ fontSize: '13px', bgcolor: tokens.panelBg }}
          >
            {requestNotice}
            {(activity?.pending_requests ?? 0) > 0
              ? ` (${activity?.pending_requests} waiting to be applied)`
              : ''}
          </Alert>
        </Snackbar>
        <Snackbar
          open={folderToast !== null}
          autoHideDuration={8000}
          onClose={() => setFolderToast(null)}
          anchorOrigin={{ vertical: 'bottom', horizontal: 'center' }}
        >
          <Alert
            severity="success"
            variant="outlined"
            onClose={() => setFolderToast(null)}
            data-testid="folder-found-toast"
            sx={{ fontSize: '13px', bgcolor: tokens.panelBg }}
          >
            {folderToast}
          </Alert>
        </Snackbar>

        <Snackbar
          open={missingTools !== null}
          onClose={(_, reason) => {
            if (reason !== 'clickaway') setMissingTools(null);
          }}
          anchorOrigin={{ vertical: 'bottom', horizontal: 'left' }}
        >
          <Alert
            severity="warning"
            variant="outlined"
            onClose={() => setMissingTools(null)}
            data-testid="missing-tools-notice"
            sx={{ fontSize: '13px', bgcolor: tokens.panelBg }}
          >
            This computer does not have everything the project needs yet: {missingTools}. You can
            still look around; install them before you build.
          </Alert>
        </Snackbar>

        {/* Stand-Up Review Reel Preview Dialog (Slice 5 preserved) */}
        <Dialog
          open={reviewMilestone !== null}
          onClose={() => setReviewMilestone(null)}
          maxWidth="sm"
          fullWidth
          PaperProps={{ 'data-testid': 'standup-review-dialog' } as object}
        >
          <DialogTitle>
            Stand-up review — {reviewMilestone?.version} {reviewMilestone?.label}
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
                Covered tickets:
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
      </OpenFileContext.Provider>
    </ThemeProvider>
  );
};
