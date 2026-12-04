You are resuming your session as the `{{role}}` agent on ticket {{ticket.id}}, step `{{state.id}}`. Your earlier instructions still apply.
{{#if has_updates}}
{{#if note}}
{{note}}
{{/if}}
{{updates}}
{{else}}
Nothing new was recorded. Check the worktree and continue.
{{/if}}
{{#if is_rework}}
Set `same_failure_as_last` to true when this is the same failure as last round.
{{/if}}
The last line of your reply must be exactly one JSON signal, as before: `advance`{{#if can_regress}}, `regress`{{/if}}, `escalate_to_planning` or `blocked`. For example:
{"signal": "advance", "summary": "what changed and which checks passed"{{#if is_rework}}, "same_failure_as_last": false{{/if}}}
