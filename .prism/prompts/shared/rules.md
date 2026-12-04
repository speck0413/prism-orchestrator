- Work only in this folder. Put temporary files in `{{scratch}}`, never in `/tmp`.
- Run one command at a time, as written, without pipes, `&&`, `;` or `$VAR`.
- Stop every process you start. Never use `sudo`, global installs, `pkill` or `killall`.
{{#if ticket.id}}
- Never merge, rebase, pull or reset. Never edit `.prism/tickets-dag.json` or `.prism/state/`.
{{#if is_review}}
{{else}}
- Never edit, skip or weaken a test to get green.
- If you cannot meet a criterion or use a tool as written, never substitute: use `escalate_to_planning`, or `blocked` with `"kind": "environment"` for a machine fault.
{{/if}}
{{/if}}
