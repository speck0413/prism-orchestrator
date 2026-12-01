# Spec-driven (GitHub Spec Kit)

Source: GitHub Spec Kit, https://github.com/github/spec-kit

```
plan --> approve plan (person) --> implement --> converge --> QA --> merge
  ^              |                     ^             |
  +--- reject ---+                     +--- gaps ----+
```

- **Plan** - an agent writes the slice's technical plan from the spec and acceptance criteria
  (posted to the ticket board).
- **Approve plan** - you approve (`prism ticket approve`) or reject back to Plan with notes.
- **Implement** - builds exactly what the approved plan says.
- **Converge** - an agent compares the code with the spec and the acceptance criteria. Gaps go
  back to Implement (three rounds, then the planner re-scopes).
- **QA** - the merge gate.

PRISM's plan generation provides the spec and the slices (Spec Kit's specify and tasks steps);
see `attribution_note` in `workflow.toml` for what is adapted.

Parameter: `gate_commands` (defaults to the project's gate commands).
