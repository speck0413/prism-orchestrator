'{{state.label}}' failed {{count}} times in a row for {{ticket.id}}; PRISM stopped it instead of starting another round.
{{#each failures}}
- Round {{round}}: {{gate}}{{#if exit_code}}, exit code {{exit_code}}{{/if}}{{#if log}}, log `{{log}}`{{/if}}
{{/each}}

Retry it (a note for the agent is optional), edit the ticket, or stop and take it over. From the command line: `prism ticket resolve {{ticket.id}} --note "<note>"` retries, `--note stop` takes it over.
