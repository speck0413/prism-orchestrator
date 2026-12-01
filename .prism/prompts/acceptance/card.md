Release acceptance, round {{round}}: {{#if percent}}{{percent}}% works for a user{{else}}not measured (a deterministic check failed first){{/if}}
Issues: {{critical}} critical, {{major}} major, {{minor}} minor.{{#if fixed}} Fixed since the last round: {{fixed}}.{{/if}}
Report: {{report}}
{{#if is_clean}}
No critical or major issue is open. {{#if minor}}The minor ones are listed in the report as the polish backlog. {{/if}}Tagged {{release_tag}}; the run is complete.
{{/if}}
{{#if is_fixing}}
Issues at or above `{{auto_fix}}` go to the planner now as {{subject}}; round {{next_round}} checks them again once the fix tickets are verified.
{{/if}}
{{#if is_approval}}
Waiting for you. Issues to decide:
{{#each issues}}
- {{id}} ({{severity}}, {{area}}): {{title}}
{{/each}}
To approve: `prism acceptance approve all` or `prism acceptance approve <id> <id>`. Approved issues go to the planner; the rest stay in the report.
{{/if}}
{{#if is_open}}
Round limit reached ({{max_rounds}}) with issues still open: {{open_ids}}. The run completes as accepted with open issues; no release tag was created. Decide whether to fix them by hand or run again.
{{/if}}
{{#if is_failed}}
The acceptance review could not be completed: {{problem}} The run is blocked. Look at the report, then run `prism run` again to retry the round.
{{/if}}
