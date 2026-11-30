# Wording of the records PRISM itself writes on the ticket board (agents read them in their
# thread) and of the reasons it gives when work stops. One `key: text` per line; `\n` is a line
# break, `\s` a leading space. A key without a line here is shown as the bare key.
escalation_resolved: Human resolved the escalation; resuming at '{{next_state_id}}': {{a0}}
milestone_resolved: Human resolved the milestone block; its end-to-end check will run again: {{a0}}
usage_waiting: {{ticket_id}} is waiting for usage {{a0}}: {{a1}} is out of usage and has no usable fallback ({{a2}}).
usage_available: {{a0}} is available again after {{a1}}s; new dispatches return to it.
plan_rejected: Plan rejected (intervention {{attempt}}/{{max_attempts}}); nothing was applied: {{error}}
resume_failed: Could not resume the {{role_key}} session {{a0}} of {{a1}} (idle {{idle}}s): {{a2}}. Starting a fresh agent with the full prompt.
attempt_budget_exceeded: budget_exceeded: the dispatch was stopped by the per-dispatch budget before it emitted a signal
sessions_disabled: The harness failed when given a new session for {{a0}} ({{role_key}}): {{a1}}. Dispatching again without a session; this ticket's agents start fresh for the rest of this run.
merge_conflict: Merge conflict with `{{integration_branch}}` on [{{files_list}}] (attempt {{a0}}/{{max_retries}}); sent back to '{{target_state}}' to resolve it.
handoff_no_summary: {{a0}} merged (no implementer summary recorded).
escalated: Escalated ({{kind}}): {{reason}}
prompt_populated: Prompt file {{a0}} was missing or empty; it was written from the factory default and read from disk.
prompt_unknown_placeholder: Prompt file {{a0}} uses the placeholder {{a1}}, which PRISM does not fill in here; it was left as written.
reason_provider_unavailable: Model provider still unavailable in '{{a0}}' after {{a1}} back-off retries: {{err}}
reason_harness_not_started: PRISM could not start harness '{{a0}}' for step '{{a1}}' (role {{role_key}}): {{err}}
reason_no_failure_route: Step '{{from_id}}' failed and the flow names no state to return to (no `on_fail`, no earlier rework target): {{reason_clone}}
reason_merge_failed: Failed to merge worktree branch {{wt_branch}} into integration branch (aborted cleanly): {{merge_err}}
reason_worker_error: PRISM could not run {{ticket_id}}: {{a0}}. This is an infrastructure failure (git, worktree or filesystem), not an agent failure; fix the cause and resolve the ticket to retry.
reason_worker_panic: PRISM worker for {{ticket_id}} panicked: {{a0}}. The ticket's worktree is preserved; this is a PRISM defect, not an agent failure.
needs_human_blocked_again: it is blocked again after the autonomous planner used all {{max_attempts}} interventions allowed for it
needs_human_planner_exhausted: the autonomous planner used all {{max_attempts}} interventions without resolving it (last error: {{error}})
needs_human_milestone_blocked: the milestone end-to-end agent reported blocked: {{reason}}
planner_checkout_failed: PRISM could not prepare the planner's checkout: {{err}}
planner_harness_not_started: PRISM could not start the planner's harness '{{a0}}': {{err}}
milestone_could_not_start: Milestone {{a0}} {{e2e_label}} could not start (failed to prepare an isolated checkout): {{err}}
milestone_harness_failed: Milestone {{a0}} {{e2e_label}} harness failed: {{a1}}
milestone_tag_failed: Milestone {{a0}} passed {{e2e_label}} at {{head_sha}} but tagging {{tag_name}} failed: {{err}}
milestone_command_failed: The E2E agent reported success but required_command `{{a0}}` exited with {{a1}} at {{head_sha}}: {{a2}}
reason_blocked_in_plan: Ticket is currently blocked awaiting user resolution.
planner_split_git_failed: git could not carry out the split of {{a0}}: {{e}}
reason_usage_gave_up: {{a0}} has been out of usage for {{a1}}s, longer than [runner].max_usage_wait_secs = {{max_wait_secs}}, and no fallback is usable: {{a2}}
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
gate_line: {{gate}} `{{command}}` {{verdict}} (exit {{exit_code}})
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
review_approved: Approved: {{a0}}
review_changes_requested: Changes requested: {{a0}}
gate_decision: Human {{verdict}} '{{a0}}'.
gate_decision_note: Human {{verdict}} '{{a0}}': {{note}}
milestone_failed: Milestone end-to-end check did not pass: {{reason}}
milestone_passed: Passed at {{head_sha}}, tagged {{tag_name}}: {{a0}}
prompt_problem: Prompt file {{a0}}: {{a1}}.
reason_harness_failed: Harness execution failed in '{{a0}}': {{err}}
planner_dispatch_failed: the planner dispatch failed: {{err}}
gate_output_entry: $ {{a0}} (exit {{a1}})\n{{a2}}
board_show_title: PRISM board ({{count}} entries)
board_show_title_subject: PRISM board — {{subject}} ({{count}} entries)
board_show_older: \s\s({{count}} older entries not shown; raise --limit)
board_show_entry: [{{time}}] {{subject}} {{kind}} by {{author}}: {{body}}
board_show_command: \s\s\s\scommand: `{{command}}` (exit {{exit_code}})
board_show_output_line: \s\s\s\s| {{line}}
board_show_files: \s\s\s\s{{label}}: {{files}}
merge_conflict_regress_reason: Parallel-wave merge conflict with '{{integration_branch}}' on [{{files_list}}] (attempt {{a0}}/{{max_retries}})
merge_conflict_event: Merge conflict with {{integration_branch}} on [{{files_list}}]; started the merge in the worktree and regressed {{ticket_id}} to {{target_state}} for automatic resolution (attempt {{a0}}/{{max_retries}}).
human_submitted: Submitted by a human: {{summary}}
