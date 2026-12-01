Setup command `{{command}}` {{#if timed_out}}timed out ({{exit_code}}; it was killed, which is a timeout and not a failing command){{else}}failed ({{exit_code}}){{/if}} in {{where}}, so nothing can be built or checked there. Fix the cause (a missing tool is listed by `prism doctor`), then unblock.

Output (tail):
{{output}}
