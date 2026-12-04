// The command registry: one list that feeds the ribbon, the command palette and the shortcuts.
// A command is described once (label, icon, where it sits, what it does, when it is enabled);
// `buildCommands(ctx)` resolves it against the live app state. Design spec B4 and C1.
import type { SvgIconComponent } from '@mui/icons-material';
import AddCircleOutlineIcon from '@mui/icons-material/AddCircleOutline';
import FolderOpenOutlinedIcon from '@mui/icons-material/FolderOpenOutlined';
import FolderCopyOutlinedIcon from '@mui/icons-material/FolderCopyOutlined';
import GitHubIcon from '@mui/icons-material/GitHub';
import PlaylistAddOutlinedIcon from '@mui/icons-material/PlaylistAddOutlined';
import FileDownloadOutlinedIcon from '@mui/icons-material/FileDownloadOutlined';
import ViewKanbanOutlinedIcon from '@mui/icons-material/ViewKanbanOutlined';
import ForumOutlinedIcon from '@mui/icons-material/ForumOutlined';
import DescriptionOutlinedIcon from '@mui/icons-material/DescriptionOutlined';
import LayersOutlinedIcon from '@mui/icons-material/LayersOutlined';
import TimelineOutlinedIcon from '@mui/icons-material/TimelineOutlined';
import GridOnOutlinedIcon from '@mui/icons-material/GridOnOutlined';
import NotificationsNoneOutlinedIcon from '@mui/icons-material/NotificationsNoneOutlined';
import RocketLaunchOutlinedIcon from '@mui/icons-material/RocketLaunchOutlined';
import RefreshOutlinedIcon from '@mui/icons-material/RefreshOutlined';
import EditOutlinedIcon from '@mui/icons-material/EditOutlined';
import CodeOutlinedIcon from '@mui/icons-material/CodeOutlined';
import FlagOutlinedIcon from '@mui/icons-material/FlagOutlined';
import NoteAddOutlinedIcon from '@mui/icons-material/NoteAddOutlined';
import SendOutlinedIcon from '@mui/icons-material/SendOutlined';
import MovieOutlinedIcon from '@mui/icons-material/MovieOutlined';
import AccountTreeOutlinedIcon from '@mui/icons-material/AccountTreeOutlined';
import ListAltOutlinedIcon from '@mui/icons-material/ListAltOutlined';
import PaidOutlinedIcon from '@mui/icons-material/PaidOutlined';
import ShieldOutlinedIcon from '@mui/icons-material/ShieldOutlined';
import ViewSidebarOutlinedIcon from '@mui/icons-material/ViewSidebarOutlined';
import VerticalSplitOutlinedIcon from '@mui/icons-material/VerticalSplitOutlined';
import TerminalOutlinedIcon from '@mui/icons-material/TerminalOutlined';
import VisibilityOutlinedIcon from '@mui/icons-material/VisibilityOutlined';
import SaveOutlinedIcon from '@mui/icons-material/SaveOutlined';
import UndoOutlinedIcon from '@mui/icons-material/UndoOutlined';
import MemoryOutlinedIcon from '@mui/icons-material/MemoryOutlined';
import AltRouteOutlinedIcon from '@mui/icons-material/AltRouteOutlined';
import WebAssetOutlinedIcon from '@mui/icons-material/WebAssetOutlined';
import TuneOutlinedIcon from '@mui/icons-material/TuneOutlined';
import CheckCircleOutlineIcon from '@mui/icons-material/CheckCircleOutline';
import PersonOutlineIcon from '@mui/icons-material/PersonOutline';
import ContentCopyOutlinedIcon from '@mui/icons-material/ContentCopyOutlined';
import CloseIcon from '@mui/icons-material/Close';
import PlayArrowIcon from '@mui/icons-material/PlayArrow';
import PauseIcon from '@mui/icons-material/Pause';
import StopIcon from '@mui/icons-material/Stop';
import SearchIcon from '@mui/icons-material/Search';
import ExpandLessIcon from '@mui/icons-material/ExpandLess';
import SettingsOutlinedIcon from '@mui/icons-material/SettingsOutlined';
import FormatBoldIcon from '@mui/icons-material/FormatBold';
import FormatItalicIcon from '@mui/icons-material/FormatItalic';
import FormatStrikethroughIcon from '@mui/icons-material/FormatStrikethrough';
import LinkOutlinedIcon from '@mui/icons-material/LinkOutlined';
import TitleIcon from '@mui/icons-material/Title';
import FormatListBulletedIcon from '@mui/icons-material/FormatListBulleted';
import FormatListNumberedIcon from '@mui/icons-material/FormatListNumbered';
import ChecklistIcon from '@mui/icons-material/Checklist';
import FormatQuoteIcon from '@mui/icons-material/FormatQuote';
import TableChartOutlinedIcon from '@mui/icons-material/TableChartOutlined';
import InfoOutlinedIcon from '@mui/icons-material/InfoOutlined';
import DataObjectIcon from '@mui/icons-material/DataObject';
import ImageOutlinedIcon from '@mui/icons-material/ImageOutlined';
import HorizontalRuleIcon from '@mui/icons-material/HorizontalRule';
import TaskAltIcon from '@mui/icons-material/TaskAlt';
import FormatClearIcon from '@mui/icons-material/FormatClear';
import TableRowsOutlinedIcon from '@mui/icons-material/TableRowsOutlined';
import FindReplaceIcon from '@mui/icons-material/FindReplace';
import NotesOutlinedIcon from '@mui/icons-material/NotesOutlined';
import FolderOutlinedIcon from '@mui/icons-material/FolderOutlined';
import BuildOutlinedIcon from '@mui/icons-material/BuildOutlined';
import TrackChangesOutlinedIcon from '@mui/icons-material/TrackChangesOutlined';
import DarkModeOutlinedIcon from '@mui/icons-material/DarkModeOutlined';
import LightModeOutlinedIcon from '@mui/icons-material/LightModeOutlined';
import type { ActiveDoc, DocOp } from '../../editor/activeEditor';
import type {
  ReleaseMilestone,
  RunPhase,
  ThemeMode,
  Ticket,
  TicketRunState,
  ViewTabId,
  WorkspaceSummary,
} from '../../types/prism';

export type RibbonTabId = 'home' | 'plan' | 'review' | 'view' | 'settings' | 'ticket' | 'file' | 'format';
export type CorePanelTabId = Exclude<RibbonTabId, 'ticket' | 'file' | 'format'>;

export const RIBBON_TABS: { id: RibbonTabId; label: string; contextual?: boolean }[] = [
  { id: 'home', label: 'Home' },
  { id: 'plan', label: 'Plan' },
  { id: 'review', label: 'Review' },
  { id: 'view', label: 'View' },
  { id: 'settings', label: 'Settings' },
  { id: 'ticket', label: 'Ticket', contextual: true },
  { id: 'file', label: 'File', contextual: true },
  { id: 'format', label: 'Format', contextual: true },
];

/** `keep` keeps its label at every width, `low` loses it first, `overflow` lives under the "…". */
export type CommandPriority = 'keep' | 'normal' | 'low' | 'overflow';

export interface Placement {
  tab: RibbonTabId;
  group: string;
  priority: CommandPriority;
  /** The label this tab shows, when it differs (the same command reads "Read" under Plan). */
  label?: string;
}

export interface MenuEntry {
  id: string;
  label: string;
  help?: string;
  shortcut?: string;
  enabled?: boolean;
  pressed?: boolean;
  icon?: SvgIconComponent;
  testid?: string;
  /** False for entries that are not commands of their own (the recent-project list). */
  palette?: boolean;
  run: () => void;
}

export interface Command {
  id: string;
  label: string;
  icon: SvgIconComponent;
  shortcut?: string;
  /** One line shown in the tooltip, the palette and menus. */
  help?: string;
  /** Shown in the palette before the label. */
  category: string;
  kind: 'button' | 'toggle' | 'menu';
  places: Placement[];
  enabled: boolean;
  /** Said in the tooltip when the command is disabled (it stays focusable). */
  disabledReason?: string;
  pressed?: boolean;
  badge?: number;
  /** Shown as an icon only at every width (Bold, Italic, Strikethrough, Code). */
  iconOnly?: boolean;
  /** Primary fill (Settings › Save while there are unsaved changes). */
  primary?: boolean;
  children?: MenuEntry[];
  testid?: string;
  /** A menu command that also does something on its own click is listed in the palette itself. */
  paletteSelf?: boolean;
  run: () => void;
}

export interface CommandActions {
  selectView: (view: ViewTabId) => void;
  openProjects: () => void;
  /** Open the folder dialog and open or import what is chosen (the Projects page without a dialog). */
  pickFolder: () => void;
  openWizard: (importMode: boolean) => void;
  /** Open the wizard on "Start from a GitHub repository". */
  openGithub: () => void;
  /** Open "Add features" for the open project. */
  addFeatures: () => void;
  /** Scopes: make one, change one, choose what the board shows, switch one on or off. */
  newScope: () => void;
  editScope: (id: string) => void;
  showScope: (id: string | null) => void;
  toggleScope: (id: string, on: boolean) => void;
  addFeaturesInScope: (id: string) => void;
  openSettings: (section?: SettingsSection) => void;
  openFile: (relativePath: string) => void;
  /** Plan › Read (Reading) and Plan › Edit… (Live preview with the Format tab): the Specification view on the real file. */
  openSpec: (how: 'read' | 'edit') => void;
  closeFile: (relativePath: string) => void;
  saveFile: () => void;
  switchProject: (root: string) => void;
  reloadPlan: () => void;
  refreshModels: () => void;
  launchApp: (mode: 'stable' | 'experimental') => void;
  toggleSidePanel: () => void;
  toggleDetails: () => void;
  showDetails: (section?: string) => void;
  toggleDrawer: () => void;
  openDrawer: (tab: 'git' | 'audit') => void;
  toggleReplaced: () => void;
  toggleTheme: () => void;
  toggleRibbon: () => void;
  openPalette: () => void;
  showNeedsYou: () => void;
  openUsage: () => void;
  addNote: (ticketId?: string) => void;
  sendNotes: () => void;
  watchReview: (milestone: ReleaseMilestone) => void;
  approve: () => void;
  sendBack: () => void;
  unblock: () => void;
  doItMyself: () => void;
  copyWorktree: () => void;
  clearSelection: () => void;
  postNote: () => void;
  settingsCommand: (kind: 'save' | 'discard') => void;
  startRun: () => void;
  pauseRun: () => void;
  stopRun: () => void;
  /** A Format or File command on the document editor whose tab is showing. */
  doc: (op: DocOp) => void;
}

export type SettingsSection =
  | 'ai'
  | 'spending'
  | 'permissions'
  | 'flow'
  | 'prompts'
  | 'window'
  | 'advanced';

/** The sections of the Settings page, as the ribbon's Go to commands name them. */
export const SETTINGS_SECTIONS: { id: SettingsSection; label: string; help: string }[] = [
  { id: 'ai', label: 'AI tools and models', help: 'Which AI tool builds, and which models it uses' },
  { id: 'spending', label: 'Spending', help: 'Spending cap and cost tracking' },
  { id: 'permissions', label: 'What agents may run', help: 'The commands the agents may run' },
  { id: 'flow', label: 'How work flows', help: 'The steps each ticket goes through' },
  { id: 'prompts', label: 'Prompts', help: 'The instructions each agent gets' },
  { id: 'window', label: 'Window', help: 'Notifications and window behaviour' },
  { id: 'advanced', label: 'Advanced', help: 'Model list rules, step editor, agent files and stand-up reviews' },
];

export interface CommandContext {
  hasProject: boolean;
  /** The view in the main area (a file tab is `file:<path>`). */
  activeView: ViewTabId;
  settingsOpen: boolean;
  projectsOpen: boolean;
  sidePanelOpen: boolean;
  detailsOpen: boolean;
  drawerOpen: boolean;
  showReplaced: boolean;
  replacedCount: number;
  ribbonCollapsed: boolean;
  themeSetting: ThemeMode;
  /** Light or dark right now (what "Follow Windows" resolved to). */
  themeResolved: 'light' | 'dark';
  selectedTicket: Ticket | null;
  ticketRun: TicketRunState | null;
  worktreePath: string | null;
  canAssign: boolean;
  needsCount: number;
  queuedNotes: number;
  milestones: ReleaseMilestone[];
  recentProjects: WorkspaceSummary[];
  activeRoot: string | null;
  launchTag: string | null;
  launching: boolean;
  settingsDirty: boolean;
  activeFile: string | null;
  runPhase: RunPhase | null;
  /** The document editor the File and Format tabs act on (null when the open file is not a document). */
  doc: ActiveDoc | null;
  /** Why "Add features" cannot open right now (planning another addition), if it cannot. */
  addFeaturesBlocked?: string | null;
  /** The project's scopes and the one the board shows (null: all of them). */
  scopes?: { id: string; name: string; enabled: boolean }[];
  shownScope?: string | null;
  a: CommandActions;
}

const at = (tab: RibbonTabId, group: string, priority: CommandPriority = 'normal', label?: string): Placement => ({
  tab,
  group,
  priority,
  label,
});

const VIEW_ICON: Record<string, SvgIconComponent> = {
  kanban: ViewKanbanOutlinedIcon,
  board: ForumOutlinedIcon,
  prd: DescriptionOutlinedIcon,
  gantt: TimelineOutlinedIcon,
  matrix: GridOnOutlinedIcon,
};

function shortTag(tag: string | null): string {
  if (!tag) return '';
  return tag.replace(/^prism-stable-/, '');
}

/** Resolve every command against the current state. The order here is the order in each group. */
export function buildCommands(ctx: CommandContext): Command[] {
  const { a } = ctx;
  const out: Command[] = [];
  const noProject = 'Open or create a project first';
  const onView = (view: ViewTabId) => !ctx.settingsOpen && !ctx.projectsOpen && ctx.activeView === view;

  const add = (c: Omit<Command, 'enabled' | 'kind'> & { enabled?: boolean; kind?: Command['kind'] }) => {
    out.push({
      enabled: true,
      kind: c.children ? 'menu' : 'button',
      ...c,
    } as Command);
  };

  // ---- Home ----
  add({
    id: 'new-project',
    label: 'New project',
    icon: AddCircleOutlineIcon,
    help: 'Start a new project with the guided setup',
    category: 'Project',
    places: [at('home', 'Project', 'keep')],
    run: () => a.openWizard(false),
  });
  add({
    id: 'open-folder',
    label: 'Open folder…',
    icon: FolderOpenOutlinedIcon,
    help: 'Open a project folder, or pick a recent project',
    category: 'Project',
    paletteSelf: true,
    places: [at('home', 'Project')],
    children: [
      ...ctx.recentProjects.slice(0, 8).map<MenuEntry>((p) => ({
        id: `recent-${p.project_id}`,
        label: p.project_name,
        help: p.workspace_root,
        pressed: p.workspace_root === ctx.activeRoot,
        palette: false,
        run: () => a.switchProject(p.workspace_root),
      })),
      {
        id: 'open-other-folder',
        label: 'Another folder…',
        help: 'Choose a folder on this computer',
        palette: false,
        run: a.pickFolder,
      },
    ],
    run: a.openProjects,
  });
  add({
    id: 'projects',
    label: 'Projects',
    icon: FolderCopyOutlinedIcon,
    help: 'All your projects',
    category: 'Project',
    kind: 'toggle',
    pressed: ctx.projectsOpen,
    testid: 'activity-home-btn',
    places: [at('home', 'Project')],
    run: a.openProjects,
  });
  add({
    id: 'import-project',
    label: 'Import…',
    icon: FileDownloadOutlinedIcon,
    help: 'Bring an existing project into PRISM',
    category: 'Project',
    places: [at('home', 'Project', 'low')],
    run: () => a.openWizard(true),
  });
  add({
    id: 'start-from-github',
    label: 'Start from a GitHub repository…',
    icon: GitHubIcon,
    help: 'Copy a GitHub repository to this computer and carry on from it',
    category: 'Project',
    places: [at('home', 'Project', 'low')],
    run: () => a.openGithub(),
  });

  add({
    id: 'add-features',
    label: 'Add features to this project',
    icon: PlaylistAddOutlinedIcon,
    help: 'Describe new work; PRISM plans it against what is already built',
    category: 'Project',
    places: [at('home', 'Project', 'low', 'Add features')],
    enabled: ctx.hasProject && !ctx.addFeaturesBlocked,
    disabledReason: ctx.addFeaturesBlocked ?? noProject,
    run: a.addFeatures,
  });

  const scopes = ctx.scopes ?? [];
  const shownScope = scopes.find((x) => x.id === ctx.shownScope) ?? null;
  add({
    id: 'scope-menu',
    label: 'Scopes',
    icon: TrackChangesOutlinedIcon,
    help: 'Work in one part of a very large repository: choose the part, see what it shows, switch it on or off',
    category: 'Project',
    enabled: ctx.hasProject,
    disabledReason: noProject,
    places: [at('home', 'Project', 'low')],
    testid: 'scope-menu-command',
    children: [
      ...(scopes.length > 0
        ? [
            {
              id: 'scope-show-all',
              label: 'Show all scopes on the board',
              icon: TrackChangesOutlinedIcon,
              pressed: shownScope === null,
              run: () => a.showScope(null),
            } as MenuEntry,
          ]
        : []),
      ...scopes.map<MenuEntry>((x) => ({
        id: `scope-show-${x.id}`,
        label: `Show ${x.name} on the board`,
        icon: TrackChangesOutlinedIcon,
        pressed: shownScope?.id === x.id,
        run: () => a.showScope(x.id),
      })),
      ...scopes.map<MenuEntry>((x) => ({
        id: `scope-toggle-${x.id}`,
        label: `${x.enabled ? 'Switch off' : 'Switch on'} ${x.name}`,
        help: x.enabled ? 'Its tickets wait until it is switched on again' : 'Its tickets can start again',
        icon: TrackChangesOutlinedIcon,
        run: () => a.toggleScope(x.id, !x.enabled),
      })),
      { id: 'scope-new', label: 'New scope…', icon: AddCircleOutlineIcon, run: a.newScope },
      {
        id: 'scope-edit',
        label: 'Edit this scope…',
        icon: EditOutlinedIcon,
        enabled: shownScope !== null,
        help: shownScope ? undefined : 'Choose a scope to show first',
        run: () => shownScope && a.editScope(shownScope.id),
      },
      {
        id: 'scope-add-features',
        label: 'Add features in this scope…',
        icon: PlaylistAddOutlinedIcon,
        enabled: shownScope !== null,
        help: shownScope ? undefined : 'Choose a scope to show first',
        run: () => shownScope && a.addFeaturesInScope(shownScope.id),
      },
    ],
    run: () => undefined,
  });

  const viewCmd = (
    view: Extract<ViewTabId, 'kanban' | 'board' | 'prd' | 'gantt' | 'matrix'>,
    id: string,
    label: string,
    help: string,
    shortcut: string | undefined,
    places: Placement[],
  ) =>
    add({
      id,
      label,
      icon: VIEW_ICON[view],
      help,
      shortcut,
      category: 'View',
      kind: 'toggle',
      pressed: onView(view),
      enabled: ctx.hasProject,
      disabledReason: noProject,
      testid: `view-tab-${view}`,
      places,
      run: () => a.selectView(view),
    });
  viewCmd('kanban', 'view-kanban', 'Board', 'Tickets in columns by what is happening to them', 'Ctrl+1', [
    at('home', 'Views', 'normal'),
    at('view', 'Views', 'normal'),
  ]);
  viewCmd('board', 'view-board', 'Activity', 'What the agents and the planner have said and decided', 'Ctrl+2', [
    at('home', 'Views', 'normal'),
    at('view', 'Views', 'normal'),
  ]);
  viewCmd('prd', 'view-prd', 'Specification', 'The project specification', 'Ctrl+3', [
    at('home', 'Views', 'low'),
    at('view', 'Views', 'low'),
  ]);
  viewCmd('gantt', 'view-gantt', 'Timeline', 'Tickets on a timeline, with what depends on what', 'Ctrl+4', [
    at('plan', 'Plan'),
    at('view', 'Views', 'low'),
  ]);
  viewCmd('matrix', 'view-matrix', 'Coverage', 'Which tickets cover which parts of the specification', 'Ctrl+5', [
    at('plan', 'Plan'),
    at('view', 'Views', 'low'),
  ]);
  add({
    id: 'more-views',
    label: 'More views',
    icon: LayersOutlinedIcon,
    help: 'Timeline and Coverage',
    category: 'View',
    enabled: ctx.hasProject,
    disabledReason: noProject,
    places: [at('home', 'Views', 'low')],
    children: [
      { id: 'view-gantt', label: 'Timeline', shortcut: 'Ctrl+4', icon: TimelineOutlinedIcon, pressed: onView('gantt'), testid: 'view-tab-gantt', run: () => a.selectView('gantt') },
      { id: 'view-matrix', label: 'Coverage', shortcut: 'Ctrl+5', icon: GridOnOutlinedIcon, pressed: onView('matrix'), testid: 'view-tab-matrix', run: () => a.selectView('matrix') },
    ],
    run: () => undefined,
  });

  add({
    id: 'needs-you',
    label: 'Requests',
    icon: NotificationsNoneOutlinedIcon,
    help: 'Things that wait for you',
    category: 'Review',
    badge: ctx.needsCount,
    enabled: ctx.hasProject,
    disabledReason: noProject,
    testid: 'ribbon-needs-you',
    places: [at('home', 'Needs you', 'keep'), at('review', 'Requests', 'keep', 'Needs you')],
    run: a.showNeedsYou,
  });

  const stableLabel = ctx.launchTag ? `Checked version (${shortTag(ctx.launchTag)})` : 'Checked version';
  add({
    id: 'open-app',
    label: 'Open the app',
    icon: RocketLaunchOutlinedIcon,
    help: 'Start the app this project builds',
    category: 'Try it',
    enabled: ctx.hasProject && !ctx.launching,
    disabledReason: ctx.launching ? 'The app is starting' : noProject,
    testid: 'launch-app-btn',
    places: [at('home', 'Try it', 'low')],
    children: [
      {
        id: 'launch-stable',
        label: stableLabel,
        help: 'The last version that passed its real-app checks',
        icon: CheckCircleOutlineIcon,
        testid: 'launch-mode-stable',
        run: () => a.launchApp('stable'),
      },
      {
        id: 'launch-experimental',
        label: 'Latest work in progress',
        help: 'May be broken. Experimental.',
        icon: CodeOutlinedIcon,
        testid: 'launch-mode-experimental',
        run: () => a.launchApp('experimental'),
      },
    ],
    run: () => undefined,
  });
  add({
    id: 'reload-plan',
    label: 'Reload the plan from disk',
    icon: RefreshOutlinedIcon,
    category: 'Project',
    places: [at('home', 'Try it', 'overflow'), at('plan', 'Plan', 'overflow')],
    run: a.reloadPlan,
  });
  add({
    id: 'refresh-models',
    label: 'Refresh the model list',
    icon: RefreshOutlinedIcon,
    help: 'Look for new models on this computer',
    category: 'Models',
    places: [at('home', 'Try it', 'overflow'), at('settings', 'Check', 'overflow')],
    run: a.refreshModels,
  });

  // ---- Plan ----
  add({
    id: 'spec-read',
    label: 'Read',
    icon: VisibilityOutlinedIcon,
    help: 'Read the specification',
    category: 'Plan',
    enabled: ctx.hasProject,
    disabledReason: noProject,
    places: [at('plan', 'Specification')],
    run: () => a.openSpec('read'),
  });
  add({
    id: 'spec-edit',
    label: 'Edit…',
    icon: EditOutlinedIcon,
    help: 'Open the specification in the editor',
    category: 'Plan',
    enabled: ctx.hasProject,
    disabledReason: noProject,
    places: [at('plan', 'Specification')],
    run: () => a.openSpec('edit'),
  });
  add({
    id: 'milestones',
    label: 'Milestones',
    icon: FlagOutlinedIcon,
    help: 'Jump to a milestone on the timeline',
    category: 'Plan',
    enabled: ctx.hasProject && ctx.milestones.length > 0,
    disabledReason: ctx.hasProject ? 'This project has no milestones yet' : noProject,
    places: [at('plan', 'Plan', 'low')],
    children: ctx.milestones.map<MenuEntry>((m) => ({
      id: `milestone-${m.id}`,
      label: `${m.version} · ${m.label}`,
      help: 'Show on the timeline',
      icon: FlagOutlinedIcon,
      run: () => a.selectView('gantt'),
    })),
    run: () => undefined,
  });
  add({
    id: 'add-note',
    label: 'Add a note…',
    icon: NoteAddOutlinedIcon,
    help: 'Write a note for the planner. It reads it on its next pass.',
    category: 'Tell the planner',
    enabled: ctx.hasProject,
    disabledReason: noProject,
    places: [at('plan', 'Tell the planner', 'keep'), at('ticket', 'Tell the planner', 'low')],
    run: () => a.addNote(ctx.selectedTicket?.id),
  });
  add({
    id: 'send-notes',
    label: ctx.queuedNotes > 0 ? `Send notes (${ctx.queuedNotes})` : 'Send notes',
    icon: SendOutlinedIcon,
    help: 'Hand the notes you wrote to the planner now',
    category: 'Tell the planner',
    enabled: ctx.hasProject && ctx.queuedNotes > 0,
    disabledReason: ctx.hasProject ? 'You have no notes waiting' : noProject,
    places: [at('plan', 'Tell the planner')],
    run: a.sendNotes,
  });
  add({
    id: 'standup-review',
    label: 'Stand-up review',
    icon: MovieOutlinedIcon,
    help: 'Watch the review of a finished milestone',
    category: 'Milestone review',
    enabled: ctx.hasProject && ctx.milestones.length > 0,
    disabledReason: ctx.hasProject ? 'This project has no milestones yet' : noProject,
    places: [at('plan', 'Milestone review', 'low')],
    children: ctx.milestones.map<MenuEntry>((m) => ({
      id: `standup-${m.id}`,
      label: `Watch ${m.version}`,
      help: m.label,
      icon: MovieOutlinedIcon,
      run: () => a.watchReview(m),
    })),
    run: () => undefined,
  });
  add({
    id: 'edit-plan-file',
    label: 'Edit the plan file…',
    icon: CodeOutlinedIcon,
    category: 'Plan',
    enabled: ctx.hasProject,
    disabledReason: noProject,
    places: [at('plan', 'Milestone review', 'overflow')],
    run: () => a.openFile('.prism/tickets-dag.json'),
  });

  // ---- Review ----
  add({
    id: 'changes',
    label: 'Changes',
    icon: AccountTreeOutlinedIcon,
    help: 'Files changed and side-by-side differences',
    category: 'Review',
    enabled: ctx.hasProject,
    disabledReason: noProject,
    places: [at('review', 'What changed')],
    run: () => a.openDrawer('git'),
  });
  add({
    id: 'logs',
    label: 'Logs and checks',
    icon: ListAltOutlinedIcon,
    help: 'What ran, what passed and what it cost',
    category: 'Review',
    enabled: ctx.hasProject,
    disabledReason: noProject,
    places: [at('review', 'What changed')],
    run: () => a.openDrawer('audit'),
  });
  add({
    id: 'usage',
    label: 'Usage and cost',
    icon: PaidOutlinedIcon,
    help: 'Tokens and cost so far',
    category: 'Review',
    enabled: ctx.hasProject,
    disabledReason: noProject,
    places: [at('review', 'Cost')],
    run: a.openUsage,
  });
  add({
    id: 'spending-cap',
    label: 'Spending cap…',
    icon: ShieldOutlinedIcon,
    help: 'Set how much a run may spend',
    category: 'Review',
    places: [at('review', 'Cost', 'low')],
    run: () => a.openSettings('spending'),
  });
  add({
    id: 'post-note',
    label: 'Post a note…',
    icon: ForumOutlinedIcon,
    help: 'Write to the agents on the Activity page',
    category: 'Review',
    enabled: ctx.hasProject,
    disabledReason: noProject,
    places: [at('review', 'Talk to the agents', 'low')],
    run: a.postNote,
  });

  // ---- View ----
  add({
    id: 'toggle-sidebar',
    label: 'Project',
    icon: ViewSidebarOutlinedIcon,
    help: 'Show or hide the project panel',
    shortcut: 'Ctrl+B',
    category: 'Layout',
    kind: 'toggle',
    pressed: ctx.sidePanelOpen,
    places: [at('view', 'Panels')],
    run: a.toggleSidePanel,
  });
  add({
    id: 'details',
    label: 'Details',
    icon: VerticalSplitOutlinedIcon,
    help: 'Show or hide the details of the selected ticket',
    category: 'Layout',
    kind: 'toggle',
    pressed: ctx.selectedTicket !== null && ctx.detailsOpen,
    enabled: ctx.selectedTicket !== null,
    disabledReason: 'Select a ticket first',
    places: [at('view', 'Panels'), at('ticket', 'Ticket', 'keep')],
    run: a.toggleDetails,
  });
  add({
    id: 'toggle-engineering-drawer',
    label: 'Changes and logs',
    icon: TerminalOutlinedIcon,
    help: 'Show or hide the drawer along the bottom',
    category: 'Layout',
    kind: 'toggle',
    pressed: ctx.drawerOpen,
    enabled: ctx.hasProject,
    disabledReason: noProject,
    places: [at('view', 'Panels', 'low')],
    run: a.toggleDrawer,
  });
  add({
    id: 'toggle-replaced',
    label: 'Replaced tickets',
    icon: VisibilityOutlinedIcon,
    help: 'Show the tickets the planner replaced',
    category: 'Layout',
    kind: 'toggle',
    pressed: ctx.showReplaced,
    enabled: ctx.hasProject && ctx.replacedCount > 0,
    disabledReason: ctx.hasProject ? 'The planner has not replaced any tickets' : noProject,
    places: [at('view', 'Board', 'low')],
    run: a.toggleReplaced,
  });
  add({
    id: 'toggle-ribbon',
    label: ctx.ribbonCollapsed ? 'Show the ribbon' : 'Collapse the ribbon',
    icon: ExpandLessIcon,
    shortcut: 'Ctrl+F1',
    category: 'Layout',
    places: [at('view', 'Appearance')],
    run: a.toggleRibbon,
  });
  add({
    id: 'open-palette',
    label: 'Command palette',
    icon: SearchIcon,
    help: 'Search every command and ticket',
    shortcut: 'Ctrl+K',
    category: 'Layout',
    places: [at('view', 'Appearance', 'overflow')],
    run: a.openPalette,
  });
  add({
    id: 'toggle-theme',
    label: ctx.themeResolved === 'dark' ? 'Switch to the light theme' : 'Switch to the dark theme',
    icon: ctx.themeResolved === 'dark' ? LightModeOutlinedIcon : DarkModeOutlinedIcon,
    category: 'Appearance',
    testid: 'theme-toggle-btn',
    places: [],
    run: a.toggleTheme,
  });

  // ---- Settings ----
  add({
    id: 'settings-save',
    label: 'Save',
    icon: SaveOutlinedIcon,
    help: 'Save the settings',
    category: 'Settings',
    primary: ctx.settingsOpen && ctx.settingsDirty,
    enabled: ctx.settingsOpen,
    disabledReason: 'Open Settings first',
    places: [at('settings', 'Changes', 'keep')],
    run: () => a.settingsCommand('save'),
  });
  add({
    id: 'settings-discard',
    label: 'Discard',
    icon: UndoOutlinedIcon,
    help: 'Throw away the changes you have not saved',
    category: 'Settings',
    enabled: ctx.settingsOpen && ctx.settingsDirty,
    disabledReason: 'There are no unsaved changes',
    places: [at('settings', 'Changes')],
    run: () => a.settingsCommand('discard'),
  });
  const goto: Record<SettingsSection, SvgIconComponent> = {
    ai: MemoryOutlinedIcon,
    spending: PaidOutlinedIcon,
    permissions: ShieldOutlinedIcon,
    flow: AltRouteOutlinedIcon,
    prompts: DescriptionOutlinedIcon,
    window: WebAssetOutlinedIcon,
    advanced: TuneOutlinedIcon,
  };
  for (const s of SETTINGS_SECTIONS) {
    add({
      id: `settings-${s.id}`,
      label: s.label,
      icon: goto[s.id],
      help: s.help,
      category: 'Settings',
      places: [at('settings', 'Go to', s.id === 'ai' ? 'normal' : 'low')],
      run: () => a.openSettings(s.id),
    });
  }
  add({
    id: 'check-ai-tools',
    label: 'Check AI tools',
    icon: BuildOutlinedIcon,
    help: 'Look for AI coding tools and models on this computer',
    category: 'Settings',
    places: [at('settings', 'Check', 'low')],
    run: a.refreshModels,
  });
  add({
    id: 'restore-prompts',
    label: 'Restore all prompts to the built-in versions…',
    icon: UndoOutlinedIcon,
    help: 'Opens the prompts section; it asks before it changes anything',
    category: 'Settings',
    places: [at('settings', 'Check', 'overflow')],
    run: () => a.openSettings('prompts'),
  });
  add({
    id: 'open-settings-file',
    label: 'Open the settings file',
    icon: CodeOutlinedIcon,
    help: 'prism.config.toml in the editor',
    category: 'Settings',
    enabled: ctx.hasProject,
    disabledReason: noProject,
    places: [at('settings', 'Check', 'overflow')],
    run: () => a.openFile('prism.config.toml'),
  });

  // ---- Ticket (contextual) ----
  const t = ctx.selectedTicket;
  const awaitingApproval = Boolean(t && t.status === 'awaiting_human' && ctx.ticketRun?.awaiting_approval);
  const stuck = Boolean(t && t.status === 'blocked' && ctx.ticketRun?.escalation && !ctx.ticketRun.escalation.resolved);
  add({
    id: 'show-in-activity',
    label: 'Show in Activity',
    icon: ForumOutlinedIcon,
    help: 'Open the Activity page',
    category: 'Ticket',
    enabled: t !== null,
    disabledReason: 'Select a ticket first',
    places: [at('ticket', 'Ticket', 'low')],
    run: () => a.selectView('board'),
  });
  add({
    id: 'approve',
    label: 'Approve',
    icon: CheckCircleOutlineIcon,
    help: 'Let this ticket carry on past its approval step',
    category: 'Ticket',
    enabled: awaitingApproval,
    disabledReason: 'Select a ticket that is waiting for your approval',
    places: [at('ticket', 'Decide')],
    run: a.approve,
  });
  add({
    id: 'send-back',
    label: 'Send back…',
    icon: UndoOutlinedIcon,
    help: 'Say what to change, then send the ticket back',
    category: 'Ticket',
    enabled: awaitingApproval,
    disabledReason: 'Select a ticket that is waiting for your approval',
    places: [at('ticket', 'Decide')],
    run: a.sendBack,
  });
  add({
    id: 'unblock',
    label: 'Unblock and retry',
    icon: RefreshOutlinedIcon,
    help: 'Tell the agent to try this ticket again',
    category: 'Ticket',
    enabled: stuck,
    disabledReason: 'Select a ticket that is stuck',
    places: [at('ticket', 'Decide', 'low')],
    run: a.unblock,
  });
  add({
    id: 'change-model',
    label: 'Change model',
    icon: MemoryOutlinedIcon,
    help: 'Choose which model builds this ticket',
    category: 'Ticket',
    enabled: t !== null,
    disabledReason: 'Select a ticket first',
    places: [at('ticket', 'Who builds it')],
    run: () => a.showDetails('inspector-model-section'),
  });
  add({
    id: 'do-it-myself',
    label: "I'll do it myself",
    icon: PersonOutlineIcon,
    help: 'Assign this ticket to you instead of an agent',
    category: 'Ticket',
    enabled: t !== null && ctx.canAssign,
    disabledReason: t ? 'Assigning needs the desktop app' : 'Select a ticket first',
    places: [at('ticket', 'Who builds it', 'low')],
    run: a.doItMyself,
  });
  add({
    id: 'submit-checks',
    label: 'Submit my work for checks',
    icon: SendOutlinedIcon,
    help: 'For tickets you build yourself',
    category: 'Ticket',
    enabled: t !== null,
    disabledReason: 'Select a ticket first',
    places: [at('ticket', 'Tell the planner', 'overflow')],
    run: () => a.showDetails('inspector-human-work'),
  });
  add({
    id: 'copy-worktree',
    label: 'Copy the work folder path',
    icon: ContentCopyOutlinedIcon,
    category: 'Ticket',
    enabled: ctx.worktreePath !== null,
    disabledReason: 'This ticket has no work folder yet',
    places: [at('ticket', 'Tell the planner', 'overflow')],
    run: a.copyWorktree,
  });
  add({
    id: 'owned-files',
    label: 'Files this ticket owns',
    icon: FolderOutlinedIcon,
    category: 'Ticket',
    enabled: t !== null,
    disabledReason: 'Select a ticket first',
    places: [at('ticket', 'Tell the planner', 'overflow')],
    run: () => a.showDetails('inspector-owned-paths'),
  });
  add({
    id: 'clear-selection',
    label: 'Clear selection',
    icon: CloseIcon,
    shortcut: 'Esc',
    category: 'Ticket',
    enabled: t !== null,
    disabledReason: 'No ticket is selected',
    places: [at('ticket', 'Tell the planner', 'overflow')],
    run: a.clearSelection,
  });

  // ---- File (contextual) ----
  add({
    id: 'file-save',
    label: 'Save',
    icon: SaveOutlinedIcon,
    shortcut: 'Ctrl+S',
    help: 'Save the open file',
    category: 'File',
    enabled: ctx.activeFile !== null,
    disabledReason: 'No file is open',
    places: [at('file', 'File', 'keep')],
    run: a.saveFile,
  });
  add({
    id: 'file-close',
    label: 'Close file',
    icon: CloseIcon,
    category: 'File',
    enabled: ctx.activeFile !== null,
    disabledReason: 'No file is open',
    places: [at('file', 'File')],
    run: () => ctx.activeFile && a.closeFile(ctx.activeFile),
  });

  // ---- File tab: the document commands (design spec M) ----
  const doc = ctx.doc;
  if (doc) {
    const reading = doc.mode === 'read';
    const edit = (op: DocOp) => () => a.doc(op);
    const mode = (m: 'source' | 'live' | 'read', label: string, icon: SvgIconComponent, shortcut?: string): void => {
      add({
        id: `doc-mode-${m}`,
        label,
        icon,
        shortcut,
        help: m === 'source' ? 'Every character as typed' : m === 'live' ? 'Formatted as you type. The marks show where you are editing' : 'Formatted. Cannot be changed by accident',
        category: 'File',
        kind: 'toggle',
        pressed: doc.mode === m,
        testid: `ribbon-doc-mode-${m}`,
        places: [at('file', 'Show as', 'normal')],
        run: edit(`mode-${m}` as DocOp),
      });
    };
    mode('source', 'Source', CodeOutlinedIcon, 'Ctrl+Shift+E');
    mode('live', 'Live preview', NotesOutlinedIcon, 'Ctrl+Shift+E');
    mode('read', 'Reading', VisibilityOutlinedIcon, 'Ctrl+E');
    add({
      id: 'doc-find',
      label: 'Find',
      icon: SearchIcon,
      shortcut: 'Ctrl+F',
      help: 'Search this document',
      category: 'File',
      enabled: !reading,
      disabledReason: 'Show the document as Source or Live preview to search it',
      places: [at('file', 'Find', 'low')],
      run: edit('find'),
    });
    add({
      id: 'doc-replace',
      label: 'Replace',
      icon: FindReplaceIcon,
      shortcut: 'Ctrl+H',
      help: 'Find and replace in this document',
      category: 'File',
      enabled: !reading,
      disabledReason: 'Show the document as Source or Live preview to change it',
      places: [at('file', 'Find', 'low')],
      run: edit('replace'),
    });
    add({
      id: 'doc-copy-path',
      label: 'Copy the file path',
      icon: ContentCopyOutlinedIcon,
      category: 'File',
      places: [at('file', 'File', 'overflow')],
      run: edit('copy-path'),
    });
    add({
      id: 'doc-reload',
      label: 'Load the file from disk again',
      icon: RefreshOutlinedIcon,
      help: 'Read the file again; asks first when you have unsaved changes',
      category: 'File',
      places: [at('file', 'File', 'overflow')],
      run: edit('reload'),
    });
    add({
      id: 'doc-open-as-code',
      label: 'Open in the code editor instead',
      icon: CodeOutlinedIcon,
      category: 'File',
      places: [at('file', 'File', 'overflow')],
      run: edit('open-as-code'),
    });

    // ---- Format tab: only while a document can be edited ----
    if (!reading) {
      const m = doc.marks;
      const toggle = (
        id: string,
        label: string,
        icon: SvgIconComponent,
        op: DocOp,
        pressed: boolean,
        shortcut: string,
        group: 'Text' | 'Paragraph',
        priority: CommandPriority,
        help?: string,
        iconOnly = false,
      ) =>
        add({
          id,
          label,
          icon,
          shortcut,
          help,
          category: 'Format',
          kind: 'toggle',
          pressed,
          iconOnly,
          places: [at('format', group, priority)],
          run: edit(op),
        });
      toggle('fmt-bold', 'Bold', FormatBoldIcon, 'bold', m.bold, 'Ctrl+B', 'Text', 'normal', undefined, true);
      toggle('fmt-italic', 'Italic', FormatItalicIcon, 'italic', m.italic, 'Ctrl+I', 'Text', 'normal', undefined, true);
      toggle('fmt-strike', 'Strikethrough', FormatStrikethroughIcon, 'strike', m.strike, 'Ctrl+Shift+X', 'Text', 'normal', undefined, true);
      toggle('fmt-code', 'Code', DataObjectIcon, 'code', m.code, 'Ctrl+`', 'Text', 'normal', 'Show the selection as code', true);
      toggle('fmt-link', 'Link…', LinkOutlinedIcon, 'link', m.link, 'Ctrl+K', 'Text', 'normal', 'Add or change a link');

      const heading = (level: 0 | 1 | 2 | 3): MenuEntry => ({
        id: `fmt-heading-${level}`,
        label: level === 0 ? 'Normal text' : `Heading ${level}`,
        shortcut: `Ctrl+Alt+${level}`,
        pressed: m.heading === level,
        testid: `fmt-heading-${level}`,
        run: edit(`heading-${level}` as DocOp),
      });
      add({
        id: 'fmt-heading',
        label: 'Heading',
        icon: TitleIcon,
        help: 'Make the lines a heading, or normal text',
        category: 'Format',
        places: [at('format', 'Paragraph', 'normal')],
        children: [heading(0), heading(1), heading(2), heading(3)],
        run: () => undefined,
      });
      toggle('fmt-bullets', 'Bullets', FormatListBulletedIcon, 'bullets', m.bullets, 'Ctrl+Shift+8', 'Paragraph', 'low');
      toggle('fmt-numbers', 'Numbers', FormatListNumberedIcon, 'numbers', m.numbers, 'Ctrl+Shift+7', 'Paragraph', 'low');
      toggle('fmt-tasks', 'Tasks', ChecklistIcon, 'tasks', m.tasks, 'Ctrl+Shift+9', 'Paragraph', 'low');
      toggle('fmt-quote', 'Quote', FormatQuoteIcon, 'quote', m.quote, 'Ctrl+Shift+.', 'Paragraph', 'low');

      add({
        id: 'ins-table',
        label: 'Table',
        icon: TableChartOutlinedIcon,
        help: 'Insert a table with three columns',
        category: 'Format',
        places: [at('format', 'Insert', 'low')],
        run: edit('table'),
      });
      const diagram = (kind: string, label: string): MenuEntry => ({
        id: `ins-diagram-${kind}`,
        label,
        testid: `ins-diagram-${kind}`,
        run: edit(`diagram-${kind}` as DocOp),
      });
      add({
        id: 'ins-diagram',
        label: 'Diagram',
        icon: AccountTreeOutlinedIcon,
        help: 'Insert a diagram that is drawn from a few lines of text',
        category: 'Format',
        places: [at('format', 'Insert', 'keep')],
        children: [
          diagram('flowchart', 'Flowchart'),
          diagram('sequence', 'Sequence'),
          diagram('timeline', 'Timeline'),
          diagram('empty', 'Empty diagram block'),
        ],
        run: () => undefined,
      });
      const callout = (kind: string, label: string): MenuEntry => ({
        id: `ins-callout-${kind}`,
        label,
        testid: `ins-callout-${kind}`,
        run: edit(`callout-${kind}` as DocOp),
      });
      add({
        id: 'ins-callout',
        label: 'Callout',
        icon: InfoOutlinedIcon,
        help: 'A coloured box for a note, a tip or a warning',
        category: 'Format',
        places: [at('format', 'Insert', 'low')],
        children: [callout('note', 'Note'), callout('tip', 'Tip'), callout('warning', 'Warning')],
        run: () => undefined,
      });
      add({
        id: 'ins-code',
        label: 'Code block',
        icon: DataObjectIcon,
        help: 'Insert a block of code',
        category: 'Format',
        places: [at('format', 'Insert', 'low')],
        run: edit('code-block'),
      });
      add({
        id: 'ins-image',
        label: 'Picture…',
        icon: ImageOutlinedIcon,
        help: 'Insert a picture from this project',
        category: 'Format',
        places: [at('format', 'Insert', 'low')],
        run: edit('picture'),
      });
      add({
        id: 'ins-rule',
        label: 'Divider',
        icon: HorizontalRuleIcon,
        help: 'Insert a line across the page',
        category: 'Format',
        places: [at('format', 'Insert', 'low')],
        run: edit('rule'),
      });
      add({
        id: 'fmt-task-toggle',
        label: 'Tick or untick the task',
        icon: TaskAltIcon,
        shortcut: 'Ctrl+L',
        category: 'Format',
        enabled: m.taskLine,
        disabledReason: 'The line the caret is on is not a task',
        places: [at('format', 'Insert', 'overflow')],
        run: edit('task-toggle'),
      });
      add({
        id: 'fmt-clear',
        label: 'Remove formatting',
        icon: FormatClearIcon,
        help: 'Take the formatting marks off the selected lines',
        category: 'Format',
        places: [at('format', 'Insert', 'overflow')],
        run: edit('clear'),
      });
      add({
        id: 'fmt-table-tidy',
        label: 'Tidy the table',
        icon: TableRowsOutlinedIcon,
        help: 'Line up the columns of the table the caret is in',
        category: 'Format',
        enabled: m.inTable,
        disabledReason: 'The caret is not in a table',
        places: [at('format', 'Insert', 'overflow')],
        run: edit('table-tidy'),
      });
    }
  }

  // ---- Palette only (the run header takes these over in batch 1c) ----
  const phase = ctx.runPhase ?? 'not_started';
  const active = phase === 'running' || phase === 'pausing';
  add({
    id: 'run-start',
    label: phase === 'not_started' ? 'Start the build' : 'Resume the build',
    icon: PlayArrowIcon,
    category: 'Run',
    enabled: ctx.hasProject && !active && phase !== 'completed',
    disabledReason: active ? 'The build is already running' : 'The build is finished',
    places: [],
    run: a.startRun,
  });
  add({
    id: 'run-pause',
    label: 'Pause the build (after current steps)',
    icon: PauseIcon,
    category: 'Run',
    enabled: phase === 'running',
    disabledReason: 'The build is not running',
    places: [],
    run: a.pauseRun,
  });
  add({
    id: 'run-stop',
    label: 'Stop the build now',
    icon: StopIcon,
    category: 'Run',
    enabled: active,
    disabledReason: 'The build is not running',
    places: [],
    run: a.stopRun,
  });
  add({
    id: 'open-settings',
    label: 'Open Settings',
    icon: SettingsOutlinedIcon,
    category: 'Settings',
    places: [],
    run: () => a.openSettings(),
  });
  return out;
}

/** Commands with a place on a tab, in registry order, grouped in first-seen order. */
export interface PlacedCommand {
  command: Command;
  place: Placement;
  label: string;
}

/** Group order on each tab (a command is registered once, but its place may come from anywhere). */
const GROUP_ORDER: Record<RibbonTabId, string[]> = {
  home: ['Project', 'Views', 'Needs you', 'Try it'],
  plan: ['Specification', 'Plan', 'Tell the planner', 'Milestone review'],
  review: ['Requests', 'What changed', 'Cost', 'Talk to the agents'],
  view: ['Views', 'Panels', 'Board', 'Appearance'],
  settings: ['Changes', 'Go to', 'Check'],
  ticket: ['Ticket', 'Decide', 'Who builds it', 'Tell the planner'],
  file: ['File', 'Show as', 'Find'],
  format: ['Text', 'Paragraph', 'Insert'],
};

export function commandsForTab(commands: Command[], tab: RibbonTabId): PlacedCommand[] {
  const out: PlacedCommand[] = [];
  for (const command of commands) {
    for (const place of command.places) {
      if (place.tab === tab) out.push({ command, place, label: place.label ?? command.label });
    }
  }
  const rank = (p: PlacedCommand) => {
    const i = GROUP_ORDER[tab].indexOf(p.place.group);
    return i < 0 ? GROUP_ORDER[tab].length : i;
  };
  // Array.prototype.sort is stable: commands keep their registry order inside a group.
  return out.sort((a, b) => rank(a) - rank(b));
}

export interface PaletteEntry {
  id: string;
  category: string;
  label: string;
  hint?: string;
  enabled: boolean;
  disabledReason?: string;
  run: () => void;
}

/**
 * Every command the palette lists: each leaf command and each menu entry, once. A menu is not
 * listed itself when its entries are commands of their own; "More views" is only a container.
 */
export function paletteEntries(commands: Command[]): PaletteEntry[] {
  const out: PaletteEntry[] = [];
  const seen = new Set<string>();
  const push = (e: PaletteEntry) => {
    if (seen.has(e.id)) return;
    seen.add(e.id);
    out.push(e);
  };
  // Menu entries that are also top-level commands are listed from the command, not the menu.
  const topLevel = new Set(commands.filter((c) => !c.children).map((c) => c.id));
  for (const c of commands) {
    if (c.children) {
      if (c.paletteSelf) {
        push({
          id: c.id,
          category: c.category,
          label: c.label.replace(/…$/, ''),
          hint: c.help,
          enabled: c.enabled,
          disabledReason: c.disabledReason,
          run: c.run,
        });
      }
      for (const child of c.children) {
        if (child.palette === false || topLevel.has(child.id)) continue;
        push({
          id: child.id,
          category: c.category,
          label: `${c.label}: ${child.label}`,
          hint: child.shortcut ?? child.help,
          enabled: c.enabled && child.enabled !== false,
          disabledReason: c.disabledReason,
          run: child.run,
        });
      }
      continue;
    }
    push({
      id: c.id,
      category: c.category,
      label: c.label.replace(/…$/, ''),
      hint: c.shortcut ?? c.help,
      enabled: c.enabled,
      disabledReason: c.disabledReason,
      run: c.run,
    });
  }
  return out;
}

/** Match a keyboard event against a shortcut written as `Ctrl+Shift+K` or `F1`. */
export function matchesShortcut(e: KeyboardEvent, shortcut: string): boolean {
  const parts = shortcut.split('+');
  const key = parts[parts.length - 1].toLowerCase();
  const wantMod = parts.includes('Ctrl');
  const wantShift = parts.includes('Shift');
  const wantAlt = parts.includes('Alt');
  const mod = e.ctrlKey || e.metaKey;
  if (wantMod !== mod || wantShift !== e.shiftKey || wantAlt !== e.altKey) return false;
  return e.key.toLowerCase() === key;
}
