---
name: {{skill_name}}
description: Read PRISM's ticket board and navigate code with PRISM's CLI from inside a ticket.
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

# Code navigation: capped, sorted answers that name their source (exit 1 = nothing found)
"{{bin}}" nav def|symbol|refs|callers|callees|outline|includes|files|symbols|map <name-or-path> [--path <dir>] [--json]

# Part of a file in your scope (a path outside it is refused: see the reason it prints)
"{{bin}}" context show <path>[:<from>-<to>]
```

PRISM itself owns orchestration (starting runs, worktrees, merges, tags). Do not start runs or
create/remove worktrees yourself, and do not extend the plan: `"{{bin}}" plan extend "<text>"`
(plan and add a new release to this project) is for the person, never for an agent mid-ticket; finish your state and emit the signal below.

## Signal

End your step with the one-line JSON signal your prompt's `output_format` lists; that list is the
contract for your step. The common shapes:

- `{"signal": "advance", "summary": "<what changed and passed>"}`
- `{"signal": "escalate_to_planning", "reason": "<what is missing>"}`
- `{"signal": "blocked", "kind": "environment", "reason": "<command, output, clean-base result>"}`

Every signal accepts an optional `"notes"` string. PRISM records it on the
ticket board, where dependent and parallel tickets read it: use it for API contracts you
introduced, shared files you touched, decisions and traps.
