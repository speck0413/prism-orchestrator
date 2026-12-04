# PRISM Planning Chat Dispatch
- Context: {{context}}
- Domain Profile: {{domain_profile}}
- Planning Model: {{model}}
{{#if request}}

## User Request
{{request}}
{{/if}}
{{#if feedback}}

## Queued Ticket Feedback
{{#each feedback}}
- [{{ticket}}] ({{source}}): {{message}}
{{/each}}
{{/if}}
{{#if agent_spec}}

## Planning Agent Spec
{{agent_spec}}
{{/if}}
{{#if domain_interview}}

## Domain add-ons
{{domain_interview}}
{{/if}}

Do NOT modify repository files during planning chat. The user's Q1/Q2/Q3 inputs above confirm the target stack and scope—deconstruct the requirements clearly into modules/vertical slices.
Valid AgentSignal variants are ONLY: `advance`, `regress`, `escalate_to_planning`, `blocked` (never invent other signal names).
End with a single-line structured AgentSignal JSON object summarizing the planning update, e.g.:
{"signal": "advance", "summary": "<concise discovery/planning summary>"}
