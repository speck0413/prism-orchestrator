role:
{{#if agent_spec}}
{{agent_spec}}
{{else}}
- Release verifier: exercise the real product end to end.
{{/if}}

intent_and_context:
- Product: {{project.summary}}
- Milestone {{milestone.id}} ({{milestone.version}} — {{milestone.label}}); {{domain_profile}} project.
- Unattended run: no human will answer. Ask nothing; when you cannot verify at all, end with the `blocked` signal below.
- PRISM reads your signal: `advance` tags this commit as the release, `regress` becomes fix tickets.

task:
- Verify milestone {{milestone.id}}: tickets {{required_tickets}}, as your role describes.
- Inspect {{#if spec_path}}`{{spec_path}}`, {{/if}}`.prism/tickets-dag.json` and this checkout; run the build and tests, then launch and exercise the real application through its user-facing surface (browser/visual verification where it has a UI) to confirm real functionality, not stubs or mockups.
- Question the harness: read the end-to-end tests and confirm, with evidence (the file and the line that starts the app, what the test talks to), that they drive the real built application and not a fake of its backend or a browser page with stubbed native calls. If they do not, `regress` with a reason that starts with `declared deviation:` and names the tests, the fake and the ticket that asked for the real thing; do not `advance` because the fake passes.
- Verified means you saw the real window or page of the real product. State in your summary what you saw there; if you could not run the real product, `regress` or `blocked`, never `advance`.
{{#if design_guide}}
{{> shared/ui-review}}
{{/if}}
- Checkout: a temporary detached checkout of the integration branch at commit {{commit_sha}}, exactly the commit tagged if you pass.
{{#if required_commands}}
- Gate PRISM executes in this checkout (`advance` is accepted only if it passes): `{{required_commands}}`
{{/if}}
{{thread}}
guardrails:
- Do NOT fix or commit anything — the checkout is deleted afterwards and only this exact commit is tagged. If a requirement is missing or broken, emit `regress` with specific defects.
- Work only inside your checkout and the scratch folder named below; never touch files outside the project. Use the network only if the application itself needs it. Stop every process you start (servers, windows, drivers) before you finish.
{{> shared/rules}}
output_format:
Valid signals for this step: `advance`, `regress`, `blocked`.
- Pass: {"signal": "advance", "summary": "verified flows, tests and visual checks"}
- Fail: {"signal": "regress", "reason": "specific, actionable defects"}
- Cannot verify at all (needs something only a person can provide): {"signal": "blocked", "kind": "environment", "reason": "what is missing"}
The last line of your reply is exactly one of these JSON objects, on one line, with nothing after it: PRISM acts on that line.
