// Generated from design-spec-markdown.md section P (the feature-parity checklist), then curated by hand in parity.spec.ts.
export interface ParityRow {
  sec: string;
  feature: string;
  home: string;
  /** Test ids the feature had before; `*` ends a prefix. */
  ids: string[];
}

export const ROWS: ParityRow[] = [
  {
    "sec": "P1",
    "feature": "Feature today",
    "home": "New home",
    "ids": []
  },
  {
    "sec": "P1",
    "feature": "New project",
    "home": "Home › New project; project switcher; empty state",
    "ids": [
      "home-new-project-btn",
      "empty-workspace-new-project-btn"
    ]
  },
  {
    "sec": "P1",
    "feature": "Open a folder by typing its path",
    "home": "Home › Open folder… (system picker); recent projects in its menu",
    "ids": [
      "home-open-folder-input",
      "home-open-folder-btn",
      "empty-workspace-open-btn"
    ]
  },
  {
    "sec": "P1",
    "feature": "Your projects: cards with status and progress, open one",
    "home": "Home › Projects page",
    "ids": [
      "home-workspace-card-*",
      "home-workspace-phase-*",
      "home-workspace-progress-*",
      "home-open-workspace-*"
    ]
  },
  {
    "sec": "P1",
    "feature": "Back to the current project",
    "home": "Any view command; Esc",
    "ids": [
      "home-return-workspace-btn"
    ]
  },
  {
    "sec": "P1",
    "feature": "Import an existing project",
    "home": "Home › Import…",
    "ids": [
      "home-import-project-btn"
    ]
  },
  {
    "sec": "P1",
    "feature": "Switch project",
    "home": "Project switcher menu; palette",
    "ids": [
      "explorer-workspace-*"
    ]
  },
  {
    "sec": "P1",
    "feature": "Views: Board, Activity, Specification, Timeline, Coverage",
    "home": "Home › Views, View › Views, Plan",
    "ids": [
      "view-tab-*"
    ]
  },
  {
    "sec": "P1",
    "feature": "Command palette: commands, projects, tickets; arrows, Enter, Esc",
    "home": "Search box; Ctrl+P always, Ctrl+K outside an editor",
    "ids": [
      "command-palette-*",
      "palette-item-*"
    ]
  },
  {
    "sec": "P1",
    "feature": "Palette lists every ticket and jumps to it",
    "home": "Same",
    "ids": [
      "ticket-*"
    ]
  },
  {
    "sec": "P1",
    "feature": "Show or hide the Project panel",
    "home": "View › Project; Ctrl+B outside an editor, Ctrl+Alt+B always",
    "ids": [
      "toggle-sidebar"
    ]
  },
  {
    "sec": "P1",
    "feature": "Resize the Project panel by dragging",
    "home": "Kept",
    "ids": []
  },
  {
    "sec": "P1",
    "feature": "Plan outline: click a ticket to select it",
    "home": "Project panel › Plan",
    "ids": [
      "outline-ticket-*"
    ]
  },
  {
    "sec": "P1",
    "feature": "Open a file from the tree (double-click)",
    "home": "Project panel › Files, single click",
    "ids": [
      "explorer-file-*"
    ]
  },
  {
    "sec": "P1",
    "feature": "Plan file row: click shows the Board, double-click edits the file",
    "home": "Files: click opens the file; Plan › overflow \"Edit the plan file…\"",
    "ids": [
      "explorer-file-dag"
    ]
  },
  {
    "sec": "P1",
    "feature": "Specification file row: click shows the view, double-click edits",
    "home": "Opens the Specification view (it is the editor)",
    "ids": [
      "explorer-file-prd"
    ]
  },
  {
    "sec": "P1",
    "feature": "Settings file row",
    "home": "Files; Settings › overflow \"Open the settings file\"",
    "ids": [
      "explorer-file-config"
    ]
  },
  {
    "sec": "P1",
    "feature": "File tabs: select, close, back to the view",
    "home": "File tab strip",
    "ids": [
      "file-tab-*",
      "file-strip-view"
    ]
  },
  {
    "sec": "P1",
    "feature": "Esc order: palette, review dialog, wizard, Settings, projects, ticket selection",
    "home": "Same order, after the focused editor's own Esc (I7)",
    "ids": []
  },
  {
    "sec": "P1",
    "feature": "Theme: light, dark, follow Windows; quick switch",
    "home": "Tab-row icon, View › Theme, Settings › Window, palette",
    "ids": [
      "theme-toggle-btn"
    ]
  },
  {
    "sec": "P1",
    "feature": "Collapse the ribbon",
    "home": "Same",
    "ids": []
  },
  {
    "sec": "P1",
    "feature": "Open the app: checked version / latest",
    "home": "Home › Open the app ▾",
    "ids": [
      "launch-app-btn",
      "launch-mode-*"
    ]
  },
  {
    "sec": "P1",
    "feature": "Launch result with its output",
    "home": "Toast with Details",
    "ids": [
      "launch-output-banner"
    ]
  },
  {
    "sec": "P1",
    "feature": "Reload the plan from disk; Refresh the model list",
    "home": "Home and Plan overflow; Settings overflow",
    "ids": [
      "reload-plan",
      "refresh-models"
    ]
  },
  {
    "sec": "P1",
    "feature": "Status bar: AI tool, counts, usage (opens Usage and cost), checked version, drawer toggle",
    "home": "Status bar (B1), plus the document item",
    "ids": [
      "facet-status-bar",
      "status-usage-summary",
      "status-engineering-drawer-toggle"
    ]
  },
  {
    "sec": "P1",
    "feature": "Window title with the needs-you count",
    "home": "Same",
    "ids": []
  },
  {
    "sec": "P1",
    "feature": "First-paint loader; no project; empty folder; damaged project with details",
    "home": "Full-area states (C9)",
    "ids": [
      "app-loading",
      "empty-workspace-*",
      "workspace-error*"
    ]
  },
  {
    "sec": "P2",
    "feature": "Feature today",
    "home": "New home",
    "ids": []
  },
  {
    "sec": "P2",
    "feature": "Start, Resume, Pause",
    "home": "Run header primary button, \"…\" menu, palette",
    "ids": [
      "exec-run-btn",
      "exec-resume-btn",
      "exec-pause-btn",
      "run-control-*"
    ]
  },
  {
    "sec": "P2",
    "feature": "Stop now, with confirmation",
    "home": "Run header \"…\" › Stop now…",
    "ids": [
      "run-stop-dialog",
      "run-stop-confirm",
      "run-stop-cancel"
    ]
  },
  {
    "sec": "P2",
    "feature": "Progress, what is happening now, final try-out line, waiting for shared code",
    "home": "Run header",
    "ids": [
      "run-progress",
      "run-now",
      "run-acceptance",
      "run-waiting-for-base"
    ]
  },
  {
    "sec": "P2",
    "feature": "Cost so far, opens Usage and cost",
    "home": "Run header",
    "ids": [
      "run-cost"
    ]
  },
  {
    "sec": "P3",
    "feature": "Feature today",
    "home": "New home",
    "ids": []
  },
  {
    "sec": "P3",
    "feature": "Allow a command / allow everything",
    "home": "Request card: Permission",
    "ids": [
      "run-status-allow-*",
      "run-status-allow-everything-*"
    ]
  },
  {
    "sec": "P3",
    "feature": "Unblock a stuck ticket with a note",
    "home": "Request card: Stuck; Ticket › Unblock and retry",
    "ids": [
      "run-status-resolve-*",
      "run-status-note-*",
      "inspector-resolve-escalation-btn"
    ]
  },
  {
    "sec": "P3",
    "feature": "Check a milestone again",
    "home": "Request card: Milestone check",
    "ids": []
  },
  {
    "sec": "P3",
    "feature": "Approve or send back at an approval step (note required to send back)",
    "home": "Request card; Ticket › Approve, Send back…",
    "ids": [
      "inspector-gate-approve",
      "inspector-gate-reject",
      "inspector-gate-note"
    ]
  },
  {
    "sec": "P3",
    "feature": "Your turn to build: open the ticket",
    "home": "Request card: Your turn",
    "ids": [
      "run-status-waiting-*"
    ]
  },
  {
    "sec": "P3",
    "feature": "Spending cap reached: raise",
    "home": "Request card: Spending",
    "ids": [
      "run-spend-cap-raise"
    ]
  },
  {
    "sec": "P3",
    "feature": "Budget request: approve with an amount, or decline",
    "home": "Request card: Budget request",
    "ids": [
      "budget-request-approve-*",
      "budget-request-decline-*",
      "budget-request-amount-*"
    ]
  },
  {
    "sec": "P3",
    "feature": "Final try-out decision",
    "home": "Request card",
    "ids": []
  },
  {
    "sec": "P3",
    "feature": "Things the planner is handling",
    "home": "Closed disclosure at the foot of the panel",
    "ids": [
      "run-status-planner-*"
    ]
  },
  {
    "sec": "P3",
    "feature": "\"Open ticket\" link on every request",
    "home": "\"Open T06\" on the request card (C4)",
    "ids": [
      "run-status-open-*"
    ]
  },
  {
    "sec": "P3",
    "feature": "Per-tool \"out of usage\" list with when each comes back",
    "home": "Run header in the usage state names the tool and time; when more than one tool waits, a \"Waiting for usage (2)\" disclosure in the Needs-you panel lists each",
    "ids": [
      "run-status-usage-*",
      "run-status-wait-notice"
    ]
  },
  {
    "sec": "P3",
    "feature": "Dismissible notice after answering a request",
    "home": "The card's own \"Answered: allowed\" line for 3 s, then a toast; errors stay inline in the card",
    "ids": [
      "run-request-notice",
      "run-request-notice-dismiss"
    ]
  },
  {
    "sec": "P4",
    "feature": "Feature today",
    "home": "New home",
    "ids": []
  },
  {
    "sec": "P4",
    "feature": "Columns by status; select a card",
    "home": "Board, five columns",
    "ids": [
      "kanban-column-*",
      "kanban-card-*"
    ]
  },
  {
    "sec": "P4",
    "feature": "Queue a note for the planner from a card",
    "home": "Card \"…\" menu and right-click › Add a note for the planner…",
    "ids": [
      "kanban-context-queue-feedback",
      "kanban-feedback-input",
      "kanban-feedback-submit"
    ]
  },
  {
    "sec": "P4",
    "feature": "Send all notes",
    "home": "Plan › Send notes (n)",
    "ids": [
      "kanban-send-all-feedback-btn"
    ]
  },
  {
    "sec": "P4",
    "feature": "Who builds it: a model, or You",
    "home": "Card menu and Ticket › Change model / I'll do it myself",
    "ids": [
      "kanban-assignee-*"
    ]
  },
  {
    "sec": "P4",
    "feature": "Model shown on the card, with the planner's reason",
    "home": "Model chip; reason as text in Details",
    "ids": [
      "model-badge-*"
    ]
  },
  {
    "sec": "P4",
    "feature": "Replaced tickets: show or hide",
    "home": "View › Replaced tickets",
    "ids": [
      "kanban-superseded-toggle",
      "kanban-superseded-*"
    ]
  },
  {
    "sec": "P4",
    "feature": "\"Replaced by T13, T14\" links",
    "home": "On the Replaced card (C3)",
    "ids": [
      "kanban-replacement-*"
    ]
  },
  {
    "sec": "P4",
    "feature": "Waiting-for-approval and waiting-for-usage marks on a card",
    "home": "Card states Needs you and Waiting for usage (C3)",
    "ids": [
      "kanban-awaiting-approval-*",
      "kanban-usage-wait-*"
    ]
  },
  {
    "sec": "P4",
    "feature": "Error on a card after a failed change, with dismiss",
    "home": "Inline error inside the card (C3, C9) with a close button",
    "ids": [
      "kanban-card-error-*",
      "kanban-card-error-dismiss-*",
      "kanban-assign-notice-*"
    ]
  },
  {
    "sec": "P4",
    "feature": "The planner's last reply after notes are sent",
    "home": "Toast \"The planner replied\" with **Read it**, which opens Details › Note for the planner where the reply is rendered",
    "ids": [
      "kanban-feedback-dispatch-banner"
    ]
  },
  {
    "sec": "P5",
    "feature": "Feature today",
    "home": "New home",
    "ids": []
  },
  {
    "sec": "P5",
    "feature": "Open, close",
    "home": "Ticket › Details; View › Details",
    "ids": [
      "inspector-close-btn"
    ]
  },
  {
    "sec": "P5",
    "feature": "Status, who builds it",
    "home": "\"What is happening now\", \"Who builds it\"",
    "ids": [
      "inspector-status",
      "inspector-assignee"
    ]
  },
  {
    "sec": "P5",
    "feature": "Description, Done when",
    "home": "Same sections, rendered",
    "ids": [
      "inspector-acceptance-criteria"
    ]
  },
  {
    "sec": "P5",
    "feature": "Change the model; the planner's reason",
    "home": "`ModelPicker` + reason as text",
    "ids": [
      "inspector-model-override",
      "inspector-model-rationale",
      "inspector-model-error"
    ]
  },
  {
    "sec": "P5",
    "feature": "Refresh the model list from Details, with a status line",
    "home": "A \"Refresh the list\" row at the foot of the `ModelPicker` popover (add to C5), showing \"Checked 2 minutes ago\"",
    "ids": [
      "inspector-refresh-models-btn",
      "inspector-models-status"
    ]
  },
  {
    "sec": "P5",
    "feature": "Note for the planner: write, queue, send all; queued notes; the reply",
    "home": "Details › Note for the planner (Field; notes and reply rendered)",
    "ids": [
      "inspector-chat-input",
      "inspector-chat-submit",
      "inspector-send-all-feedback-btn",
      "inspector-feedback-item",
      "inspector-planning-response"
    ]
  },
  {
    "sec": "P5",
    "feature": "Stuck banner; \"asked the planner\" state",
    "home": "Request card at the top of Details (C10)",
    "ids": [
      "inspector-escalation-banner",
      "inspector-escalation-requested"
    ]
  },
  {
    "sec": "P5",
    "feature": "Waiting for usage notice",
    "home": "\"What is happening now\"",
    "ids": [
      "inspector-usage-wait"
    ]
  },
  {
    "sec": "P5",
    "feature": "Cost and tokens; sessions",
    "home": "\"Cost so far\"; sessions under Details disclosure",
    "ids": [
      "inspector-usage",
      "inspector-usage-total",
      "inspector-sessions"
    ]
  },
  {
    "sec": "P5",
    "feature": "Your work: work folder, \"What did you change?\", Submit for checks",
    "home": "Details › Your work; Ticket overflow",
    "ids": [
      "inspector-human-work",
      "inspector-worktree-path",
      "inspector-submit-summary",
      "inspector-submit-for-qa-btn",
      "inspector-submit-notice"
    ]
  },
  {
    "sec": "P5",
    "feature": "What it builds on; Conversation",
    "home": "Same sections, rendered",
    "ids": [
      "inspector-parent-handoffs",
      "inspector-handoff-*",
      "inspector-thread*"
    ]
  },
  {
    "sec": "P5",
    "feature": "Files this ticket owns; copy the work folder path",
    "home": "Details disclosure; Ticket overflow",
    "ids": [
      "inspector-owned-paths"
    ]
  },
  {
    "sec": "P5",
    "feature": "Show in Activity; clear selection (Esc)",
    "home": "Ticket › Show in Activity; overflow",
    "ids": []
  },
  {
    "sec": "P6",
    "feature": "Feature today",
    "home": "New home",
    "ids": []
  },
  {
    "sec": "P6",
    "feature": "Filter by kind, by who, by ticket; entry count",
    "home": "Activity header (shared `Select`)",
    "ids": [
      "board-filter-kind",
      "board-filter-role",
      "board-filter-subject",
      "board-count"
    ]
  },
  {
    "sec": "P6",
    "feature": "Open and close an entry",
    "home": "Summary line + expand (C10)",
    "ids": [
      "board-entry-toggle-*"
    ]
  },
  {
    "sec": "P6",
    "feature": "Entry facts: model, step, tokens and cost, changed files, check command and exit code, end of the output",
    "home": "The entry's closed \"Details\" (step in words via `words.ts`); output stays plain",
    "ids": [
      "board-entry-details-*",
      "board-entry-usage-*"
    ]
  },
  {
    "sec": "P6",
    "feature": "\"Open ticket\" from an entry",
    "home": "The ticket chip on the entry is a link that selects the ticket",
    "ids": [
      "board-entry-open-ticket-*"
    ]
  },
  {
    "sec": "P6",
    "feature": "Override a planner decision",
    "home": "Stays on the entry",
    "ids": [
      "board-entry-override-*"
    ]
  },
  {
    "sec": "P6",
    "feature": "Post a note, about a chosen ticket; Ctrl+Enter",
    "home": "Composer (Field); Review › Post a note…",
    "ids": [
      "board-comment-input",
      "board-comment-subject",
      "board-comment-send"
    ]
  },
  {
    "sec": "P6",
    "feature": "Empty state; result notice",
    "home": "C9 empty state; toast or inline error",
    "ids": [
      "board-empty",
      "board-notice"
    ]
  },
  {
    "sec": "P7",
    "feature": "Feature today",
    "home": "New home",
    "ids": []
  },
  {
    "sec": "P7",
    "feature": "Read the specification",
    "home": "Specification view on the real file, Reading",
    "ids": [
      "view-prd"
    ]
  },
  {
    "sec": "P7",
    "feature": "Edit the specification",
    "home": "Plan › Edit… (Live preview)",
    "ids": [
      "explorer-file-prd"
    ]
  },
  {
    "sec": "P7",
    "feature": "Milestone list with required tickets and real-app check state (passed with tag / pending)",
    "home": "Rail › In the plan",
    "ids": []
  },
  {
    "sec": "P7",
    "feature": "Ticket inventory with descriptions; click selects",
    "home": "Rail › In the plan (title; description in Details)",
    "ids": []
  },
  {
    "sec": "P7",
    "feature": "Project id, domain profile, output layers, the layers note",
    "home": "Rail › \"About this plan\" (closed)",
    "ids": []
  },
  {
    "sec": "P8",
    "feature": "Feature today",
    "home": "New home",
    "ids": []
  },
  {
    "sec": "P8",
    "feature": "Timeline: tickets by round, dependency lines, click selects",
    "home": "Timeline view",
    "ids": [
      "gantt-ticket-*",
      "gantt-wave-*",
      "gantt-connectors-svg"
    ]
  },
  {
    "sec": "P8",
    "feature": "Milestone markers; jump to a milestone",
    "home": "Timeline; Plan › Milestones ▾",
    "ids": [
      "gantt-milestones",
      "gantt-milestone-*"
    ]
  },
  {
    "sec": "P8",
    "feature": "Coverage: tickets by layer, highlighted cells, click a row to select",
    "home": "Coverage view",
    "ids": [
      "vertical-slices-table",
      "matrix-row-*",
      "matrix-cell-*",
      "matrix-layer-header-*"
    ]
  },
  {
    "sec": "P8",
    "feature": "Watch a stand-up review for a milestone",
    "home": "Plan › Stand-up review ▾",
    "ids": [
      "gantt-watch-review-*",
      "matrix-watch-review-*"
    ]
  },
  {
    "sec": "P8",
    "feature": "The review dialog: file, covered tickets, voice",
    "home": "Same dialog, restyled",
    "ids": [
      "standup-review-dialog"
    ]
  },
  {
    "sec": "P8",
    "feature": "Stand-up settings: on/off, need all tickets, voice engine and voice, folder, generate for a milestone",
    "home": "Settings › Advanced › Stand-up review videos",
    "ids": [
      "settings-standup-*"
    ]
  },
  {
    "sec": "P9",
    "feature": "Feature today",
    "home": "New home",
    "ids": []
  },
  {
    "sec": "P9",
    "feature": "Open, close, switch tab",
    "home": "Review › Changes / Logs and checks; View › Changes and logs; status bar",
    "ids": [
      "engineering-drawer",
      "drawer-tab-git",
      "drawer-tab-audit",
      "engineering-drawer-close-btn"
    ]
  },
  {
    "sec": "P9",
    "feature": "Changed files; pick one; side-by-side differences; refresh",
    "home": "Changes tab",
    "ids": [
      "drawer-panel-git",
      "git-side-by-side-diff"
    ]
  },
  {
    "sec": "P9",
    "feature": "List of checked-version tags",
    "home": "Changes tab, left column \"Checked versions\"",
    "ids": [
      "git-stable-tag-*"
    ]
  },
  {
    "sec": "P9",
    "feature": "Log lines, including the last launch",
    "home": "Logs and checks tab",
    "ids": [
      "audit-logs-panel",
      "audit-logs-empty"
    ]
  },
  {
    "sec": "P9",
    "feature": "Context use bars per agent session",
    "home": "Logs and checks tab, \"How full each agent's memory is\", status tokens",
    "ids": [
      "audit-token-bar-*"
    ]
  },
  {
    "sec": "P9",
    "feature": "Usage and cost: totals, by kind of work, share on fallback models, fresh and resumed sessions, expected total",
    "home": "Usage and cost dialog",
    "ids": [
      "usage-panel",
      "usage-table-*",
      "usage-fallback-share",
      "usage-fresh",
      "usage-resumed",
      "usage-projection"
    ]
  },
  {
    "sec": "P10",
    "feature": "Feature today",
    "home": "New home",
    "ids": []
  },
  {
    "sec": "P10",
    "feature": "Edit code, JSON, TOML with highlighting",
    "home": "Unchanged",
    "ids": [
      "monaco-code-editor-view"
    ]
  },
  {
    "sec": "P10",
    "feature": "Save (button, Ctrl+S, ribbon); edited mark; \"Saved\"; language chip; path",
    "home": "Editor header (shared `FileHeader`) + File › Save",
    "ids": [
      "monaco-save-btn",
      "monaco-saved-badge",
      "monaco-editor-filepath"
    ]
  },
  {
    "sec": "P10",
    "feature": "Edit `.md` files",
    "home": "Document editor",
    "ids": []
  },
  {
    "sec": "P11",
    "feature": "Feature today",
    "home": "New home (E1)",
    "ids": []
  },
  {
    "sec": "P11",
    "feature": "Open Settings; Save everything; saved mark",
    "home": "Settings tab; one Save (E2)",
    "ids": [
      "activity-settings-btn",
      "settings-save-all-btn",
      "settings-saved-badge"
    ]
  },
  {
    "sec": "P11",
    "feature": "Choose the AI coding tool; set its path",
    "home": "AI tools card: Make default, Set the path…",
    "ids": [
      "settings-harness-select"
    ]
  },
  {
    "sec": "P11",
    "feature": "Local model addresses; check one",
    "home": "AI tools card › Local model server",
    "ids": [
      "settings-endpoint-row-*",
      "settings-check-endpoint-*",
      "settings-endpoint-check-result"
    ]
  },
  {
    "sec": "P11",
    "feature": "Planning and building models",
    "home": "Who does what",
    "ids": [
      "settings-planning-model-select",
      "settings-execution-model-select"
    ]
  },
  {
    "sec": "P11",
    "feature": "Tier names (aliases)",
    "home": "Folded into Who does what rows",
    "ids": [
      "settings-alias-*"
    ]
  },
  {
    "sec": "P11",
    "feature": "Roles: model and fallback per role",
    "home": "Who does what",
    "ids": [
      "settings-role-*",
      "settings-role-model-*",
      "settings-role-fallback-*"
    ]
  },
  {
    "sec": "P11",
    "feature": "Fallback rules: add, remove, mode",
    "home": "\"When usage runs out\" column; More fallback rules",
    "ids": [
      "settings-fallbacks-table",
      "settings-fallback-add",
      "settings-fallback-remove-*",
      "settings-fallback-mode-*"
    ]
  },
  {
    "sec": "P11",
    "feature": "Refresh the model list; checked mark",
    "home": "Check again; Settings overflow",
    "ids": [
      "settings-refresh-models-btn",
      "settings-models-verification-badge"
    ]
  },
  {
    "sec": "P11",
    "feature": "Allowed and blocked model lists; custom list command; effective pool",
    "home": "Advanced › Model list rules",
    "ids": [
      "settings-models-allowed",
      "settings-models-denied",
      "settings-models-list-cmd",
      "settings-effective-models-pool"
    ]
  },
  {
    "sec": "P11",
    "feature": "Context limits per model",
    "home": "Advanced › Context limits",
    "ids": [
      "settings-limit-*"
    ]
  },
  {
    "sec": "P11",
    "feature": "Spending cap: set, no limit, spent, state; cost tracking",
    "home": "Spending",
    "ids": [
      "settings-run-cap*",
      "settings-cost-tracking*"
    ]
  },
  {
    "sec": "P11",
    "feature": "Cap per agent session",
    "home": "Spending",
    "ids": [
      "settings-runner-budget"
    ]
  },
  {
    "sec": "P11",
    "feature": "Approve the planner's cap proposal; pending requests",
    "home": "Spending; Needs-you",
    "ids": [
      "settings-budget-approve-proposal",
      "budget-request-*"
    ]
  },
  {
    "sec": "P11",
    "feature": "Prices: source, address, per-role in and out prices, \"none\", refresh, save",
    "home": "Spending › Prices",
    "ids": [
      "settings-pricing-*",
      "pricing-*"
    ]
  },
  {
    "sec": "P11",
    "feature": "Permissions: mode; allowed commands add and remove; project and user rows; reviewers",
    "home": "What agents may run",
    "ids": [
      "settings-permission-*",
      "settings-reviewers-*"
    ]
  },
  {
    "sec": "P11",
    "feature": "Tools the agents get",
    "home": "What agents may run",
    "ids": [
      "settings-harness-tools"
    ]
  },
  {
    "sec": "P11",
    "feature": "Flow templates: list, apply, export, import, save current, keep in this project, attribution, \"applies on next start\"",
    "home": "How work flows",
    "ids": [
      "workflow-*"
    ]
  },
  {
    "sec": "P11",
    "feature": "How work is checked; session reuse; lean start; specification file path",
    "home": "How work flows",
    "ids": [
      "settings-planning-test-strategy",
      "settings-runner-session-reuse",
      "settings-harness-lean",
      "settings-planning-spec-path"
    ]
  },
  {
    "sec": "P11",
    "feature": "Prompts: list by group with state; open; edit; save; show changes; restore one; restore all",
    "home": "Prompts; Settings overflow \"Restore all…\"",
    "ids": [
      "prompt-*"
    ]
  },
  {
    "sec": "P11",
    "feature": "Agent role files: pick, edit, save",
    "home": "Advanced › Agent role files",
    "ids": [
      "settings-agent-spec-*"
    ]
  },
  {
    "sec": "P11",
    "feature": "Step editor: planning and building machines, table and diagram modes, policy, add and remove a step, step options (kind, role, scope, rounds, on fail, when exhausted, description)",
    "home": "Advanced › Step editor",
    "ids": [
      "sm-*"
    ]
  },
  {
    "sec": "P11",
    "feature": "Extra instructions and tools (skills, MCP)",
    "home": "Advanced, shown when detected",
    "ids": [
      "settings-skill-*",
      "settings-mcp-*"
    ]
  },
  {
    "sec": "P11",
    "feature": "Window: size, remember position, reopen maximised",
    "home": "Window",
    "ids": [
      "settings-section-window"
    ]
  },
  {
    "sec": "P12",
    "feature": "Feature today",
    "home": "New home (D)",
    "ids": []
  },
  {
    "sec": "P12",
    "feature": "Name, folder, three answers",
    "home": "Screen 2",
    "ids": [
      "wizard-project-name",
      "wizard-workspace-root",
      "wizard-q1-user",
      "wizard-q2-workflows",
      "wizard-q3-constraints"
    ]
  },
  {
    "sec": "P12",
    "feature": "AI tool, planning and building models, summary",
    "home": "Screen 3 summary card and Advanced",
    "ids": [
      "wizard-harness-select",
      "wizard-planning-model-select",
      "wizard-model-summary",
      "wizard-ai-summary"
    ]
  },
  {
    "sec": "P12",
    "feature": "Permissions choice with explanation",
    "home": "Screen 3, three radio cards",
    "ids": [
      "wizard-permission-card",
      "wizard-agents-may-run",
      "wizard-run-without-asking-toggle",
      "wizard-permission-explanation"
    ]
  },
  {
    "sec": "P12",
    "feature": "Flow template with description",
    "home": "Screen 3 › Advanced",
    "ids": [
      "wizard-workflow-*"
    ]
  },
  {
    "sec": "P12",
    "feature": "How work is checked (tests first, or real-app checks only)",
    "home": "Screen 3 › Advanced, radio pair \"How work is checked\" (add to D)",
    "ids": [
      "wizard-test-strategy",
      "wizard-test-strategy-*"
    ]
  },
  {
    "sec": "P12",
    "feature": "\"Split a broad request into parts first\" switch with its note",
    "home": "Screen 3 › Advanced, checkbox, on by default (add to D)",
    "ids": [
      "wizard-due-diligence-toggle",
      "wizard-due-diligence-notice"
    ]
  },
  {
    "sec": "P12",
    "feature": "\"Let the planner read your description and say what it understood\"",
    "home": "Screen 2, a low-key link under the answers: \"Check my description\"; the reply shows in a card, rendered (add to D)",
    "ids": [
      "wizard-dispatch-planning-btn",
      "wizard-planning-response"
    ]
  },
  {
    "sec": "P12",
    "feature": "Write the plan; progress; continue after a failure",
    "home": "Screen 4",
    "ids": [
      "wizard-generate-spec-btn",
      "wizard-plan-progress",
      "wizard-plan-error",
      "wizard-plan-continue",
      "wizard-plan-pending"
    ]
  },
  {
    "sec": "P12",
    "feature": "Plan numbers; milestones; tickets with \"done when\"",
    "home": "Screen 5",
    "ids": [
      "wizard-plan-stats",
      "wizard-milestone-*",
      "wizard-slice-list",
      "wizard-slice-toggle-*",
      "wizard-slice-criteria-*"
    ]
  },
  {
    "sec": "P12",
    "feature": "Plan warnings",
    "home": "Screen 5, an inline `needsYou` box above the tickets: \"2 things to look at\" (add to D)",
    "ids": [
      "wizard-plan-warnings",
      "wizard-plan-warning-*"
    ]
  },
  {
    "sec": "P12",
    "feature": "Read the generated specification",
    "home": "Screen 5 › \"Read the full specification\", rendered",
    "ids": [
      "wizard-prd-preview"
    ]
  },
  {
    "sec": "P12",
    "feature": "Change the technology and plan again",
    "home": "Screen 5 link",
    "ids": [
      "wizard-stack-change*"
    ]
  },
  {
    "sec": "P12",
    "feature": "What the project needs on this computer",
    "home": "Screen 5",
    "ids": [
      "wizard-prerequisites*"
    ]
  },
  {
    "sec": "P12",
    "feature": "Spending cap: suggested, another amount, no limit",
    "home": "Screen 5 radio cards",
    "ids": [
      "plan-budget-*"
    ]
  },
  {
    "sec": "P12",
    "feature": "Suggestions: sharper wording, edge cases, checks; skip",
    "home": "Screen 2 interstitial; Screen 5 \"Tighten the plan\"",
    "ids": [
      "wizard-rewrite-*",
      "wizard-edge-*",
      "wizard-check-*",
      "wizard-checks-confirm",
      "wizard-skip-suggestions",
      "wizard-suggestions-*"
    ]
  },
  {
    "sec": "P12",
    "feature": "Create; create without starting; errors",
    "home": "Screen 5 footer",
    "ids": [
      "wizard-create-btn",
      "wizard-just-create-checkbox",
      "wizard-create-error",
      "wizard-create-hint"
    ]
  },
  {
    "sec": "P12",
    "feature": "Back, Next, step marks",
    "home": "Frame",
    "ids": [
      "wizard-back-btn",
      "wizard-next-btn",
      "setup-wizard-stepper"
    ]
  },
  {
    "sec": "P12",
    "feature": "Import: scan a folder; what was found (stack, commands, tests, checks, tool note); errors",
    "home": "Screen 2 import variant",
    "ids": [
      "wizard-import-*"
    ]
  },
  {
    "sec": "P13",
    "feature": "Feature",
    "home": "Home",
    "ids": []
  },
  {
    "sec": "P13",
    "feature": "Formatted text in every **Render** row of H1",
    "home": "as listed",
    "ids": []
  },
  {
    "sec": "P13",
    "feature": "Diagrams drawn in every Editor, Field and Render place; themed; lazy; error state",
    "home": "J",
    "ids": []
  },
  {
    "sec": "P13",
    "feature": "Document editor with Source, Live preview and Reading",
    "home": "I1",
    "ids": []
  },
  {
    "sec": "P13",
    "feature": "Reveal rules for every construct in I2",
    "home": "I2",
    "ids": []
  },
  {
    "sec": "P13",
    "feature": "Task boxes clickable; table toolbar; link card; find and replace",
    "home": "I4–I8",
    "ids": []
  },
  {
    "sec": "P13",
    "feature": "File › Show as, Find; the Format tab; all shortcuts in I7",
    "home": "M",
    "ids": []
  },
  {
    "sec": "P13",
    "feature": "Specification view on the real file with the plan rail",
    "home": "H1 row 1",
    "ids": []
  },
  {
    "sec": "P13",
    "feature": "Editors for prompts and role files; the compact Field in every note box",
    "home": "H1",
    "ids": []
  },
  {
    "sec": "P13",
    "feature": "Unsaved-changes guard and \"changed on disk\" notice for files",
    "home": "I1",
    "ids": []
  },
  {
    "sec": "P14",
    "feature": "Feature",
    "home": "Home",
    "ids": []
  },
  {
    "sec": "P14",
    "feature": "The system folder dialog at every place a folder is chosen; the typed path only behind \"Type a path instead\" / Advanced",
    "home": "Q1",
    "ids": []
  },
  {
    "sec": "P14",
    "feature": "After choosing: not writable, already PRISM, git without PRISM, not empty, empty, gone",
    "home": "Q2",
    "ids": []
  },
  {
    "sec": "P14",
    "feature": "A folder or repository with PRISM opens as it is: Found moment, tickets Done from the plan, header state from the plan, recent projects",
    "home": "R",
    "ids": []
  },
  {
    "sec": "P14",
    "feature": "Newer / older project format; missing tools, tool or model on this computer",
    "home": "R5",
    "ids": []
  },
  {
    "sec": "P14",
    "feature": "Three start cards with the computer check folded in",
    "home": "S1",
    "ids": []
  },
  {
    "sec": "P14",
    "feature": "Paste a link (checked as typed) or pick from my repositories (GitHub CLI: ready, missing, signed out)",
    "home": "S2",
    "ids": []
  },
  {
    "sec": "P14",
    "feature": "Copy with progress and Cancel; sign-in and other failures with what to do",
    "home": "S3",
    "ids": []
  },
  {
    "sec": "P14",
    "feature": "After the copy: What to do next, or open the PRISM project it contains",
    "home": "S4, S5",
    "ids": []
  },
  {
    "sec": "P14",
    "feature": "Today's import scan and findings (`wizard-import-*`) on the Bring-in path's own screen (replaces the P12 row \"Import: scan a folder\" target \"Screen 2 import variant\")",
    "home": "S5",
    "ids": []
  },
  {
    "sec": "P14",
    "feature": "Add features: six entry points; Describe with queued notes; Planning; Review with the new milestone, Builds-on links, specification section, cap raise, warnings, suggestions; add now or later; safe point while building",
    "home": "T",
    "ids": []
  }
];
