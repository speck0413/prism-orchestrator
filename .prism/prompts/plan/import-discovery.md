# PRISM Import Discovery
- Domain Profile: {{domain_profile}}
- Planning Model: {{model}}

The user is bringing an existing project into PRISM. PRISM already read the folder; the project dossier is below. Treat it as what the documentation and the code say.

{{import_dossier}}

## What the user wrote
{{request}}
{{#if agent_spec}}

## Planning Agent Spec
{{agent_spec}}
{{/if}}

Do NOT modify repository files. Do not ask anything the dossier answers (stack, commands, layout, how tests run). Ask ONLY about what is missing, and only about these three things:
1. What the user wants to change or add next (if "What the user wrote" does not say it clearly).
2. What must not break (flows, data, behaviour the user depends on).
3. How to run and verify the app, when the dossier shows no way to start it or no end-to-end test that drives the real app.

Reply with a short summary in plain words: what you understood the project to be, what the user wants next, and at most three open questions, one line each, most important first. Valid AgentSignal variants are ONLY: `advance`, `regress`, `escalate_to_planning`, `blocked`.
End with a single-line structured AgentSignal JSON object whose `summary` holds that text, e.g.:
{"signal": "advance", "summary": "<what you understood; then 'Open questions: 1. ...'>"}
