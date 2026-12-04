# Wording of the records of the release-acceptance stage (key: text). `\n` is a line break.
round_started: Release acceptance round {{round}} of {{max_rounds}} started on {{head}}.
deterministic_done: Acceptance round {{round}}: {{commands_ok}} of {{commands_total}} checks passed; {{e2e_summary}}; {{issues}} issue(s) found by PRISM.
walkthrough_skipped: Acceptance round {{round}}: the walk-through was not dispatched because a deterministic check failed (critical); the failing checks are the issues of this round.
walkthrough_dispatch: Dispatching the acceptance walk-through of round {{round}} to {{model}} at {{head}} in {{checkout}}.
walkthrough_invalid: The acceptance walk-through of round {{round}} returned a report PRISM cannot use ({{attempt}}/2): {{error}}
walkthrough_blocked: The acceptance reviewer could not start the application: {{reason}}
walkthrough_failed: The acceptance walk-through of round {{round}} failed: {{error}}
walkthrough_unusable: The acceptance reviewer returned an unusable report twice: {{error}}
round_done: Acceptance round {{round}} finished: {{percent}} works for a user; {{critical}} critical, {{major}} major, {{minor}} minor; report {{report}}.
percent_unknown: not measured
issues_planned: Acceptance round {{round}}: {{count}} issue(s) went to the planner as {{subject}}: {{ids}}.
issues_approved: Acceptance round {{round}}: approved by a person for the planner: {{ids}}.
approval_unknown: The approval names issues that are not open in round {{round}}: {{ids}}. Nothing was approved.
approval_none: Nobody has an approval to give: no acceptance round waits for one.
approval_waiting: Acceptance round {{round}} waits for your approval of its issues (`prism acceptance approve <ids|all>`).
planned_by_planner: The planner turned the acceptance issues of round {{round}} into fix tickets: {{tickets}}.
released: Release acceptance passed in round {{round}}; tagged {{tag}} at {{head}}.
released_tag_failed: Release acceptance passed in round {{round}} but tagging {{tag}} failed: {{err}}
accepted_open: Release acceptance ended after {{round}} round(s) with open issues ({{ids}}); the run completes as accepted with open issues and no release tag.
needs_human_failed: the release-acceptance review of round {{round}} could not be completed: {{problem}}
retry_reset: The earlier acceptance review problem was cleared; the round is checked again.
setup_failed: Acceptance round {{round}}: the setup commands failed in the clean checkout: {{problem}}
checkout_failed: PRISM could not prepare the acceptance checkout: {{err}}
harness_not_started: PRISM could not start the acceptance reviewer's harness '{{harness}}': {{err}}
usage_wait: Release acceptance: {{pair}} is out of usage ({{reason}}); waiting {{until}}.
issue_command_title: A required command fails on a clean checkout: `{{command}}`
issue_command_expected: `{{command}}` exits with 0.
issue_command_actual: It exited with {{exit_code}}: {{output}}
issue_command_repro: Check out {{head}}, run the setup commands, then run `{{command}}`.
issue_standin_title: {{stand_in}} of {{total}} end-to-end specs drive a stand-in instead of the real application
issue_standin_expected: Every end-to-end spec drives the real, built application and fails on a wrong result.
issue_standin_actual: These specs match a stand-in pattern: {{files}}
issue_standin_repro: Run PRISM's e2e inventory over the whole suite, or open the listed files and look for the matching lines.
issue_release_hooks_title: {{count}} environment-variable read(s) in the release sources are not gated by cfg
issue_release_hooks_expected: Test-only overrides (an env var that changes a path or behaviour for tests) are compiled only into debug or test builds, for example behind #[cfg(any(test, debug_assertions, feature = "e2e"))].
issue_release_hooks_actual: These reads reach the release build: {{places}}. PRISM's check is textual and conservative (literal names, a cfg within 8 lines above); a hit may be a legitimate setting. Read each one and gate the test-only ones.
issue_release_hooks_repro: Search the Rust sources for env::var, env::var_os, env! and option_env! with a literal name and look at the lines named.
e2e_found_summary: {{stand_in}} of {{e2e_total}} end-to-end specs drive a stand-in
e2e_none_summary: no end-to-end specs found under {{globs}}
issue_no_e2e_title: No end-to-end specs were found under {{globs}}
issue_no_e2e_expected: The end-to-end suite exists and its specs drive the real, built application.
issue_no_e2e_actual: PRISM found no end-to-end specs under {{globs}}, so nothing proves the application works for a user. Name the real spec folders in `e2e_test_globs` or fix `conventions.test_location`.
issue_no_e2e_repro: List the files matching the globs in the checkout; none is an end-to-end spec.
issue_smoke_title: The launch check of the real application failed
issue_smoke_expected: The application starts and its screenshot is not blank.
issue_smoke_actual: {{problem}}
issue_smoke_repro: Check out {{head}} and run `{{command}}`.
area_build: Build and tests
area_harness: End-to-end test harness
area_launch: Launching the application
subject_title: Release acceptance round {{round}}
previous_fixed: fixed
previous_still_present: still present
previous_not_checked: not re-checked (the walk-through did not run)
outcome_released: Accepted. No critical or major issue is open; the release is tagged {{tag}}.
outcome_open: Accepted with open issues. No release tag was created.
outcome_approval: Waiting for a person to approve which issues go to the planner.
outcome_fixing: The issues went to the planner; round {{next}} checks them again.
result_passed: passed
result_failed: FAILED
smoke_passed: The real application was launched with `{{command}}` and its screenshot is not blank ({{detail}}).
smoke_failed: The launch check `{{command}}` failed: {{detail}}
check_line: `{{command}}`: {{result}}{{counts}}
check_counts: {{passed}} passed, {{failed}} failed
invalid_no_report: your reply has no JSON object with an `acceptance` key. End the reply with the fenced json block of the output format.
invalid_report_shape: the `acceptance` object does not match the output format ({{error}}).
invalid_no_areas: `areas` is empty. List every capability of the specification as an area.
invalid_percent: `works_for_user_percent` is {{percent}}; it must be a number from 0 to 100.
invalid_area: the area `{{name}}` has status `{{status}}`. Every area needs a unique non-empty `name` and a `status` of {{allowed}}.
invalid_area_evidence: the area `{{name}}` is `works` but has no `screenshot`. Save the evidence (a screenshot, or a text transcript with command, output and exit code) in `{{evidence_dir}}` and name the file.
invalid_screenshot_missing: the screenshot `{{path}}` of area `{{name}}` does not exist. Save evidence files (screenshots, or `.txt` transcripts) inside your working directory in `{{evidence_dir}}` and name each file relative to that folder.
invalid_issue_id: the issue id `{{id}}` is empty or used twice. Every issue needs its own non-empty `id`.
invalid_issue_field: issue `{{id}}` has no `{{field}}`. Fill it in.
invalid_issue_area: issue `{{id}}` names the area `{{area}}`, which is not in `areas`. Use the name of an area exactly.
invalid_area_without_issue: the area `{{name}}` is not `works` but no issue names it. Add the issue with its reproduction steps.
invalid_percent_inconsistent: `works_for_user_percent` is 100 but an area is not `works` or an issue is listed. Correct the percent or the areas.
invalid_previous_missing: `previous` does not report these earlier issues: {{ids}}. Check each and list it as `fixed` or `still_present`.
invalid_previous_still: `{{id}}` is `still_present` but is missing from `issues`. Keep it in `issues` with its id.
invalid_previous_fixed: `{{id}}` is `fixed` but is still listed in `issues`. Remove it from `issues` or mark it `still_present`.
invalid_previous_status: `previous` gives `{{id}}` the status `{{status}}`; it must be `fixed` or `still_present`.
scope_checks_instead: Release acceptance did not walk through a running application: this project has no application to launch, and every milestone belongs to a scope. The milestones were verified by their scope's own checks instead ({{checks}}); no application was run.
