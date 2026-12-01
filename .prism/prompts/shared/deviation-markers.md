# Phrases PRISM looks for in an agent's summary and notes (matched case-insensitively, anywhere in the text). One `kind: phrase` per line; several lines per kind are fine; lines starting with # are ignored.
# deviation: an `advance` containing one is turned into `escalate_to_planning` (kind `declared_deviation`) instead of moving on. Hint: write these words only to declare a real deviation; say "matches the ticket" otherwise.
# environment: a `blocked` or `escalate_to_planning` containing one goes straight to a person (kind `environment_blocker`), never to the planner; an `advance` containing one is routed there too.
# host_error: a failing gate whose output contains one is the machine's failure whatever the ticket changed (kind `environment`), but the project can usually fix it (test-tool config, fewer workers): it is retried once, then the planner gets one pass (setup command or a config fix ticket). The FIRST phrase in this file found in the output names the cause, so list the real causes before their symptoms.
# host_fatal: same, but only the machine's owner can fix it (disk space, a display): a person gets the card directly, with no planner pass.
# negation: a deviation phrase right after one of these words ("no deviation") is not a declaration.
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
negation: no
negation: without
negation: zero
negation: not
