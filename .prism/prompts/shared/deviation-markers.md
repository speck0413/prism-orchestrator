# Phrases PRISM looks for in an agent's summary and notes (matched case-insensitively, anywhere in the text). One `kind: phrase` per line; several lines per kind are fine; lines starting with # are ignored.
# deviation: an IMPLEMENTER's `advance` (never a reviewer's) containing one in the part describing its new work (see `heading` and `legacy` below) is turned into `escalate_to_planning` (kind `declared_deviation`) instead of moving on. Hint: write these words only to declare a real deviation; say "matches the ticket" otherwise.
# environment: a `blocked` WITHOUT a `kind` containing one goes straight to a person (kind `environment_blocker`), never to the planner; an implementer's `advance` containing one with a deviation phrase is routed there too. An explicit `escalate_to_planning`, and a `blocked` that names a `kind`, are never reclassified from their text.
# host_error: a failing gate whose output contains one is the machine's failure whatever the ticket changed (kind `environment`), but the project can usually fix it (test-tool config, fewer workers): it is retried once, then the planner gets one pass (setup command or a config fix ticket). The FIRST phrase in this file found in the output names the cause, so list the real causes before their symptoms.
# host_fatal: same, but only the machine's owner can fix it (disk space, a display): a person gets the card directly, with no planner pass.
# timeout: a failing command whose output contains one looks like a timeout, which a loaded machine produces without any fault in the code. The base check then waits for a quiet moment (no other heavy command running), re-runs the command alone and only parks tickets if it fails again; when it passes quietly the ticket's own failure is retried once quietly, without being counted. Real tool wordings, not "timeout" alone.
# contradiction: a milestone or high-stakes reviewer's `blocked` or `regress` containing one says a ticket's description and its criteria or tests disagree. It is not for a person to settle: PRISM hands it to the planner as plan-scope review findings (the planner amends the ticket and picks the reading it recommends).
# weaken / stub: model escalation (see [escalation] in prism.config.toml). A reviewer's reason (QA, high-stakes) containing a `weaken` or `stub` phrase says the work was proved by loosening or faking the test: PRISM promotes the ticket to the next model of its ladder at once. Read in a reviewer's report only.
# testpath: a path containing one of these words is a test file (a base-fix ticket may not own test files).
# negation: a deviation phrase right after one of these words ("no deviation") is not a declaration.
# usage_limit / usage_limit_explicit: a harness's "out of usage" message (matched case-insensitively). `usage_limit` phrases are read in a failed run's stderr and in the text of its JSON result envelope (never in the rest of its stdout, where a test log may say 429); `usage_limit_explicit` phrases are the unmistakable ones, also read in an agent that exited 0 without a signal. One section per harness; a resume time is read only from `retry-after: N`-style durations ("resets in 79h51m36s", "retry after 30 seconds", "try again in 2 hours").
# claude
usage_limit_explicit: usage limit
usage_limit_explicit: hit your
usage_limit_explicit: limit · resets
usage_limit_explicit: limit resets
usage_limit_explicit: quota resets
usage_limit: credit balance is too low
usage_limit: out of credits
# opencode, pi, codex, custom
usage_limit: rate limit
usage_limit: rate_limit
usage_limit: ratelimit
usage_limit: 429
usage_limit: too many requests
usage_limit: insufficient_quota
# antigravity (agy)
usage_limit: quota
usage_limit: resource_exhausted
usage_limit: resource exhausted
deviation: deviation
deviation: instead of
deviation: could not use
deviation: couldn't use
deviation: workaround
deviation: work-around
deviation: hangs on this machine
deviation: skipped because
deviation: substituted
deviation: fell back to
deviation: stand-in
contradiction: conflicts with its acceptance criteria
contradiction: conflicts with its criteria
contradiction: conflicts with its tests
contradiction: conflicts with the acceptance criteria
contradiction: contradicts its acceptance criteria
contradiction: contradicts its criteria
contradiction: contradicts the acceptance criteria
contradiction: contradiction between
contradiction: description and its criteria
contradiction: description and acceptance criteria
contradiction: person should decide which is intended
contradiction: decide which is intended
environment: on this machine
environment: not installed
environment: permission denied
environment: hangs
environment: no display
environment: cannot open display
environment: command not found
host_error: emfile
host_error: too many open files
host_error: gpu process exited unexpectedly
host_fatal: enospc
host_fatal: no space left on device
host_fatal: cannot open display
host_fatal: no display
timeout: test timed out in
timeout: exceeded timeout of
timeout: has been running for over
timeout: timed out
timeout: timeout of
timeout: ms exceeded
timeout: test timeout
timeout: etimedout
weaken: weakened the test
weaken: weakened the assertion
weaken: weakened assertion
weaken: loosened the assertion
weaken: loosened the test
weaken: removed the assertion
weaken: deleted the test
weaken: disabled the test
weaken: skipped the test
weaken: skips the test
weaken: test was skipped
weaken: tests were skipped
weaken: assertion was removed
weaken: assertions were removed
weaken: made the test pass by
weaken: always passes
weaken: trivially passes
stub: stub proof
stub: stubbed out
stub: stubbed the
stub: mocked out the
stub: faked the
stub: fake implementation
stub: hard-coded the expected
stub: hardcoded the expected
stub: placeholder implementation
testpath: test
testpath: spec
testpath: __tests__
testpath: e2e
negation: no
negation: without
negation: zero
negation: not
# legacy / heading: which part of an IMPLEMENTER's `advance` is scanned for `deviation` phrases (reviewers' advances, QA and high-stakes, are never scanned; an explicit `escalate_to_planning`, or a `blocked` that names a `kind`, is never reclassified from its text).
# heading: if a line starts with one of these (e.g. `Deviations: ...`), ONLY the text after it is scanned, so `Deviations: none` is clean.
# legacy: otherwise every sentence containing one of these words is skipped, because it talks about work that was already there (retained or pre-existing tests), not the new work.
heading: deviations:
legacy: existing
legacy: pre-existing
legacy: preexisting
legacy: retained
legacy: retain
legacy: old
legacy: older
legacy: predate
legacy: predates
legacy: predating
legacy: earlier
legacy: previous
legacy: legacy
legacy: untouched
legacy: unchanged
legacy: other criteria
