Needs you — {{#if is_scope}}scope{{else}}{{#if is_permission}}permission{{else}}{{#if is_decision}}decision{{else}}environment{{/if}}{{/if}}{{/if}}: {{title}}

What is wrong: {{what}}
{{#if command}}{{#if is_scope}}Paths the agent needs{{else}}{{#if is_permission}}Refused command{{else}}Failing command{{/if}}{{/if}}: `{{command}}`
{{/if}}{{#if evidence}}Evidence (output tail):
{{evidence}}
{{/if}}{{#if base_evidence}}On a clean checkout of the integration branch: {{base_evidence}}
{{/if}}{{#if tried}}Already tried:
{{#each tried}}- {{item}}
{{/each}}{{/if}}Options:
{{#each options}}{{index}}. {{label}}{{#if detail}} — {{detail}}{{/if}}{{#if recommended}} (recommended){{/if}}
{{/each}}
Affected tickets: {{tickets}}. The rest of the run carries on meanwhile.
{{#if is_scope}}To answer: press Widen the scope or Keep it narrow in the app, or run `prism ticket resolve {{ticket}} --note "1"` (widen: the paths are added to the scope file and the change is committed) or `--note "2 <what to do instead>"` (keep it narrow).
{{else}}{{#if is_permission}}To answer: press Allow in the app, run `prism permissions allow '{{command}}'` (every command listed is allowed), or `prism ticket resolve {{ticket}} --note "1"` (the same). Option 2 (allow everything, `--note "2"`) is for a sandbox only. Every affected ticket is released together.
{{else}}To answer: `prism ticket resolve {{ticket}} --note "<option number and what you did or decided>"`, or press Resolve on {{ticket}} in the app. Every affected ticket is released together.
{{/if}}{{/if}}