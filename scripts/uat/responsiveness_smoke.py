#!/usr/bin/env python3
"""Real-app responsiveness check: the window must keep answering while a project is created and a
run is started.

Drives `target/release/prism-desktop` through tauri-driver on Xvfb (see `common.py`). A git template
directory with a slow `pre-commit` hook makes creating a project take a few seconds on purpose, and
a plan prerequisite whose check sleeps makes the run start slow. While each backend command runs,
three heartbeats are measured:

- the round trip of a WebDriver script (it needs the window's own thread, so a frozen window shows);
- the largest gap between ticks of a 20 ms timer in the page;
- the round trip of a backend command that Tauri runs on the window's thread (`set_launch_mode`).

All three must stay under the limit (default 250 ms). The harness is a stub (`/bin/false`): nothing
calls a model. Linux only (hooks are shell scripts, the harness is tauri-driver).

Usage: python3 scripts/uat/responsiveness_smoke.py [--limit-ms 250] [--hook-secs 2] [--keep]
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))

from scripts.uat.common import (  # noqa: E402
    RESULTS_ROOT,
    TauriDesktopSession,
    git_init_workspace,
)

OUT = RESULTS_ROOT / "responsiveness-smoke"

STUB_CONFIG = """[harness]
active = "custom"
binary_path = "/bin/false"

[planning]
default_model = "big-model"
default_execution_model = "small-model"
ui_default_profile = "facet-mui-vscode-dense"
test_strategy = "e2e_only"

[context_limits]
default = 100000

[models]
allowed = []
denied = []

[models.aliases]
planning = "big-model"
fast = "small-model"
e2e_vision = "big-model"

[git]
use_worktrees = true
worktree_root = ".prism/worktrees"
stable_tag_prefix = "prism-stable-"

[ui]
theme = "dark+"
chrome_budget_px = 120
command_palette_shortcuts = ["Ctrl+P", "Ctrl+K"]
orthogonal_gantt_connectors = true

[state_machines.planning]
policy = "back_any_forward_one"

[[state_machines.planning.states]]
id = "discovery"
label = "Discovery"

[state_machines.implementation]
policy = "back_any_forward_one"

[[state_machines.implementation.states]]
id = "implement"
role = "implement"
label = "Implement"
"""


def project_request(root: Path, prerequisite_secs: int) -> dict[str, Any]:
    """A create-project request for the stub harness, with one slow prerequisite check."""
    ticket = {
        "id": "T01",
        "title": "Walking skeleton",
        "description": "The first slice.",
        "status": "queued",
        "depends_on": [],
        "layers_impacted": ["Core", "Command line"],
        "implementation_state": "implement",
        "model_assignment": {
            "model": "small-model",
            "rationale": "Small slice.",
            "user_override": False,
            "context_tokens": 0,
        },
        "worktree_branch": None,
        "milestone_id": "m1",
    }
    dag = {
        "project_id": "heartbeat",
        "project_name": "Heartbeat",
        "domain_profile": "cli_script",
        "architectural_layers": ["Core", "Command line"],
        "output_layers": ["Command line"],
        "tickets": [ticket],
        "milestones": [
            {
                "id": "m1",
                "version": "v0.1.0",
                "label": "First",
                "required_tickets": ["T01"],
                "vision_e2e_passed": False,
                "stable_git_tag": None,
                "standup_review_artifact": None,
            }
        ],
        "prerequisites": [
            {
                "name": "slow-tool",
                "check": f"sleep {prerequisite_secs}",
                "install_hint": "Nothing to install; this check is only slow.",
            }
        ],
    }
    return {
        "workspace_root": str(root),
        "project_id": "heartbeat",
        "project_name": "Heartbeat",
        "harness": "custom",
        "planning_model": "big-model",
        "execution_model": "small-model",
        "skills": [],
        "mcp_servers": [],
        "generic_prompt_due_diligence": False,
        "prd_markdown": "# Heartbeat\n\nA project made by the responsiveness check.\n",
        "dag": dag,
        "qa_required_commands": [],
        "test_strategy": "e2e_only",
        "run_without_asking": True,
        "workflow_params": {},
        "planning_calls": [],
        "import": False,
    }


# Starts a backend command without waiting for it and runs the in-page heartbeats until it ends.
KICK = """
const [cmd, args] = arguments;
const invoke = window.__TAURI_INTERNALS__.invoke;
const P = { done: false, result: null, maxGap: 0, maxInvoke: 0, beats: 0, probes: 0, t0: performance.now() };
window.__probe = P;
let last = performance.now();
const timer = setInterval(() => {
  const now = performance.now();
  P.maxGap = Math.max(P.maxGap, now - last);
  last = now;
  P.beats += 1;
}, 20);
(async () => {
  while (!P.done) {
    const t = performance.now();
    try { await invoke('set_launch_mode', { mode: 'stable', workspaceRoot: null }); } catch (e) {}
    P.maxInvoke = Math.max(P.maxInvoke, performance.now() - t);
    P.probes += 1;
    await new Promise((r) => setTimeout(r, 30));
  }
  clearInterval(timer);
})();
invoke(cmd, args)
  .then((value) => { P.result = { ok: true, value }; P.done = true; P.elapsed = performance.now() - P.t0; })
  .catch((err) => { P.result = { ok: false, error: String(err) }; P.done = true; P.elapsed = performance.now() - P.t0; });
return true;
"""

POLL = "const P = window.__probe; return { done: P.done, maxGap: P.maxGap, maxInvoke: P.maxInvoke, beats: P.beats, probes: P.probes, elapsed: P.elapsed || null, result: P.result };"


def measure(app: TauriDesktopSession, command: str, args: dict[str, Any], timeout: float = 90.0) -> dict[str, Any]:
    """Run one backend command in the real window and report how responsive the window stayed."""
    app.execute_sync(KICK, [command, args])
    round_trips: list[float] = []
    deadline = time.time() + timeout
    state: dict[str, Any] = {}
    while time.time() < deadline:
        started = time.perf_counter()
        state = app.execute_sync(POLL)
        round_trips.append((time.perf_counter() - started) * 1000)
        if state["done"]:
            break
        time.sleep(0.05)
    else:
        raise AssertionError(f"{command} did not finish within {timeout}s")
    return {
        "command": command,
        "elapsed_ms": state["elapsed"],
        "webdriver_round_trip_max_ms": max(round_trips),
        "webdriver_round_trips": len(round_trips),
        "timer_gap_max_ms": state["maxGap"],
        "timer_beats": state["beats"],
        "sync_command_round_trip_max_ms": state["maxInvoke"],
        "sync_command_probes": state["probes"],
        "result": state["result"],
    }


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--limit-ms", type=float, default=250.0)
    parser.add_argument("--hook-secs", type=int, default=2, help="how slow every git commit is made")
    parser.add_argument("--keep", action="store_true", help="keep the temporary folders")
    args = parser.parse_args()

    parent = Path(tempfile.mkdtemp(prefix="prism-heartbeat-"))
    OUT.mkdir(parents=True, exist_ok=True)
    start_ws = parent / "start"
    git_init_workspace(
        start_ws,
        {
            "prism.config.toml": STUB_CONFIG,
            ".prism/tickets-dag.json": json.dumps(
                {
                    "project_id": "start",
                    "project_name": "Start",
                    "domain_profile": "cli_script",
                    "architectural_layers": ["Core"],
                    "output_layers": ["Core"],
                    "tickets": [],
                    "milestones": [],
                }
            ),
        },
    )
    new_ws = parent / "created"

    # Every `git init` copies this template, so every commit in a new project is slow.
    template = parent / "git-template"
    hooks = template / "hooks"
    hooks.mkdir(parents=True)
    hook = hooks / "pre-commit"
    hook.write_text(f"#!/bin/sh\nsleep {args.hook_secs}\nexit 0\n", encoding="utf-8")
    hook.chmod(0o755)
    os.environ["GIT_TEMPLATE_DIR"] = str(template)

    reports: list[dict[str, Any]] = []
    failures: list[str] = []
    try:
        with TauriDesktopSession(start_ws, width=1280, height=800) as app:
            # Idle baseline: what a round trip costs when nothing is running.
            idle = []
            for _ in range(10):
                started = time.perf_counter()
                app.execute_sync("return 1;")
                idle.append((time.perf_counter() - started) * 1000)
                time.sleep(0.03)
            baseline = {"webdriver_round_trip_max_ms": max(idle)}

            create = measure(app, "create_project_workspace", {"request": project_request(new_ws, 3)})
            reports.append(create)
            if not create["result"] or not create["result"]["ok"]:
                failures.append(f"create_project_workspace failed: {create['result']}")
            if (create["elapsed_ms"] or 0) < args.hook_secs * 1000 * 0.8:
                failures.append(
                    f"creation took {create['elapsed_ms']} ms: the slow commit hook did not run, "
                    "so this run proves nothing"
                )
            commits = os.popen(f"git -C '{new_ws}' rev-list --count HEAD").read().strip()
            if commits != "1":
                failures.append(f"a new project must be one commit, found {commits}")

            # A fresh project names no non-Claude models, in its config or in its model list.
            config_text = (new_ws / "prism.config.toml").read_text(encoding="utf-8").lower()
            for foreign in ("gemini", "inkling", "qwen"):
                if foreign in config_text:
                    failures.append(f"the new project's config mentions {foreign!r}")
            catalog = app.invoke_tauri(
                "list_available_models",
                {"refresh": False, "harnessOverride": None, "workspaceRoot": str(new_ws), "cacheOnly": True},
            )
            models = list(catalog.get("effective_models", []))
            # (The stub request's own "big-model"/"small-model" are the project's choices.)
            foreign_models = [m for m in models if any(f in m.lower() for f in ("gemini", "inkling", "qwen"))]
            if not models or foreign_models:
                failures.append(f"a fresh project's model list names other vendors' models: {models}")

            # A new project starts from the neutral starter config (it no longer copies the open
            # project's), so point its custom harness at the stub, as a user would in Settings.
            cfg_path = new_ws / "prism.config.toml"
            cfg_text = cfg_path.read_text(encoding="utf-8")
            if "binary_path" not in cfg_text:
                cfg_path.write_text(
                    cfg_text.replace("[harness]\n", '[harness]\nbinary_path = "/bin/false"\n', 1),
                    encoding="utf-8",
                )

            # The backend now has the new project open: start a run on the stub harness. The
            # prerequisite check sleeps; it must not hold the window.
            start = measure(
                app,
                "start_execution_run",
                {"maxParallel": 2, "workspaceRoot": str(new_ws)},
            )
            reports.append(start)
            if not start["result"] or not start["result"]["ok"]:
                failures.append(f"start_execution_run failed: {start['result']}")
            if (start["elapsed_ms"] or 0) > 2500:
                failures.append(
                    f"start_execution_run took {start['elapsed_ms']} ms; the runner's own checks "
                    "must not delay the answer"
                )

            # While the runner prepares, the backend reports the starting phase or the pid.
            seen_phase = False
            deadline = time.time() + 20
            while time.time() < deadline:
                activity = app.invoke_tauri("get_workspace_activity", {"workspaceRoot": str(new_ws)})
                if activity.get("starting") or activity.get("active_run_pid") is not None:
                    seen_phase = True
                    break
                time.sleep(0.1)
            if not seen_phase:
                failures.append("the backend never reported a starting or active run")

            try:
                app.invoke_tauri("stop_execution_run", {"workspaceRoot": str(new_ws)}, timeout=60)
            except Exception as exc:  # the stub run may already be over
                reports.append({"stop_note": str(exc)})

        for report in reports:
            if "command" not in report:
                continue
            for key in (
                "webdriver_round_trip_max_ms",
                "timer_gap_max_ms",
                "sync_command_round_trip_max_ms",
            ):
                if report[key] > args.limit_ms:
                    failures.append(
                        f"{report['command']}: {key} = {report[key]:.0f} ms (limit {args.limit_ms:.0f})"
                    )
            # Only the slow command is long enough to count heartbeats in.
            if report["command"] == "create_project_workspace" and (
                report["webdriver_round_trips"] < 10 or report["sync_command_probes"] < 10
            ):
                failures.append(
                    f"{report['command']}: too few heartbeats "
                    f"({report['webdriver_round_trips']} round trips, {report['sync_command_probes']} probes)"
                )
    finally:
        os.environ.pop("GIT_TEMPLATE_DIR", None)
        evidence = {"limit_ms": args.limit_ms, "baseline": locals().get("baseline"), "reports": reports, "failures": failures}
        (OUT / "evidence.json").write_text(json.dumps(evidence, indent=2) + "\n", encoding="utf-8")
        if not args.keep:
            shutil.rmtree(parent, ignore_errors=True)

    for report in reports:
        if "command" in report:
            print(
                f"{report['command']}: took {report['elapsed_ms']:.0f} ms; "
                f"webdriver max {report['webdriver_round_trip_max_ms']:.0f} ms, "
                f"timer gap max {report['timer_gap_max_ms']:.0f} ms, "
                f"window-thread command max {report['sync_command_round_trip_max_ms']:.0f} ms"
            )
    if failures:
        print("FAIL")
        for failure in failures:
            print(f"  - {failure}")
        return 1
    print("PASS: the window stayed responsive while a project was created and a run started")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
