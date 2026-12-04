#!/bin/sh
# {{project_name}}: a PRISM add-on pack (sidecar). argv 1 is the message, stdin is the JSON request,
# stdout is one JSON object. A message this pack does not know answers {"unsupported":true}.
input=$(cat)

case "$1" in
  describe)
    printf '%s' '{"id":"{{project_slug}}","version":"0.1.0","protocol_min":1,"protocol_max":1,"summary":"{{project_name}}: a PRISM add-on pack.","flows":[{"id":"{{project_slug}}-block","domain":"{{project_slug}}","globs":["src/**"],"workflow":"flows/{{project_slug}}-block"}],"gate_lint":[],"layers":[],"planner_fragment":"fragments/planner.md","interview_fragment":"fragments/interview.md"}'
    ;;
  detect) printf '%s' '{"score":0,"reasons":[],"globs":[]}' ;;
  *) printf '%s' '{"unsupported":true}' ;;
    esac
    ;;
  *) printf '%s' '{"unsupported":true}' ;;
esac
