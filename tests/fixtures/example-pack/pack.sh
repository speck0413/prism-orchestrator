#!/bin/sh
# A tiny sidecar pack for PRISM's own tests and the starting point of `prism-pack` scaffolds.
# argv 1 is the message, stdin is the JSON request, stdout is the JSON reply. A message this pack
# does not know gets {"unsupported":true} and PRISM uses its file defaults.
input=$(cat)

# The first path of a digest request (`"paths":["/x/y.log"]`) and its kind.
first_path() { printf '%s' "$input" | sed -n 's/.*"paths":\["\([^"]*\)".*/\1/p'; }
kind() { printf '%s' "$input" | sed -n 's/.*"kind":"\([a-z]*\)".*/\1/p'; }

# `ERROR <file>:<line> <rule> <message>` lines of a log become findings.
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
    printf '%s' '{"id":"example","version":"1.0.0","protocol_min":1,"protocol_max":1,"summary":"An example pack (sidecar).","flows":[{"id":"example-block","domain":"example","globs":["rtl/**"],"workflow":"flows/example-block"}],"gate_lint":["lint_off"],"layers":["Spec","Rtl","Check"],"planner_fragment":"fragments/planner.md","interview_fragment":"fragments/interview.md","experts":[{"id":"example.author","label":"Example author","tier":"fast","base":"implement"}]}'
    ;;
  detect) printf '%s' '{"score":90,"reasons":["example"],"globs":["rtl/**"]}' ;;
  digest)
    case "$(kind)" in
      log)
        path=$(first_path)
        list=$(findings "$path")
        count=$(printf '%s' "$list" | grep -o '"rule"' | wc -l | tr -d ' ')
        printf '{"findings":[%s],"summary":"example checks: %s blocking finding(s)"}' "$list" "$count"
        ;;
      brief) printf '%s' '{"findings":[],"summary":"Estimate: 12 minutes and 2 GB of disk (from the example pack, resting on the last smoke run)."}' ;;
      evidence)
        path=$(first_path)
        if [ -f "$path" ]; then
          line=$(head -n 1 "$path" | tr -d '"\\')
          printf '{"findings":[],"summary":"%s"}' "$line"
        else
          printf '%s' '{"findings":[{"file":"","line":0,"rule":"missing","severity":"error","message":"the evidence file is missing"}],"summary":"missing"}'
        fi
        ;;
      *) printf '%s' '{"unsupported":true}' ;;
    esac
    ;;
  run) printf '%s' "$input" ;;
  crash) exit 3 ;;
  hang) sleep 600 ;;
  garbage) printf '\377\376 not json' ;;
  *) printf '%s' '{"unsupported":true}' ;;
esac
