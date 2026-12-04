# PRISM prompt templates

Everything PRISM says to an agent is read from these files (and from `.prism/agents/*.md`, the
role instructions) every time an agent is dispatched. Edit them freely: the next dispatch uses
your text. Nothing an agent reads is built into the program.

- A file that is missing or empty is written again from the factory default the next time the
  workspace is opened, validated or needs it, and the run says so.
- A file you edited is never overwritten, except when you ask: `prism prompts restore <file>` (or
  "Restore factory default" in Settings).
- PRISM records the hash of every factory file it writes (`.prism/state/factory-hashes.json`). When
  a new PRISM version changes a factory file you never edited, the file is upgraded when the
  workspace is opened (the run says which files); an edited file is kept.
- `prism prompts list` shows which files are `default`, `outdated default (will upgrade)`,
  `modified` or `custom`; `prism prompts diff <file>` shows your changes.

## Syntax

- `{{name}}` is replaced by a value. A name PRISM does not know stays visible in the prompt and
  is reported once per run as a warning.
- `{{#if name}} ... {{else}} ... {{/if}}` keeps the first part when the value is not empty.
- `{{#each name}} ... {{/each}}` repeats for every item of a list. Inside, `{{item}}` is the item,
  `{{index}}` its position starting at 1, and an item's own fields are available by name.
- `{{> folder/file}}` includes another template.
- A line holding only `{{#if ...}}`, `{{else}}`, `{{/if}}`, `{{#each ...}}` or `{{/each}}` leaves
  no empty line behind.
- `\{{` writes a literal `{{`.

In the `key: text` files a key that has no line is shown as the bare key, so a deleted line is
visible rather than silent; `\n` is a line break and `\s` a leading space.

Keep the signal format (the JSON line with `"signal"`) in the files that have it: PRISM only
understands an agent that ends with it. `prism init` warns when it is gone.

## The UI guide values

`design_guide` is the path of the UI guide inside the agent's checkout, empty when the project has
none (`[design]` in `prism.config.toml`, `.prism/design/README.md`); every UI line disappears when
it is empty. `design_prism` is on when the guide is PRISM's own, whose rules have ids (`UI-33`).
`design_phone` is on when reviews also include the phone-width pass (`[design] phone`). They are
set for the prompts that build, review or plan UI (`slice/frame.md`, `milestone/verify.md`,
`acceptance/walkthrough.md`, `planner/intervention.md`, `plan/outline.md`, `plan/area.md`,
`plan/spec-design.md`) and only for graphical-app projects.

## Code navigation values and the `[nav]` section

`nav` is off by default. It is on for a ticket whose `prompt_flags` (set by the planner) include
`nav`, when code navigation is on for the project (`[nav] enabled`, default true), and turns the
`shared/nav.md` lines on in that ticket's `slice/frame.md` and in a `planner/intervention.md` about
it. `nav_bin` is the
full path of the `prism` program the agent runs (`"{{nav_bin}}" nav def <name>`); PRISM allows
`prism nav` for every harness, so agents are not asked to approve it.

```toml
[nav]
enabled = true                  # false: no prompt lines, `prism nav` answers "turned off"
answer_tokens = 1500            # cap of one answer
provider = "my-nav --stdio"     # optional: exact answers from your own tool; empty = built-in only
# rg_path = "/opt/mine/rg"      # optional: your own ripgrep, used after PRISM's own and before PATH
# ctags_path = "/opt/mine/ctags" # optional: your own universal-ctags, same order
```

`prism nav` uses ripgrep (else `git grep`) and universal-ctags (else a built-in scanner); both are
optional. Releases bundle them (`tools/` next to `prism`, or `prism-rg` and `prism-ctags` next to the
desktop app); a build without them can download the pinned build into PRISM's own folder
(Settings › AI tools › Code navigation; `tools/manifest.toml` has the versions, URLs and SHA-256).
Order: bundled, downloaded (`<app data>/prism/tools/<version>`), `[nav] rg_path` / `ctags_path`, `PATH`,
fallback; `prism doctor` shows which one is in use. Nothing is installed system-wide. `nav map [dir] [--depth n]` lists the folders of
Git's tree with file counts (it works in a sparse ticket folder); `prism context show <path>[:a-b]` prints part
of a file, capped, and reads it through Git when a sparse folder does not hold it. In a scoped ticket
(`PRISM_SCOPE`, or `--scope <id>`) results outside the scope are counted, not shown ("N more outside this
ticket's scope", the `nav_outside_scope` entry of `board/records.md`), and `context show` refuses a path
outside it (`context_refused`) with the way to ask for it: end with `escalate_to_planning` and the reason
`scope_too_narrow: <paths>`. PRISM turns that reason, or a second put-back of the same ticket by the
changed-paths guard, into one Needs-you card (`board/human-request.md`, `is_scope`): "Widen the scope" adds the
paths to the scope file (`change` after the guard, `read` after a request) and commits it; "Keep it narrow"
tells the agent. Their wording is the `scope_*`, `human_*_scope*` and `attempt_scope_too_narrow` entries of
`board/records.md` (placeholders `count`, `path`, `paths`, `scope`, `tier`, `why`, `verb`, `extra` (the person's own words), `sparse`, `problem`, `reason`, `ticket`). Every call is logged in
`.prism/state/nav-log.jsonl` (ticket, step, command, backend, results, tokens, milliseconds).

**The provider.** `provider` is a command template. PRISM replaces `{verb}`, `{name}`, `{root}`,
`{commit}` and `{path}` in it; a template that never writes `{verb}` gets
`nav <verb> <name> --root <root> --commit <sha> [--path <dir>] --json` appended. The program runs
once per call (20 second limit) in the checkout and prints exactly one JSON object on stdout:

```json
{ "provider": "my-nav 0.3 (clangd)", "exact": true,
  "results": [ { "path": "src/a.c", "line": 12, "kind": "fn", "text": "int open(void)" } ],
  "more": 0 }
```

`path` is relative to the checkout, `line` starts at 1 (0 = whole file), `kind` is `fn`, `type`,
`macro`, `module`, `var`, `ref`, `call` or `include`, `text` is the line or signature, `more` counts
results the provider left out. PRISM applies the folder filter, the cap and the log, and labels the
answer `source: provider <provider> (exact)`. Exit code 3 ("cannot answer this"), any other failure,
invalid JSON or the time limit makes PRISM answer with the built-in backend and say so on the first
line. PRISM never installs, starts or configures a provider. Language servers found on the computer
(typescript-language-server, rust-analyzer, csharp-ls, clangd, pyright) are only reported, as
"available for exact navigation (later)".

## The five sections

Every prompt an agent works from follows one plain convention, labels on their own line (not XML
tags, not strict YAML) in this order:

```
role:                 who the agent is in this step and its expertise; the role file from .prism/agents/
intent_and_context:   the product ({{project.summary}}), the subject, unattended run (ask nothing)
task:                 the complete job and what "done" means (criteria, owned paths, gates, ticket thread)
guardrails:           the constraints, one short plain sentence each (shared/rules.md)
output_format:        "the last line must be exactly one JSON signal", then one example per valid signal
```

Write each line as a short plain sentence, not packed telegraph style (`a | b | c`): small local
models follow plain sentences more reliably. Keep the exact one-line JSON examples, since models
copy them. A line earns its place only when it changes what agents do; the size of every role's
prompt is pinned by `prompt_budget_per_role` in `src/runner.rs` (run it with `-- --nocapture` to
see the sizes, and `PRISM_PRINT_PROMPTS=1` to see the prompts). After a run, `python3 scripts/retro.py <workspace>` (a developer
script, not part of PRISM) counts denials, repeated commands and tokens per prompt hash and per
optional piece shown, to decide which lines to keep. Multi-line data (the ticket thread, gate output) simply follows
under its label. Keep text terse: prompts are paid for on every dispatch. The short injected notes
(`notes/*`, `probe/*`) do not need the labels. A role file starts with the role itself (who you are,
your expertise); the frame supplies the label, so do not repeat the signal format or the shared
rules in it. `{{project.summary}}` is the planner's `project_summary` stored in
`.prism/tickets-dag.json`; plans that predate it give the project name.

## Files and their placeholders

| File | Used for | Placeholders |
| --- | --- | --- |
| `slice/frame.md` | prompt of a fresh agent step | `project.summary`, `ticket.id`, `ticket.title`, `state.id`, `state.label`, `role`, `domain_profile`, `layers` (these last three are set but unused by default), `description`, `criteria` (list), `owned_paths`, `spec_path`, `check` (list, one command per line, never joined with `&&`: this step's own commands, else the ticket's `gate_commands`, else the flow's merge gate; empty for a test author), `must_fail_commands` (list), `visual_check`, `note`, `thread`, `agent_spec`, `can_regress`, `is_review` (on for a review step: the build-only lines are left out), `is_rework` (a build step that already ran for this ticket: the advance example asks for `same_failure_as_last`), `regress_target`, `design_guide`, `design_prism`, `design_phone`, `nav`, `nav_bin`, `setup` (the ticket's `prompt_flags` include `setup`: how to register a setup command), `is_test_author` (the red step: its stop line is about failing tests), `regress_targets` (list: the earlier steps of the flow this step may send work back to, one `regress` example each), `test_change` (the ticket's `prompt_flags` include `test_change`, set by PRISM on a base-fix ticket that may change only test timeouts or configuration: its reviewers get that rule) |
| `slice/resume.md` | short prompt of a resumed session: what changed and a reminder of the signal, never the rules or schemas again | `ticket.id`, `ticket.title`, `state.id`, `state.label`, `role`, `has_updates`, `note`, `updates`, `can_regress`, `is_rework`, `regress_target` |
| `shared/rules.md` | the shared rules, included by the frames | `scratch` (a ticket's step: `.prism/tmp`, inside its worktree and ignored by Git; otherwise an absolute folder under `.prism/state/scratch/`), `ticket.id` (set only in a ticket's step: the worktree lines are left out of the milestone check and release acceptance), `is_review` |
| `shared/ui.md` | the UI guide rule for agents that build or review UI (included by `slice/frame.md` when the project has a guide) | `design_guide`, `design_prism`, `design_phone`, `is_review` |
| `shared/ui-review.md` | how the milestone check and release acceptance review the UI, the phone-width pass included | `design_guide`, `design_prism`, `design_phone` |
| `shared/nav.md` | how agents use `prism nav` instead of searching broadly (included by `slice/frame.md` and `planner/intervention.md` for a ticket flagged `nav`) | `nav_bin` |
| `shared/regress.md` | what a `regress` reason must contain: one required fix per defect and the test that must pass (included for reviewers only) | none |
| `shared/deviation-markers.md` | the phrases PRISM looks for in an agent's summary and notes (`kind: phrase` lines, several per kind; `#` lines are comments): `deviation` (an `advance` containing one becomes an `escalate_to_planning` of kind `declared_deviation`), `environment` (a `blocked` or `escalate_to_planning` containing one, or `"kind": "environment"`, goes straight to a person as `environment_blocker`), `host_error` (a failing gate whose output contains one is the machine's fault: it goes to a person and never back to the implementer), `negation` (a word before a deviation phrase that cancels it, as in "no deviation") | none |
| `reasons/declared-deviation.md` | escalation text of a declared deviation | `role`, `state.id`, `marker`, `text` |
| `reasons/environment-blocker.md`, `reasons/environment-blocker-detail.md` | the one line shown to a person ("Needs you — environment: ...") and the explanation stored with the escalation | `reason`; `marker`, `reason` |
| `shared/board-labels.md` | headings of the board sections (`key: text` lines) | none |
| `milestone/verify.md` | milestone verification | `project.summary`, `milestone.id`, `milestone.version`, `milestone.label`, `domain_profile`, `required_tickets`, `spec_path`, `commit_sha`, `required_commands` (list), `thread`, `agent_spec`, `design_guide`, `design_prism`, `design_phone` |
| `acceptance/walkthrough.md` | release acceptance: the reviewer walks through every capability of the specification in the real running application (its own role line: the high-stakes role file is not used, its regress and scope signals are not valid here) and returns the JSON report PRISM validates | `project.summary`, `domain_profile`, `round`, `max_rounds`, `commit_sha`, `spec_path`, `app_smoke`, `shots_dir`, `evidence_dir`, `evidence_rel`, `is_gui`, `checks` (list), `e2e_total`, `e2e_real`, `e2e_stand_in`, `stand_in_files`, `has_previous`, `previous_round`, `previous_percent`, `previous_issues` (list: `id`, `title`, `severity`, `area`, `repro`), `previous_error`, `plan_checks` (list: the checks the person confirmed), `person_checks` (list: the checks the person keeps for themselves), `agent_spec`, `design_guide`, `design_prism`, `design_phone` |
| `acceptance/report.md` | the report PRISM writes to `.prism/acceptance/round-N/report.md` | `round`, `max_rounds`, `commit_sha`, `generated`, `percent`, `outcome`, `suites` (list: `command`, `result`, `passed`, `failed`), `e2e_total`, `e2e_real`, `e2e_stand_in`, `stand_in_rows` (list: `file`, `matches`), `smoke`, `areas` (list: `name`, `status`, `screenshot`, `check`, `notes`), `previous` (list: `id`, `title`, `status`), `critical`, `major`, `minor`, `issues` (list: `id`, `severity`, `title`, `area`, `origin`, `repro`, `expected`, `actual`, `evidence`, `files`), `backlog` (list: `id`, `title`, `area`), `unverified` (list), `person_checks` (list) |
| `acceptance/card.md` | the Agent Chat card of an acceptance round | `round`, `max_rounds`, `next_round`, `percent`, `critical`, `major`, `minor`, `fixed`, `report`, `release_tag`, `auto_fix`, `subject`, `open_ids`, `problem`, `is_clean`, `is_fixing`, `is_approval`, `is_open`, `is_failed`, `issues` (list: `id`, `severity`, `area`, `title`) |
| `acceptance/correction.md` | asks the same walkthrough session to correct a report that failed validation (no second walkthrough) | `round`, `error`, `evidence_dir` |
| `acceptance/subject.md` | the acceptance issues as the planner reads them | `round`, `percent`, `report`, `issues` (list: `id`, `severity`, `title`, `area`, `origin`, `repro`, `expected`, `actual`, `evidence`, `files`) |
| `acceptance/messages.md` | wording of acceptance events and of the issues PRISM itself finds (`key: text`) | `allowed`, `area`, `attempt`, `checkout`, `checks`, `command`, `commands_ok`, `commands_total`, `count`, `counts`, `critical`, `detail`, `e2e_summary`, `e2e_total`, `err`, `error`, `exit_code`, `failed`, `field`, `files`, `globs`, `harness`, `head`, `id`, `ids`, `issues`, `major`, `max_rounds`, `minor`, `model`, `name`, `next`, `output`, `pair`, `passed`, `path`, `places`, `percent`, `problem`, `reason`, `report`, `result`, `round`, `shots_dir`, `evidence_dir`, `stand_in`, `status`, `subject`, `tag`, `tickets`, `total`, `until` |
| `planner/intervention.md` | the autonomous planner; only the active mode's actions are rendered | `project.summary`, `is_ticket`, `is_base`, `is_restricted`, `signature`, `is_review`, `is_acceptance`, `subject.id`, `subject.title`, `kind`, `reason`, `description`, `current_state`, `state_ids`, `attempt`, `max_attempts`, `previous_error`, `rejected_plan`, `gate_output`, `thread`, and the values of `planner/plan-summary.md`, `design_guide`, `design_prism`, `design_phone`, `nav`, `nav_bin` |
| `planner/slice-rules.md` | the slice rules a new or split ticket follows (included by `planner/intervention.md`) | none |
| `planner/host-remedies.md` | remedies for a host-fault signature the planner may apply inside the project (included in the planner prompt when `signature` is set) | `signature` |
| `planner/plan-summary.md` | the plan as the planner sees it (included) | `layers`, `output_layers`, `milestones` (list: `id`, `version`, `requires`, `passed`), `tickets` (list: `id`, `status`, `human`, `milestone`, `deps`, `title`), `more_tickets` |
| `plan/outline.md` | plan generation, step 1 | `project_name`, `target_user`, `core_workflows`, `constraints`, `discovery`, `planner_guidance` (the role files of the planning states, shown under `role:`), `scaffolds` (list: `id`, `name`, `description`, `languages`, `project_types`, `size`, `parameters`), `has_scaffolds`, `import` (flag), `import_needs_harness` (flag), `import_dossier`, `findings` (list: `code`, `subject`, `message`), `previous_json`, `design_guide`, `design_prism`, `design_phone` |
| `plan/area.md` | plan generation, step 2 (its `planner_guidance` is the slice planner's role file only) | the brief fields, `project.summary`, `stack`, `domain_profile`, `layers`, `output_layers`, `gate_commands`, `prerequisites`, `conv.source_roots`, `conv.module_naming`, `conv.test_location`, `conv.test_naming`, `conv.entry_points`, `conv.shared_files`, `spec`, `spec_truncated`, `areas` (list: `id`, `yours`, `milestone`, `title`), `area.id`, `area.title`, `area.scope`, `area.depends_on`, `is_first`, `import`, `import_needs_harness`, `import_dossier`, `scaffold_id`, `scaffold_name`, `scaffold_guide`, `scaffold_tests`, `scaffold_registration` (empty without a scaffold), `planner_guidance`, `findings`, `previous_json`, `design_guide`, `design_prism`, `design_phone` |
| `plan/increment-outline.md` | adding to an existing project, step 1: the new capability areas | `planner_guidance`, `project_name`, `project.summary`, `change_request`, `constraints`, `next_version`, `existing_plan` (the plan summary: layers, milestones, tickets), `verified` (list: `id`, `title`, `layers`), `layers`, `output_layers`, `conv.*`, `gate_commands`, `import_dossier` (empty unless the project was imported), `spec_excerpt`, `spec_truncated`, `findings`, `previous_json`, `design_guide`, `design_prism`, `design_phone`, `scope.id`, `scope.name`, `scope.change`, `scope.read`, `scope.checks_setup`, `scope.checks_ticket`, `scope.checks_milestone` (empty without a scope) |
| `plan/increment-area.md` | adding to an existing project, step 2: slices of one new area | `planner_guidance`, `project_name`, `project.summary`, `change_request`, `constraints`, `existing_plan`, `layers`, `output_layers`, `conv.*`, `gate_commands`, `spec_excerpt`, `spec_truncated`, `areas` (list: `id`, `yours`, `title`), `area.id`, `area.title`, `area.scope`, `area.depends_on`, `findings`, `previous_json`, `design_guide`, `design_prism`, `design_phone`, `scope.id`, `scope.name`, `scope.change`, `scope.read`, `scope.checks_setup`, `scope.checks_ticket`, `scope.checks_milestone` (empty without a scope) |
| `plan/increment-spec.md` | adding to an existing project, step 3: the specification section (PRISM writes its heading, `## vX.Y.0: label`, itself) | `planner_guidance`, `project_name`, `change_request`, `constraints`, `milestone_label`, `new_slices` (list: `id`, `title`, `criteria`), `spec_excerpt`, `spec_truncated` |
| `plan/budget.md` | plan generation, the proposed spending cap with confidence | `project_name`, `project_summary`, `slices`, `has_history` (flag), `history_tickets`, `lines` (list: `item`, `count`, `price`, `usd`), `baseline_total`, `baseline_low`, `baseline_high`, `baseline_confidence`, `has_price_basis` (flag), `price_basis`, `stack`, `warnings` |
| `plan/decisions.md` | after the person confirmed checks and answered edge-case questions: the planner adds them to the slices' acceptance criteria | `planner_guidance`, `project_summary`, `checks` (list: `n`, `text`), `decisions` (list: `n`, `question`, `choice`), `slices` (list: `id`, `kind`, `title`, `criteria`), `max_criteria` |
| `plan/rewrite.md` | the wizard: sharper rewrites of vague answers | `project_name`, `answers` (list: `field`, `label`, `text`, `terms`) |
| `plan/spec-checks.md`, `plan/spec-decisions.md` | the specification sections "How we'll know it works" and "Decisions and edge cases" | `checks` (list: `text`, `source`, `user_will_verify`), `decisions` (list: `question`, `choice`, `user_decided`, `decided_by`) |
| `plan/merge-repair.md` | plan generation, repair of the merged plan | `findings` (list), `milestones` (list: `id`, `version`, `label`, `count`), `slices` (list: `id`, `kind`, `area`, `milestone`, `title`, `owns`, `depends_on`), `max_slices` |
| `plan/repair.md`, `plan/signal-footer.md` | included by the plan prompts | `findings`, `previous_json` |
| `plan/spec-stack.md`, `plan/spec-conventions.md` | sections added to the specification when the planner left them out | `stack`, `stack_justification`, the `conv.*` values |
| `plan/spec-scaffold.md` | section added to the specification of a plan that uses a scaffold | `scaffold_id`, `scaffold_name`, `scaffold_guide`, `scaffold_registration` |
| `plan/spec-design.md` | section added to the specification of a graphical app (when it has no "Design" section) | `design_guide`, `design_prism`, `design_phone` |
| `reasons/scaffold-failed.md` | the run is blocked because the scaffold could not be generated | `scaffold`, `problem`, `output` |
| `plan/chat.md` | planning chat in the desktop app | `context`, `domain_profile`, `model`, `request`, `feedback` (list: `ticket`, `source`, `message`), `agent_spec`, `domain_interview` (the interview fragments of the add-on packs the project uses; empty without any) |
| `plan/import-discovery.md` | planning chat when an existing project is imported: asks only what the dossier does not answer | `domain_profile`, `model`, `request`, `agent_spec`, `import_dossier` |
| `plan/import-spec.md` | included by `plan/outline.md` for an import: the rules for planning only the requested changes | `import_dossier`, `import_needs_harness` (flag), `core_workflows`, `scope.*` (as above) |
| `plan/scope-card.md` | included by the increment outline, increment area and import prompts when the work is planned inside a scope: the scope's card and the planning rules | `scope.id`, `scope.name`, `scope.change`, `scope.read`, `scope.checks_setup`, `scope.checks_ticket`, `scope.checks_milestone` |
| `plan/import-dossier.md` | the project dossier (also written to `.prism/import/dossier.md`) | `d.name`, `d.kind`, `d.stack`, `d.languages` (list: `name`, `files`), `d.manifests` (list: `path`, `kind`, `summary`), `d.commands` (list: `role`, `command`, `source`), `d.gate_commands`, `d.test_files`, `d.test_folders`, `d.test_runners`, `d.test_naming`, `d.e2e_total`, `d.e2e_real`, `d.e2e_stand_in`, `d.stand_in_files`, `d.needs_e2e_harness` (flag), `d.source_roots`, `d.test_location`, `d.entry_points`, `d.tree` (list: `line`), `d.commits` (list: `subject`), `d.docs` (list: `path`, `text`, `cut`), `d.skipped`, `d.truncated`, `d.via_git` (flag), `d.paths`, `d.total_files`, `d.scanned_files`, `d.max_files`, `d.left_out_any` (flag), `d.left_out_total`, `d.left_out` (list: `folder`, `files`, `why`), `d.case_total`, `d.case_collisions` (list: `pair`), `d.scoped` (flag), `d.scope_id`, `d.scope_name`, `d.scope_change`, `d.scope_read`, `d.scope_checks` (list: `line`), `d.repo_tree` (list: `line`) |
| `notes/harness-retry.md` | a dispatch ended without a valid signal | `attempt`, `max_attempts`, `state.id`, `no_signal`, `invalid_signal`, `killed`, `exit_code`, `output`, `can_regress`, `regress_target` |
| `notes/must-fail-refused.md` | must-fail commands did not fail | `state.id`, `exited_zero`, `timed_out`, `exit_code`, `command`, `stderr`, `commands` |
| `notes/outside-scope.md` | the changed-paths guard put back changes outside the scope's may-change paths | `files`, `scope.name`, `change` |
| `notes/regress-first-step.md` | regress from the first step | `state.id`, `reason` |
| `notes/promotion.md` | a stronger model takes a step over after a promotion (model escalation) | `trigger_label` |
| `notes/regression-feedback.md` | feedback for the step a failure returned to | `from.id`, `reason` |
| `notes/command-failed.md` | outcome of a failed commands step | `must_fail`, `timed_out`, `command`, `exit_code`, `step.label`, `output` |
| `notes/check-failed.md` | a commands step sent the ticket back | `from.id`, `reason` |
| `notes/gate-rejected.md`, `notes/gate-approved.md` | a human's decision at a gate | `gate.label`, `note` |
| `notes/merge-conflict.md` | automatic merge-conflict resolution | `attempt`, `max_attempts`, `integration_branch`, `files` |
| `notes/merge-gate-failure.md` | the merge gate failed | `failures`, `max_failures`, `integration_branch`, `command`, `output` |
| `reasons/budget-stop.md` | escalation text | `state.id`, `limit` |
| `reasons/permission-denied.md` | escalation text | `state.id`, `command`, `others`, `skipped` |
| `reasons/step-cap.md` | escalation text | `max_steps` |
| `reasons/rework-loop.md`, `reasons/rounds-exhausted.md` | escalation text | `ticket.id`, `state.label`, `rounds`, `max_rounds`, `last_failure` |
| `reasons/spiral.md` | card when a step failed `[runner].max_qa_rounds` times in a row | `ticket.id`, `state.label`, `count`, `failures` (rows: `round`, `gate`, `exit_code`, `log`) |
| `reasons/required-command-failed.md` | escalation text | `state.id`, `timed_out`, `command`, `exit_code`, `stderr` |
| `reasons/merge-gate-failed.md` | escalation text | `command`, `integration_branch`, `failures`, `max_failures` |
| `reasons/setup-failed.md` | escalation text | `timed_out`, `command`, `exit_code`, `where`, `output` |
| `notes/setup-commands-rejected.md` | note to an agent whose `setup_commands_add` entries were refused | `state.id`, `rejected` (list: `command`, `reason`), `accepted` |
| `reasons/setup-command-rejected.md` | why a `setup_commands_add` entry was refused, by reason code (`key: text`) | none |
| `reasons/base-broken.md` | text of the planner subject `base:<command>`: a command fails on the integration branch itself | `command`, `head`, `tickets`, `base_output`, `ticket_output` |
| `notes/base-fixed.md` | note to a ticket requeued after the integration branch was fixed | `command`, `integration_branch` |
| `notes/review-fixed.md` | note to a ticket sent back to review after the planner's fixes for the reviewer's findings are merged | `fix_tickets`, `integration_branch` |
| `board/missing-prerequisite.md` | board text for a ticket held for a missing tool | `ticket.id`, `prerequisites` (list: `name`, `install_hint`) |
| `probe/usage-probe.md`, `probe/cross-check.md` | one-line prompts that test whether usage is back | `harness`, `model` |
| `board/human-assigned.md` | board text for a ticket a person builds | `findings`, `worktree`, `branch`, `ticket.id`, `description` |
| `board/human-request.md` | the one card a person gets for an environment problem, a decision or a refused command (the options and the recommended one are marked) | `is_decision`, `is_permission`, `is_scope`, `title`, `what`, `command`, `evidence`, `base_evidence`, `tried` (list), `options` (list: `label`, `detail`, `recommended`), `tickets`, `ticket` |
| `board/human-joined.md` | board text of a ticket that joins an open request instead of getting a second card | `ticket`, `subject` |
| `board/pack-card.md` | the card a person gets to approve an add-on pack (new or changed) and when one failed three times in a run | `pack`, `version`, `dir`, `hash`, `is_approval`, `is_changed`, `failures`, `reason` |
| `board/human-gate.md` | board text for a ticket waiting for approval | `gate.label`, `ticket.id`, `ticket.title`, `description`, `worktree`, `work`, `reject_route` |
| `bridge/tool-protocol.md`, `bridge/tool-call-repair.md` | what PRISM's endpoint bridge tells a local model that has no native tool calling | none |
| `board/records.md` | wording of the records PRISM writes on the ticket board and of the reasons it gives when work stops (`key: text` lines; an unknown key shows as the bare key) | `how`, `logs`, `old`, `new`, `archived`, `attempt`, `by_person`, `author`, `body`, `cap`, `checkouts`, `checks`, `command`, `commit`, `count`, `decisions`, `description`, `detail`, `e`, `e2e_label`, `err`, `error`, `exit_code`, `file`, `files`, `files_list`, `owned`, `folder`, `folders`, `freed`, `from_id`, `gate`, `gate_label`, `harness`, `hash`, `head_sha`, `idle`, `integration_branch`, `kind`, `label`, `limit`, `line`, `max_attempts`, `max_retries`, `max_wait_secs`, `merge_err`, `milestone_id`, `model`, `next_check`, `next_state_id`, `note`, `output`, `pair`, `panic_message`, `pending`, `placeholder`, `problem`, `reason`, `reason_clone`, `retries`, `role_key`, `root`, `scaffold`, `screenshot`, `scope`, `secs`, `session_id`, `signal`, `size`, `slices`, `spent`, `state_id`, `subject`, `summary`, `tag_name`, `tickets`, `commands`, `target_state`, `waiting`, `until`, `wait`, `text`, `ticket`, `ticket_id`, `ticket_title`, `time`, `verdict`, `who`, `wait_until`, `waited_secs`, `what`, `wt_branch`, `estimate`, `remaining`, `over_cap`, `step`, `from_pair`, `to_pair`, `from_model`, `to_model`, `trigger`, `trigger_label`, `evidence` |
| `plan/lint-messages.md` | wording of plan lint findings, one line per stable code (`code: text`; an unknown code shows as the bare code) | `MAX_ACCEPTANCE_CRITERIA`, `domains` (the domains a slice spans), `flow`, `test`, `file`, `word`, `MAX_SLICES_PER_MILESTONE`, `a`, `allowed`, `b`, `change`, `count`, `dep`, `epic_id`, `err`, `first`, `kept`, `key`, `kind`, `layer`, `layers`, `limit_percent`, `milestone_id`, `more_paths`, `name`, `on`, `other`, `pa`, `path`, `path_len`, `paths`, `prerequisites`, `problem`, `problems`, `roots`, `scope`, `second`, `slice_count`, `ticket`, `wave_width`, `what` |
| `planner/messages.md` | wording of plan rejections fed back to the planner and of the planner's effects (`key: text`) | `count`, `description`, `e`, `err`, `id`, `inherit`, `inherit_note`, `kind`, `max`, `milestone_id`, `new_id`, `new_ids`, `note`, `old_id`, `original_title`, `rationale`, `state`, `state_id`, `status`, `ticket_id`, `title` |
| `bridge/markers.md` | the tool listing line, the tool result label and the markers left where old output was shortened (`key: text`) | `name`, `description`, `parameters`, `id`, `content`, `head`, `chars`, `tail` |
| `board/records.md` | wording of every record PRISM writes on the board and of the reasons it gives when work stops (`key: text` lines; each line shows its own placeholders) | per line |
| `plan/lint-messages.md` | wording of plan lint findings, by code (`key: text`) | per line |
| `planner/messages.md` | wording of plan rejections and planner effects (`key: text`) | per line |
| `detect/reasons.md` | why project-kind detection thinks a folder is what it is, one line per signal id, and the caveat lines (`key: text`) | `what` |
| `bridge/markers.md` | tool listing line, tool result label and compaction markers for local models (`key: text`) | per line |
| `skill/prism-cli.md` | the skill file written into each worktree | `skill_name`, `bin` |
