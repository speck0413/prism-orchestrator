#!/bin/sh
# A tiny sidecar pack for PRISM's own tests and the starting point of `prism-pack` scaffolds.
# argv 1 is the message, stdin is the JSON request, stdout is the JSON reply. A message this pack
# does not know gets {"unsupported":true} and PRISM uses its file defaults.
input=$(cat)

case "$1" in
  describe)
    printf '%s' '{"id":"example","version":"1.0.0","protocol_min":1,"protocol_max":1,"summary":"An example pack (sidecar).","flows":[{"id":"example-block","domain":"example","globs":["rtl/**"],"workflow":"flows/example-block"}],"gate_lint":["lint_off"],"layers":["Spec","Rtl","Check"],"planner_fragment":"fragments/planner.md","interview_fragment":"fragments/interview.md","experts":[{"id":"example.author","label":"Example author","tier":"fast","base":"implement"}]}'
    ;;
  detect) printf '%s' '{"score":90,"reasons":["example"],"globs":["rtl/**"]}' ;;
  run) printf '%s' "$input" ;;
  crash) exit 3 ;;
  hang) sleep 600 ;;
  garbage) printf '\377\376 not json' ;;
  *) printf '%s' '{"unsupported":true}' ;;
esac
