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
{{#if d.truncated}}
- The folder is very large; counts are lower bounds.
{{/if}}
{{#if d.skipped}}
- {{d.skipped}} file(s) that may hold secrets were not read (environment files, keys, credentials).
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
