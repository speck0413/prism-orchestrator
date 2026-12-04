#!/usr/bin/env python3
"""Category 3: Execution Control, Crash Recovery, Escalation, Git Merge Conflict, and Launch (UAT-R01..R03, UAT-G01..G02)."""

from __future__ import annotations

import json
import os
import shutil
import signal
import stat
import subprocess
import time
from pathlib import Path
from typing import Any

from .common import (
    PRISM_BIN,
    REPO_ROOT,
    TauriDesktopSession,
    git_init_workspace,
    make_temp_dir,
    run_cmd,
    write_evidence,
)


def _make_executable(p: Path, content: str) -> Path:
    p.write_text(content, encoding="utf-8")
    p.chmod(p.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    return p


def _custom_config(binary_path: Path, extra_states: str = "") -> str:
    states = extra_states or """[[state_machines.implementation.states]]
id = "make_it_green"
label = "Make it green"
agent_spec = ".prism/agents/implementer.md"
"""
    return f"""[harness]
active = "custom"
binary_path = "{binary_path}"
skills = ["prism-orchestrator-cli"]
mcp_servers = []

[planning]
default_model = "custom-model"
default_execution_model = "custom-model"
generic_prompt_due_diligence = false
ui_default_profile = "facet-mui-vscode-dense"

[context_limits]
default = 100000

[models]
allowed = []
denied = []

[models.aliases]
fast = "custom-model"
planning = "custom-model"
e2e_vision = "custom-model"

# These scenarios test the runner, not release acceptance (a walk-through reply they do not script).
[acceptance]
enabled = false

[git]
use_worktrees = true
worktree_root = ".prism/worktrees"
stable_tag_prefix = "prism-stable-"

[ui]
theme = "dark+"
chrome_budget_px = 122
command_palette_shortcuts = ["Ctrl+P", "Ctrl+K"]
orthogonal_gantt_connectors = true

[standup_review]
enabled = false
tts_engine = "mock"
tts_voice = "af_heart"
output_dir = ".prism/reviews"
require_all_milestone_slices = true

[state_machines.planning]
policy = "back_any_forward_one"
[[state_machines.planning.states]]
id = "discovery"
label = "Discovery"
[[state_machines.planning.states]]
id = "spec_prd"
label = "Specification & PRD"

[state_machines.implementation]
policy = "back_any_forward_one"
{states}
"""


def run_uat_r01() -> dict[str, Any]:
    """Pause mid-wave and resume cleanly in live prism-desktop."""
    ws = make_temp_dir("uat-r01-pause")
    aux = make_temp_dir("uat-r01-aux")
    try:
        log_file = aux / "invocations.log"
        t01_started = aux / "t01.started"
        harness_script = _make_executable(
            aux / "pause_harness.py",
            f"""#!/usr/bin/env python3
import json, os, sys, time, subprocess
from pathlib import Path
ticket = os.environ.get("PRISM_TICKET_ID", "UNKNOWN")
Path({str(log_file)!r}).open("a").write(ticket + "\\n")
if ticket == "T01":
    Path({str(t01_started)!r}).write_text("started")
    time.sleep(2.5)
    Path("t01.txt").write_text("done t01\\n")
    subprocess.run(["git", "add", "t01.txt"], check=True)
    subprocess.run(["git", "commit", "-m", "feat: t01"], check=True)
elif ticket == "T02":
    Path("t02.txt").write_text("done t02\\n")
    subprocess.run(["git", "add", "t02.txt"], check=True)
    subprocess.run(["git", "commit", "-m", "feat: t02"], check=True)
print(json.dumps({{"signal": "advance", "summary": f"completed {{ticket}}"}}))
""",
        )
        dag = {
            "project_id": "uat-r01-pause",
            "project_name": "UAT R01 Pause & Resume",
            "domain_profile": "cli_script",
            "architectural_layers": ["Core", "CLI"],
            "output_layers": ["CLI"],
            "tickets": [
                {
                    "id": "T01",
                    "title": "First slice",
                    "description": "Slice 1",
                    "status": "queued",
                    "depends_on": [],
                    "layers_impacted": ["Core", "CLI"],
                    "implementation_state": "make_it_green",
                    "model_assignment": {"model": "custom-model", "rationale": "r01", "user_override": False, "context_tokens": 0},
                    "worktree_branch": None,
                    "milestone_id": "m1",
                },
                {
                    "id": "T02",
                    "title": "Second slice",
                    "description": "Slice 2",
                    "status": "queued",
                    "depends_on": ["T01"],
                    "layers_impacted": ["Core", "CLI"],
                    "implementation_state": "make_it_green",
                    "model_assignment": {"model": "custom-model", "rationale": "r01", "user_override": False, "context_tokens": 0},
                    "worktree_branch": None,
                    "milestone_id": "m1",
                },
            ],
            "milestones": [
                {
                    "id": "m1",
                    "version": "v0.1.0",
                    "label": "M1",
                    "required_tickets": ["T01", "T02"],
                    "vision_e2e_passed": False,
                    "stable_git_tag": None,
                    "standup_review_artifact": None,
                }
            ],
        }
        git_init_workspace(
            ws,
            {
                "prism.config.toml": _custom_config(harness_script),
                ".prism/tickets-dag.json": json.dumps(dag, indent=2),
            },
        )

        with TauriDesktopSession(ws) as app:
            app.click_button_in("exec-run-btn")
            # Wait until T01 is actively executing inside the worker
            deadline = time.time() + 15.0
            while time.time() < deadline and not t01_started.exists():
                time.sleep(0.1)
            assert t01_started.exists(), "T01 never started"

            # Pause mid-wave
            app.click_button_in("exec-pause-btn")
            # Wait for runner to settle into paused state (T01 finishes, T02 must NOT run yet)
            paused_state = None
            deadline = time.time() + 15.0
            while time.time() < deadline:
                rs = app.invoke_tauri("get_run_state", {"workspaceRoot": str(ws)})
                if rs.get("status") == "paused" and rs["tickets"]["T01"]["status"] == "verified":
                    paused_state = rs
                    break
                time.sleep(0.25)
            assert paused_state is not None, "Run did not pause cleanly after T01"
            assert paused_state["tickets"]["T02"]["status"] != "verified", "T02 ran despite pause!"
            shot_paused = app.screenshot_png(write_evidence("UAT-R01", "paused.png", b""))

            # Resume cleanly
            app.click_button_in("exec-resume-btn")
            completed_state = None
            deadline = time.time() + 20.0
            while time.time() < deadline:
                rs = app.invoke_tauri("get_run_state", {"workspaceRoot": str(ws)})
                if rs.get("status") == "completed":
                    completed_state = rs
                    break
                time.sleep(0.25)
            assert completed_state is not None, "Run did not complete after resume"
            shot_done = app.screenshot_png(write_evidence("UAT-R01", "resumed-completed.png", b""))

        invocations = [l.strip() for l in log_file.read_text(encoding="utf-8").splitlines() if l.strip()]
        assert invocations.count("T01") == 1, f"T01 was re-executed after resume: {invocations}"
        assert invocations.count("T02") == 1, f"T02 did not run exactly once: {invocations}"
        assert (ws / "t01.txt").exists() and (ws / "t02.txt").exists()

        ev_path = write_evidence(
            "UAT-R01",
            "evidence.json",
            {
                "invocations": invocations,
                "paused_status": paused_state["status"],
                "completed_status": completed_state["status"],
                "screenshots": [str(shot_paused), str(shot_done)],
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": f"Paused mid-wave and resumed cleanly in live prism-desktop; invocations={invocations}",
        }
    finally:
        shutil.rmtree(ws, ignore_errors=True)
        shutil.rmtree(aux, ignore_errors=True)


def run_uat_r02() -> dict[str, Any]:
    """Simulate worker crash (SIGKILL) and verify crash recovery from .prism/state/run-state.json."""
    ws = make_temp_dir("uat-r02-sigkill")
    aux = make_temp_dir("uat-r02-aux")
    try:
        log_file = aux / "invocations.log"
        t02_inflight = aux / "t02.inflight"
        harness_script = _make_executable(
            aux / "crash_harness.py",
            f"""#!/usr/bin/env python3
import os, time, subprocess
from pathlib import Path
ticket = os.environ.get("PRISM_TICKET_ID", "UNKNOWN")
Path({str(log_file)!r}).open("a").write(ticket + "\\n")
if ticket == "T01":
    Path("t01.txt").write_text("t01 ok\\n")
    subprocess.run(["git", "add", "t01.txt"], check=True)
    subprocess.run(["git", "commit", "-m", "feat: t01"], check=True)
    print('{{"signal": "advance", "summary": "t01 complete"}}')
elif ticket == "T02":
    marker = Path({str(t02_inflight)!r})
    if not marker.exists():
        marker.write_text("inflight")
        # Hang so parent test sends SIGKILL to prism run
        time.sleep(30)
    Path("t02.txt").write_text("t02 recovered\\n")
    subprocess.run(["git", "add", "t02.txt"], check=True)
    subprocess.run(["git", "commit", "-m", "feat: t02"], check=True)
    print('{{"signal": "advance", "summary": "t02 complete after recovery"}}')
else:
    print('{{"signal": "advance", "summary": "milestone verified"}}')
""",
        )
        dag = {
            "project_id": "uat-r02-sigkill",
            "project_name": "UAT R02 SIGKILL Crash Recovery",
            "domain_profile": "cli_script",
            "architectural_layers": ["Core", "CLI"],
            "output_layers": ["CLI"],
            "tickets": [
                {
                    "id": "T01",
                    "title": "Verified before crash",
                    "description": "Slice 1",
                    "status": "queued",
                    "depends_on": [],
                    "layers_impacted": ["Core", "CLI"],
                    "implementation_state": "make_it_green",
                    "model_assignment": {"model": "custom-model", "rationale": "r02", "user_override": False, "context_tokens": 0},
                    "worktree_branch": None,
                    "milestone_id": "m1",
                },
                {
                    "id": "T02",
                    "title": "Killed mid-flight and recovered",
                    "description": "Slice 2",
                    "status": "queued",
                    "depends_on": ["T01"],
                    "layers_impacted": ["Core", "CLI"],
                    "implementation_state": "make_it_green",
                    "model_assignment": {"model": "custom-model", "rationale": "r02", "user_override": False, "context_tokens": 0},
                    "worktree_branch": None,
                    "milestone_id": "m1",
                },
            ],
            "milestones": [
                {
                    "id": "m1",
                    "version": "v0.1.0",
                    "label": "M1",
                    "required_tickets": ["T01", "T02"],
                    "vision_e2e_passed": False,
                    "stable_git_tag": None,
                    "standup_review_artifact": None,
                }
            ],
        }
        git_init_workspace(
            ws,
            {
                "prism.config.toml": _custom_config(harness_script),
                ".prism/tickets-dag.json": json.dumps(dag, indent=2),
            },
        )

        # Launch live `prism run` subprocess in its own process group so SIGKILL is clean
        proc = subprocess.Popen(
            [str(PRISM_BIN), "run", "--max-parallel", "1"],
            cwd=str(ws),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            start_new_session=True,
        )
        deadline = time.time() + 15.0
        while time.time() < deadline and not t02_inflight.exists():
            time.sleep(0.1)
        assert t02_inflight.exists(), "T02 did not enter in-flight state before SIGKILL"

        # Send real SIGKILL to the entire process group
        os.killpg(proc.pid, signal.SIGKILL)
        kill_rc = proc.wait(timeout=5)
        assert kill_rc == -signal.SIGKILL, f"Expected SIGKILL exit (-9), got {kill_rc}"

        # Inspect persisted run-state.json right after SIGKILL
        rs_crash = json.loads((ws / ".prism" / "state" / "run-state.json").read_text(encoding="utf-8"))
        assert rs_crash["tickets"]["T01"]["status"] == "verified", "T01 was not persisted as verified before crash"

        # Now re-run `prism run` and prove crash recovery skips T01 and finishes T02
        recover_res = run_cmd([str(PRISM_BIN), "run", "--max-parallel", "1"], cwd=ws, timeout=60)
        assert recover_res.returncode == 0, f"Recovery run failed: {recover_res.stderr or recover_res.stdout}"

        rs_final = json.loads((ws / ".prism" / "state" / "run-state.json").read_text(encoding="utf-8"))
        invocations = [l.strip() for l in log_file.read_text(encoding="utf-8").splitlines() if l.strip()]
        assert rs_final["status"] == "completed", f"Expected completed, got {rs_final['status']}"
        assert invocations.count("T01") == 1, f"Crash recovery re-executed verified T01! invocations={invocations}"
        assert invocations.count("T02") == 2, f"Expected T02 invoked twice (killed + recovered), got {invocations}"
        assert (ws / "t01.txt").exists() and (ws / "t02.txt").exists()

        ev_path = write_evidence(
            "UAT-R02",
            "evidence.json",
            {
                "kill_returncode": kill_rc,
                "post_crash_t01_status": rs_crash["tickets"]["T01"]["status"],
                "final_status": rs_final["status"],
                "invocations": invocations,
                "recovery_stdout": recover_res.stdout,
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": f"SIGKILL crash recovered cleanly from run-state.json without re-running T01; invocations={invocations}",
        }
    finally:
        shutil.rmtree(ws, ignore_errors=True)
        shutil.rmtree(aux, ignore_errors=True)


def run_uat_r03() -> dict[str, Any]:
    """Trigger real EscalateToPlanning -> Blocked, resolve interactively in live Inspector UI,
    and verify clean resume with user's resolution note injected."""
    ws = make_temp_dir("uat-r03-escalation")
    run_proc: subprocess.Popen[str] | None = None
    aux = make_temp_dir("uat-r03-aux")
    try:
        captured_prompt = aux / "resumed_prompt.txt"
        token = "USER_DECISION_TOKEN_99"
        harness_script = _make_executable(
            aux / "escalate_harness.py",
            f"""#!/usr/bin/env python3
import json, os, sys, subprocess
from pathlib import Path
prompt = sys.argv[-1] if len(sys.argv) > 1 else ""
# Only the ticket's own work is ambiguous; the milestone check that follows it just passes.
if os.environ.get("PRISM_TICKET_ID") != "T01":
    print(json.dumps({{"signal": "advance", "summary": "not the ticket under test"}}))
elif {token!r} not in prompt:
    print(json.dumps({{
        "signal": "escalate_to_planning",
        "target_planning_state": "spec_prd",
        "reason": "Ambiguous output schema: should we emit JSON v1 or JSON v2?"
    }}))
else:
    Path({str(captured_prompt)!r}).write_text(prompt, encoding="utf-8")
    Path("resolved.txt").write_text("applied {token}\\n")
    subprocess.run(["git", "add", "resolved.txt"], check=True)
    subprocess.run(["git", "commit", "-m", "feat: resolved escalation"], check=True)
    print(json.dumps({{
        "signal": "advance",
        "summary": "Resumed cleanly with user resolution note injected"
    }}))
""",
        )
        dag = {
            "project_id": "uat-r03-escalation",
            "project_name": "UAT R03 Escalation Resolution",
            "domain_profile": "cli_script",
            "architectural_layers": ["Core", "CLI"],
            "output_layers": ["CLI"],
            "tickets": [
                {
                    "id": "T01",
                    "title": "Schema format decision",
                    "description": "Decide schema format",
                    "status": "queued",
                    "depends_on": [],
                    "layers_impacted": ["Core", "CLI"],
                    "implementation_state": "make_it_green",
                    "model_assignment": {"model": "custom-model", "rationale": "r03", "user_override": False, "context_tokens": 0},
                    "worktree_branch": None,
                    "milestone_id": "m1",
                }
            ],
            "milestones": [
                {
                    "id": "m1",
                    "version": "v0.1.0",
                    "label": "M1",
                    "required_tickets": ["T01"],
                    "vision_e2e_passed": False,
                    "stable_git_tag": None,
                    "standup_review_artifact": None,
                }
            ],
        }
        git_init_workspace(
            ws,
            {
                "prism.config.toml": _custom_config(harness_script),
                ".prism/tickets-dag.json": json.dumps(dag, indent=2),
            },
        )

        # 1. Trigger real EscalateToPlanning via compiled prism run. The planner is asked first; it cannot
        # decide either, so the ticket needs a person and the run WAITS for the answer (it does not exit).
        run_proc = subprocess.Popen(
            [str(PRISM_BIN), "run", "--max-parallel", "1"],
            cwd=str(ws),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            start_new_session=True,
        )
        rs_blocked = None
        deadline = time.time() + 40.0
        while time.time() < deadline:
            rs_file = ws / ".prism" / "state" / "run-state.json"
            if rs_file.exists():
                try:
                    cur = json.loads(rs_file.read_text(encoding="utf-8"))
                except ValueError:
                    cur = None
                if cur and cur["tickets"]["T01"]["status"] == "blocked":
                    rs_blocked = cur
                    break
            time.sleep(0.25)
        assert rs_blocked is not None, "T01 never became blocked on the escalation"

        with TauriDesktopSession(ws) as app:
            app.click_testid("outline-ticket-T01")
            banner_txt = app.wait_for_testid("inspector-escalation-banner", timeout=10.0)
            # The card appears with the ticket; it names the escalation once the run state arrives.
            deadline = time.time() + 10.0
            while time.time() < deadline and "Escalated to planning" not in banner_txt:
                time.sleep(0.3)
                banner_txt = app.wait_for_testid("inspector-escalation-banner", timeout=5.0)
            assert "Escalated to planning" in banner_txt, banner_txt
            # The run itself kept what the agent asked for, in the agent's words.
            esc = rs_blocked["tickets"]["T01"]["escalation"]
            assert esc["kind"] == "escalate_to_planning" and esc["target_planning_state"] == "spec_prd", esc
            assert "Ambiguous output schema" in esc["reason"], esc
            shot_blocked = app.screenshot_png(write_evidence("UAT-R03", "inspector-blocked.png", b""))

            app.set_input_value("inspector-escalation-note", f"Use JSON v2 format ({token})")
            app.click_testid("inspector-resolve-escalation-btn")
            time.sleep(0.8)

            # The waiting run picks the answer up and carries on. If it already gave up waiting (ended as
            # blocked), the user presses the run header's primary button (Resume) instead.
            completed = None
            deadline = time.time() + 30.0
            pressed = False
            while time.time() < deadline:
                rs = app.invoke_tauri("get_run_state", {"workspaceRoot": str(ws)})
                if rs.get("status") == "completed":
                    completed = rs
                    break
                if not pressed and run_proc.poll() is not None:
                    app.click_button_in("exec-run-btn", timeout=5.0)
                    pressed = True
                time.sleep(0.25)
            if completed is None:
                ev_tail = (ws / ".prism" / "state" / "events.jsonl").read_text(encoding="utf-8")[-3000:]
                shot_fail = app.screenshot_png(write_evidence("UAT-R03", "not-completed.png", b""))
                raise AssertionError(f"Run did not complete after resolving escalation: {rs.get('status')} proc={run_proc.poll()} {ev_tail} {shot_fail}")
            shot_done = app.screenshot_png(write_evidence("UAT-R03", "inspector-resolved.png", b""))

        assert captured_prompt.exists(), "Resumed harness never received the user's resolution note!"
        prompt_text = captured_prompt.read_text(encoding="utf-8")
        assert token in prompt_text, "Resolution note token missing from resumed prompt"
        assert (ws / "resolved.txt").exists()

        ev_path = write_evidence(
            "UAT-R03",
            "evidence.json",
            {
                "initial_run_rc": run_proc.returncode,
                "blocked_banner": banner_txt,
                "final_status": completed["status"],
                "resolution_note_injected": True,
                "prompt_excerpt": prompt_text[-600:],
                "screenshots": [str(shot_blocked), str(shot_done)],
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": "Triggered EscalateToPlanning, resolved interactively in live Inspector UI, and verified resolution note injection on resume",
        }
    finally:
        if run_proc is not None and run_proc.poll() is None:
            try:
                run_proc.terminate()
                run_proc.wait(timeout=10)
            except Exception:
                run_proc.kill()
        shutil.rmtree(ws, ignore_errors=True)
        shutil.rmtree(aux, ignore_errors=True)


def _write_boundary_phase(aux: Path) -> dict[str, Any]:
    """A ticket owning `src/` writes a file outside it: the merge is refused naming the file."""
    ws = make_temp_dir("uat-g01-boundary")
    try:
        log = aux / "boundary.log"
        harness_script = _make_executable(
            aux / "boundary_harness.py",
            f"""#!/usr/bin/env python3
import os, subprocess, sys
from pathlib import Path
ticket = os.environ.get("PRISM_TICKET_ID", "UNKNOWN")
if ticket != "T01":
    print('{{"signal": "advance", "summary": "milestone verified"}}')
    sys.exit(0)
with open({str(log)!r}, "a") as f:
    f.write("PROMPT-NAMES-STRAY=" + str("stray.txt" in sys.argv[-1]) + "\\n")
# Code navigation from the ticket's worktree: the agent asks PRISM where a function is defined.
nav = subprocess.run([os.environ["PRISM_BIN"], "nav", "def", "greet_user"], capture_output=True, text=True)
with open({str(log) + ".nav"!r}, "a") as f:
    f.write(str(nav.returncode) + "\\n" + nav.stdout)
stray = Path("stray.txt")
if stray.exists():
    stray.unlink()
    print('{{"signal": "advance", "summary": "removed the file outside src/"}}')
else:
    Path("src").mkdir(exist_ok=True)
    Path("src/ok.txt").write_text("ok\\n")
    stray.write_text("outside\\n")
    print('{{"signal": "advance", "summary": "wrote src/ok.txt and stray.txt"}}')
""",
        )
        dag = {
            "project_id": "uat-g01-boundary",
            "project_name": "UAT G01 Write Boundary",
            "domain_profile": "cli_script",
            "architectural_layers": ["Core", "CLI"],
            "output_layers": ["CLI"],
            "tickets": [
                {
                    "id": "T01",
                    "title": "Write src/ok.txt",
                    "description": "Only src/ may change",
                    "status": "queued",
                    "depends_on": [],
                    "layers_impacted": ["Core", "CLI"],
                    "implementation_state": "make_it_green",
                    "model_assignment": {"model": "custom-model", "rationale": "g01", "user_override": False, "context_tokens": 0},
                    "worktree_branch": None,
                    "milestone_id": "m1",
                    "owned_paths": ["src/"],
                }
            ],
            "milestones": [
                {
                    "id": "m1",
                    "version": "v0.1.0",
                    "label": "M1",
                    "required_tickets": ["T01"],
                    "vision_e2e_passed": False,
                    "stable_git_tag": None,
                    "standup_review_artifact": None,
                }
            ],
        }
        git_init_workspace(
            ws,
            {
                "README.md": "boundary\n",
                "lib/greet.py": "def greet_user(name):\n    return 'hi ' + name\n",
                "prism.config.toml": _custom_config(harness_script),
                ".prism/tickets-dag.json": json.dumps(dag, indent=2),
            },
        )
        res = run_cmd([str(PRISM_BIN), "run"], cwd=ws, timeout=90)
        assert res.returncode == 0, f"Write-boundary run failed: {res.stderr or res.stdout}"
        rs = json.loads((ws / ".prism" / "state" / "run-state.json").read_text(encoding="utf-8"))
        assert rs["status"] == "completed", rs["status"]
        calls = log.read_text(encoding="utf-8").splitlines()
        assert calls == ["PROMPT-NAMES-STRAY=False", "PROMPT-NAMES-STRAY=True"], calls
        nav_out = (aux / "boundary.log.nav").read_text(encoding="utf-8").splitlines()
        assert nav_out[0] == "0", nav_out
        assert nav_out[1].startswith("source: "), nav_out
        assert "lib/greet.py:1  fn  def greet_user(name):" in nav_out, nav_out
        nav_log = [
            json.loads(l)
            for l in (ws / ".prism" / "state" / "nav-log.jsonl").read_text(encoding="utf-8").splitlines()
        ]
        assert nav_log and nav_log[0]["ticket"] == "T01" and nav_log[0]["command"] == "def" and nav_log[0]["results"] == 1, nav_log
        assert (ws / "src" / "ok.txt").exists(), "the owned file is merged"
        assert not (ws / "stray.txt").exists(), "the file outside src/ never reached the integration branch"
        return {"dispatches": calls}
    finally:
        shutil.rmtree(ws, ignore_errors=True)


def _scoped_folder_phase(aux: Path) -> dict[str, Any]:
    """A scoped ticket on the 36,000-file fixture works in a small sparse folder and its merge lands."""
    ws = make_temp_dir("uat-g01-scoped")
    try:
        make = run_cmd(
            ["python3", str(REPO_ROOT / "scripts" / "uat" / "make_big_repo.py"), str(ws), "--files", "36000"],
            timeout=120,
        )
        assert make.returncode == 0, make.stderr
        log = aux / "scoped.log"
        harness_script = _make_executable(
            aux / "scoped_harness.py",
            f"""#!/usr/bin/env python3
import os, subprocess, sys
from pathlib import Path
if os.environ.get("PRISM_TICKET_ID", "UNKNOWN") != "T01":
    print('{{"signal": "advance", "summary": "milestone verified"}}')
    sys.exit(0)
count = sum(len(files) for root, dirs, files in os.walk(".") if ".git" not in root.split(os.sep))
Path("drivers/usb/serial/DONE").write_text("ok\\n")
check = subprocess.run([sys.executable, "scripts/check.py", "drivers/usb/serial"], capture_output=True, text=True)
with open({str(log)!r}, "a") as f:
    f.write(f"files={{count}} check={{check.returncode}} fs_ext4={{os.path.exists('fs/ext4')}}\\n")
print('{{"signal": "advance", "summary": "added the DONE marker"}}')
""",
        )
        scope = (
            'id = "usb-serial"\nname = "USB serial drivers"\nchange = ["drivers/usb/serial"]\n'
            'read = ["include/linux/usb", "drivers/usb/core"]\nbuild = ["scripts"]\n'
            'checkout = "sparse"\n'
        )
        dag = {
            "project_id": "uat-g01-scoped",
            "project_name": "UAT G01 Scoped Ticket Folder",
            "domain_profile": "cli_script",
            "architectural_layers": ["Core", "CLI"],
            "output_layers": ["CLI"],
            "tickets": [
                {
                    "id": "T01",
                    "title": "Mark the USB serial drivers done",
                    "description": "Add the DONE marker",
                    "status": "queued",
                    "depends_on": [],
                    "layers_impacted": ["Core", "CLI"],
                    "implementation_state": "make_it_green",
                    "model_assignment": {"model": "custom-model", "rationale": "g01", "user_override": False, "context_tokens": 0},
                    "worktree_branch": None,
                    "milestone_id": "m1",
                    "owned_paths": ["drivers/usb/serial"],
                    "scope": "usb-serial",
                }
            ],
            "milestones": [
                {
                    "id": "m1",
                    "version": "v0.1.0",
                    "label": "USB serial",
                    "required_tickets": ["T01"],
                    "vision_e2e_passed": False,
                    "stable_git_tag": None,
                    "standup_review_artifact": None,
                    "scope": "usb-serial",
                }
            ],
        }
        git_init_workspace(
            ws,
            {
                "prism.config.toml": _custom_config(harness_script),
                ".prism/tickets-dag.json": json.dumps(dag, indent=2),
                ".prism/scopes/usb-serial.toml": scope,
            },
        )
        res = run_cmd([str(PRISM_BIN), "run"], cwd=ws, timeout=120)
        assert res.returncode == 0, f"Scoped run failed: {res.stderr or res.stdout}"
        rs = json.loads((ws / ".prism" / "state" / "run-state.json").read_text(encoding="utf-8"))
        assert rs["status"] == "completed", rs["status"]
        line = log.read_text(encoding="utf-8").strip()
        files = int(line.split("files=")[1].split()[0])
        assert files < 36000 * 0.05, f"the ticket folder held {files} files: {line}"
        assert "check=0" in line and "fs_ext4=False" in line, line
        assert (ws / "drivers/usb/serial/DONE").is_file(), "the merge landed in the integration branch"
        assert (ws / "fs/ext4/Kconfig").is_file(), "the main folder is still a full checkout"
        return {"folder_files": files, "line": line}
    finally:
        shutil.rmtree(ws, ignore_errors=True)


def run_uat_g01() -> dict[str, Any]:
    """Parallel worktree merge-conflict auto-regression and clean resolution."""
    ws = make_temp_dir("uat-g01-merge-conflict")
    aux = make_temp_dir("uat-g01-aux")
    try:
        t01_merged_marker = aux / "t01.done"
        harness_script = _make_executable(
            aux / "conflict_harness.py",
            f"""#!/usr/bin/env python3
import os, time, subprocess
from pathlib import Path
ticket = os.environ.get("PRISM_TICKET_ID", "UNKNOWN")
shared = Path("shared.txt")
if ticket == "T01":
    shared.write_text("line1-from-T01\\n")
    subprocess.run(["git", "add", "shared.txt"], check=True)
    subprocess.run(["git", "commit", "-m", "feat: T01 edit shared"], check=True)
    Path({str(t01_merged_marker)!r}).write_text("done")
    print('{{"signal": "advance", "summary": "T01 updated shared.txt"}}')
elif ticket == "T02":
    content = shared.read_text() if shared.exists() else ""
    if "<<<<<<<" in content or Path(".git/MERGE_HEAD").exists():
        # Auto-regressed conflict resolution pass
        shared.write_text("line1-from-T01+T02\\n")
        subprocess.run(["git", "add", "shared.txt"], check=True)
        subprocess.run(["git", "commit", "--no-edit"], check=True)
        print('{{"signal": "advance", "summary": "T02 resolved merge conflict cleanly"}}')
    else:
        # Wait slightly so T01 merges first, guaranteeing a real merge conflict
        for _ in range(40):
            if Path({str(t01_merged_marker)!r}).exists():
                break
            time.sleep(0.05)
        time.sleep(0.3)
        shared.write_text("line1-from-T02\\n")
        subprocess.run(["git", "add", "shared.txt"], check=True)
        subprocess.run(["git", "commit", "-m", "feat: T02 conflicting edit"], check=True)
        print('{{"signal": "advance", "summary": "T02 updated shared.txt"}}')
else:
    print('{{"signal": "advance", "summary": "milestone verified"}}')
""",
        )
        dag = {
            "project_id": "uat-g01-conflict",
            "project_name": "UAT G01 Parallel Worktree Merge Conflict",
            "domain_profile": "cli_script",
            "architectural_layers": ["Core", "CLI"],
            "output_layers": ["CLI"],
            "tickets": [
                {
                    "id": "T01",
                    "title": "Edit shared.txt (worker 1)",
                    "description": "Modify shared.txt",
                    "status": "queued",
                    "depends_on": [],
                    "layers_impacted": ["Core", "CLI"],
                    "implementation_state": "make_it_green",
                    "model_assignment": {"model": "custom-model", "rationale": "g01", "user_override": False, "context_tokens": 0},
                    "worktree_branch": None,
                    "milestone_id": "m1",
                },
                {
                    "id": "T02",
                    "title": "Edit shared.txt (worker 2)",
                    "description": "Modify shared.txt in parallel",
                    "status": "queued",
                    "depends_on": [],
                    "layers_impacted": ["Core", "CLI"],
                    "implementation_state": "make_it_green",
                    "model_assignment": {"model": "custom-model", "rationale": "g01", "user_override": False, "context_tokens": 0},
                    "worktree_branch": None,
                    "milestone_id": "m1",
                },
            ],
            "milestones": [
                {
                    "id": "m1",
                    "version": "v0.1.0",
                    "label": "M1",
                    "required_tickets": ["T01", "T02"],
                    "vision_e2e_passed": False,
                    "stable_git_tag": None,
                    "standup_review_artifact": None,
                }
            ],
        }
        git_init_workspace(
            ws,
            {
                "shared.txt": "line1-initial\n",
                "prism.config.toml": _custom_config(harness_script),
                ".prism/tickets-dag.json": json.dumps(dag, indent=2),
            },
        )

        res = run_cmd([str(PRISM_BIN), "run", "--max-parallel", "2"], cwd=ws, timeout=90)
        assert res.returncode == 0, f"Merge-conflict run failed: {res.stderr or res.stdout}"

        rs = json.loads((ws / ".prism" / "state" / "run-state.json").read_text(encoding="utf-8"))
        final_shared = (ws / "shared.txt").read_text(encoding="utf-8").strip()
        conflict_events = [
            ev for ev in rs.get("events", []) if "conflict" in ev.get("message", "").lower()
        ]
        assert rs["status"] == "completed"
        assert final_shared == "line1-from-T01+T02", f"Unexpected merged shared.txt: {final_shared!r}"
        assert len(conflict_events) >= 1, "Expected merge-conflict auto-regression event in run-state.json"

        # Write boundary: a ticket that owns only `src/` writes `stray.txt` outside it, the merge
        # is refused with the file named, and the next pass removes it and merges.
        boundary = _write_boundary_phase(aux)
        # Scoped work on a very large repository: the ticket folder is a small sparse checkout.
        scoped = _scoped_folder_phase(aux)
        ev_path = write_evidence(
            "UAT-G01",
            "evidence.json",
            {
                "returncode": res.returncode,
                "final_shared_txt": final_shared,
                "conflict_events": conflict_events,
                "write_boundary": boundary,
                "scoped_folder": scoped,
                "stdout": res.stdout,
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": (
                f"Parallel worktree merge conflict auto-regressed and resolved cleanly ({final_shared}); "
                "a write outside owned_paths was refused, named, and fixed; "
                f"a scoped ticket on the 36,000-file fixture worked in a folder of {scoped['folder_files']} files and merged"
            ),
        }
    finally:
        shutil.rmtree(ws, ignore_errors=True)
        shutil.rmtree(aux, ignore_errors=True)


def run_uat_g02() -> dict[str, Any]:
    """Launch: Dev (HEAD) vs Launch: Stable (prism-stable-* tag) via .prism/launch.json in live prism-desktop."""
    ws = make_temp_dir("uat-g02-launch")
    try:
        dag = {
            "project_id": "uat-g02-launch",
            "project_name": "UAT G02 Launch Dev vs Stable",
            "domain_profile": "cli_script",
            "architectural_layers": ["Core", "CLI"],
            "output_layers": ["CLI"],
            "tickets": [
                {
                    "id": "T01",
                    "title": "Release v1",
                    "description": "Release v1",
                    "status": "verified",
                    "depends_on": [],
                    "layers_impacted": ["Core", "CLI"],
                    "implementation_state": "vision_e2e",
                    "model_assignment": {"model": "custom-model", "rationale": "g02", "user_override": False, "context_tokens": 0},
                    "worktree_branch": None,
                    "milestone_id": "m1",
                }
            ],
            "milestones": [
                {
                    "id": "m1",
                    "version": "v1.0.0",
                    "label": "Stable v1.0.0",
                    "required_tickets": ["T01"],
                    "vision_e2e_passed": True,
                    "stable_git_tag": "prism-stable-v1.0.0",
                    "standup_review_artifact": None,
                }
            ],
        }
        launch_json = {
            "stable": {
                "command": "cat",
                "args": ["version.txt"],
                "cwd": ".",
                "env": {},
                "description": "Print stable version",
            },
            "experimental": {
                "command": "cat",
                "args": ["version.txt"],
                "cwd": ".",
                "env": {},
                "description": "Print dev HEAD version",
            },
        }
        git_init_workspace(
            ws,
            {
                "version.txt": "STABLE_V1.0.0\n",
                "prism.config.toml": _custom_config(Path("/bin/true")),
                ".prism/tickets-dag.json": json.dumps(dag, indent=2),
                ".prism/launch.json": json.dumps(launch_json, indent=2),
            },
        )
        # Tag stable v1.0.0
        tag_res = run_cmd(["git", "tag", "prism-stable-v1.0.0"], cwd=ws)
        assert tag_res.returncode == 0
        # Advance HEAD to DEV_HEAD_V2.0.0
        (ws / "version.txt").write_text("DEV_HEAD_V2.0.0\n", encoding="utf-8")
        run_cmd(["git", "add", "version.txt"], cwd=ws)
        run_cmd(["git", "commit", "-m", "feat: dev head v2"], cwd=ws)

        with TauriDesktopSession(ws) as app:
            # 1. Launch: Dev (experimental HEAD)
            dev_res = app.invoke_tauri("launch_workspace_app", {"mode": "experimental", "workspaceRoot": str(ws)})
            # 2. Launch: Stable (prism-stable-v1.0.0 isolated checkout)
            stable_res = app.invoke_tauri("launch_workspace_app", {"mode": "stable", "workspaceRoot": str(ws)})
            # Also exercise the real ribbon menu: Home > Try it > Open the app > Checked version
            app.click_testid("launch-app-btn")
            app.click_testid("launch-mode-stable")
            time.sleep(0.5)
            shot = app.screenshot_png(write_evidence("UAT-G02", "launch-stable.png", b""))

        assert "DEV_HEAD_V2.0.0" in dev_res.get("stdout", ""), f"Dev launch did not run HEAD: {dev_res}"
        assert "STABLE_V1.0.0" in stable_res.get("stdout", ""), f"Stable launch did not checkout tag: {stable_res}"
        assert stable_res.get("git_ref") == "prism-stable-v1.0.0", f"Unexpected git_ref: {stable_res}"
        # Ensure master working tree remained untouched on DEV_HEAD_V2.0.0
        assert (ws / "version.txt").read_text(encoding="utf-8").strip() == "DEV_HEAD_V2.0.0"

        ev_path = write_evidence(
            "UAT-G02",
            "evidence.json",
            {
                "dev_launch": dev_res,
                "stable_launch": stable_res,
                "screenshot": str(shot),
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": "Launch: Dev ran HEAD (DEV_HEAD_V2.0.0) and Launch: Stable checked out prism-stable-v1.0.0 (STABLE_V1.0.0)",
        }
    finally:
        shutil.rmtree(ws, ignore_errors=True)


SCENARIOS = {
    "UAT-R01": run_uat_r01,
    "UAT-R02": run_uat_r02,
    "UAT-R03": run_uat_r03,
    "UAT-G01": run_uat_g01,
    "UAT-G02": run_uat_g02,
}
