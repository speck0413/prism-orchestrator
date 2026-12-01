# Anthropic generator and evaluator

Source: Anthropic Engineering, "Harness design for long-running application development",
https://www.anthropic.com/engineering/harness-design-long-running-apps

```
generate --> evaluate --> milestone E2E
   ^            |
   +-- feedback-+
```

- **Planner** - PRISM's plan generation already produces the slices and acceptance criteria.
- **Generate** - builds the slice and fixes what the evaluator found.
- **Evaluate** - a different agent (its own role, so it can run on a different model) starts the
  app, uses it end to end and grades each acceptance criterion. A failure returns to Generate
  with the findings; after three failed rounds the planner re-scopes the ticket.
- **Milestone E2E** - PRISM's own check once per milestone.

Parameter: `gate_commands` (defaults to the project's gate commands).
