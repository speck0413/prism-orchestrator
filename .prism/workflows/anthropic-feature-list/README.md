# Anthropic feature list

Source: Anthropic Engineering, "Effective harnesses for long-running agents",
https://www.anthropic.com/engineering/effective-harnesses-for-long-running-agents

```
implement one feature (verify end to end) --> QA gate --> merge
```

- Each ticket is one feature. The coding agent builds it, runs it end to end and only then
  advances. Tests may not be removed or edited; the reason is in the agent's guardrails.
- QA (the built-in `e2e-qa-reviewer.md`) checks that, runs the gate commands, and merges.

Parameter: `gate_commands` (defaults to the project's gate commands).
