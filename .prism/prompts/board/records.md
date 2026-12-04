# Wording of the records PRISM itself writes on the ticket board (agents read them in their
# thread) and of the reasons it gives when work stops. One `key: text` per line; `\n` is a line
# break, `\s` a leading space. A key without a line here is shown as the bare key.
escalation_resolved: Human resolved the escalation; resuming at '{{next_state_id}}': {{note}}
milestone_resolved: Human resolved the milestone block; its end-to-end check will run again: {{note}}
usage_waiting: {{ticket_id}} is waiting for usage {{wait_until}}: {{pair}} is out of usage and has no usable fallback ({{reason}}).
usage_available: {{pair}} is available again after {{waited_secs}}s; new dispatches return to it.
plan_rejected: Plan rejected (intervention {{attempt}}/{{max_attempts}}); nothing was applied: {{error}}
resume_failed: Could not resume the {{role_key}} session {{session_id}} of {{ticket_id}} (idle {{idle}}s): {{error}}. Starting a fresh agent with the full prompt.
attempt_budget_exceeded: budget_exceeded: the dispatch was stopped by the per-dispatch budget before it emitted a signal
sessions_disabled: The harness failed when given a new session for {{ticket_id}} ({{role_key}}): {{error}}. Dispatching again without a session; this ticket's agents start fresh for the rest of this run.
merge_conflict: Merge conflict with `{{integration_branch}}` on [{{files_list}}] (attempt {{attempt}}/{{max_retries}}); sent back to '{{target_state}}' to resolve it.
handoff_no_summary: {{ticket_title}} merged (no implementer summary recorded).
parked_on_dependency: Waiting for {{ticket}}: this ticket needs that work first ({{reason}}). It runs again, with the integration branch merged in, once {{ticket}} is verified.
escalated: Escalated ({{kind}}): {{reason}}
prompt_populated: Prompt file {{file}} was missing or empty; it was written from the factory default and read from disk.
prompt_unknown_placeholder: Prompt file {{file}} uses the placeholder {{placeholder}}, which PRISM does not fill in here; it was left as written.
reason_provider_unavailable: Model provider still unavailable in '{{state_id}}' after {{retries}} back-off retries: {{err}}
reason_cost_cannot_be_counted: The run has a spending cap, but {{pair}} (step '{{state_id}}') reports no cost and the price table has no price for its model, so its cost cannot be counted and the cap could not hold. Add a price for the model (`prism pricing`), choose another model, or remove the cap.
reason_harness_not_started: PRISM could not start harness '{{harness}}' for step '{{state_id}}' (role {{role_key}}): {{err}}
reason_no_failure_route: Step '{{from_id}}' failed and the flow names no state to return to (no `on_fail`, no earlier rework target): {{reason_clone}}
reason_merge_failed: Failed to merge worktree branch {{wt_branch}} into integration branch (aborted cleanly): {{merge_err}}
reason_worker_error: PRISM could not run {{ticket_id}}: {{error}}. This is an infrastructure failure (git, worktree or filesystem), not an agent failure; fix the cause and resolve the ticket to retry.
reason_worker_panic: PRISM worker for {{ticket_id}} panicked: {{panic_message}}. The ticket's worktree is preserved; this is a PRISM defect, not an agent failure.
needs_human_blocked_again: it is blocked again after the autonomous planner used all {{max_attempts}} interventions allowed for it
needs_human_planner_exhausted: the autonomous planner used all {{max_attempts}} interventions without resolving it (last error: {{error}})
needs_human_lineage_exhausted: the autonomous planner used all {{max_attempts}} interventions allowed for {{root}} and the tickets split from it
needs_human_review_rounds: the high-stakes reviewer's findings already went to the planner {{rounds}} times (at most {{max_rounds}} allowed, [runner].max_review_rounds_per_milestone) and it found another problem, so a person decides.\nRounds so far:\n{{summary}}\nLatest finding:\n{{findings}}
milestone_answer_hint: To answer: `prism milestone resolve {{milestone_id}} --note "<what you did or decided>"`, or press Resolve on the milestone in the app.
milestone_ticket_resolve_hint: {{subject}} is a milestone, not a ticket. Answer it with `prism milestone resolve {{milestone_id}} --note "<what you did or decided>"` (add `--workspace <path>` outside the workspace).
needs_human_milestone_blocked: the milestone end-to-end agent reported blocked: {{reason}}
planner_checkout_failed: PRISM could not prepare the planner's checkout: {{err}}
planner_harness_not_started: PRISM could not start the planner's harness '{{harness}}': {{err}}
milestone_could_not_start: Milestone {{milestone_id}} {{e2e_label}} could not start (failed to prepare an isolated checkout): {{err}}
milestone_harness_failed: Milestone {{milestone_id}} {{e2e_label}} harness failed: {{error}}
milestone_tag_failed: Milestone {{milestone_id}} passed {{e2e_label}} at {{head_sha}} but tagging {{tag_name}} failed: {{err}}
milestone_command_failed: The E2E agent reported success but required_command `{{command}}` failed ({{exit_code}}) at {{head_sha}}: {{output}}
reason_blocked_in_plan: Ticket is currently blocked awaiting user resolution.
planner_split_git_failed: git could not carry out the split of {{ticket_id}}: {{e}}
reason_usage_gave_up: {{pair}} has been out of usage for {{waited_secs}}s, longer than [runner].max_usage_wait_secs = {{max_wait_secs}}, and no fallback is usable: {{reason}}
attempt: {{signal}}: {{text}}
assignee_human: a human
what.submission: submission
what.assignment: assignment
what.approval: approval
what.rejection: rejection
verdict.approved: approved
verdict.rejected: rejected
gate.required_command: required command
gate.must_fail_command: must-fail command
gate.merge_gate: merge gate
gate.milestone_required_command: milestone required command
gate_verdict.passed: passed
gate_verdict.failed: failed
gate_verdict.failed_as_required: failed as required
gate_verdict.did_not_fail_advance_refused: did not fail; advance refused
gate_verdict.did_not_fail: did not fail
setup_commands_registered: {{ticket}} registered setup commands that now run in every worktree (setup is re-run at each worktree's next merge-in): {{commands}}
setup_commands_rejected: {{ticket}} listed setup commands that PRISM refused: {{commands}}
base_broken_ticket: {{ticket}} is waiting for the integration branch to be fixed: `{{command}}` fails on a clean checkout of the integration branch too, so the failure is not this ticket's and is not counted against it. Planner subject: {{subject}}.
base_broken_subject: `{{command}}` fails on the integration branch itself (HEAD {{head}}); first seen by {{ticket}}.
base_fixed_ticket: {{ticket}} was requeued: `{{command}}` passes on the integration branch again.
base_fixed: `{{command}}` passes on the integration branch again (HEAD {{head}}); requeued: {{tickets}}.
review_plan_scope_ticket: Changes requested by the high-stakes reviewer; the problem is outside this slice, so the planner plans the fix ({{subject}}). This ticket waits and is reviewed again afterwards; no failure is counted.\n{{findings}}
review_plan_scope_subject: {{ticket}} was reviewed and its findings cross slices. The planner may add fix tickets (prerequisites of {{ticket}}), amend tickets or escalate to a human.\n{{findings}}
review_plan_scope_event: {{ticket}} is held for the planner ({{subject}}): the reviewer's findings cross slices.
review_plan_scope_milestone: The high-stakes reviewer found problems outside any one slice; the planner plans the fix ({{subject}}). The milestone is checked again when its tickets, fixes included, are verified.\n{{findings}}
review_fixed: {{ticket}} goes back to review: the tickets the planner created for the findings ({{fix_tickets}}) are verified.
command_timed_out: timed out after {{secs}} s
gate_line: {{gate}} `{{command}}` {{verdict}} ({{exit_code}})
factory_files_upgraded_at_start: These factory files were an untouched older default and were upgraded to the current one when the run started (files you edited are never replaced): {{files}}
factory_templates_pruned_at_start: These scaffold and workflow template folders were untouched copies of the factory ones and were removed from the project (a project's test runner would collect their files); PRISM reads the factory templates from its binary, and a folder you edited is kept: {{files}}
scratch_swept_at_start: Scratch cleanup at run start: {{folders}} leftover scratch folder(s) and {{checkouts}} leftover detached checkout(s) from earlier runs removed, {{freed}} freed ({{archived}} of logs and small files kept in .prism/state/scratch-archive/).
scratch_oversized: Scratch folder {{folder}} holds {{size}} (limit {{limit}}). Scratch is for logs and small temporary files; build output and dependency caches belong in the worktree's normal build directory, which is removed with the worktree. It is deleted when this subject finishes (a small residue of logs is archived).
prompts_populated_at_start: These prompt and role files were missing or empty and were written from the factory defaults when the run started: {{files}}
wait_until_time: until {{time}}
wait_until_unknown: until it is available again (reset time unknown; next check {{next_check}})
attempt_human: advance: {{summary}}
assigned: Ticket assigned to {{description}}.
assignee_model: model {{model}}
request_rejected: Rejected {{what}} for {{ticket_id}}: {{err}}
blocked_usage: Blocked for a human (harness_unavailable): {{reason}}
blocked_for_human: Blocked for a human ({{kind}}): {{reason}}
left_for_human: Left for a human: {{reason}}
review_approved: Approved: {{summary}}
review_changes_requested: Changes requested: {{summary}}
gate_decision: Human {{verdict}} '{{gate_label}}'.
gate_decision_note: Human {{verdict}} '{{gate_label}}': {{note}}
milestone_failed: Milestone end-to-end check did not pass: {{reason}}
milestone_passed: Passed at {{head_sha}}, tagged {{tag_name}}: {{summary}}
prompt_problem: Prompt file {{file}}: {{detail}}.
reason_harness_failed: Harness execution failed in '{{state_id}}': {{err}}
planner_dispatch_failed: the planner dispatch failed: {{err}}
gate_output_entry: $ {{command}} ({{exit_code}})\n{{output}}
full_output_note: The full output is in {{file}}; grep for the lines you need.
full_output_and_logs_note: The full output is in {{file}}; the tool also wrote {{logs}}. grep for the lines you need.
tool_logs_note: The tool wrote {{logs}}; grep for the lines you need.
board_show_title: PRISM board ({{count}} entries)
board_show_title_subject: PRISM board — {{subject}} ({{count}} entries)
board_show_older: \s\s({{count}} older entries not shown; raise --limit)
board_show_entry: [{{time}}] {{subject}} {{kind}} by {{author}}: {{body}}
board_show_command: \s\s\s\scommand: `{{command}}` ({{exit_code}})
board_show_output_line: \s\s\s\s| {{line}}
board_show_files: \s\s\s\s{{label}}: {{files}}
merge_conflict_regress_reason: Parallel-wave merge conflict with '{{integration_branch}}' on [{{files_list}}] (attempt {{attempt}}/{{max_retries}})
merge_conflict_event: Merge conflict with {{integration_branch}} on [{{files_list}}]; started the merge in the worktree and regressed {{ticket_id}} to {{target_state}} for automatic resolution (attempt {{attempt}}/{{max_retries}}).
human_submitted: Submitted by a human: {{summary}}
scaffold_applied: Project scaffold `{{scaffold}}` generated and committed as `{{commit}}` (content hash {{hash}}); skeleton slices adapt and extend it.
scaffold_present: Project scaffold `{{scaffold}}` is already committed ({{commit}}, content hash {{hash}}); it was not generated again.
scaffold_failed: Project scaffold `{{scaffold}}` failed ({{problem}}); the run is blocked until it is fixed.
app_smoke_passed: The real app was launched at {{head_sha}} and its screenshot is not blank: {{screenshot}} ({{detail}}).
app_smoke_failed: The real-app smoke check failed at {{head_sha}}: {{problem}}\nCommand: `{{command}}` ({{exit_code}}). Screenshot expected at {{screenshot}}.\n{{output}}
app_smoke_regress: The agent reported success but the real-app smoke check did not pass: {{problem}} (command `{{command}}`, screenshot {{screenshot}}). A product whose real window nobody has seen is not verified: make the real app start and render, do not change the check.
write_boundary_rejected: This slice changed files outside the paths it owns ({{owned}}): {{files}}. Revert those changes. If the slice cannot be done without them, say so in your summary instead of editing them.
pack_gate_lint_failed: The files this slice owns silence the checks of the {{pack}} add-on with inline suppressions: {{findings}}. Remove them and fix what they hid. If a suppression is truly needed, say so in your summary.
e2e_lint_no_globs: No end-to-end test files are named, so the lint cannot tell whether the end-to-end tests drive the real app. Set `e2e_test_globs` (in the plan's conventions or `[runner]`) to the folders or files of the end-to-end specs.
e2e_lint_no_patterns: The end-to-end lint looked for nothing: no `e2e_forbidden_patterns` are set and this is not a Tauri project, so the stand-ins to forbid are unknown. Set `e2e_forbidden_patterns` to the text that means a fake of the app is driven.
e2e_lint_failed: The end-to-end tests drive a fake of the app instead of the real app: {{findings}}
human_request_title_base: `{{command}}` fails the same way in this project's setup and on a clean checkout of the integration branch
human_request_title_host: `{{command}}` fails with `{{marker}}`, which is a limit or fault of this machine
human_request_title_decision: {{ticket}} needs a decision the ticket does not settle
human_request_what_base: Every ticket that runs `{{command}}` fails it whatever it changes, so none of them can pass. The failure is not in their code.
human_request_what_host: The gate output shows a fault of the machine (`{{marker}}`), not of the code: running it again or editing tests would not fix it.
human_request_what_environment: {{reason}}
human_request_what_decision: {{reason}}
human_request_tried_planner_setup: The planner added the setup command(s) {{commands}}; the failure came back.
human_request_tried_planner_none: The planner looked once and could not fix it with a setup command.
human_request_tried_planner_said: The planner's conclusion: {{reason}}
human_request_tried_planner_rejected: The planner's one pass produced no valid environment fix: {{error}}
human_request_tried_none: Nothing was changed: PRISM does not edit tests or add workarounds for this kind of failure.
human_request_not_reproduced: it passed on the clean checkout in this run, so the fault is intermittent or depends on the load of this machine
human_option_environment_1: Fix the machine or the project setup so that `{{command}}` passes on a clean checkout (install or provision what is missing, raise the limit), then resolve.
human_option_environment_2: Add a setup script to the repository, list it in `setup_commands` of `.prism/tickets-dag.json`, then resolve.
human_option_environment_3: Change the gate in `prism.config.toml` (for example run it with fewer workers or leave out the test that needs the missing piece), then resolve.
human_option_decision_1: No options were given (the agent named none and the planner could not supply any): write your decision in the note; the ticket then continues with it.
human_request_joined: {{ticket}} joined the open request {{subject}} (same cause).
human_request_title_permission: An agent was refused `{{command}}`
human_request_what_permission: An agent tried to run `{{command}}` and Claude Code refused it, because it is not one of the commands agents may run (`prism permissions show` lists them), and the step then ended without finishing (or the same command was refused twice in a row). Nothing was changed and the work was not marked as a machine problem.
human_request_tried_permission: Nothing: PRISM does not widen what agents may run without being asked.
preflight_card: Preflight before the run: commands in this project were checked against this computer.\n{{lines}}\nInstall what is missing (`prism doctor` lists the plan's prerequisites) and start the run again; tickets whose commands need it will otherwise stop on an environment card.
human_request_permission_skipped: Not offered for the allowlist: {{skipped}}.
human_option_permission_1: Allow `{{command}}` for agents from now on, with any arguments (adds its program and subcommand to `[permissions].allowed_commands`), then resolve.
human_option_permission_2: Switch to allow_everything (agents run any command without asking; only for a sandbox, container or VM), then resolve.
human_option_permission_3: Leave the permissions as they are and change the ticket or the project so the command is not needed, then resolve.
needs_human_milestone_permission: The milestone check's agent was refused `{{command}}`{{#if others}} (also refused: `{{others}}`){{/if}}: not one of the commands agents may run. Allow {{#if others}}them{{else}}it{{/if}} (press Allow, or `prism permissions allow '{{command}}'`) and the check is dispatched again.{{#if skipped}} Not offered: {{skipped}}.{{/if}} Switching to allow_everything is a last resort, only in a sandbox.
attempt_permission_milestone: permission_denied: the milestone check's agent was refused `{{command}}` and could not finish the check
milestone_contradiction_to_planner: The milestone check found a conflict between a ticket's description and its criteria or tests, which a person is not needed to settle: the planner amends the ticket and picks the reading it recommends ({{subject}}). The milestone is checked again when its tickets, fixes included, are verified.\n{{findings}}
decision_for_planner: Decision made by PRISM (the recommended option): {{choice}}. Question: {{question}} Amend the ticket or add the fix tickets so the work follows this choice, and do not ask again.
attempt_permission_denied: permission_denied: the agent was refused `{{command}}` and could not finish the step
permission_denials_noted: Claude Code refused these commands during the dispatch (the agent was told and may adapt): `{{commands}}`
human_wait_notice: Waiting for you: {{waiting}}. Nothing else can move until you answer. The run will wait until {{until}} ({{wait}} from now) and then end as blocked; its state is saved and `prism resume` continues it. Answer with `prism ticket resolve <ticket> --note "..."` (blocked tickets and cards), `prism ticket approve <ticket>` or `prism ticket submit <ticket> --summary "..."`, or `prism milestone resolve <milestone> --note "..."`; `prism status` shows what each one needs. To end the run now: `prism stop`.
human_request_resolved: Human answered {{subject}}: {{note}}. Released: {{tickets}}.
human_request_event: {{subject}} needs a human: {{title}} (affects {{tickets}}).
needs_human_host_error: the gate output shows a fault of this machine (`{{marker}}`); no change to the ticket or its tests can fix that
needs_human_setup_did_not_help: the setup commands the planner added did not make the command pass on the integration branch
needs_human_planner_off: the autonomous planner is switched off, so this goes to a person at once
spend_cap_reached: The run is paused: it has spent ${{spent}} and `[runner] max_run_usd` is ${{cap}}. Nothing new was started once the cap was reached, and the work already running finished. Still pending: {{pending}}. To continue, a person raises the cap (the Raise button, `prism budget raise`, or `prism budget set <usd>`; -1 = unlimited) and runs `prism resume`; an agent cannot change it.
setup_fixed_retry: {{ticket}}: `{{command}}` failed in a worktree prepared before the planner added setup commands, so the failure says nothing about the ticket or the branch. It runs again in a fresh setup and is not counted against the ticket.
quiet_timeout_retry: {{ticket}}: `{{command}}` failed with a timeout, but it passes on the integration branch when nothing else runs: the machine was loaded. It runs once more at a quiet moment, with no failure counted; only a repeat counts.
host_fault_retry: {{ticket}}: `{{command}}` failed with `{{marker}}`, a fault of this machine that did not show on a clean checkout. It runs once more as it is; only a repeat is acted on.
plan_approved: Plan approved by {{who}} at {{time}}: {{slices}} slice(s), {{checks}} check(s) and {{decisions}} edge-case decision(s) in the specification, {{by_person}} of them confirmed by a person.
decision_auto_notice: Decided automatically: {{choice}}\nQuestion ({{ticket}}): {{question}}\nThis is the recommended option and {{ticket}} continues with it. Override with `prism decision override {{id}} <option|text>` or in the app.
decision_auto_resolution: Decision made by PRISM (the recommended option): {{choice}}. Question: {{question}} Build it that way; a person may override it later.
decision_spec_not_written: The decision could not be written into the specification: {{err}}
decision_override_unknown: No automatic decision `{{id}}` exists. Ids look like D1 and D2 (see the notice in Agent Chat).
decision_override_empty: Give the option number or your own answer: `prism decision override <id> <option|text>`.
decision_override_same: Decision {{id}} is already `{{choice}}`; nothing changed.
decision_override_before_work: {{ticket}} has not used the earlier choice yet and gets this one.
decision_override_follow_up: The ticket already ran with the earlier choice, so a follow-up ticket changes the behaviour: {{tickets}}.
decision_override_notice: Decision {{id}} overridden for {{ticket}}: {{choice}}\nQuestion: {{question}}\n{{how}}
decision_follow_up_title: Change behaviour: {{question}}
decision_follow_up_description: Decision {{question}} was taken automatically for {{ticket}} as `{{old}}`. A person overrode it: the behaviour must now be `{{new}}`. Change the code and its tests to match; the specification already records the new choice.
decision_follow_up_criterion: {{question}} now behaves as: {{new}} (an end-to-end test shows it).
scope_off: Its scope is switched off: {{ticket}} waits until scope {{scope}} is switched on again (`prism scope on`).
nav_outside_scope: {{count}} more outside this ticket's scope.
context_refused: `{{path}}` is outside this ticket's scope. If the ticket cannot be done without it, end with `escalate_to_planning` and the reason `scope_too_narrow: {{path}}`.
attempt_scope_too_narrow: scope_too_narrow: the agent needs {{paths}}, outside the scope "{{scope}}"; a person decides whether to widen it
scope_too_narrow_reason: The ticket needs {{paths}}, which lie outside the scope "{{scope}}" ({{why}}).
scope_why_strays: the agent changed them twice and PRISM put the changes back both times
scope_why_asked: the agent asked for them
human_request_title_scope: {{ticket}} needs files outside its scope "{{scope}}"
human_request_what_scope: {{reason}} PRISM does not widen what an agent may touch without being asked. Widening adds the paths to the scope's `{{tier}}` list; the scope file is saved and committed.
human_request_tried_scope: Nothing: the changes outside the scope were put back, and the scope was left as it is.
human_option_scope_1: Widen the scope: add {{paths}} to its `{{tier}}` list, then the ticket continues.
human_option_scope_2: Keep it narrow: leave the scope as it is; the agent is told to work within it (add what it should do instead in the note).
scope_widened_note: The owner widened the scope "{{scope}}": you may now {{verb}} {{paths}}. Continue the ticket.
scope_kept_narrow_note: The owner kept the scope "{{scope}}" as it is: do not touch {{paths}}. Work within the scope or say what is missing.{{#if extra}} The owner adds: {{extra}}{{/if}}
scope_widen_failed: Could not widen the scope "{{scope}}": {{problem}}. The ticket continues with the scope as it was.
scope_widen_done: Widened the scope "{{scope}}": {{paths}} added to its `{{tier}}` list ({{sparse}}).

# Model escalation (promotion to a stronger model). Placeholders for the promotion_* keys:
# {{ticket_id}}, {{step}} (the step's label), {{state_id}}, {{from_pair}} and {{to_pair}} (harness / model),
# {{from_model}}, {{to_model}}, {{trigger}} (the rule's name), {{trigger_label}} (the promotion_trigger_* text),
# {{evidence}} (what was seen), {{spent}} (USD the ticket cost so far); promotion_card also has
# {{estimate}} and {{remaining}} (USD; remaining is empty without a spending cap) and {{over_cap}}
# (set when the estimate is more than is left). promotion_trigger_* only has {{evidence}};
# promotion_declined only {{ticket_id}} and {{to_model}}; promotion_unavailable those and {{from_model}}.
promotion_trigger_weakened_test: a test was weakened or the proof was stubbed ({{evidence}})
promotion_trigger_missing_signal: a review step ended without a valid signal twice
promotion_trigger_same_failure: the agent reports the same failure as last time ({{evidence}})
promotion_trigger_planner_churn: the planner has had to step in repeatedly ({{evidence}})
promotion_trigger_start_above: this kind of step starts on a stronger model
promotion_trigger_local_crash: the local model crashed or timed out twice ({{evidence}})
promotion_applied: Promoted {{ticket_id}} from {{from_pair}} to {{to_pair}} for '{{step}}': {{trigger_label}}. It runs again in a fresh session; the rest of this ticket stays on the stronger model. Spent on this ticket so far: ${{spent}}.
promotion_chip: Promoted to {{to_model}}: {{trigger_label}}
promotion_card: Promote {{ticket_id}} to {{to_model}}? Why: {{trigger_label}}. Approving runs '{{step}}' again on {{to_pair}} (now {{from_pair}}) in a fresh session, and the rest of the ticket stays there. One more pass is estimated at ${{estimate}}{{#if remaining}}, with ${{remaining}} left under the run's spending cap{{#if over_cap}}: more than is left, so raise the cap (`prism budget` or `max_run_usd`) first{{/if}}{{else}} (no spending cap){{/if}}. Declining keeps the model and the normal path. From the command line: `prism ticket resolve {{ticket_id}} --note approve` or `--note decline`.
promotion_declined: A person declined promoting {{ticket_id}} to {{to_model}}; it carries on as before.
promotion_unavailable: {{to_model}} is no longer available, so {{ticket_id}} continues on {{from_model}} as if the promotion had been declined.
