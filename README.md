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
