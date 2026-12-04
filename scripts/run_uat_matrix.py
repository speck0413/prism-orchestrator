#!/usr/bin/env python3
"""Master real-runtime runner for PRISM's `.prism/uat-matrix.json`.

Usage:
  python3 scripts/run_uat_matrix.py                      # Run all 22 scenarios
  python3 scripts/run_uat_matrix.py --category harnesses_and_endpoints
  python3 scripts/run_uat_matrix.py --only UAT-H01 UAT-E01
"""

from __future__ import annotations

import argparse
import json
import sys
import time
import traceback
from pathlib import Path
from typing import Any, Callable

# Ensure repo root is on sys.path
REPO_ROOT = Path(__file__).resolve().parents[1]
if str(REPO_ROOT) not in sys.path:
    sys.path.insert(0, str(REPO_ROOT))

from scripts.uat.common import RESULTS_ROOT, ensure_binaries_exist, kill_all_started_groups, leaked_processes
from scripts.uat.suite_desktop_ui import SCENARIOS as DESKTOP_SCENARIOS
from scripts.uat.suite_harnesses import SCENARIOS as HARNESS_SCENARIOS
from scripts.uat.suite_modalities import SCENARIOS as MODALITY_SCENARIOS
from scripts.uat.suite_packs import SCENARIOS as PACK_SCENARIOS
from scripts.uat.suite_recovery_git import SCENARIOS as RECOVERY_SCENARIOS
from scripts.uat.suite_scopes import SCENARIOS as SCOPE_SCENARIOS

ALL_HANDLERS: dict[str, Callable[[], dict[str, Any]]] = {
    **HARNESS_SCENARIOS,
    **MODALITY_SCENARIOS,
    **RECOVERY_SCENARIOS,
    **SCOPE_SCENARIOS,
    **PACK_SCENARIOS,
    **DESKTOP_SCENARIOS,
}


def main() -> int:
    parser = argparse.ArgumentParser(description="Execute PRISM real-runtime UAT matrix.")
    parser.add_argument("--category", help="Run only scenarios in this category")
    parser.add_argument("--only", nargs="+", help="Run only specific scenario IDs")
    args = parser.parse_args()

    ensure_binaries_exist()
    matrix_path = REPO_ROOT / ".prism" / "uat-matrix.json"
    matrix = json.loads(matrix_path.read_text(encoding="utf-8"))
    scenarios = matrix["scenarios"]

    selected = []
    for sc in scenarios:
        if args.category and sc["category"] != args.category:
            continue
        if args.only and sc["id"] not in args.only:
            continue
        selected.append(sc)

    if not selected:
        print("No matching scenarios found.", file=sys.stderr)
        return 2

    RESULTS_ROOT.mkdir(parents=True, exist_ok=True)
    results: list[dict[str, Any]] = []
    t_suite_start = time.time()

    for sc in selected:
        sid = sc["id"]
        handler = ALL_HANDLERS.get(sid)
        if not handler:
            results.append(
                {
                    "id": sid,
                    "category": sc["category"],
                    "title": sc["title"],
                    "status": "FAIL",
                    "error": f"No handler registered for {sid}",
                }
            )
            continue

        print(f"\n==> [{sid}] {sc['title']}", flush=True)
        t0 = time.time()
        try:
            try:
                outcome = handler()
            finally:
                # No process a scenario started may outlive it. Anything left is reported, then
                # stopped by its group handle (never by name), and the scenario fails.
                leaks = leaked_processes()
                if leaks:
                    kill_all_started_groups()
            if leaks:
                raise AssertionError("the scenario left processes running: " + "; ".join(leaks[:8]))
            elapsed = round(time.time() - t0, 2)
            rec = {
                "id": sid,
                "category": sc["category"],
                "title": sc["title"],
                "target": sc["target"],
                "status": outcome.get("status", "PASS"),
                "elapsed_secs": elapsed,
                "summary": outcome.get("summary", ""),
                "evidence": outcome.get("evidence", ""),
            }
            print(f"    PASS ({elapsed}s) — {rec['summary']}", flush=True)
        except Exception as exc:
            elapsed = round(time.time() - t0, 2)
            tb = traceback.format_exc()
            err_file = RESULTS_ROOT / sid / "error.log"
            err_file.parent.mkdir(parents=True, exist_ok=True)
            err_file.write_text(tb, encoding="utf-8")
            rec = {
                "id": sid,
                "category": sc["category"],
                "title": sc["title"],
                "target": sc["target"],
                "status": "FAIL",
                "elapsed_secs": elapsed,
                "error": str(exc),
                "evidence": str(err_file),
            }
            print(f"    FAIL ({elapsed}s) — {exc}", flush=True)
        results.append(rec)

    passed = sum(1 for r in results if r["status"] == "PASS")
    failed = len(results) - passed
    total_elapsed = round(time.time() - t_suite_start, 2)

    report = {
        "matrix_version": matrix["version"],
        "total": len(results),
        "passed": passed,
        "failed": failed,
        "elapsed_secs": total_elapsed,
        "results": results,
    }
    report_json = RESULTS_ROOT / "report.json"
    report_json.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

    # Write concise markdown report
    lines = [
        "# PRISM Real-Runtime UAT Coverage Report",
        "",
        f"- **Pass Rate:** {passed}/{len(results)} ({'100%' if failed == 0 else f'{failed} failed'})",
        f"- **Elapsed:** {total_elapsed}s",
        "",
        "| Scenario ID | Category | Target | Status | Time | Summary / Evidence |",
        "|---|---|---|---|---|---|",
    ]
    for r in results:
        detail = r.get("summary") or r.get("error") or ""
        ev = r.get("evidence", "")
        rel_ev = ev.replace(str(REPO_ROOT) + "/", "")
        lines.append(
            f"| `{r['id']}` | `{r['category']}` | `{r.get('target', '')}` | **{r['status']}** | {r['elapsed_secs']}s | {detail} (`{rel_ev}`) |"
        )
    report_md = RESULTS_ROOT / "report.md"
    report_md.write_text("\n".join(lines) + "\n", encoding="utf-8")

    print(f"\n=== UAT MATRIX COMPLETE: {passed}/{len(results)} PASSED ({total_elapsed}s) ===", flush=True)
    return 0 if failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
