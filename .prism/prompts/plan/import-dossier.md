# Project dossier: {{d.name}}

What PRISM found by reading the folder (no agent was involved). Nothing here was changed.

## Overview
- Kind: {{d.kind}}
- Stack: {{#if d.stack}}{{d.stack}}{{else}}not detected{{/if}}
{{#if d.languages}}
- Languages by file count:
{{#each d.languages}}
  - {{name}}: {{files}}
{{/each}}
{{/if}}
- Files read: {{d.scanned_files}} of {{d.total_files}}{{#if d.via_git}} (listed with git: tracked files and untracked files that are not ignored){{/if}}
{{#if d.paths}}
- Only these folders were read: {{d.paths}}
{{/if}}
{{#if d.truncated}}
- The folder is very large: only the first {{d.max_files}} files were read, so every count here is a lower bound.
{{/if}}
{{#if d.left_out_any}}
- {{d.left_out_total}} file(s) were left out and are not described anywhere in this dossier:
{{#each d.left_out}}
  - {{folder}}: {{files}} ({{why}})
{{/each}}
{{/if}}
{{#if d.case_collisions}}
- Warning: {{d.case_total}} pair(s) of paths differ only by letter case, which breaks on Windows and macOS:
{{#each d.case_collisions}}
  - {{pair}}
{{/each}}
{{/if}}
{{#if d.skipped}}
- {{d.skipped}} file(s) that may hold secrets were not read (environment files, keys, credentials).
{{/if}}

{{#if d.scoped}}
## Scope: {{d.scope_name}} (`{{d.scope_id}}`)
This dossier describes one part of a very large repository ({{d.total_files}} files in all). Everything below was read inside the scope, plus the files at the top level.
- PRISM may change: {{d.scope_change}}
{{#if d.scope_read}}
- Can read, not change: {{d.scope_read}}
{{/if}}
{{#if d.scope_checks}}
- The scope's own checks:
{{#each d.scope_checks}}
  - {{line}}
{{/each}}
{{/if}}
{{#if d.repo_tree}}
- Where the scope sits in the whole repository (top two levels, with file counts):

```
{{#each d.repo_tree}}
{{line}}
{{/each}}
```
{{/if}}

{{/if}}
## Manifests
{{#each d.manifests}}
- `{{path}}` ({{kind}}){{#if summary}}: {{summary}}{{/if}}
{{/each}}

## Commands found
{{#if d.commands}}
{{#each d.commands}}
- {{role}}: `{{command}}` (from {{source}})
{{/each}}
- Proposed gate (what must pass before a change is merged): {{#if d.gate_commands}}`{{d.gate_commands}}`{{else}}none found{{/if}}
{{else}}
- None found.
{{/if}}

## Tests
- Test files: {{d.test_files}}{{#if d.test_runners}} (frameworks: {{d.test_runners}}){{/if}}
{{#if d.test_folders}}
- Folders with tests: {{d.test_folders}}
{{/if}}
{{#if d.test_naming}}
- Naming: {{d.test_naming}}
{{/if}}
- End-to-end specs: {{d.e2e_total}}, of which {{d.e2e_real}} drive the real app and {{d.e2e_stand_in}} drive a stand-in{{#if d.stand_in_files}} ({{d.stand_in_files}}){{/if}}
{{#if d.needs_e2e_harness}}
- No end-to-end spec drives the real app: the project has nothing yet that verifies a change the way a user would.
{{/if}}

## Layout
- Source roots: {{d.source_roots}}
{{#if d.test_location}}
- Tests live in: {{d.test_location}}
{{/if}}
{{#if d.entry_points}}
- Entry points: {{d.entry_points}}
{{/if}}
{{#if d.tree}}

```
{{#each d.tree}}
{{line}}
{{/each}}
```
{{/if}}
{{#if d.commits}}

## Recent history (subjects only)
{{#each d.commits}}
- {{subject}}
{{/each}}
{{/if}}
{{#if d.docs}}

## Documentation
{{#each d.docs}}

### {{path}}{{#if cut}} (start of the file){{/if}}

{{text}}
{{/each}}
{{/if}}
