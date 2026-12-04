#!/usr/bin/env bash
# Fails if the Rust tests leave anything behind in the temp folder.
#
# Runs a representative subset of the suite (unit tests, the phase 4 flows, the navigator, the
# scaffolds, the 30,000-file import fixtures and the guard's own test) with TMPDIR pointing at a
# fresh empty folder, then requires that folder to be empty. A private TMPDIR is more reliable
# than counting /tmp/prism-* before and after: other programs writing to /tmp cannot confuse it,
# and anything a test creates through std::env::temp_dir() is seen, whatever its name.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo test --no-run -q -p prism-core --lib --test tempdir_guard --test phase4_flows \
  --test nav --test scaffolds --test import --test sparse_git

probe="$(mktemp -d)"
trap 'rmdir "$probe" 2>/dev/null || true' EXIT
TMPDIR="$probe" cargo test -q -p prism-core --lib --test tempdir_guard --test phase4_flows \
  --test nav --test scaffolds --test import --test sparse_git

left="$(find "$probe" -mindepth 1 -maxdepth 1 | wc -l)"
if [ "$left" -ne 0 ]; then
  echo "FAIL: the tests left $left entries in the temp folder:" >&2
  find "$probe" -mindepth 1 -maxdepth 1 | head -20 >&2
  exit 1
fi
echo "OK: the tests left nothing in the temp folder"
