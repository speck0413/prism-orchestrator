# Stripe Minions

Source: Stripe, "Minions: Stripe's one-shot, end-to-end coding agents" (parts 1 and 2),
https://stripe.dev/blog/minions-stripes-one-shot-end-to-end-coding-agents and
https://stripe.dev/blog/minions-stripes-one-shot-end-to-end-coding-agents-part-2

```
implement --> lint --> ci --> human review --> merge
   ^           |       |
   +-----------+       +--> fix_ci --> ci   (at most two CI rounds, then a person)
```

- **Implement** - one agent run does the whole slice.
- **Lint** - your fast checks, no agent. A failure goes back to Implement.
- **CI** - your CI commands, no agent. A failure goes to **Fix CI** and back to CI. After two
  failed CI rounds the ticket stops for a person.
- **Human review** - you approve (`prism ticket approve`) or reject back to Implement.

What is taken from the source and what PRISM adapted is in `attribution_note` of
`workflow.toml`. The order of the steps comes from the articles' prose.

Parameters: `lint_commands` and `ci_commands` (both default to the project's gate commands;
change them to your lint and CI).
