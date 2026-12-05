# PRISM UI guide

For people who change `ui/src`. The app is React 18 and MUI 6, run in a Tauri window (and, for the tests, in a browser preview). This guide says what the rules are; the code says how. If the two disagree, fix whichever is wrong.

## 1. The shell and the 122 px chrome budget

The fixed chrome at 1280 x 800 is **122 px** and no more:

| Row | Height | What it holds |
|---|---|---|
| Tab row | 40 px | project switcher, search box (Ctrl+P, and Ctrl+K outside an editor), the ribbon tabs, the needs-you bell, the theme switch |
| Command row | 60 px | the commands of the open tab, with small group labels under them |
| Status bar | 22 px | neutral facts (AI tool, counts, usage, checked version, the Changes and logs toggle); collapses to icons below 1000 px |

Everything else belongs to the work area: the run header, the views (Board, Activity, Specification, Timeline, Coverage), the Project panel on the left, Details or Needs you on the right, the Changes and logs drawer at the bottom. `e2e/ribbon-nav.ts` has `assertChromeBudget`, which tests call after anything that could add chrome. A new row, banner or toolbar goes inside the work area, never above or below the three rows above.

The 122 appears in `prism.config.toml` (`[ui] chrome_budget_px`), the config defaults in Rust and the e2e titles. Change them together.

## 2. Tokens and the theme

All colour, type, spacing, radius, elevation and motion values live in `ui/src/theme/tokens.ts` (`PRISM_TOKENS`, light and dark). Components never write a colour, a pixel font size or a shadow by hand:

- inside a component, read the theme: `sx={(t) => ({ color: t.prism.text.secondary })}`;
- from a module-level map or a string border, use the CSS variables: `STATUS_VAR.error.fg` is `var(--prism-status-error-fg)`;
- `FacetTokens` (`facetTheme.ts`) is the older flat object some views still take as a `tokens` prop. It is built from the same tokens. New code uses `theme.prism`.

`npm run lint:style` (part of `npm run build`) fails on a hex colour, a font size under 12 px, or `innerHTML` and its relatives outside `ui/src/markdown/`. Its allow-list, `scripts/ui-style-allowlist.json`, is **empty and must stay empty**: the lint fails when it has an entry. `e2e/style-lint.spec.ts` checks that too.

Status colours (`needsYou`, `waiting`, `usage`, `ok`, `error`, `running`) each have `fg`, `bg`, `border`, `solid` and `onSolid`. Use `fg` for text and icons on any surface, `bg` and `border` for a tinted box, `solid` and `onSolid` for a bar or a strong button. Contrast is tested in `e2e/theme-contrast.spec.ts`; a new token pair needs a row there. Dark mode's primary hover is `#3F6DE3` (white on it is 4.66:1).

Dialogs, menus and popovers are styled once in the theme (`facetTheme.ts`): the panel colour with a 1 px border, no elevation overlay, a title bar, 16 x 24 px content padding. Do not restyle them per component.

## 3. Components worth knowing

- `shell/Ribbon.tsx`, `RibbonTabs.tsx`, `commands.ts`: the ribbon and its command registry (section 4).
- `shell/RunHeader.tsx`, `runHeadline.ts`: the run header (section 5).
- `panels/NeedsYouPanel.tsx`, `RequestCard.tsx`, `needsYouModel.ts`: every request that waits for the person, one card each.
- `board/KanbanBoard.tsx`, `TicketCard.tsx`, `CardMenu.tsx`: the Board. A card is a labelled group, not a button, because it holds real buttons. Enter or Space on a focused card opens Details; Shift+F10, the Menu key or the "..." button opens its menu.
- `InspectorPanel.tsx`, `TicketDetailSections.tsx`: Details. Closed disclosures hold the internal facts.
- `models/ModelPicker.tsx`: the one place a model is chosen. The button's name starts with what it shows and then says what it is for.
- `settings/`: Settings. Seven sections (AI tools and models, Spending, What agents may run, How work flows, Prompts, Window, Advanced), one Save. `Disclosure` (in `SettingsParts.tsx`) is a closed section.
- `wizard/`, `increment/`: the new-project wizard and "Add features". They share `PlanProgress.tsx`.
- `common/`: `EmptyState`, `LoadingState`, `InlineError`.
- `BusyButton.tsx`: any action that takes more than a moment. A spinner in the button, the button disabled, the label changed ("Creating...").

## 4. The command registry and the ribbon

`buildCommands(ctx)` in `shell/commands.ts` is the single list of commands. The ribbon, its overflow menu, the command palette and the shortcuts all read it, so a command is described once: `id`, `label`, `icon`, `category`, `kind` (`button`, `toggle` or `menu`), `places` (which tab and group it sits in, and how eagerly it keeps its label when the row is narrow: `keep`, `low`), `enabled` with a `disabledReason`, an optional `shortcut` and `badge`, and `run`.

Rules:

- Every command renders `data-cmd="<id>"`. Tests find commands by that, not by position. A `testid` is kept only where an old test id still has users.
- A disabled command stays focusable and says why in its tooltip.
- Labels are sentence case verbs. An ellipsis means the command asks for more before it acts.
- The ribbon is a roving-tabindex toolbar: one Tab stop, arrows move, Home and End jump, Enter runs. Do not add `tabIndex` by hand.
- A new command goes in the registry first. If it is not there, the palette and the shortcut list do not have it. `e2e/ribbon.spec.ts` lists the ids the registry must contain.
- The Ticket, File and Format tabs are contextual: they show while a ticket is selected or a document can be edited.

## 5. The run header

`runHeadline.ts` is a pure function of what the app knows: the run phase, the active steps, the needs-you list, usage waits and the plan. The first match wins: lost contact, needs you, waiting for usage, starting, building, pausing, paused, finished, not started (with "new work is ready" before not started). It returns the state word, a sub line, the "Now" lines, the primary button, the optional secondary one and the "..." menu. `RunHeader.tsx` only draws it.

- Add a state in `runHeadline.ts` and cover it in `e2e/run-headline.spec.ts`; do not branch on the phase inside the component.
- The header's text block is a polite live region (`role="status"`, `aria-live="polite"`), so a screen reader hears the word change and nothing else.
- "New work is ready" comes from the plan: the newest milestone's tickets are all queued while everything outside it is done. An in-session marker from "Add features" is used when there is one, so the header is right after a restart too.
- "Blocked" is never a word the header says.

## 6. Panels, Details and the Project panel

- The right-hand slot holds one thing: Details (a ticket is selected) or Needs you. The bell and the status bar count open the panel; Esc closes it.
- Details leads with "What is happening now" and "Who builds it", then the description and "Done when". Everything internal (sessions, owned files, work folder path) is in closed disclosures.
- The Project panel (Ctrl+B outside an editor, Ctrl+Alt+B always) has Plan and Files. A double-click on a file opens it and puts the caret in it.
- A panel never shows a state id. Use `ui/src/utils/words.ts`.

## 7. Editors

- Markdown files open in the document editor (`editor/MarkdownFileEditor.tsx`): Source, Live preview and Reading, with the Format and File tabs. The same editor is the Specification view. A compact version (`markdown/MarkdownField.tsx`) is every note box.
- Other files open in Monaco (`CodeEditorView.tsx`). Both editors stay mounted while another tab shows, so unsaved edits survive, and both report unsaved edits through `handleDirtyChange`. Closing a tab, switching project, closing the window or leaving Settings with unsaved edits asks Save, Discard or Stay (`fileEditors.ts` lets that dialog save a buffer).
- Rendered text (notes, replies, the specification) goes through `markdown/`: markdown-it, then DOMPurify, then the code highlighter, with Mermaid for diagrams, all in a lazy chunk. **`innerHTML` and its relatives are allowed only in `ui/src/markdown/`**, where every string is sanitised first. Raw HTML in a document is shown as text, never run.
- Links in rendered text open in the system browser through `urlPolicy.ts`; only http, https and mailto leave the app.

## 8. Errors, empty and loading states

One pattern, from `common/`:

- `InlineError` shows an alert icon, one plain sentence, one suggestion, optional buttons, and the raw text behind a closed "Details". Feed it `error` (with `doing`, which finishes "Something went wrong while ...") or ready-made `words`. Its box has `role="alert"`. Every failed action in Settings, the wizard, the board and the header uses it.
- `utils/errorWords.ts` turns the backend's text into the sentence and the suggestion (sign-in, not found, usage limit, network, permission, git lock, invalid plan, damaged project, timeout). Add a case there, with a row in `e2e/error-words.spec.ts`, rather than writing a sentence in a component.
- `EmptyState` says what is missing and offers the one next step. `LoadingState` is a polite status with a spinner.
- A field-level validation message (a number out of range) may stay a small line under its field; an action that failed may not.

## 9. Wording

The words are a contract, tested by `e2e/wording.spec.ts`. The table is `GLOSSARY` in `ui/src/utils/words.ts`:

- Say **project, ticket, step, milestone, build, AI coding tool, model, specification, plan, Board, Activity, Timeline, Coverage, Details, Changes and logs, Needs you, stuck, checked version, spending cap, usage, checks, note for the planner, Add features, copy, repository**.
- Do not say workspace, slice, harness, PRD, wave, verified, escalate, increment, extend, DAG, worktree, MCP, Kanban, Gantt, Inspector, clone, repo or credentials in the default UI. They may appear in a tooltip, in a closed "Details", or under Settings > Advanced.
- No raw state ids (`make_it_red`), config keys (`planning.spec_path`) or snake_case. `words.ts` maps ids to words: `stepWords` ("writing code"), `stepNoun` ("Write code"), `ticketStatusWord`, `RUN_PHASE_WORD`, `harnessWords`, `promptStatusWords`, `permissionModeWords`, `originWords`. The order for a step is the workflow's own label, then the table, then the id with spaces.
- Sentence case everywhere: headings, buttons, tabs, menu items. Buttons are verbs. No "please", no exclamation marks. Numbers before nouns ("3 requests"). Times on the user's clock; durations as "3 min".
- Text a person or an agent wrote (documents, notes, file differences, log text) is theirs and is not checked.
- The spec heading for new work is `## vX.Y.0: label` (the version of the new milestone), in the prompt and in `increment.rs`.

To change the banned list, edit `BANNED` in `e2e/wording.spec.ts` and `GLOSSARY` together. The spec's allow-list (`ALLOW`) is short on purpose: Settings > Advanced, elements whose test id ends in `-details`, and text a person wrote.

## 10. Accessibility

WCAG 2.1 AA. Applied in every change, and tested by `e2e/a11y.spec.ts` (axe, `@axe-core/playwright`, every main view, panel, dialog, wizard step and Settings section, in light and dark, no serious or critical finding):

1. Every control has a name: a visible label, `aria-label` or `aria-labelledby`. An icon-only button has an `aria-label` and a tooltip. A name must start with, or contain, the text the control shows (axe `label-content-name-mismatch`).
2. A form control has a real `<label>` (or `htmlFor`/`aria-label`); a MUI `Select` needs `labelId` or `SelectDisplayProps['aria-label']`.
3. Status is an icon **and** words. Colour only reinforces. Never put a state in a colour alone.
4. Live regions: the run header (polite), inline errors (`role="alert"`), toasts and notices (`role="status"`), plan progress (polite).
5. Everything with a hover or right-click action has a keyboard path: the card menu (Shift+F10, the Menu key, the "..." button), the model's reason (visible text in Details), the ribbon, the palette.
6. Dialogs trap focus, start on the first field or the primary button, return focus to what opened them, and close with Esc (the wizard asks first if there is something to lose). MUI `Dialog` does this; do not turn it off.
7. Focus rings are always visible. Targets are at least 24 x 24 px, 28 px or more on the main paths. Text is at least 12 px.
8. Reduced motion is respected (`prefers-reduced-motion`).
9. Tab is never trapped; it leaves every panel.
10. Text on a surface meets 4.5:1. Placeholders count: use `text.secondary`, not `text.disabled`.

## 11. Testing

Two layers, plus Rust.

**Playwright** (`e2e/`, run with `npx playwright test`, which serves the built app from `dist/` through `npm run preview`; run `npm run build` first). The browser preview has a fake backend in `ui/src/api/prismClient.ts` with named scenarios (`?preview=cards|needs|building|usage|paused|finished|spendcap|noplan|recents|...`) and hooks (`window.__PRISM_PREVIEW_*`, `__PRISM_PICK_FOLDER`). A feature that shows only in some state needs a scenario there. Helpers: `ribbon-nav.ts`, `settings-nav.ts`, `wizard-nav.ts`. Specs worth knowing:

- `surfaces.ts` is the list of every view, panel, dialog, wizard step and Settings section. `wording.spec.ts` and `a11y.spec.ts` walk it; add a surface there and both check it.
- `parity.spec.ts` walks the feature-parity checklist (`parity-rows.ts`, from the redesign spec's section P): each row's control must be reachable in its new home, or be named by another spec that asserts it, or be listed as real-app-only with the UAT scenario that covers it. A row with no home fails.
- `settings-design.spec.ts` covers Settings > How work flows > "How apps look" (`[design]`: the guide choice, path rules, the phone pass, Save and Open the guide). The preview mirrors the saved section into its `prism.config.toml`, readable through `window.__prismPreviewDisk`.
- `theme-contrast.spec.ts`, `error-words.spec.ts`, `run-headline.spec.ts`, `ribbon.spec.ts` guard the rules above.
- Tests find things by `data-testid` and `data-cmd`, never by position or colour. New controls get a test id named for what they are.

**UAT** (`scripts/uat/`, Python and tauri-driver on Xvfb against `target/release/prism-desktop`): scenarios that need the real window, folder dialog, processes or git. UAT-R01..R03 (recovery), G01..G02 (git), E01..E03 (modalities) and U01..U10 (the desktop UI) are local and use stub agents; UAT-H and UAT-M call real models and are run only by hand. A feature a browser cannot reach (the system folder dialog, opening the app, copying a repository) is covered by a UAT scenario, and `parity.spec.ts` names which. Run some with `python3 scripts/run_uat_matrix.py --only UAT-U01 UAT-U02` (after `npm run build` and `cargo build --release --workspace`); never name an H or M scenario unless you mean to spend real model time.

**Rust**: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`. Use rustup's toolchain (`export PATH=$HOME/.cargo/bin:$PATH`); the system rustc is too old. Every child process goes through `process_util::command`. Prompts live in markdown under `.prism/prompts/`, every placeholder documented in `.prism/prompts/README.md`.

Before a commit that touches `ui/src`: `npm run build` (this runs the style lint and `tsc`), then the specs that touch what you changed; before a release, the whole suite with `--repeat-each=3`.

## 12. Responsiveness

Every backend command that touches disk, git, the network or a process is `async` and runs off the window's thread. The window polls the run, board and activity every 1.5 s while building and 4 s otherwise; the git report is read only while the Changes tab is open (at most every 10 s). App-side git reads use `--no-optional-locks`. The model list shows what is known at once and looks for new models in the background. The first paint shows a spinner ("Loading your project...") until the first snapshot arrives. Anything that takes more than a moment uses `BusyButton`.

## 13. House style

The house style for every GUI PRISM has or builds. The guide for built apps carries it as UI-100 to
UI-106 in `.prism/design/prism/ui-guide.md`. In PRISM's own window it means:

- **Dense.** 13 px text, rows 24 to 32 px, 28 px controls, no large heading over each view.
- **Status colours.** Done green, running yellow (amber in dark), needs you and failed red (both need
  the person; the icon, the word and a badge naming the reason tell them apart), queued grey, usage
  purple. Never colour alone. Needs-you items sort first, then failed, running, waiting, done.
- **Plain words.** Steps read "Writing tests", "Making it pass", "Reviewing", "Waiting for you";
  never `tdd-red`, ticket ids or enum names in the default view.
- **Hidden machinery.** Model names and pickers sit behind "Show advanced choices"; the default
  reads "Auto". Raw config, token formulas and log text go behind a closed "Details".
- **No command line.** Signing in to an AI tool is a button, the browser, an optional "Paste the
  code" box, then "You're signed in". Errors are one sentence and one button.
- **Collapsing.** Runs, phases and long lists collapse; finished ones start closed, active, failed
  and queued ones open.
- **Home dashboard.** With several projects or sessions open: one card each (state, current task
  and step in plain words, done/total, cost today, last activity, context use), sorted as above,
  with filter chips and search.
- **Input.** Enter sends, Shift+Enter or Ctrl+J adds a line; typing while work runs is queued
  ("Queued – read at the next step"); Esc never stops work.
- **Task menus.** Right-click and a "..." button on every task: View conversation, Give feedback,
  Status & history, Move / Approve / Reject / Retry / Run now, Open check log.
- **Progress.** Schedules show start, original and current estimate, actual and slip, from the
  clock; test screenshots are grouped per run and bordered by pass or fail.

Where the window does not do one of these yet, it is a gap to close, not a reason to change the
rule.
