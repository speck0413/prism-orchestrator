# Wording of plan rejections (fed back to the planner) and of the planner's effects on the board,
# one `key: text` per line (`\n` is a line break).
the_plan_json_does: the plan JSON does not match the contract: {{err}}
new_ticket_has_an: new ticket '{{id}}' has an empty title
new_ticket_has_an.2: new ticket '{{id}}' has an empty description (it must state acceptance criteria)
unknown_ticket: unknown ticket '{{ticket_id}}'
ticket_is_not_blocked: ticket '{{ticket_id}}' is {{a0}}, not blocked; it cannot be resumed
ticket_is_waiting_for: ticket '{{ticket_id}}' is waiting for a human
ticket_is_blocked_with: ticket '{{ticket_id}}' is blocked with kind '{{a0}}', which only a human may resolve
ticket_has_no_open: ticket '{{ticket_id}}' has no open escalation
resume_state_is_not: resume_state '{{state_id}}' is not a state of the implementation machine
resume_of_needs_a: resume of '{{ticket_id}}' needs a `note` with specific guidance
planner_resumed_at: Planner resumed {{ticket_id}} at '{{state}}': {{a0}}
amend_of_has_an: amend of '{{ticket_id}}' has an empty description
unknown_ticket.2: unknown ticket '{{ticket_id}}'
ticket_is_and_cannot: ticket '{{ticket_id}}' is {{a0}} and cannot be amended
planner_amended: Planner amended {{ticket_id}}: {{a0}}
resumed_at: \s(resumed at '{{state}}': {{note}})
unknown_ticket.3: unknown ticket '{{ticket_id}}'
ticket_is_and_cannot.2: ticket '{{ticket_id}}' is {{a0}} and cannot be split
ticket_is_waiting_for.2: ticket '{{ticket_id}}' is waiting for a human
split_of_needs_replacement: split of '{{ticket_id}}' needs replacement tickets in `into`
ticket_id_is_invalid: ticket id '{{id}}' is invalid (letters, digits, '-' and '_' only)
ticket_id_already_exists: ticket id '{{id}}' already exists
inherit_work_is_not: inherit_work '{{inherit}}' is not one of the replacement tickets
superseded_by: Superseded by {{a0}}
planner_split_into: Planner split {{ticket_id}} into {{a0}}{{a1}}.
inherit_worktree: . This ticket's worktree starts from {{ticket_id}}'s branch: its work so far is already here; read {{ticket_id}}'s thread with `board show {{ticket_id}}` before changing it.
created_by_the_planner: Created by the planner from a split of {{ticket_id}} ({{a0}}): {{a1}}{{a2}}
unknown_milestone: unknown milestone '{{milestone_id}}'
ticket_id_is_invalid.2: ticket id '{{id}}' is invalid (letters, digits, '-' and '_' only)
ticket_id_already_exists.2: ticket id '{{id}}' already exists
created_by_the_planner.2: Created by the planner for milestone {{milestone_id}}: {{a0}}
planner_added_to_milestone: Planner added {{a0}} to milestone {{milestone_id}}; its end-to-end check runs again once they are verified.
the_plan_leaves_ticket: the plan leaves ticket '{{id}}' blocked: resume, amend or split it, or use escalate_human
the_plan_does_not: the plan does not address milestone '{{id}}': add fix tickets to it with add_tickets, or use escalate_human
the_resulting_ticket_dag: the resulting ticket DAG is invalid: {{e}}
planner_rationale: Planner rationale: {{a0}}
