#!/usr/bin/env python3
"""Domain add-on packs in the real app (UAT-P01), real `prism` binary and window, stub harness.

The example pack of PRISM's own tests (a shell sidecar) is installed in a temporary per-user packs
folder (`PRISM_PACKS_DIR`, which also holds the approval file, so nothing of the person's own is
touched). The project's flow has a commands step that names the pack's digest, a human gate with a
brief, and a required-evidence list. The run starts, the window asks for approval, the person
(this script, in the real window) approves, and the ticket goes on: the digest replaced the raw log,
the gate shows its brief above the buttons, and Details lists the evidence.
"""

from __future__ import annotations

import json
import os
import shutil
import time
from pathlib import Path
from typing import Any

from .common import REPO_ROOT, TauriDesktopSession, git_init_workspace, make_temp_dir, write_evidence
from .suite_recovery_git import _custom_config, _make_executable

EXAMPLE_PACK = REPO_ROOT / "tests" / "fixtures" / "example-pack"

STATES = """[[state_machines.implementation.states]]
id = "implement"
label = "Implement the block"
agent_spec = ".prism/agents/implementer.md"

[[state_machines.implementation.states]]
id = "checks"
kind = "commands"
label = "Example checks"
required_commands = ["sh checks.sh"]
digest = { pack = "example", kind = "log" }

[[state_machines.implementation.states]]
id = "launch"
kind = "human_gate"
label = "Launch"
description = "Read the brief, then approve the launch or send the block back."
brief = ".prism/briefs/{ticket}.md"
digest = { pack = "example", kind = "brief" }

[[state_machines.implementation.evidence]]
name = "Waveform coverage"
path = ".prism/evidence/{ticket}/coverage.txt"
digest = { pack = "example", kind = "evidence" }

[packs]
active = ["example"]
"""


def _present(app: TauriDesktopSession, testid: str) -> bool:
    return bool(app.execute_sync("return !!document.querySelector(`[data-testid=\"${arguments[0]}\"]`);", [testid]))


def _text(app: TauriDesktopSession, testid: str) -> str:
    return str(
        app.execute_sync(
            "const el = document.querySelector(`[data-testid=\"${arguments[0]}\"]`); return el ? el.innerText : '';",
            [testid],
        )
        or ""
    )


def _wait_present(app: TauriDesktopSession, testid: str, timeout: float = 60.0) -> None:
    deadline = time.time() + timeout
    while time.time() < deadline:
        if _present(app, testid):
            return
        time.sleep(0.25)
    raise RuntimeError(f"{testid} never appeared; the panel says: {_text(app, 'needs-panel')[:600]!r}")


def _css_click(app: TauriDesktopSession, css: str, timeout: float = 20.0) -> None:
    deadline = time.time() + timeout
    while time.time() < deadline:
        ok = app.execute_sync(
            "const el = document.querySelector(arguments[0]);"
            " if (!el) return false; el.scrollIntoView({block: 'center'}); el.click(); return true;",
            [css],
        )
        if ok:
            return
        time.sleep(0.2)
    raise RuntimeError(f"nothing to click for {css!r}")


def _open_needs_panel(app: TauriDesktopSession) -> None:
    if _present(app, "needs-panel"):
        return
    # The status bar's "n need you" opens the panel whatever the run is doing (the header's own
    # button says Pause while the build runs).
    _css_click(app, '[data-testid="status-needs-you"]', timeout=40.0)
    _wait_present(app, "needs-panel", timeout=20.0)


def run_uat_p01() -> dict[str, Any]:
    ws = make_temp_dir("uat-p01-repo")
    aux = make_temp_dir("uat-p01-aux")
    packs_dir = make_temp_dir("uat-p01-packs")
    saved = os.environ.get("PRISM_PACKS_DIR")
    os.environ["PRISM_PACKS_DIR"] = str(packs_dir)
    try:
        shutil.copytree(EXAMPLE_PACK, packs_dir / "example")
        trust = packs_dir / "trust.json"
        harness = _make_executable(
            aux / "pack_harness.py",
            f"""#!/usr/bin/env python3
import json, os, subprocess, sys, time
from pathlib import Path
ticket = os.environ.get("PRISM_TICKET_ID", "UNKNOWN")
# The window has to approve the add-on first: wait until the approval is on disk.
deadline = time.time() + 120
trust = Path({str(trust)!r})
while time.time() < deadline and not (trust.is_file() and "example" in trust.read_text()):
    time.sleep(0.2)
Path(".prism/briefs").mkdir(parents=True, exist_ok=True)
Path(".prism/briefs", ticket + ".md").write_text("## Launch brief\\n\\n- The block passes its checks.\\n- Nothing else changed.\\n")
Path(".prism/evidence", ticket).mkdir(parents=True, exist_ok=True)
Path(".prism/evidence", ticket, "coverage.txt").write_text("coverage 96 percent of the goal\\n")
Path("block.txt").write_text("done\\n")
subprocess.run(["git", "add", "-A"], check=True)
subprocess.run(["git", "commit", "-m", "feat: block"], check=True)
print(json.dumps({{"signal": "advance", "summary": "implemented " + ticket}}))
""",
        )
        dag = {
            "project_id": "uat-p01",
            "project_name": "UAT P01 Add-on packs",
            "domain_profile": "cli_script",
            "architectural_layers": ["Core", "CLI"],
            "output_layers": ["CLI"],
            "tickets": [
                {
                    "id": "T01",
                    "title": "The block",
                    "description": "Implement the block",
                    "status": "queued",
                    "depends_on": [],
                    "layers_impacted": ["Core", "CLI"],
                    "implementation_state": "implement",
                    "owned_paths": ["block.txt", ".prism/briefs", ".prism/evidence"],
                    "model_assignment": {"model": "custom-model", "rationale": "p01", "user_override": False, "context_tokens": 0},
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
                "prism.config.toml": _custom_config(harness, STATES),
                ".prism/tickets-dag.json": json.dumps(dag, indent=2),
                "checks.sh": "echo 'all example checks ran'\nexit 0\n",
            },
        )

        with TauriDesktopSession(ws, width=1280, height=900) as app:
            app.click_button_in("exec-run-btn")

            # a) The run asks for approval of the new add-on; nothing of it runs before.
            alert = None
            deadline = time.time() + 60.0
            while time.time() < deadline:
                rs = app.invoke_tauri("get_run_state", {"workspaceRoot": str(ws)})
                alert = (rs.get("pack_alerts") or {}).get("example")
                if alert:
                    break
                time.sleep(0.3)
            assert alert and alert["kind"] == "pack_needs_approval", rs.get("pack_alerts")
            assert not trust.is_file(), "the add-on was approved before a person did"
            addons = app.invoke_tauri("list_addons", {"workspaceRoot": str(ws)})
            assert [a["id"] for a in addons] == ["example"] and addons[0]["trust"] == "new", addons
            _open_needs_panel(app)
            _wait_present(app, "pack-approve-example", timeout=30.0)
            card = _text(app, "run-status-needs-example")
            assert "needs your approval" in card, card
            app.screenshot_png(write_evidence("UAT-P01", "approval-card.png", b""))

            # b) Approve it in the real window; the card goes and the run goes on.
            app.click_testid("pack-approve-example")
            deadline = time.time() + 30.0
            while time.time() < deadline and _present(app, "pack-approve-example"):
                time.sleep(0.25)
            assert not _present(app, "pack-approve-example"), "the approval card stayed after Approve"
            assert trust.is_file() and "example" in trust.read_text(encoding="utf-8")
            addons = app.invoke_tauri("list_addons", {"workspaceRoot": str(ws)})
            assert addons[0]["trust"] == "approved" and addons[0]["on"] is True, addons

            # c) The ticket passes its checks through the digest and stops at the launch gate.
            gate = None
            deadline = time.time() + 120.0
            while time.time() < deadline:
                rs = app.invoke_tauri("get_run_state", {"workspaceRoot": str(ws)})
                gate = rs["tickets"]["T01"].get("awaiting_approval")
                if gate == "launch":
                    break
                time.sleep(0.4)
            assert gate == "launch", rs["tickets"]["T01"]
            board = (ws / ".prism" / "state" / "board.jsonl").read_text(encoding="utf-8")
            assert "example checks: 0 blocking finding(s)" in board, board[-1500:]

            # d) The gate's card shows the brief above its buttons; Details lists the evidence.
            brief = app.invoke_tauri("get_gate_brief", {"ticketId": "T01", "workspaceRoot": str(ws)})
            assert brief and "Launch brief" in brief["text"] and "Estimate: 12 minutes" in brief["summary"], brief
            _open_needs_panel(app)
            _wait_present(app, "gate-brief-T01", timeout=60.0)
            shown = _text(app, "gate-brief-T01")
            assert "Launch brief" in shown and "Estimate: 12 minutes" in shown, shown
            above = app.execute_sync(
                "const b = document.querySelector('[data-testid=\"gate-brief-T01\"]');"
                " const a = document.querySelector('[data-testid=\"needs-gate-approve-T01\"]');"
                " return !!b && !!a && b.getBoundingClientRect().top < a.getBoundingClientRect().top;"
            )
            assert above, "the brief is not above the gate buttons"
            app.screenshot_png(write_evidence("UAT-P01", "brief.png", b""))
            evidence = app.invoke_tauri("get_ticket_evidence", {"ticketId": "T01", "workspaceRoot": str(ws)})
            assert evidence and evidence[0]["status"] == "present", evidence
            assert evidence[0]["summary"] == "coverage 96 percent of the goal", evidence
            _css_click(app, '[data-testid="kanban-card-T01"]')
            _wait_present(app, "inspector-evidence-section", timeout=30.0)
            assert "coverage 96 percent" in _text(app, "inspector-evidence-section")

            # e) Approve the gate in the window: the run completes.
            _open_needs_panel(app)
            app.click_testid("needs-gate-approve-T01")
            done = None
            deadline = time.time() + 90.0
            while time.time() < deadline:
                rs = app.invoke_tauri("get_run_state", {"workspaceRoot": str(ws)})
                if rs["tickets"]["T01"]["status"] == "verified":
                    done = rs
                    break
                time.sleep(0.5)
            assert done is not None, rs["tickets"]["T01"]

        ev = write_evidence(
            "UAT-P01",
            "evidence.json",
            {"alert": alert, "brief": brief, "evidence": evidence, "gate": gate},
        )
        return {
            "status": "PASS",
            "evidence": str(ev),
            "summary": (
                "example pack as a sidecar: the run raised the approval card, Approve in the real window pinned it, "
                "the checks step used the pack's digest, the launch gate showed its brief above the buttons, "
                "and Details listed the required evidence with the digest's line"
            ),
        }
    finally:
        if saved is None:
            os.environ.pop("PRISM_PACKS_DIR", None)
        else:
            os.environ["PRISM_PACKS_DIR"] = saved
        for d in (ws, aux, packs_dir):
            shutil.rmtree(d, ignore_errors=True)


SCENARIOS = {
    "UAT-P01": run_uat_p01,
}
