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
base_needs_fix: the plan does not fix the integration branch: `{{command}}` fails on it, so tickets cannot pass their gate whatever they change. Add a fix ticket with add_tickets (its acceptance criteria say when `{{command}}` passes on the integration branch), or use escalate_human. Do not resume the waiting tickets: they are not the problem.
review_needs_fix: the plan does not address the reviewer's findings: add fix tickets with add_tickets (they are made prerequisites of the reviewed ticket automatically), amend the ticket or tickets whose acceptance criteria cannot be met as written, or use escalate_human. Do not resume the reviewed ticket: it is not blocked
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
