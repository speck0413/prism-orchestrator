# PRISM orchestrator

PRISM turns a plain-language description of an app into a plan of thin, independently testable
slices, then has coding agents build them unattended: each slice in its own git worktree, a
stronger model planning and reviewing, a faster model implementing, and Rust enforcing every gate
(tests, merge checks, milestone end-to-end verification).

It drives existing agent CLIs: Claude Code (primary), with OpenCode, Pi, Codex and Antigravity
supported. It ships as a Rust CLI (`prism`) and a Tauri desktop app (`prism-desktop`).

## Highlights
- **Size-driven planning**: a brief becomes as many slices as the project needs, each with at most
  three acceptance criteria and its own files (`prism plan generate`).
- **Add to a project**: `prism plan extend "<what to add>"` plans a new release (milestone, slices,
  a specification section and a cost estimate) against the plan you already have; `--dry-run` only
  shows it, `--decide N=<choice>` answers its questions, `--run` starts building it.
- **Import an existing project**: `prism import <dir>` (or Home > Import existing project) reads the
  folder (docs, manifests, CI, tests, tree, recent history; secrets are never read), asks only what
  the files do not answer, and plans just the changes you want, with the project's own commands as
  gates. If nothing drives the real app, the first change builds a test that does. A git repository
  is listed with `git ls-files`; `--path <folder or glob>` (repeatable, or "Only look at these
  folders" in the wizard) limits what is read, and the dossier says how many files were left out of
  each top-level folder. Paths that differ only by letter case are reported (they break on Windows
  and macOS).
- **Agent Chat**: a durable per-ticket thread of attempts, reviews, gate results and handoffs that
  every agent reads, and that you can read and write.
- **Unattended by design**: an autonomous planner re-scopes stuck tickets, usage limits are waited
  out or routed to fallback agents, and long-lived agent sessions are resumed instead of restarted.
- **Everything editable**: every word an agent reads comes from markdown under `.prism/prompts/` and
  `.prism/agents/`; built-in defaults only fill missing files or restore factory settings.
- **Configurable workflows**: state machines with agent, command and human-approval steps, roles
  mapped to any harness and model, and per-role or per-model fallbacks.
- **Real accounting**: per-dispatch tokens and cost by model, role and tool, plus a configuration
  fingerprint of the prompts, tools and workflow each dispatch used.

## Controlling a run
Works the same for a run started from a terminal and from the desktop app (same workspace):

- `prism pause`: finish the agent steps in progress, then pause. `prism stop`: stop now; agents are
  killed, interrupted steps are requeued and redone (in the same agent session where possible) on the
  next run, and `prism stop` prints what was interrupted. `prism resume [--max-parallel n]` starts a run
  and refuses while one is active.
- `prism status` shows the run state, the active process, the agents working (ticket and step) and
  what waits (a human, usage, a pending pause). `prism ticket resolve <id> --note <text> [--state <id>]`
  unblocks a blocked ticket (through the run's inbox while a run is active).
- The desktop app shows the same as a status line with labelled **Pause (after current steps)**,
  **Stop now** (asks first) and **Resume** buttons.
- Agents get a private scratch folder, `$PRISM_SCRATCH` (under `.prism/state/scratch/<ticket>/`), for
  temporary files and logs. `[roles.skeleton]` in `prism.config.toml` may name a stronger agent for
  skeleton slices, which never use a fallback agent unless that role names one.

## How apps look
Apps PRISM builds with a screen follow a UI guide: PRISM's own (`.prism/design/prism/ui-guide.md`, with colour
tokens, a phone-ready starter shell and a style check that new projects copy), none, or a markdown file of
your own. Choose in **Settings > How work flows > How apps look**, or in `prism.config.toml`:

```toml
[design]
system = "prism"   # "prism" (default), "none", or a markdown file inside the project, e.g. "docs/design-system.md"
phone = true       # also check every screen at phone width (390 x 844, touch)
```

A path must be relative, stay inside the project and end in `.md`. With `"none"` no look and feel guidance
reaches the agents and new apps get no starter styling; with your own file the agents follow it and the starter
styling is still generated. The older `[planning] ui_default_profile` key is ignored; old configs still load.

## Build
See [docs/BUILD.md](docs/BUILD.md). In short:

```bash
cargo build --release --bin prism
npm install && npm run desktop:build
```

## Status
Early and moving fast. Expect breaking changes to configuration and file formats.

## License
MIT
