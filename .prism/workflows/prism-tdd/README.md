# PRISM test-first

1. **Make it red** - a test author writes focused failing tests for the slice. With a
   `test_command`, PRISM itself runs it and only accepts the step when it fails.
2. **Make it green** - the implementer makes them pass without changing them.
3. **QA** - red-team and style review; the gate commands run before the slice merges.
4. **Milestone E2E** - once per milestone, the finished product is verified from the outside.

Source: PRISM's own flow. Agent instructions are the built-in files `tdd-author.md`,
`implementer.md`, `qa-style-reviewer.md` and `vision-e2e.md` in `.prism/agents/`.

Parameters: `gate_commands` (defaults to the project's gate commands) and `test_command`
(optional; must fail after the test author's step).
