# PRISM prompt templates

Everything PRISM says to an agent is read from these files (and from `.prism/agents/*.md`, the
role instructions) every time an agent is dispatched. Edit them freely: the next dispatch uses
your text. Nothing an agent reads is built into the program.

- A file that is missing or empty is written again from the factory default the next time the
  workspace is opened, validated or needs it, and the run says so.
- A file you edited is never overwritten, except when you ask: `prism prompts restore <file>` (or
  "Restore factory default" in Settings).
- `prism prompts list` shows which files are `default` or `modified`; `prism prompts diff <file>`
  shows your changes.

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

## The five sections

Every prompt an agent works from follows one plain convention, labels on their own line (not XML
tags, not strict YAML) in this order:

```
role:                 who the agent is in this step and its expertise; the role file from .prism/agents/
intent_and_context:   the product ({{project.summary}}), unattended run (ask nothing), how the output is used
task:                 the complete job and what "done" means (criteria, owned paths, gates, ticket thread)
guardrails:           every constraint with its reason in a few words (shared/rules.md, shared/efficiency.md)
output_format:        the exact signal JSON, one example per valid signal
```

Write a rule as `- do X — reason`: an agent that knows why follows a rule more reliably and
spends fewer tokens on guessing. Multi-line data (the ticket thread, gate output) simply follows
under its label. Keep text terse: prompts are paid for on every dispatch. The short injected notes
(`notes/*`, `probe/*`) do not need the labels. A role file starts with the role itself (who you are,
your expertise); the frame supplies the label, so do not repeat the signal format or the shared
rules in it. `{{project.summary}}` is the planner's `project_summary` stored in
`.prism/tickets-dag.json`; plans that predate it give the project name.

## Files and their placeholders

| File | Used for | Placeholders |
| --- | --- | --- |
| `slice/frame.md` | prompt of a fresh agent step | `project.summary`, `ticket.id`, `ticket.title`, `state.id`, `state.label`, `role`, `domain_profile`, `layers`, `description`, `criteria` (list), `owned_paths`, `spec_path`, `required_commands`, `must_fail_commands`, `visual_check`, `note`, `thread`, `agent_spec`, `can_regress`, `regress_target` |
| `slice/resume.md` | short prompt of a resumed session | `ticket.id`, `ticket.title`, `state.id`, `state.label`, `role`, `has_updates`, `note`, `updates`, `can_regress`, `regress_target` |
| `shared/rules.md`, `shared/efficiency.md` | included by the frames | none |
| `shared/board-labels.md` | headings of the board sections (`key: text` lines) | none |
| `milestone/verify.md` | milestone verification | `project.summary`, `milestone.id`, `milestone.version`, `milestone.label`, `domain_profile`, `required_tickets`, `spec_path`, `commit_sha`, `required_commands`, `thread`, `agent_spec` |
| `planner/intervention.md` | the autonomous planner | `project.summary`, `is_ticket`, `subject.id`, `subject.title`, `kind`, `reason`, `description`, `current_state`, `state_ids`, `attempt`, `max_attempts`, `previous_error`, `gate_output`, `thread`, `planner_guidance`, and the values of `planner/plan-summary.md` |
| `planner/plan-summary.md` | the plan as the planner sees it (included) | `layers`, `output_layers`, `milestones` (list: `id`, `version`, `requires`, `passed`), `tickets` (list: `id`, `status`, `human`, `milestone`, `deps`, `title`), `more_tickets` |
| `plan/outline.md` | plan generation, step 1 | `project_name`, `target_user`, `core_workflows`, `constraints`, `discovery`, `planner_guidance` (the role files of the planning states, shown under `role:`), `findings` (list: `code`, `subject`, `message`), `previous_json` |
| `plan/area.md` | plan generation, step 2 | the brief fields, `project.summary`, `stack`, `domain_profile`, `layers`, `output_layers`, `gate_commands`, `prerequisites`, `conv.source_roots`, `conv.module_naming`, `conv.test_location`, `conv.test_naming`, `conv.entry_points`, `conv.shared_files`, `spec`, `spec_truncated`, `areas` (list: `id`, `yours`, `milestone`, `title`), `area.id`, `area.title`, `area.scope`, `area.depends_on`, `is_first`, `planner_guidance`, `findings`, `previous_json` |
| `plan/merge-repair.md` | plan generation, repair of the merged plan | `findings` (list), `milestones` (list: `id`, `version`, `label`, `count`), `slices` (list: `id`, `area`, `milestone`, `title`, `owns`, `depends_on`), `max_slices` |
| `plan/repair.md`, `plan/signal-footer.md` | included by the plan prompts | `findings`, `previous_json` |
| `plan/spec-stack.md`, `plan/spec-conventions.md` | sections added to the specification when the planner left them out | `stack`, `stack_justification`, the `conv.*` values |
| `plan/chat.md` | planning chat in the desktop app | `context`, `domain_profile`, `model`, `request`, `feedback` (list: `ticket`, `source`, `message`), `agent_spec` |
| `notes/harness-retry.md` | a dispatch ended without a valid signal | `attempt`, `max_attempts`, `state.id`, `no_signal`, `invalid_signal`, `killed`, `exit_code`, `output`, `can_regress`, `regress_target` |
| `notes/must-fail-refused.md` | must-fail commands did not fail | `state.id`, `exited_zero`, `command`, `stderr`, `commands` |
| `notes/regress-first-step.md` | regress from the first step | `state.id`, `reason` |
| `notes/regression-feedback.md` | feedback for the step a failure returned to | `from.id`, `reason` |
| `notes/command-failed.md` | outcome of a failed commands step | `must_fail`, `command`, `exit_code`, `step.label`, `output` |
| `notes/check-failed.md` | a commands step sent the ticket back | `from.id`, `reason` |
| `notes/gate-rejected.md`, `notes/gate-approved.md` | a human's decision at a gate | `gate.label`, `note` |
| `notes/merge-conflict.md` | automatic merge-conflict resolution | `attempt`, `max_attempts`, `integration_branch`, `files` |
| `notes/merge-gate-failure.md` | the merge gate failed | `failures`, `max_failures`, `integration_branch`, `command`, `output` |
| `reasons/budget-stop.md` | escalation text | `state.id`, `limit` |
| `reasons/step-cap.md` | escalation text | `max_steps` |
| `reasons/rework-loop.md`, `reasons/rounds-exhausted.md` | escalation text | `ticket.id`, `state.label`, `rounds`, `max_rounds`, `last_failure` |
| `reasons/required-command-failed.md` | escalation text | `state.id`, `command`, `exit_code`, `stderr` |
| `reasons/merge-gate-failed.md` | escalation text | `command`, `integration_branch`, `failures`, `max_failures` |
| `reasons/setup-failed.md` | escalation text | `command`, `exit_code`, `where`, `output` |
| `board/missing-prerequisite.md` | board text for a ticket held for a missing tool | `ticket.id`, `prerequisites` (list: `name`, `install_hint`) |
| `probe/usage-probe.md`, `probe/cross-check.md` | one-line prompts that test whether usage is back | `harness`, `model` |
| `board/human-assigned.md` | board text for a ticket a person builds | `findings`, `worktree`, `branch`, `ticket.id`, `description` |
| `board/human-gate.md` | board text for a ticket waiting for approval | `gate.label`, `ticket.id`, `ticket.title`, `description`, `worktree`, `work`, `reject_route` |
| `bridge/tool-protocol.md`, `bridge/tool-call-repair.md` | what PRISM's endpoint bridge tells a local model that has no native tool calling | none |
| `board/records.md` | wording of the records PRISM writes on the ticket board and of the reasons it gives when work stops (`key: text` lines; an unknown key shows as the bare key) | `a0`, `a1`, `a2`, `attempt`, `author`, `body`, `command`, `count`, `description`, `e`, `e2e_label`, `err`, `error`, `exit_code`, `files`, `files_list`, `from_id`, `gate`, `head_sha`, `idle`, `integration_branch`, `kind`, `label`, `line`, `max_attempts`, `max_retries`, `max_wait_secs`, `merge_err`, `model`, `next_check`, `next_state_id`, `note`, `reason`, `reason_clone`, `role_key`, `signal`, `subject`, `summary`, `tag_name`, `target_state`, `text`, `ticket_id`, `time`, `verdict`, `what`, `wt_branch` |
| `plan/lint-messages.md` | wording of plan lint findings, one line per stable code (`code: text`; an unknown code shows as the bare code) | `MAX_ACCEPTANCE_CRITERIA`, `MAX_SLICES_PER_MILESTONE`, `a`, `a0`, `a1`, `b`, `dep`, `err`, `layer`, `name`, `on`, `other`, `pa`, `path`, `ticket` |
| `planner/messages.md` | wording of plan rejections fed back to the planner and of the planner's effects (`key: text`) | `a0`, `a1`, `a2`, `e`, `err`, `id`, `inherit`, `milestone_id`, `note`, `state`, `state_id`, `ticket_id` |
| `bridge/markers.md` | the tool listing line, the tool result label and the markers left where old output was shortened (`key: text`) | `name`, `description`, `parameters`, `id`, `content`, `head`, `chars`, `tail` |
| `board/records.md` | wording of every record PRISM writes on the board and of the reasons it gives when work stops (`key: text` lines; each line shows its own placeholders) | per line |
| `plan/lint-messages.md` | wording of plan lint findings, by code (`key: text`) | per line |
| `planner/messages.md` | wording of plan rejections and planner effects (`key: text`) | per line |
| `bridge/markers.md` | tool listing line, tool result label and compaction markers for local models (`key: text`) | per line |
| `skill/prism-cli.md` | the skill file written into each worktree | `skill_name`, `bin` |
