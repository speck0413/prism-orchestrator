#!/usr/bin/env python3
"""Scoped work on a very large repository (UAT-S01), real `prism` binary, stub harness, no network.

The fixture is the 36,000-file kernel-shaped repository of `make_big_repo.py`. Nothing here calls a
model: the "harness" is a script that answers planning steps with canned JSON and does a ticket's
work the way a careless agent would (it also writes outside its scope on the first try).
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
from pathlib import Path
from typing import Any

import time

from .common import PRISM_BIN, REPO_ROOT, TauriDesktopSession, make_temp_dir, run_cmd, write_evidence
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
if (first or (LOG.parent / "always-stray").exists()) and target == "drivers/usb/serial":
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


def _css_click(app: TauriDesktopSession, css: str, timeout: float = 15.0) -> None:
    """Click the first element that matches `css`, once it is there."""
    deadline = time.time() + timeout
    while time.time() < deadline:
        ok = app.execute_sync(
            "const el = document.querySelector(arguments[0]);"
            " if (!el) return false; el.scrollIntoView({block: 'center'}); el.click(); return true;",
            [css],
        )
        if ok:
            return
        time.sleep(0.15)
    raise RuntimeError(f"nothing to click for {css!r} within {timeout}s")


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


def _wait_text(app: TauriDesktopSession, testid: str, needle: str, timeout: float = 90.0) -> str:
    deadline = time.time() + timeout
    seen = ""
    while time.time() < deadline:
        seen = _text(app, testid)
        if needle in seen:
            return seen
        time.sleep(0.3)
    raise RuntimeError(f"{testid} never said {needle!r} (last: {seen!r})")


def _tick(app: TauriDesktopSession, tier: str, path: str) -> None:
    """Open each folder on the way to `path`, then tick its box in the real picker."""
    parts = path.split("/")
    for i in range(1, len(parts)):
        parent = "/".join(parts[:i])
        child = "/".join(parts[: i + 1])
        if not _present(app, f"scope-row-node-{child}"):
            app.click_testid(f"scope-expand-{parent}")
        app.wait_for_testid(f"scope-row-node-{child}", timeout=20.0)
    app.click_testid(f"scope-{tier}-{path}")


def run_uat_s02() -> dict[str, Any]:
    """The scope picker in the real app on the 36,000-file repository: scope A made through the
    window, its checks tried, its tickets on the board, switched off with the waiting reason."""
    ws = make_temp_dir("uat-s02-repo")
    aux = make_temp_dir("uat-s02-aux")
    cache = make_temp_dir("uat-s02-cache")
    try:
        make = run_cmd(
            ["python3", str(REPO_ROOT / "scripts" / "uat" / "make_big_repo.py"), str(ws), "--files", str(TOTAL_FILES)],
            timeout=180,
        )
        assert make.returncode == 0, make.stderr
        log = aux / "stub.log"
        harness = _stub_harness(aux, log)
        template = aux / "template.toml"
        template.write_text(_custom_config(harness), encoding="utf-8")
        env = {"PRISM_PRICING_OFFLINE": "1", "PRISM_CACHE_DIR": str(cache)}

        def prism(args: list[str], timeout: int = 300) -> Any:
            return run_cmd([str(PRISM_BIN), *args], cwd=ws, env=env, timeout=timeout)

        # The project already exists with scope B (ext4), made the command-line way.
        _scope_new(ws, "fs-ext4", "ext4 file system", "fs/ext4", ["fs/jbd2", "include/linux"])
        imported = prism(
            ["import", str(ws), "--scope", "fs-ext4", "--config", str(template), "--want", "Mark ext4 done", "--skip-suggestions"],
            timeout=600,
        )
        assert imported.returncode == 0, f"import failed: {imported.stderr or imported.stdout}"

        with TauriDesktopSession(ws, width=1280, height=900) as app:
            # a) The board shows the scope the project already has.
            app.wait_for_testid("scope-strip", timeout=30.0)
            assert "ext4 file system" in _text(app, "scope-strip"), _text(app, "scope-strip")
            assert "Scope: All scopes" in _text(app, "scope-switcher")

            # b) Home > Scopes > New scope...: the tree reads one level at a time from Git's tree.
            _css_click(app, '[data-cmd="scope-menu"]')
            _css_click(app, '[data-cmd="scope-new"]')
            app.wait_for_testid("scope-picker", timeout=15.0)
            app.wait_for_testid("scope-row-node-drivers", timeout=20.0)
            sub = _text(app, "scope-subline")
            assert "36," in sub and "files" in sub, sub
            assert not _present(app, "scope-row-node-drivers/usb"), "the tree must not read below an unopened folder"

            _tick(app, "change", "drivers/usb/serial")
            _tick(app, "read", "include/linux/usb")
            app.set_input_value("scope-name", "USB serial")
            app.click_testid("scope-advanced-toggle")
            app.set_input_value("scope-build", "scripts")
            meter = _text(app, "scope-meter-text")
            assert "of" in meter and "files in each ticket" in meter, meter

            # c) "Check this scope": the first check cannot pass (the change is not made yet).
            app.set_input_value("scope-checks", "python3 scripts/check.py drivers/usb/serial")
            app.click_testid("scope-try")
            app.wait_for_testid("scope-try-advice", timeout=120.0)
            failed = _text(app, "scope-try-result")
            assert "did not pass" in failed and "DONE is missing" in failed, failed
            assert (ws / ".prism/scopes/usb-serial.toml").is_file(), "the check saves the scope first"

            # ... and a check that proves the scope's folder holds only the scope passes.
            probe = (
                'python3 -c "import os,sys; sys.exit(0 if os.path.isfile(\'include/linux/usb/serial.h\')'
                " and not os.path.exists('fs/ext4') else 1)\""
            )
            app.set_input_value("scope-checks", probe)
            app.click_testid("scope-try")
            ok = _wait_text(app, "scope-try-result", "Tried it", timeout=120.0)
            assert "the checks pass in a folder that holds only this scope" in ok, ok

            # d) Use this scope: the file is on disk, the switcher and the strip know it.
            app.click_testid("scope-save")
            deadline = time.time() + 15.0
            while time.time() < deadline and _present(app, "scope-picker"):
                time.sleep(0.2)
            assert not _present(app, "scope-picker"), "the picker stayed open after Use this scope"
            toml = (ws / ".prism/scopes/usb-serial.toml").read_text(encoding="utf-8")
            assert 'change = ["drivers/usb/serial"]' in toml and "include/linux/usb" in toml and '"scripts"' in toml, toml
            shown = prism(["scope", "show", "usb-serial"])
            assert shown.returncode == 0 and "drivers/usb/serial" in shown.stdout, shown.stderr
            _wait_text(app, "scope-strip", "USB serial", timeout=20.0)

            # e) Its tickets (planned the command-line way, in the new scope) reach the board.
            extended = prism(["plan", "extend", "Mark USB serial done", "--scope", "usb-serial"], timeout=600)
            assert extended.returncode == 0, f"plan extend failed: {extended.stderr or extended.stdout}"
            dag = json.loads((ws / ".prism" / "tickets-dag.json").read_text(encoding="utf-8"))
            mine = [t["id"] for t in dag["tickets"] if t.get("scope") == "usb-serial"]
            theirs = [t["id"] for t in dag["tickets"] if t.get("scope") == "fs-ext4"]
            assert mine and theirs, dag["tickets"]
            app.wait_for_testid(f"kanban-card-{mine[0]}", timeout=30.0)
            _css_click(app, '[data-testid="scope-chip-usb-serial"]')
            cards = app.execute_sync(
                "return Array.from(document.querySelectorAll('[data-testid^=\"kanban-card-\"][data-ticket]')).map((e) => e.dataset.ticket).sort();"
            )
            assert cards == sorted(mine), f"the board shows {cards}, expected {sorted(mine)}"
            assert "Scope: USB serial" in _text(app, "scope-switcher")

            # f) Switch it off through the window: the file says so, and its queued tickets say why.
            _css_click(app, '[data-testid="scope-switcher"]')
            app.wait_for_testid("scope-menu", timeout=10.0)
            app.click_testid("scope-toggle-usb-serial")
            deadline = time.time() + 15.0
            while time.time() < deadline and "enabled = false" not in (ws / ".prism/scopes/usb-serial.toml").read_text(encoding="utf-8"):
                time.sleep(0.2)
            assert "enabled = false" in (ws / ".prism/scopes/usb-serial.toml").read_text(encoding="utf-8")
            app.execute_sync("document.dispatchEvent(new KeyboardEvent('keydown', {key: 'Escape', bubbles: true}));")
            reason = _wait_text(app, f"card-scope-wait-{mine[0]}", "Waiting: its scope is switched off", timeout=30.0)
            listing = prism(["scope", "list"])
            assert "off" in listing.stdout and "usb-serial" in listing.stdout, listing.stdout
            status = prism(["status"])
            assert status.returncode == 0, status.stderr

            # g) Back on, and the waiting reason goes.
            _css_click(app, '[data-testid="scope-switcher"]')
            app.wait_for_testid("scope-menu", timeout=10.0)
            app.click_testid("scope-toggle-usb-serial")
            deadline = time.time() + 20.0
            while time.time() < deadline and _present(app, f"card-scope-wait-{mine[0]}"):
                time.sleep(0.3)
            assert not _present(app, f"card-scope-wait-{mine[0]}"), "the waiting reason stayed after switching on"
            assert "enabled = false" not in (ws / ".prism/scopes/usb-serial.toml").read_text(encoding="utf-8")

            # h) An agent that keeps writing outside the scope: after the second put-back the app
            #    shows one "scope too narrow" card; Widen the scope writes the scope file.
            (aux / "always-stray").write_text("x", encoding="utf-8")
            (aux / f"seen-{mine[0]}").unlink(missing_ok=True)
            # The run waits for a person while a request is open, so it runs beside the window.
            run_env = {**os.environ, **env}
            narrow_run = subprocess.Popen(
                [str(PRISM_BIN), "run"], cwd=str(ws), env=run_env, text=True,
                stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            )
            key = f"scope:{mine[0]}"
            rs: dict[str, Any] = {}
            deadline = time.time() + 300.0
            while time.time() < deadline and key not in rs.get("human_requests", {}):
                time.sleep(1.0)
                try:
                    rs = json.loads((ws / ".prism/state/run-state.json").read_text(encoding="utf-8"))
                except (OSError, ValueError):
                    rs = {}
            assert key in rs.get("human_requests", {}), rs.get("human_requests")
            asked = rs["human_requests"][key]
            assert asked["kind"] == "scope" and asked["tier"] == "change", asked
            assert "fs/jbd2/stray.c" in asked["paths"], asked
            guard = [e for e in rs.get("events", []) if e.get("event_type") == "scope_guard" and e.get("ticket_id") == mine[0]]
            assert len(guard) == 2, guard
            _css_click(app, '[data-testid="ribbon-bell"]')
            app.wait_for_testid(f"run-status-needs-{mine[0]}", timeout=60.0)
            said = _wait_text(app, f"run-status-needs-{mine[0]}", "Scope too narrow", timeout=30.0)
            assert "fs/jbd2/stray.c" in said and "Widen the scope" in said and "Keep it narrow" in said, said
            before = (ws / ".prism/scopes/usb-serial.toml").read_text(encoding="utf-8")
            app.click_testid(f"scope-widen-{mine[0]}")
            deadline = time.time() + 60.0
            widened = before
            while time.time() < deadline and widened == before:
                time.sleep(0.3)
                widened = (ws / ".prism/scopes/usb-serial.toml").read_text(encoding="utf-8")
            assert "fs/jbd2" in widened and "fs/jbd2" not in before, widened
            deadline = time.time() + 30.0
            while time.time() < deadline and _present(app, f"run-status-needs-{mine[0]}"):
                time.sleep(0.3)
            assert not _present(app, f"run-status-needs-{mine[0]}"), "the card stayed after the answer"
            rs = json.loads((ws / ".prism/state/run-state.json").read_text(encoding="utf-8"))
            assert key not in rs.get("human_requests", {}), rs.get("human_requests")
            try:
                tail, _ = narrow_run.communicate(timeout=600)
            except subprocess.TimeoutExpired:
                narrow_run.kill()
                tail, _ = narrow_run.communicate()
                raise AssertionError("the run did not finish after the scope was widened: " + (tail or "")[-1500:])
            assert narrow_run.returncode == 0, (narrow_run.returncode, (tail or "")[-1500:])
            assert (ws / "include/linux/usb/serial.h").read_text(encoding="utf-8") == "/* edited by the agent */\n", "the widened change merged"

        evidence = write_evidence(
            "UAT-S02",
            "evidence.json",
            {
                "scope_file": toml,
                "meter": meter,
                "first_check": failed,
                "second_check": ok,
                "tickets": {"usb-serial": mine, "fs-ext4": theirs},
                "waiting_reason": reason,
                "scope_too_narrow_card": said,
                "scope_file_after_widening": widened,
            },
        )
        return {
            "status": "PASS",
            "evidence": str(evidence),
            "summary": (
                f"scope A made in the real picker on a {TOTAL_FILES}-file repository: tree read one level at a time, "
                "its checks tried (a failing one with its output, then a passing one), the file written, "
                f"ticket {mine[0]} on the board, switched off with the waiting reason and on again, "
                "then a scope-too-narrow card after two put-backs and Widen the scope writing the scope file"
            ),
        }
    finally:
        for d in (ws, aux, cache):
            shutil.rmtree(d, ignore_errors=True)


SCENARIOS = {
    "UAT-S01": run_uat_s01,
    "UAT-S02": run_uat_s02,
}
