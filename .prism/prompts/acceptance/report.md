# Release acceptance, round {{round}}

Commit {{commit_sha}}, checked {{generated}}. Round {{round}} of at most {{max_rounds}}.

**Works for a user: {{#if percent}}{{percent}}%{{else}}not measured (a deterministic check failed, so the application was not walked through){{/if}}**

Result: {{outcome}}

## Build and test suites

| Command | Result | Passed | Failed |
| --- | --- | --- | --- |
{{#each suites}}
| `{{command}}` | {{result}} | {{passed}} | {{failed}} |
{{/each}}

## End-to-end specs: real application or stand-in

{{e2e_total}} spec files scanned in the whole suite: {{e2e_real}} drive the real application, {{e2e_stand_in}} drive a stand-in.
{{#each stand_in_rows}}
- `{{file}}`: {{matches}}
{{/each}}
{{#if smoke}}

## Launch check

{{smoke}}
{{/if}}
{{#if areas}}

## Capability areas

| Area | Status | Screenshot | Independent check | Notes |
| --- | --- | --- | --- | --- |
{{#each areas}}
| {{name}} | {{status}} | {{screenshot}} | {{check}} | {{notes}} |
{{/each}}
{{/if}}
{{#if previous}}

## Earlier findings

| Issue | Title | Now |
| --- | --- | --- |
{{#each previous}}
| {{id}} | {{title}} | {{status}} |
{{/each}}
{{/if}}

## Issues, ranked

{{critical}} critical, {{major}} major, {{minor}} minor.
{{#each issues}}

### {{id}} [{{severity}}] {{title}}

- Area: {{area}} (found by {{origin}})
- Steps to reproduce: {{repro}}
- Expected: {{expected}}
- Actual: {{actual}}
- Evidence: {{evidence}}
- Suspected files: {{files}}
{{/each}}
{{#if backlog}}

## Polish backlog (minor, not fixed automatically)
{{#each backlog}}
- {{id}} {{title}} ({{area}})
{{/each}}
{{/if}}
{{#if unverified}}

## Could not be verified
{{#each unverified}}
- {{item}}
{{/each}}
{{/if}}
{{#if person_checks}}

## For you to check

You asked to check these yourself in the final walkthrough. They are not part of the percentage above.
{{#each person_checks}}
- [ ] {{item}}
{{/each}}
{{/if}}
