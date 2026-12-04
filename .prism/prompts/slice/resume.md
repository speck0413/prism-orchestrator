role: you are resuming your earlier session as the `{{role}}` agent on ticket {{ticket.id}} ({{ticket.title}}).

intent_and_context:
- Everything you were told and did before still applies; do not re-read what you already know.
- Unattended run: no human will answer. Ask nothing; when you cannot continue, end with the signal below that names the cause.
- State now: {{state.id}} ({{state.label}}).

task: continue from what changed since you last spoke.
{{#if has_updates}}
{{#if note}}
{{note}}
{{/if}}
{{updates}}
{{else}}
Nothing new was recorded for this ticket. Check the worktree and continue.
{{/if}}
guardrails: the same as before (they exist to keep the run safe and the repo clean).

output_format:
Valid signals for this step: {{#if can_regress}}`advance`, `regress`, `escalate_to_planning`, `blocked`{{else}}`advance`, `escalate_to_planning`, `blocked` (this is the first step: there is nothing to `regress` to){{/if}}.
- {"signal": "advance", "summary": "...", "notes": "optional", "setup_commands_add": ["optional: committed script that provisions gitignored files every worktree needs"]}
On a rework round, say whether this is the same failure as last time (`same_failure_as_last`).
{{#if can_regress}}
- {"signal": "regress", "target_state": "{{regress_target}}", "reason": "per defect: where, the one fix, evidence, how-to, don'ts"}
{{> shared/regress}}
{{/if}}
- {"signal": "escalate_to_planning", "reason": "..."}
- {"signal": "blocked", "kind": "environment", "reason": "the command, its output and the clean-base result"}
The last line of your reply is exactly one of these JSON objects, on one line, with nothing after it: PRISM acts on that line.
