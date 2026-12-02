# Wording of plan rejections (fed back to the planner) and of the planner's effects on the board,
# one `key: text` per line (`\n` is a line break).
the_plan_json_does: the plan JSON does not match the contract: {{err}}
new_ticket_has_an: new ticket '{{id}}' has an empty title
new_ticket_has_an.2: new ticket '{{id}}' has an empty description (it must state acceptance criteria)
unknown_ticket: unknown ticket '{{ticket_id}}'
ticket_is_not_blocked: ticket '{{ticket_id}}' is {{status}}, not blocked; it cannot be resumed
ticket_is_waiting_for: ticket '{{ticket_id}}' is waiting for a human
ticket_is_blocked_with: ticket '{{ticket_id}}' is blocked with kind '{{kind}}', which only a human may resolve
ticket_has_no_open: ticket '{{ticket_id}}' has no open escalation
resume_state_is_not: resume_state '{{state_id}}' is not a state of the implementation machine
resume_of_needs_a: resume of '{{ticket_id}}' needs a `note` with specific guidance
planner_resumed_at: Planner resumed {{ticket_id}} at '{{state}}': {{note}}
resume_already_satisfied: Planner resume of {{ticket_id}} was not needed: the amend in the same plan already requeued it.
amend_of_has_an: amend of '{{ticket_id}}' has an empty description
unknown_ticket.2: unknown ticket '{{ticket_id}}'
ticket_is_and_cannot: ticket '{{ticket_id}}' is {{status}} and cannot be amended
planner_amended: Planner amended {{ticket_id}}: {{description}}
resumed_at: \s(resumed at '{{state}}': {{note}})
unknown_ticket.3: unknown ticket '{{ticket_id}}'
ticket_is_and_cannot.2: ticket '{{ticket_id}}' is {{status}} and cannot be split
ticket_is_waiting_for.2: ticket '{{ticket_id}}' is waiting for a human
split_of_needs_replacement: split of '{{ticket_id}}' needs replacement tickets in `into`
ticket_id_is_invalid: ticket id '{{id}}' is invalid (letters, digits, '-' and '_' only)
ticket_id_already_exists: ticket id '{{id}}' already exists
inherit_work_is_not: inherit_work '{{inherit}}' is not one of the replacement tickets
superseded_by: Superseded by {{new_ids}}
planner_split_into: Planner split {{ticket_id}} into {{new_ids}}{{inherit_note}}.
inherit_worktree: . This ticket's worktree starts from {{ticket_id}}'s branch: its work so far is already here; read {{ticket_id}}'s thread with `board show {{ticket_id}}` before changing it.
created_by_the_planner: Created by the planner from a split of {{ticket_id}} ({{original_title}}): {{title}}{{inherit_note}}
unknown_milestone: unknown milestone '{{milestone_id}}'
ticket_id_is_invalid.2: ticket id '{{id}}' is invalid (letters, digits, '-' and '_' only)
ticket_id_already_exists.2: ticket id '{{id}}' already exists
created_by_the_planner.2: Created by the planner for milestone {{milestone_id}}: {{title}}
planner_added_to_milestone: Planner added {{new_ids}} to milestone {{milestone_id}}; its end-to-end check runs again once they are verified.
the_plan_leaves_ticket: the plan leaves ticket '{{id}}' blocked: resume, amend or split it, or use escalate_human
base_needs_fix: the plan does not fix the environment: `{{command}}` fails on the integration branch, so tickets cannot pass their gate whatever they change. Use `setup_commands_add` (each entry runs a committed script that provisions what is missing), `add_tickets` (a fix ticket owning the broken product files), or `escalate_human`. Nothing else is allowed here.
environment_plan_restricted: this subject is an environment problem or a decision, not a ticket to rework: the only allowed actions are `setup_commands_add` (each entry runs a committed script that provisions what is missing), for a broken integration branch `add_tickets` (a fix ticket owning the broken product files), and `escalate_human` (with `options` and `recommended`). Do not resume, amend, split or add tickets, and do not instruct test edits or workarounds.
setup_commands_add_empty: setup_commands_add has no commands
setup_command_already_runs: `{{command}}` is already one of the plan's setup commands; it did not fix the problem, so use `escalate_human`
planner_added_setup_commands: Planner added setup commands that now run in every worktree: {{commands}}
setup_commands_added_note: PRISM added these setup commands to the project: {{commands}}. They run in every worktree before work starts; continue with the ticket as written. Do not edit tests outside your owned paths; if the gate still fails for a reason outside the ticket, emit `blocked` with kind `environment`.
review_needs_fix: the plan does not address the reviewer's findings: add fix tickets with add_tickets (they are made prerequisites of the reviewed ticket automatically), amend the ticket or tickets whose acceptance criteria cannot be met as written, or use escalate_human. Do not resume the reviewed ticket: it is not blocked
acceptance_needs_fix: the plan does not address the release-acceptance issues: add fix tickets with add_tickets (one per defect cluster; each names the issue ids it fixes and reaches the user-facing layer), amend a ticket, or use escalate_human
acceptance_unplanned_issues: no new or amended ticket names these acceptance issues: {{ids}}. Every issue id must appear in the title, description or acceptance criteria of the ticket that fixes it
the_plan_does_not: the plan does not address milestone '{{id}}': add fix tickets to it with add_tickets, or use escalate_human
the_resulting_ticket_dag: the resulting ticket DAG is invalid: {{e}}
planner_rationale: Planner rationale: {{rationale}}
ticket_id_renamed: The plan named a new ticket '{{old_id}}', which already exists (or is used twice in the plan); PRISM named it '{{new_id}}' and updated the plan's references to it.
split_loses_user_facing: split of '{{ticket_id}}' leaves no vertical or integration replacement (and no integration ticket wiring one): the user-facing behaviour it covered would no longer be built; make at least one replacement `vertical` or `integration`
new_ticket_has_no_criteria: new ticket '{{id}}' has no `acceptance_criteria`: give 1 to {{max}} checks that are each verifiable end to end, so the agent and QA know when it is done
new_ticket_has_too_many: new ticket '{{id}}' has {{count}} acceptance criteria; the limit is {{max}}: split it or keep the {{max}} that matter
prerequisite_for_unknown: prerequisite_for names unknown ticket '{{ticket_id}}'
prerequisite_for_new: prerequisite_for names '{{ticket_id}}', which this same action creates; name the existing tickets that must wait for the new ones
prerequisite_for_done: ticket '{{ticket_id}}' is {{status}}; a finished ticket cannot wait for new prerequisites
prerequisite_cycle: prerequisite_for '{{ticket_id}}' would create a cycle: new ticket '{{new_id}}' already depends on it (directly or through other tickets)
planner_made_prerequisite: Planner made {{new_ids}} prerequisites of {{ticket_id}}: it is not dispatched until they are verified.
prerequisites_not_wired: WARNING: this plan added {{new_ids}} but {{ticket_id}} does not wait for them, so it is dispatched again at once, before they are merged. If they are prerequisites of {{ticket_id}}, list it in the action's `prerequisite_for`.
base_fix_owned_paths: a fix ticket for a broken integration branch must list `owned_paths` (the broken product files) and must not own tests or e2e files: editing, skipping or weakening tests is a workaround, not a fix. The one exception is a test's timeout or configuration: set `test_change` to `timeout` or `config` on that ticket (it may then own the test file and may not change any assertion)
test_change_invalid: ticket {{id}} sets `test_change` to something other than `timeout` or `config`; use one of those for a test's timeout or configuration change, or leave it out
test_change_marker: Test {{kind}} change only — no assertion, expected value, test name or test count may change; only timeout, retry, worker or configuration values.
test_change_criterion: `git diff` of the test files shows only a timeout or configuration change; no assertion, expected value, test name or test count differs.
