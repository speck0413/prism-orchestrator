# PRISM end-to-end

The flow PRISM starts new projects with.

1. **Implement + E2E tests** - the implementer builds the slice and adds end-to-end tests that
   drive the real user-facing surface. No unit tests.
2. **QA** - a skeptical reviewer maps every acceptance criterion to such a test and red-teams the
   slice. The gate commands run before the slice merges. A failure returns to Implement.
3. **Milestone E2E** - once per milestone, a verifier uses the finished product from the outside;
   passing it tags the stable release.

Source: PRISM's own flow, not adapted from anywhere. Agent instructions are the built-in files
`.prism/agents/e2e-implementer.md`, `e2e-qa-reviewer.md` and `vision-e2e.md`.

Parameter: `gate_commands` - defaults to the project's gate commands.
