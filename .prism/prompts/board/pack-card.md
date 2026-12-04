Needs you — add-on: {{pack}}

{{#if is_approval}}{{#if is_changed}}The add-on '{{pack}}' ({{version}}) changed since you approved it, so PRISM has not run it. A pack the AI wrote must be approved again after every change.{{else}}The add-on '{{pack}}' ({{version}}) has not been approved yet, so PRISM has not run it.{{/if}}
Where it lives: `{{dir}}`
Fingerprint (SHA-256): `{{hash}}`
Until you approve it, PRISM uses the built-in defaults and nothing changes for your project.
To answer: read what is in that folder, then run `prism pack approve {{pack}}` in a terminal (it asks you to confirm), or press Approve on the add-on in Settings.{{else}}The add-on '{{pack}}' failed {{failures}} times in this run, so PRISM stopped calling it and is using the built-in defaults for the rest of the run.
Last problem: {{reason}}
The run carries on. To try it again, fix the add-on and start a new run.{{/if}}
