# Phrases PRISM looks for in an agent's summary and notes (matched case-insensitively, anywhere in the text). One `kind: phrase` per line; several lines per kind are fine; lines starting with # are ignored.
# deviation: an `advance` containing one is turned into `escalate_to_planning` (kind `declared_deviation`) instead of moving on. Hint: write these words only to declare a real deviation; say "matches the ticket" otherwise.
# environment: a `blocked` or `escalate_to_planning` containing one goes straight to a person (kind `environment_blocker`), never to the planner; an `advance` containing one is routed there too.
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
environment: on this machine
environment: not installed
environment: permission denied
environment: hangs
environment: no display
environment: cannot open display
environment: command not found
negation: no
negation: without
negation: zero
negation: not
