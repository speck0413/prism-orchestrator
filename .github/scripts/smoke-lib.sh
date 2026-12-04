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

# smoke_capture <command...>: run a command (or function); its stdout and stderr go to SMOKE_OUT
# and its exit status to SMOKE_RC. Never fails.
smoke_capture() {
  set +e
  SMOKE_OUT="$("$@" 2>&1)"
  SMOKE_RC=$?
  set -e
  return 0
}

# smoke_status: SMOKE_RC in words, with the signal name when a signal killed the command.
smoke_status() {
  local sig=""
  if [ "$SMOKE_RC" -gt 128 ]; then sig=" (killed by SIG$(kill -l $((SMOKE_RC - 128)) 2>/dev/null || echo "?"))"; fi
  echo "exit ${SMOKE_RC}${sig}"
}

# smoke_run <command...>: smoke_capture, and on a non-zero exit print the command, its status
# and everything it wrote, then return 1. A failing check never dies silently inside a command
# substitution under `set -e`.
smoke_run() {
  smoke_capture "$@"
  [ "$SMOKE_RC" -eq 0 ] && return 0
  echo "FAILED: $* -> $(smoke_status)"
  if [ -n "$SMOKE_OUT" ]; then printf '%s\n' "$SMOKE_OUT"; else echo "(no output)"; fi
  return 1
}

# smoke_in <dir> <command...>: run a command with <dir> as the working directory.
smoke_in() { local d="$1"; shift; (cd "$d" && "$@"); }

# smoke_git_repo: a fresh git repository with one committed C file; prints its path.
smoke_git_repo() {
  local tmp
  tmp="$(mktemp -d)" || { echo "mktemp -d failed" >&2; return 1; }
  git init -q "$tmp/repo" >&2 || return 1
  printf 'int add(int a,int b){return a+b;}\nint main(){return add(1,2);}\n' > "$tmp/repo/a.c"
  git -C "$tmp/repo" add a.c >&2 || return 1
  git -C "$tmp/repo" -c user.name=smoke -c user.email=smoke@example.invalid commit -q -m smoke >&2 || return 1
  echo "$tmp/repo"
}

# Shared CLI checks, run against an already-extracted `prism` binary: smoke_cli_checks <prism>
smoke_cli_checks() {
  local prism="$1" repo
  smoke_run "$prism" --help || return 1
  grep -q "PRISM" <<<"$SMOKE_OUT" || { echo "--help does not mention PRISM:"; echo "$SMOKE_OUT"; return 1; }
  # No config in a fresh repo: `init` must fail cleanly (exit 1, readable error, no panic).
  smoke_run smoke_git_repo || return 1
  repo="$(tail -n1 <<<"$SMOKE_OUT")"
  smoke_capture smoke_in "$repo" "$prism" init
  echo "$SMOKE_OUT"
  [ "$SMOKE_RC" -eq 1 ] || { echo "prism init: $(smoke_status), expected exit 1"; return 1; }
  grep -qi "config" <<<"$SMOKE_OUT" || { echo "prism init error does not mention the config"; return 1; }
  if grep -qi "panicked" <<<"$SMOKE_OUT"; then echo "prism init panicked"; return 1; fi
  # Offline positive path: the embedded scaffold catalogue.
  smoke_run "$prism" scaffold list --workspace "$repo" || return 1
  grep -q "rust-cli" <<<"$SMOKE_OUT" || { echo "scaffold list is missing rust-cli:"; echo "$SMOKE_OUT"; return 1; }
  rm -rf "$(dirname "$repo")"
}

# The bundled tools run and `prism nav` uses them: smoke_tools_checks <prism> <rg> <ctags>
# (paths of the installed files: <dir>/tools/rg and tools/ctags in archives and portable folders,
# prism-rg and prism-ctags next to the app in installers). Runs the programs from where they are
# installed, then asks the installed `prism` to navigate a tiny repository. Every step that fails
# says which command failed, how, and what it printed.
smoke_tools_checks() {
  local prism="$1" rg="$2" ctags="$3" repo
  [ -f "$rg" ] || { echo "bundled ripgrep missing: $rg"; return 1; }
  [ -f "$ctags" ] || { echo "bundled universal-ctags missing: $ctags"; return 1; }
  smoke_run "$rg" --version || return 1
  echo "$SMOKE_OUT"
  grep -q "^ripgrep " <<<"$SMOKE_OUT" || { echo "$rg --version does not say ripgrep"; return 1; }
  smoke_run "$ctags" --version || return 1
  sed -n 1p <<<"$SMOKE_OUT"
  grep -q "Universal Ctags" <<<"$SMOKE_OUT" || { echo "$ctags --version does not say Universal Ctags:"; echo "$SMOKE_OUT"; return 1; }
  smoke_run "$prism" --help || return 1
  smoke_run smoke_git_repo || return 1
  repo="$(tail -n1 <<<"$SMOKE_OUT")"
  smoke_run smoke_in "$repo" "$prism" nav symbols add || return 1
  echo "$SMOKE_OUT"
  grep -q "universal-ctags index" <<<"$SMOKE_OUT" || { echo "prism nav symbols did not use universal-ctags"; return 1; }
  smoke_run smoke_in "$repo" "$prism" nav refs add || return 1
  echo "$SMOKE_OUT"
  grep -q "source: ripgrep" <<<"$SMOKE_OUT" || { echo "prism nav refs did not use ripgrep"; return 1; }
  rm -rf "$(dirname "$repo")"
}
