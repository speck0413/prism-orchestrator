#!/usr/bin/env bash
# Shared helpers for the per-OS install smoke tests (sourced, not executed).
# Every check runs in a subshell with `set -e`; its result is recorded as one row of the
# markdown summary ($GITHUB_STEP_SUMMARY, or stdout when unset). smoke_finish exits non-zero if
# any check failed.
SMOKE_FAILED=0
SMOKE_SECONDS="${SMOKE_SECONDS:-10}"
SMOKE_SUMMARY="${GITHUB_STEP_SUMMARY:-/dev/stdout}"

smoke_header() { # smoke_header <title>
  { printf '### %s\n\n| Artifact / check | Result |\n| --- | --- |\n' "$1"; } >> "$SMOKE_SUMMARY"
}

smoke_case() { # smoke_case <label> <function>
  local label="$1" fn="$2" rc
  echo "::group::$label"
  set +e
  ( set -euo pipefail; "$fn" )
  rc=$?
  set -e
  echo "::endgroup::"
  if [ "$rc" -eq 0 ]; then
    echo "| $label | PASS |" >> "$SMOKE_SUMMARY"
  else
    echo "| $label | **FAIL** (exit $rc) |" >> "$SMOKE_SUMMARY"
    echo "::error::smoke test failed: $label"
    SMOKE_FAILED=1
  fi
}

smoke_skipped() { # smoke_skipped <name>: true when listed in SMOKE_SKIP (comma separated)
  case ",${SMOKE_SKIP:-}," in *",$1,"*) return 0 ;; esac
  return 1
}

smoke_finish() {
  echo >> "$SMOKE_SUMMARY"
  if [ "$SMOKE_FAILED" -ne 0 ]; then echo "Install smoke test FAILED" >&2; exit 1; fi
  echo "Install smoke test passed"
}

# Shared CLI checks, run against an already-extracted `prism` binary: smoke_cli_checks <prism>
smoke_cli_checks() {
  local prism="$1" tmp out
  tmp="$(mktemp -d)"
  out="$("$prism" --help)"
  grep -q "PRISM" <<<"$out" || { echo "--help does not mention PRISM"; return 1; }
  # No config in a fresh repo: `init` must fail cleanly (exit 1, readable error, no panic).
  git init -q "$tmp/repo"
  set +e
  out="$(cd "$tmp/repo" && "$prism" init 2>&1)"
  local rc=$?
  set -e
  echo "$out"
  [ "$rc" -eq 1 ] || { echo "prism init exited $rc, expected 1"; return 1; }
  grep -qi "config" <<<"$out" || { echo "prism init error does not mention the config"; return 1; }
  if grep -qi "panicked" <<<"$out"; then echo "prism init panicked"; return 1; fi
  # Offline positive path: the embedded scaffold catalogue.
  out="$("$prism" scaffold list --workspace "$tmp/repo")"
  grep -q "rust-cli" <<<"$out" || { echo "scaffold list is missing rust-cli"; return 1; }
  rm -rf "$tmp"
}
