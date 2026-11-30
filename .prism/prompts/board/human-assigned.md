{{#if findings}}Returned to the human assignee. {{findings}}

{{/if}}Assigned to a human. Work in `{{worktree}}` (branch `{{branch}}`), then run `prism ticket submit {{ticket.id}} --summary "<what you did>"`. PRISM commits your changes; QA, the required commands and the merge gate then run as for any ticket.
Acceptance criteria: {{description}}