Needs you — {{#if is_permission}}permission{{else}}{{#if is_decision}}decision{{else}}environment{{/if}}{{/if}}: {{title}}

What is wrong: {{what}}
{{#if command}}{{#if is_permission}}Refused command{{else}}Failing command{{/if}}: `{{command}}`
{{/if}}{{#if evidence}}Evidence (output tail):
{{evidence}}
{{/if}}{{#if base_evidence}}On a clean checkout of the integration branch: {{base_evidence}}
{{/if}}{{#if tried}}Already tried:
{{#each tried}}- {{item}}
{{/each}}{{/if}}Options:
{{#each options}}{{index}}. {{label}}{{#if detail}} — {{detail}}{{/if}}{{#if recommended}} (recommended){{/if}}
{{/each}}
Affected tickets: {{tickets}}. The rest of the run carries on meanwhile.
{{#if is_permission}}To answer: press Allow in the app, run `prism permissions allow '{{command}}'`, or `prism ticket resolve {{ticket}} --note "1"` (allow this command) / `--note "2"` (allow everything). Every affected ticket is released together.
{{else}}To answer: `prism ticket resolve {{ticket}} --note "<option number and what you did or decided>"`, or press Resolve on {{ticket}} in the app. Every affected ticket is released together.
{{/if}}