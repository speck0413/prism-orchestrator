Needs you — {{#if is_decision}}decision{{else}}environment{{/if}}: {{title}}

What is wrong: {{what}}
{{#if command}}Failing command: `{{command}}`
{{/if}}{{#if evidence}}Evidence (output tail):
{{evidence}}
{{/if}}{{#if base_evidence}}On a clean checkout of the integration branch: {{base_evidence}}
{{/if}}{{#if tried}}Already tried:
{{#each tried}}- {{item}}
{{/each}}{{/if}}Options:
{{#each options}}{{index}}. {{label}}{{#if detail}} — {{detail}}{{/if}}{{#if recommended}} (recommended){{/if}}
{{/each}}
Affected tickets: {{tickets}}. The rest of the run carries on meanwhile.
To answer: `prism ticket resolve {{ticket}} --note "<option number and what you did or decided>"`, or press Resolve on {{ticket}} in the app. Every affected ticket is released together.
