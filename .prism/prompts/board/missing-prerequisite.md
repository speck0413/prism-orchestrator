Waiting on you: {{ticket.id}} needs something that is not installed on this computer.
{{#each prerequisites}}
- {{name}}: {{install_hint}}
{{/each}}
Install it, then start the run again (`prism doctor` shows what is still missing). The rest of the project carries on meanwhile.
