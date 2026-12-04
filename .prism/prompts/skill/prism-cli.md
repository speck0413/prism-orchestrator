---
name: {{skill_name}}
description: Invoke PRISM's deterministic Rust orchestrator CLI and emit structured AgentSignal JSON.
---

# PRISM Orchestrator CLI Skill

- **PRISM Binary:** `{{bin}}`
- **Environment Variable:** `$PRISM_BIN` (points to `{{bin}}`)

## Available Commands (read-only)

```bash
# Inspect active Planning/Implementation states, ready tickets, and context limits
"{{bin}}" status [--workspace <path>] [--config <path>] [--dag <path>]

# Validate a tickets-dag.json file and print parallel waves
"{{bin}}" dag validate <file>

# List effective models and logical tier aliases
"{{bin}}" models list [--config <path>]

# Read the ticket board (attempts, reviews, gates, handoffs, notes); subject = ticket ID,
# `milestone:<id>` or `general`
"{{bin}}" board show [<subject>] [--limit <n>]

# Leave a note other agents will see in their prompt (API contracts, shared files, traps)
"{{bin}}" board comment <subject> <text>

# Code navigation: capped, sorted answers that name their source (exit 1 = nothing found)
"{{bin}}" nav def|symbol|refs|callers|callees|outline|includes|files|symbols|map <name-or-path> [--path <dir>] [--json]

# Part of a file in your scope (a path outside it is refused: see the reason it prints)
"{{bin}}" context show <path>[:<from>-<to>]
```

PRISM itself owns orchestration (starting runs, worktrees, merges, tags). Do not start runs or
create/remove worktrees yourself, and do not extend the plan: `"{{bin}}" plan extend "<text>"`
(plan and add a new release to this project) is for the person, never for an agent mid-ticket; finish your state and emit the signal below.

## Structured Output Signal Contract

PRISM's Rust core performs zero semantic judgment on prose output. When your step finishes,
emit exactly one structured `AgentSignal` JSON object on stdout:

- Advance: `{"signal": "advance", "summary": "<what changed and passed>", "notes": "<optional: what other agents need to know>"}`
- Regress: `{"signal": "regress", "target_state": "<state_id>", "reason": "<root cause>"}`
- Escalate to Planning: `{"signal": "escalate_to_planning", "target_planning_state": "<state_id>", "reason": "<spec gap>"}`
- Blocked: `{"signal": "blocked", "reason": "<human intervention needed>"}`

Every signal accepts an optional `"notes"` string. PRISM records it on the ticket board, where
dependent and parallel tickets read it: use it for API contracts you introduced, shared files you
touched, decisions and traps.
