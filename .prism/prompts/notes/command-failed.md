{{#if must_fail}}must-fail command `{{command}}` did not fail{{else}}required command `{{command}}` failed{{/if}} (exit {{exit_code}}) in step '{{step.label}}'.

Output (tail):
{{output}}