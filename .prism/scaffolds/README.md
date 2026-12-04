# PRISM scaffolds

A scaffold is a ready-made starting project that PRISM generates deterministically, once, before any
coding agent works. The planner picks one by id (or `none`), and the skeleton slices then adapt and
extend the generated project instead of hand-writing boilerplate file by file. Nothing about a
language or project type is built into the program: everything is in these folders.

- Factory scaffolds are compiled into PRISM. A missing or empty file is written back from them when a
  workspace is opened, created or validated; a file you edited is never overwritten.
- A folder here always wins over the factory scaffold with the same id. Add your own folder to add a
  scaffold.
- `prism scaffold list` shows them (`default`, `modified`, `custom`), `prism scaffold show <id>`
  describes one, `prism scaffold apply <id> --dir <path> --param project_name=Demo` generates one into a
  directory to try it, and `prism scaffold restore <id>|--all` puts factory ones back.

## Adding a scaffold

Create `.prism/scaffolds/<id>/` (lowercase letters, digits, hyphens; the folder name is the id) with:

```
scaffold.toml     what it is and what a plan inherits
guide.md          a short markdown guide for agents: layout, where things go, pinned versions
files/            the template tree
```

### scaffold.toml

| Key | Meaning |
| --- | --- |
| `id`, `name`, `description` | the id equals the folder; the description is one line the planner reads |
| `languages`, `project_types`, `size` | `project_types` match the domain profiles (`ui_ux_app`, `cli_script`, `tui_app`, `library_full_repo`); `size` is `small`, `medium`, `large` or `any` |
| `[[parameters]]` | `name` (snake_case), `type` (`string`, `identifier`, `list`, `integer`, `boolean`), `description`, optional `default` (without one the parameter is required), `min_items` for lists |
| `commands` | generator and init commands, run in order in the project directory before the files are written |
| `post_commands` | commands run after the files are written (a lock file, an install) |
| `gate_commands`, `setup_commands`, `ignore_patterns` | the plan's defaults for the checks before every merge, the preparation of a fresh checkout and `.gitignore` |
| `[[prerequisites]]` | `name`, `check` (exits 0 when present), `install_hint` (one plain sentence) |
| `[conventions]` | `source_roots`, `module_naming`, `test_location`, `test_naming`, `entry_points`, `shared_files` (hot spots only skeleton and integration slices own), `registration_points`, `ui_guide` (the project's copy of the UI guide, for example `docs/ui-guide.md`: agents are pointed at it) |
| `[[design_files]]` | a file of the UI kit copied into the project: `from` (a path inside `.prism/design/prism/`; the workspace's own copy wins), `to` (a path inside the project), `guide = true` for the two guide documents. Copied byte for byte, never rendered. `[design] system = "none"` copies none of them; a project's own guide copies all but the `guide = true` ones. Templates and command lists can test `{{#if design_kit}}` (the kit is in the project) and `{{#if design_prism_guide}}` (PRISM's guide documents are too); a list entry or command that renders empty is dropped |
| `[launch.stable]`, `[launch.experimental]` | how PRISM starts the product for a smoke check; it must end by itself |

Prefer the language's own init tools in `commands` with pinned versions; avoid interactive generators
and anything that pulls "latest" unpinned. Network access is allowed while a scaffold is generated, but
write exact versions into the template files and commit lock files (generate them in `post_commands`).

### Parameters

`project_name` and `areas` (a `list` of capability area names, one module/crate/feature folder each) are
filled in by PRISM when the planner leaves them out. From `project_name` these are derived:
`{{project_slug}}` (`acme-notes`), `{{project_snake}}` (`acme_notes`), `{{project_pascal}}` and
`{{project_lit}}` (safe inside a string literal). `commands` and `post_commands` may only use `identifier`,
`integer` and `boolean` parameters and the derived `project_slug`/`project_snake`/`project_pascal`: free text
never reaches a shell.

### UI scaffolds and the `shell` parameter

A scaffold for a graphical app (`project_types = ["ui_ux_app"]`) carries the PRISM UI kit with `[[design_files]]`
and gates on `node scripts/check-ui-style.mjs`. `typescript-web-app` and `rust-tauri-app` both declare `shell` (`identifier`, default
`simple`): the shell of the UI guide (UI-20), `simple`, `workspace` or `data`, chosen by the planner from the
specification's "Design" section and rendered into `ui/src/app.config.ts` as a typed constant, so a wrong value
fails `tsc` in the gate. Its starter shell (`ui/src/shell/`, from `.prism/design/prism/shell/`) is phone-ready: a
command registry, a command row on wide windows, a 48 px top bar and a 56 px bottom bar with a "More" sheet below
600 px, state helpers (`emptyState`, `loadingState`, `inlineError`, `toast`, `busy`) and layout and theme specs. In
`rust-tauri-app` those specs are component specs with the stand-in backend (`e2e/component/`), the window's minimum
size is 320 x 480 and `e2e/app/native.ts` can `resize` the real window.

### Templates

`files/` is rendered with the same template engine as the prompts (see `.prism/prompts/README.md`):
`{{name}}`, `{{#if x}}...{{/if}}`, `{{#each areas}}...{{/each}}` (inside: `{{name}}`, `{{slug}}`, `{{snake}}`,
`{{pascal}}`, `{{lit}}`; `areas_sorted` lists them alphabetically, for languages whose formatter sorts
module lists), `\{{` for a literal `{{`. Paths are templates too. A file whose path mentions `{{area.slug}}`
(or `area.name`, `area.snake`, `area.pascal`, `area.lit`, `area.index`) is written once per area. Text
files are rendered, binary files copied. Every file is written after `commands`.

Design rules that keep scaffolds useful to small models:

- Keep it as small as it can be while giving the structure, a component harness, an end-to-end harness
  and registration points.
- Registration should happen once, up front: one module list (or automatic discovery) that already names
  every planned area, so feature slices never edit shell files. List those files in `registration_points`
  and, with the other hot spots, in `shared_files`; per-area files must never be shared.
- `gate_commands` must include the build or static check and the end-to-end test command, run unattended and
  end by themselves. If a build needs generated input (a built frontend), the setup and gate lists must
  produce it before any command that needs it. Re-run the dependency install at the start of the gate, so a
  checkout whose lock file changed after a merge is not stale.
- Do not install into the system or the user's home from `setup_commands`.
- Run the generated project's own gates once for real (`cargo test -- --ignored real_scaffolds`) before
  trusting a scaffold.
