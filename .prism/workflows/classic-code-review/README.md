# Classic code review

A composite of two sources, not one:

- Google's code-review practice, "Code Review", Software Engineering at Google, ch. 9,
  https://abseil.io/resources/swe-book/html/ch09.html
- GitHub flow, https://docs.github.com/en/get-started/using-github/github-flow

```
implement --> automated checks --> agent review --> human approval --> merge
    ^                |                  |                  |
    +----------------+------------------+------------------+  (any failure returns here)
```

- **Automated checks** run first (your commands), so a reviewer never spends time on what a tool
  finds.
- **Code review** - an agent reviewer judges design, correctness, tests and readability. Three
  failed rounds stop the ticket for a person.
- **Human approval** - you approve or reject (`prism ticket approve|reject`).

See `attribution_note` in `workflow.toml` for what is adapted.

Parameter: `check_commands` (defaults to the project's gate commands).
