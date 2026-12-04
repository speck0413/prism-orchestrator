#!/bin/sh
# A tiny sidecar pack for PRISM's own tests. argv 1 is the message, stdin is the JSON request.
input=$(cat)
case "$1" in
  describe) printf '%s' '{"id":"example","version":"1.0.0","protocol_min":1,"protocol_max":1,"summary":"An example pack (sidecar)."}' ;;
  detect) printf '%s' '{"score":90,"reasons":["example"],"globs":["rtl/**"]}' ;;
  run) printf '%s' "$input" ;;
  crash) exit 3 ;;
  hang) sleep 600 ;;
  garbage) printf '\377\376 not json' ;;
  *) printf '%s' '{"unsupported":true}' ;;
esac
