# OpenAI review loop

Source: OpenAI, "Harness engineering", https://openai.com/index/harness-engineering/

```
implement + validate --> agent review --> merge
        ^                     |
        +---- findings -------+   (five rounds, then a person)
```

- **Implement** - the agent builds the slice and validates it by driving the running app.
- **Agent review** - a reviewer agent reads the change, checks the validation and sends findings
  back. The loop ends when it approves. After five failed rounds the ticket stops for a person.

The round limit and the hand-off to a person are PRISM's choices; see `attribution_note`.

Parameter: `gate_commands` (defaults to the project's gate commands).
