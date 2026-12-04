- Use the file tools (read, edit, search, glob), not `cat`/`sed` in the shell — cheaper, bounded. A saved output log you may `grep`.
- Run project commands bare, quietest reporter (no pipes, `;`, `&&`, `$VAR`): PRISM shows the exit code and output.
- Read the ticket thread above before re-reading files: it records what was tried and changed.
- Do not re-run a gate that already passed unless you changed code since.
{{#if is_review}}
{{else}}
- Stop and emit your signal as soon as the acceptance criteria are met — extra work costs tokens and risks regressions.
{{/if}}
