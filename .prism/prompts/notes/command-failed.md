{{#if must_fail}}must-fail command `{{command}}` did not fail{{else}}required command `{{command}}` {{#if timed_out}}did not finish: it ran past its time limit and was killed ({{exit_code}}); that is a timeout, not a test failure, so make the command faster or ask for a longer `timeout_secs` for it{{else}}failed ({{exit_code}}){{/if}}{{/if}} in step '{{step.label}}'.

Output (tail):
{{output}}
