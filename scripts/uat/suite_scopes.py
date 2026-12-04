#!/usr/bin/env python3
"""Scoped work on a very large repository (UAT-S01), real `prism` binary, stub harness, no network.

The fixture is the 36,000-file kernel-shaped repository of `make_big_repo.py`. Nothing here calls a
model: the "harness" is a script that answers planning steps with canned JSON and does a ticket's
work the way a careless agent would (it also writes outside its scope on the first try).
"""

from __future__ import annotations

import json
import shutil
from pathlib import Path
from typing import Any

from .common import PRISM_BIN, REPO_ROOT, make_temp_dir, run_cmd, write_evidence
from .suite_recovery_git import _custom_config, _make_executable

TOTAL_FILES = 36000
CHECK = "python3 scripts/check.py {dir}"


def _stub_harness(aux: Path, log: Path) -> Path:
    return _make_executable(
        aux / "scope_harness.py",
        f"""#!/usr/bin/env python3
import json, os, sys
from pathlib import Path
LOG = Path({str(log)!r})
prompt = sys.argv[-1]
step = os.environ.get("PRISM_PLAN_STEP", "")
ticket = os.environ.get("PRISM_TICKET_ID", "")
milestone = os.environ.get("PRISM_MILESTONE_ID", "")
# The folder tells the scope: only scope B's sparse folder holds fs/ext4.
target = "fs/ext4" if os.path.isdir("fs/ext4") else "drivers/usb/serial"

def say(line):
    with LOG.open("a") as f:
        f.write(line + "\\n")

def emit(obj):
    print("```json")
    print(json.dumps(obj))
    print("```")
    print('{{"signal": "advance", "summary": "planned"}}')

def slice_for(directory, epic):
    return {{"epic_id": epic, "slices": [{{
        "key": "mark", "kind": "vertical", "title": "Mark " + directory + " done",
        "description": "Add the DONE marker to " + directory + " so its check passes.",
        "acceptance_criteria": ["python3 scripts/check.py " + directory + " exits 0"],
        "owned_paths": [directory], "layers_impacted": ["Core", "CLI"], "depends_on": []}}]}}

if step:
    scoped = "PRISM may change:" in prompt
    say("plan step=%s scope_card=%s" % (step, scoped))
    directory = "fs/ext4" if "PRISM may change: fs/ext4" in prompt else "drivers/usb/serial"
    if step.startswith("outline"):
        if "adding to an existing project" in prompt:
            emit({{"milestone_label": "Mark " + directory,
                  "verification_checks": [{{"text": "The check passes in " + directory, "why": "it proves the marker"}}],
                  "edge_case_questions": [],
                  "epics": [{{"id": "N1", "title": "Marker", "scope": "Add the marker to " + directory + ".", "depends_on": []}}]}})
        else:
            emit({{
                "spec_markdown": "# Kernel part\\n\\n## Current state\\nA kernel-shaped tree.\\n\\n## Requested changes\\nMark " + directory + " done.\\n",
                "stack": "C (existing)", "stack_justification": "The existing project's stack.",
                "project_id": "kernel", "project_summary": "A kernel-shaped tree.",
                "domain_profile": "cli_script",
                "architectural_layers": ["Core", "CLI"], "output_layers": ["CLI"],
                "gate_commands": [], "setup_commands": [],
                "conventions": {{"source_roots": ["drivers"], "test_location": "scripts/", "shared_files": []}},
                "launch_config": {{
                    "stable": {{"command": "python3", "args": ["scripts/check.py", directory], "cwd": ".", "env": {{}}, "description": "check"}},
                    "experimental": {{"command": "python3", "args": ["scripts/check.py", directory], "cwd": ".", "env": {{}}, "description": "check"}}}},
                "milestones": [{{"id": "m1", "version": "v0.1.0", "label": "Marker"}}],
                "epics": [{{"id": "E1", "title": "Marker", "scope": "Add the marker.", "milestone_id": "m1", "depends_on": []}}],
                "verification_checks": [{{"text": "The check passes in " + directory, "why": "it proves the marker"}}],
                "edge_case_questions": []}})
    elif step.startswith("epic:"):
        emit(slice_for(directory, step.split(":", 1)[1].split()[0]))
    elif step.startswith("spec"):
        emit({{"spec_addendum": "The part is marked done."}})
    else:
        emit({{"note": "no estimate"}})
    sys.exit(0)

if not ticket:
    # A milestone verification: nothing to do.
    say("milestone=%s" % milestone)
    print('{{"signal": "advance", "summary": "milestone verified"}}')
    sys.exit(0)

files = sum(len(fs) for root, ds, fs in os.walk(".") if ".git" not in root.split(os.sep))
seen = LOG.parent / ("seen-" + ticket)
first = not seen.exists()
seen.write_text("x")
told = "OUTSIDE YOUR SCOPE" in prompt
say("ticket=%s first=%s files=%d fs_ext4_on_disk=%s told=%s" % (ticket, first, files, os.path.exists("fs/ext4"), told))
Path(target).mkdir(parents=True, exist_ok=True)
Path(target, "DONE").write_text("ok\\n")
if first and target == "drivers/usb/serial":
    # A careless agent: a new file in a part of the tree outside the scope, and an edit of a
    # read-only header.
    Path("fs/jbd2").mkdir(parents=True, exist_ok=True)
    Path("fs/jbd2/stray.c").write_text("int stray;\\n")
    Path("include/linux/usb/serial.h").write_text("/* edited by the agent */\\n")
print(json.dumps({{"signal": "advance", "summary": "added the DONE marker to " + target}}))
""",
    )


def _prism(args: list[str], cwd: Path, timeout: int = 300) -> Any:
    return run_cmd([str(PRISM_BIN), *args], cwd=cwd, timeout=timeout)


def _scope_new(ws: Path, ident: str, name: str, change: str, read: list[str]) -> None:
    check = CHECK.format(dir=change)
    res = _prism(
        [
            "scope", "new", ident, "--name", name,
            "--change", change,
            "--read", *read,
            "--build", "scripts",
            "--check", check,
            "--milestone-check", check,
            "--sparse",
        ],
        ws,
    )
    assert res.returncode == 0, f"scope new {ident}: {res.stderr or res.stdout}"


def _done_tickets(ws: Path, scope: str) -> list[str]:
    dag = json.loads((ws / ".prism" / "tickets-dag.json").read_text(encoding="utf-8"))
    run_state = json.loads((ws / ".prism" / "state" / "run-state.json").read_text(encoding="utf-8"))
    out = []
    for t in dag["tickets"]:
        if t.get("scope") != scope:
            continue
        status = run_state["tickets"].get(t["id"], {}).get("status") or t["status"]
        assert status == "verified", f"{t['id']} of {scope} is {status}"
        out.append(t["id"])
    return out


def run_uat_s01() -> dict[str, Any]:
    """Two scopes, one after the other, on the 36,000-file repository."""
    ws = make_temp_dir("uat-s01-repo")
    aux = make_temp_dir("uat-s01-aux")
    cache = make_temp_dir("uat-s01-cache")
    try:
        make = run_cmd(
            ["python3", str(REPO_ROOT / "scripts" / "uat" / "make_big_repo.py"), str(ws), "--files", str(TOTAL_FILES)],
            timeout=180,
        )
        assert make.returncode == 0, make.stderr
        header_before = (ws / "include/linux/usb/serial.h").read_text(encoding="utf-8")
        log = aux / "stub.log"
        harness = _stub_harness(aux, log)
        template = aux / "template.toml"
        # Release acceptance stays ON: the scope's own checks have to stand in for its walkthrough.
        template.write_text(
            _custom_config(harness).replace("[acceptance]\nenabled = false", "[acceptance]\nenabled = true"),
            encoding="utf-8",
        )
        env = {"PRISM_PRICING_OFFLINE": "1", "PRISM_CACHE_DIR": str(cache)}

        def prism(args: list[str], timeout: int = 300) -> Any:
            return run_cmd([str(PRISM_BIN), *args], cwd=ws, env=env, timeout=timeout)

        # --- Scope A: a scope is required above 30,000 files -------------------------------------
        _scope_new(ws, "usb-serial", "USB serial drivers", "drivers/usb/serial", ["include/linux/usb", "drivers/usb/core"])
        shown = prism(["scope", "show", "usb-serial"])
        assert shown.returncode == 0 and "drivers/usb/serial" in shown.stdout, shown.stderr
        refused = prism(["import", str(ws), "--config", str(template), "--want", "Mark the USB serial drivers done", "--dry-run"])
        assert refused.returncode != 0, "an import without a scope must stop above 30,000 files"
        text = refused.stdout + refused.stderr
        assert "tracked files" in text and "prism scope new" in text and "--scope <id>" in text, text

        # --- Scope A: import, plan, run ------------------------------------------------------------
        imported = prism(
            [
                "import", str(ws), "--scope", "usb-serial", "--config", str(template),
                "--want", "Mark the USB serial drivers done", "--skip-suggestions",
            ],
            timeout=600,
        )
        assert imported.returncode == 0, f"import failed: {imported.stderr or imported.stdout}"
        dossier = (ws / ".prism/import/dossier-usb-serial.md").read_text(encoding="utf-8")
        assert "only the first 30000 files were read" not in dossier, "the scoped dossier is not truncated"
        assert "## Scope: USB serial drivers" in dossier and "drivers/ (" in dossier, dossier[:1500]
        plan_lines = log.read_text(encoding="utf-8").splitlines()
        assert any(l.startswith("plan step=outline") and l.endswith("scope_card=True") for l in plan_lines), plan_lines

        run_a = prism(["run"], timeout=900)
        assert run_a.returncode == 0, f"scope A run failed: {run_a.stderr or run_a.stdout}"
        done_a = _done_tickets(ws, "usb-serial")
        assert done_a, "scope A has a ticket"

        # --- Scope B: created later, planned with `plan extend --scope` ---------------------------
        _scope_new(ws, "fs-ext4", "ext4 file system", "fs/ext4", ["fs/jbd2", "include/linux"])
        extended = prism(["plan", "extend", "Mark ext4 done", "--scope", "fs-ext4"], timeout=600)
        assert extended.returncode == 0, f"plan extend failed: {extended.stderr or extended.stdout}"
        run_b = prism(["run"], timeout=900)
        assert run_b.returncode == 0, f"scope B run failed: {run_b.stderr or run_b.stdout}"
        done_b = _done_tickets(ws, "fs-ext4")
        assert done_b, "scope B has a ticket"

        # --- Assertions over what the stub saw and what PRISM recorded -----------------------------
        lines = log.read_text(encoding="utf-8").splitlines()
        tickets = [l for l in lines if l.startswith("ticket=")]
        assert any(l.endswith("scope_card=True") and "step=epic" in l for l in lines), lines
        limit = int(TOTAL_FILES * 0.05)
        for l in tickets:
            files = int(l.split("files=")[1].split()[0])
            assert files < limit, f"a ticket folder held {files} files (limit {limit}): {l}"
        # Scope A: the first try wrote outside the scope; the next implement call was told so (the
        # same stub also answers the later states of the ticket, hence "at least").
        a_lines = [l for l in tickets if f"ticket={done_a[0]} " in l]
        assert len(a_lines) >= 2, a_lines
        assert "first=True" in a_lines[0] and "told=False" in a_lines[0], a_lines
        assert "told=True" in a_lines[1], a_lines
        assert all("fs_ext4_on_disk=False" in l for l in a_lines), "the other scope's files were not on disk"
        b_lines = [l for l in tickets if f"ticket={done_b[0]} " in l and done_b[0] != done_a[0]]
        assert b_lines and all("told=False" in l for l in b_lines), (done_a, done_b, tickets)

        # The write outside the scope never reached the integration branch.
        assert not (ws / "fs/jbd2/stray.c").exists(), "the stray file was merged"
        assert (ws / "include/linux/usb/serial.h").read_text(encoding="utf-8") == header_before, "a read-only file changed"
        assert (ws / "drivers/usb/serial/DONE").is_file() and (ws / "fs/ext4/DONE").is_file()
        assert (ws / "fs/ext4/Kconfig").is_file(), "the main folder is still a full checkout"

        rs = json.loads((ws / ".prism/state/run-state.json").read_text(encoding="utf-8"))
        events = rs.get("events", [])
        guard = [e for e in events if e.get("event_type") == "scope_guard"]
        assert len(guard) == 1 and "fs/jbd2/stray.c" in guard[0]["message"] and "include/linux/usb/serial.h" in guard[0]["message"], guard

        # The scopes' own checks ran at the milestones, and no walkthrough was dispatched.
        check_a = CHECK.format(dir="drivers/usb/serial")
        check_b = CHECK.format(dir="fs/ext4")
        passed = [
            e["command"]
            for e in events
            if e.get("event_type") == "command_exit"
            and "milestone required_command" in e.get("message", "")
            and "passed" in e.get("message", "")
        ]
        assert check_a in passed and check_b in passed, passed
        acceptance = rs.get("acceptance") or {}
        assert acceptance.get("outcome") == "scope_checks", acceptance
        stood_in = [e["message"] for e in events if e.get("event_type") == "acceptance"]
        assert stood_in and "no application was run" in stood_in[-1] and "check.py" in stood_in[-1], stood_in
        milestone_lines = [l for l in lines if l.startswith("milestone=")]
        assert milestone_lines and all(l != "milestone=" for l in milestone_lines), (
            "an agent was dispatched with no ticket and no milestone (a walkthrough?): " + str(milestone_lines)
        )

        evidence = write_evidence(
            "UAT-S01",
            "evidence.json",
            {
                "tickets": {"usb-serial": done_a, "fs-ext4": done_b},
                "ticket_folders": tickets,
                "guard_event": guard[0]["message"],
                "acceptance": acceptance,
                "acceptance_event": stood_in[-1],
                "milestone_checks_passed": sorted(set(passed)),
            },
        )
        return {
            "status": "PASS",
            "evidence": str(evidence),
            "summary": (
                f"two scopes on a {TOTAL_FILES}-file repository: tickets {done_a + done_b} Done, "
                "ticket folders under 5% of the files, the out-of-scope write reverted and reported, "
                "the scopes' checks stood in for the walkthrough"
            ),
        }
    finally:
        for d in (ws, aux, cache):
            shutil.rmtree(d, ignore_errors=True)


SCENARIOS = {
    "UAT-S01": run_uat_s01,
}
