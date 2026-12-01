SETUP COMMANDS REFUSED: your `advance` in '{{state.id}}' listed `setup_commands_add` entries that PRISM did not register. The step itself was accepted.
{{#each rejected}}
- `{{command}}`: {{reason}}
{{/each}}
{{#if accepted}}
Registered (they run in every worktree once this ticket merges): {{accepted}}
{{/if}}
If the provisioning is still needed, fix the entry (a script committed in the repository, no `sudo`, no system packages, paths inside the project) and list it again in `setup_commands_add` on your next `advance`.
