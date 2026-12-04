- This work is planned inside ONE scope of a very large repository: "{{scope.name}}" (`{{scope.id}}`). Only this part of the repository may change; the rest is the surroundings.
  - PRISM may change: {{scope.change}}
{{#if scope.read}}
  - Can read, not change: {{scope.read}}
{{/if}}
{{#if scope.checks_ticket}}
  - Checks for each slice: {{scope.checks_ticket}}
{{/if}}
{{#if scope.checks_milestone}}
  - Checks for the whole release: {{scope.checks_milestone}}
{{/if}}
{{#if scope.checks_setup}}
  - Setup before the checks: {{scope.checks_setup}}
{{/if}}
  - Every slice's `owned_paths` must lie under the may-change paths. Do not plan changes to the read-only paths; if the work cannot be done without one, say so in `warnings` instead of planning it.
  - Use the scope's checks as each slice's gate commands unless a narrower command proves the slice.
  - The existing plan shows only this scope's tickets in full; the other scopes are one line each. Do not plan work for them.
