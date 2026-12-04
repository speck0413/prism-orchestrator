{{#if design_phone}}
- Every screen works at phone width (390 x 844, touch) — people open the app on phones: no sideways scrolling, 44 px targets, nothing that needs hover or a keyboard.
{{/if}}
{{#if is_review}}
- UI follows the guide `{{design_guide}}` — reviewers reject by rule. For every screen this slice changes, follow its "Review" section and start every finding with the rule{{#if design_prism}} id (`UI-33: ...`){{else}} or heading it breaks{{/if}}.
{{else}}
- UI follows the guide `{{design_guide}}` — one look across every app, and reviewers reject by rule. When this slice changes UI, read its "Quick card", then only the sections for what you build; use the project's tokens and shared components, never a colour, font size or component style of your own.
{{/if}}