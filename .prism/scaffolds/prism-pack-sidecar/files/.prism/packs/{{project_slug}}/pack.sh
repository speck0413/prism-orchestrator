#!/bin/sh
# {{project_name}}: a PRISM add-on pack (sidecar). argv 1 is the message, stdin is the JSON request,
# stdout is one JSON object. Replace the example `ERROR <file>:<line> <rule> <message>` log format
# with your tool's real one. A message this pack does not know answers {"unsupported":true}.
input=$(cat)

first_path() { printf '%s' "$input" | sed -n 's/.*"paths":\["\([^"]*\)".*/\1/p'; }
kind() { printf '%s' "$input" | sed -n 's/.*"kind":"\([a-z]*\)".*/\1/p'; }

findings() {
  [ -f "$1" ] || return 0
  awk '/^ERROR /{
    split($2, a, ":"); msg=$0; sub(/^ERROR [^ ]+ [^ ]+ /, "", msg)
    gsub(/\\/, "\\\\", msg); gsub(/"/, "\\\"", msg)
    printf "%s{\"file\":\"%s\",\"line\":%d,\"rule\":\"%s\",\"severity\":\"error\",\"message\":\"%s\"}", sep, a[1], a[2], $3, msg
    sep=","
  }' "$1"
}

case "$1" in
  describe)
    printf '%s' '{"id":"{{project_slug}}","version":"0.1.0","protocol_min":1,"protocol_max":1,"summary":"{{project_name}}: a PRISM add-on pack.","flows":[{"id":"{{project_slug}}-block","domain":"{{project_slug}}","globs":["src/**"],"workflow":"flows/{{project_slug}}-block"}],"gate_lint":[],"layers":[],"planner_fragment":"fragments/planner.md","interview_fragment":"fragments/interview.md"}'
    ;;
  detect) printf '%s' '{"score":0,"reasons":[],"globs":[]}' ;;
  digest)
    case "$(kind)" in
      log)
        list=$(findings "$(first_path)")
        count=$(printf '%s' "$list" | grep -o '"rule"' | wc -l | tr -d ' ')
        printf '{"findings":[%s],"summary":"%s blocking finding(s)"}' "$list" "$count"
        ;;
      *) printf '%s' '{"unsupported":true}' ;;
    esac
    ;;
  *) printf '%s' '{"unsupported":true}' ;;
esac
