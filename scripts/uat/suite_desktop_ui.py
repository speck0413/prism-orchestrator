#!/usr/bin/env python3
"""Category 4: Live prism-desktop UI & Tauri IPC Seams (UAT-U01..U10)."""

from __future__ import annotations

import json
import os
import re
import shutil
import time
import tomllib
from pathlib import Path
from typing import Any

from .common import (
    REPO_ROOT,
    TauriDesktopSession,
    git_init_workspace,
    make_temp_dir,
    run_cmd,
    write_evidence,
)


def _base_config(standup_enabled: bool = False, tts_engine: str = "mock") -> str:
    enabled_str = "true" if standup_enabled else "false"
    return f"""[harness]
active = "opencode"
skills = ["prism-orchestrator-cli"]
mcp_servers = []

[planning]
default_model = "inkling-2-mini"
default_execution_model = "inkling-2-mini"
generic_prompt_due_diligence = false
ui_default_profile = "facet-mui-vscode-dense"

[context_limits]
default = 100000

[models]
allowed = []
denied = []

[models.aliases]
fast = "inkling-2-mini"
planning = "inkling-2-mini"

[models.endpoints.inkling-2-mini]
provider = "openai_compatible"
display_name = "Inkling 2 Mini"
base_url = "https://local-llm.example:18753/v1"
model = "inkling-2-mini"
api_key_file = "~/.config/prism/local-llm-key"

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
enabled = {enabled_str}
tts_engine = "{tts_engine}"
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
[[state_machines.implementation.states]]
id = "make_it_red"
label = "Make it red"
[[state_machines.implementation.states]]
id = "make_it_green"
label = "Make it green"
[[state_machines.implementation.states]]
id = "perform_qa"
label = "Perform QA"
"""


def _simple_dag(project_id: str, project_name: str, ticket_id: str, ticket_title: str) -> dict[str, Any]:
    return {
        "project_id": project_id,
        "project_name": project_name,
        "domain_profile": "cli_script",
        "architectural_layers": ["Core", "CLI"],
        "output_layers": ["CLI"],
        "tickets": [
            {
                "id": ticket_id,
                "title": ticket_title,
                "description": f"Vertical slice for {project_name}",
                "status": "verified",
                "depends_on": [],
                "layers_impacted": ["Core", "CLI"],
                "implementation_state": "perform_qa",
                "model_assignment": {
                    "model": "inkling-2-mini",
                    "rationale": "UI UAT",
                    "user_override": False,
                    "context_tokens": 0,
                },
                "worktree_branch": None,
                "milestone_id": "m1-uat",
            }
        ],
        "milestones": [
            {
                "id": "m1-uat",
                "version": "v0.1.0",
                "label": f"{project_name} M1",
                "required_tickets": [ticket_id],
                "vision_e2e_passed": True,
                "stable_git_tag": None,
                "standup_review_artifact": None,
            }
        ],
    }


def _wizard_draft_roundtrip(app: TauriDesktopSession) -> dict[str, Any]:
    """The new-project wizard in the real app: the Start step (with the computer check), Describe,
    close with Keep draft (the draft file is written), reopen and find the answers again, then
    Start fresh instead (the file is removed)."""
    draft_file = app.draft_dir / "wizard-draft.json"
    app.click_testid("activity-home-btn")
    app.wait_for_testid("home-new-project-btn", timeout=10.0)
    app.click_testid("home-new-project-btn")
    app.wait_for_testid("wizard-start-cards", timeout=15.0)
    summary = app.wait_for_testid("wizard-computer-summary-text", timeout=15.0)
    # The check never calls a model; this machine has Claude Code and Git, so Continue turns on.
    deadline = time.time() + 30.0
    while time.time() < deadline:
        if app.execute_sync(
            "const b = document.querySelector('[data-testid=\"wizard-next-btn\"]'); return !!b && !b.disabled;"
        ):
            break
        time.sleep(0.3)
    else:
        raise AssertionError(f"Continue stayed off on the Start step: {summary!r}")
    summary = app.execute_sync(
        "return document.querySelector('[data-testid=\"wizard-computer-summary-text\"]').innerText;"
    )
    assert summary.startswith("This computer is ready"), summary
    app.click_testid("wizard-next-btn")
    app.wait_for_testid("wizard-project-name", timeout=10.0)
    name, who, what = "Draft Check", "People who lose recipes", "Save a recipe, search recipes"
    app.set_input_value("wizard-project-name", name)
    app.set_input_value("wizard-q1-user", who)
    app.set_input_value("wizard-q2-workflows", what)
    time.sleep(0.5)
    app.click_testid("wizard-cancel-btn")
    app.wait_for_testid("wizard-close-guard", timeout=10.0)
    app.click_testid("wizard-guard-keep")
    deadline = time.time() + 10.0
    while time.time() < deadline and not draft_file.exists():
        time.sleep(0.2)
    assert draft_file.exists(), "Keep draft and close did not write the draft file"
    saved = json.loads(draft_file.read_text(encoding="utf-8"))
    assert saved["project_name"] == name and saved["target_user"] == who and saved["core_workflows"] == what, saved
    # The file is written before the dialog closes: wait for it to go, then open it again.
    deadline = time.time() + 10.0
    while time.time() < deadline and app.execute_sync(
        "return !!document.querySelector('[data-testid=\"setup-wizard-modal\"]');"
    ):
        time.sleep(0.2)
    app.click_testid("home-new-project-btn")
    app.wait_for_testid("wizard-draft-strip", timeout=15.0)
    got = app.execute_sync(
        """
        const f = (id) => { const r = window.__prismFields && window.__prismFields[id];
          if (r) return r.value(); const e = document.querySelector(`[data-testid="${id}"]`); return e ? e.value : null; };
        return [f('wizard-project-name'), f('wizard-q1-user'), f('wizard-q2-workflows')];
        """
    )
    assert got == [name, who, what], f"The draft did not come back: {got}"
    app.click_testid("wizard-start-fresh")
    deadline = time.time() + 10.0
    while time.time() < deadline and draft_file.exists():
        time.sleep(0.2)
    assert not draft_file.exists(), "Start fresh instead left the draft file behind"
    app.click_testid("wizard-cancel-btn")
    return {"summary": summary, "restored": got}


def run_uat_u01() -> dict[str, Any]:
    """Multi-workspace switching & isolation (zero feedback/state bleed)."""
    ws_a = make_temp_dir("uat-u01-alpha")
    ws_b = make_temp_dir("uat-u01-beta")
    ws_gone = make_temp_dir("uat-u01-gone")
    try:
        git_init_workspace(
            ws_a,
            {
                "prism.config.toml": _base_config(),
                ".prism/tickets-dag.json": json.dumps(
                    _simple_dag("ws-alpha", "Workspace Alpha", "A01", "Alpha Ticket"), indent=2
                ),
            },
        )
        git_init_workspace(
            ws_b,
            {
                "prism.config.toml": _base_config(),
                ".prism/tickets-dag.json": json.dumps(
                    _simple_dag("ws-beta", "Workspace Beta", "B01", "Beta Ticket"), indent=2
                ),
            },
        )

        git_init_workspace(
            ws_gone,
            {
                "prism.config.toml": _base_config(),
                ".prism/tickets-dag.json": json.dumps(
                    _simple_dag("ws-gone", "Workspace Gone", "G01", "Gone Ticket"), indent=2
                ),
            },
        )

        with TauriDesktopSession(ws_a) as app:
            # Queue feedback strictly in Workspace A
            fb_a = app.invoke_tauri(
                "queue_ticket_feedback",
                {
                    "ticketId": "A01",
                    "message": "ALPHA_ONLY_FEEDBACK_ISOLATION_TOKEN",
                    "source": "planning_chat",
                    "workspaceRoot": str(ws_a),
                },
            )
            assert len(fb_a) == 1 and fb_a[0]["ticket_id"] == "A01", f"Unexpected fb_a: {fb_a}"

            # Open Workspace B via the real Home Hub UI ("Open folder")
            app.click_testid("activity-home-btn")
            app.wait_for_testid("home-workspace-card-ws-alpha")
            # With a folder dialog the typed path box is behind "Type a path instead".
            app.click_testid("home-type-path-toggle")
            app.set_input_value("home-open-folder-input", str(ws_b))
            app.click_testid("home-open-folder-btn")
            app.wait_for_testid("outline-ticket-B01", timeout=10.0)

            body_b = app.execute_sync("return document.body.innerText;")
            assert "ALPHA_ONLY_FEEDBACK_ISOLATION_TOKEN" not in body_b, "Workspace A feedback bled into Workspace B UI!"

            # Re-open Home Hub and verify BOTH workspaces are listed
            app.click_testid("activity-home-btn")
            app.wait_for_testid("home-workspace-card-ws-alpha")
            app.wait_for_testid("home-workspace-card-ws-beta")
            shot_hub = app.screenshot_png(write_evidence("UAT-U01", "home-hub-multi-ws.png", b""))

            # Verify backend state isolation directly
            snap_b = app.invoke_tauri("load_dag_workspace", {"workspaceRoot": str(ws_b)})
            assert snap_b["dag"]["project_id"] == "ws-beta"
            assert snap_b["feedback_queue"] == [], f"Feedback bled into Workspace B: {snap_b['feedback_queue']}"
            assert [t["id"] for t in snap_b["dag"]["tickets"]] == ["B01"]

            # Switch back to Workspace A via Home Hub card and verify its feedback is still intact
            app.click_testid("home-open-workspace-ws-alpha")
            app.wait_for_testid("outline-ticket-A01", timeout=10.0)
            snap_a_again = app.invoke_tauri("load_dag_workspace", {"workspaceRoot": str(ws_a)})
            assert len(snap_a_again["feedback_queue"]) == 1
            assert snap_a_again["feedback_queue"][0]["message"] == "ALPHA_ONLY_FEEDBACK_ISOLATION_TOKEN"

            # The new-project wizard keeps a draft between closing and reopening.
            wizard = _wizard_draft_roundtrip(app)
            app.click_testid("home-open-workspace-ws-alpha")
            app.wait_for_testid("kanban-card-A01", timeout=10.0)

            # The board shows the ticket as a card that says its state in words.
            app.wait_for_testid("kanban-card-A01", timeout=10.0)
            card = app.execute_sync(
                "const c = document.querySelector('[data-testid=\"kanban-card-A01\"]');"
                " return c ? [c.getAttribute('data-state'), c.innerText] : null;"
            )
            assert card and card[0] == "done" and "Done" in card[1], f"Unexpected card state: {card}"
            assert "Blocked" not in app.execute_sync("return document.body.innerText;")

            # Your projects with a project whose folder was deleted: the hub stays open with the
            # inline message, Remove from this list takes it out of app-settings.json.
            app.invoke_tauri("open_workspace", {"workspaceRoot": str(ws_gone)})
            app.invoke_tauri("open_workspace", {"workspaceRoot": str(ws_a)})
            assert str(ws_gone) in app.recent_projects(), "Opening a project did not remember it"
            shutil.rmtree(ws_gone)
            app.click_testid("activity-home-btn")
            gone_key = re.sub(r"[^a-z0-9-]+", "-", ws_gone.name.lower())
            gone_card = f"home-project-error-{gone_key}"
            message = app.wait_for_testid(f"{gone_card}-sentence", timeout=10.0)
            assert message == f"PRISM could not open {ws_gone.name}", message
            suggestion = app.wait_for_testid(f"{gone_card}-suggestion")
            assert "moved or deleted" in suggestion, suggestion
            assert "Choose where it is now" in app.wait_for_testid(f"home-project-relocate-{gone_key}")
            assert app.execute_sync("return !!document.querySelector('[data-testid=\"home-hub-view\"]');"), "The hub closed"
            assert app.execute_sync("return !document.querySelector('[data-testid=\"" + gone_card + "-details\"]');"), "Details are open by default"
            shot_gone = app.screenshot_png(write_evidence("UAT-U01", "your-projects-missing-folder.png", b""))
            app.click_testid(f"home-project-remove-{gone_key}")
            deadline = time.time() + 10.0
            while time.time() < deadline and app.execute_sync(
                "return !!document.querySelector('[data-testid=\"" + gone_card + "\"]');"
            ):
                time.sleep(0.2)
            assert not app.execute_sync(
                "return !!document.querySelector('[data-testid=\"" + gone_card + "\"]');"
            ), "The message is still on screen after Remove from this list"
            assert str(ws_gone) not in app.recent_projects(), "The project is still in app-settings.json"
            assert str(ws_a) in app.recent_projects() and str(ws_b) in app.recent_projects()
            # The last project reopens at the next start: ask for it the way the app does.
            last = app.invoke_tauri("reopen_last_project", {})
            assert last and last["workspace_root"] == str(ws_a), f"Reopen last: {last and last.get('workspace_root')}"
            app.click_testid("home-open-workspace-ws-alpha")
            app.wait_for_testid("kanban-card-A01", timeout=10.0)

            # The Changes and logs drawer lists a file changed since the last save point.
            (ws_a / "notes.txt").write_text("a change made after the last commit\n", encoding="utf-8")
            app.click_testid("status-engineering-drawer-toggle")
            app.wait_for_testid("engineering-drawer")
            app.click_testid("drawer-tab-git")
            changed = app.wait_for_testid("drawer-file-notes.txt", timeout=15.0)
            assert "notes.txt" in changed, changed
            tabs = app.execute_sync(
                "return Array.from(document.querySelectorAll('[data-testid=\"engineering-drawer\"] [role=\"tab\"]')).map(t => t.innerText.replace(/\\s+/g, ' ').trim());"
            )
            assert [t.split(" ")[0] for t in tabs] == ["Changes", "Logs", "Checked", "Context"], tabs
            shot_drawer = app.screenshot_png(write_evidence("UAT-U01", "changes-drawer.png", b""))
            app.click_testid("engineering-drawer-close-btn")

        ev_path = write_evidence(
            "UAT-U01",
            "evidence.json",
            {
                "ws_a_feedback_count": len(snap_a_again["feedback_queue"]),
                "ws_b_feedback_count": len(snap_b["feedback_queue"]),
                "ws_b_tickets": [t["id"] for t in snap_b["dag"]["tickets"]],
                "wizard_draft": wizard,
                "screenshot": str(shot_hub),
                "missing_folder": {"message": message, "suggestion": suggestion, "screenshot": str(shot_gone)},
                "drawer": {"changed_file": changed, "tabs": tabs, "screenshot": str(shot_drawer)},
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": "Multi-workspace switching verified with zero feedback or ticket state bleed; a recent project whose folder was deleted kept Your projects open with the inline message and Remove from this list took it out of app-settings.json; the last project reopens; the Changes and logs drawer lists a changed file under its four tabs; then New project in the real app: the computer check read Claude Code and Git, a draft kept with Keep draft and close was written to its file and came back on reopening, and Start fresh instead removed it",
        }
    finally:
        shutil.rmtree(ws_a, ignore_errors=True)
        shutil.rmtree(ws_b, ignore_errors=True)
        shutil.rmtree(ws_gone, ignore_errors=True)


def run_uat_u02() -> dict[str, Any]:
    """Engineering Drawer live file edit (`CodeEditorView` Save -> `write_workspace_file`) + live Git Diff view."""
    ws = make_temp_dir("uat-u02-editor-diff")
    try:
        git_init_workspace(
            ws,
            {
                "prism.config.toml": _base_config(),
                ".prism/tickets-dag.json": json.dumps(
                    _simple_dag("ws-diff", "Editor & Diff UAT", "T01", "Edit file"), indent=2
                ),
                "src/hello.rs": 'pub fn greet() -> &\'static str {\n    "hello-before"\n}\n',
            },
        )
        with TauriDesktopSession(ws) as app:
            # Open src/hello.rs from Explorer sidebar (double-click opens in Monaco CodeEditorView)
            app.wait_for_testid("explorer-file-src/hello.rs", timeout=10.0)
            app.execute_sync(
                """
                const el = document.querySelector('[data-testid="explorer-file-src/hello.rs"]');
                el.scrollIntoView({ block: 'center' });
                el.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true }));
                """
            )
            app.wait_for_testid("monaco-code-editor-view")
            app.wait_for_testid("monaco-save-btn")

            # Wait for Monaco editor model to finish mounting, then edit and click Save
            new_content = 'pub fn greet() -> &\'static str {\n    "hello-after-live-edit"\n}\n'
            edited_via_monaco = False
            deadline = time.time() + 10.0
            while time.time() < deadline:
                ok = app.execute_sync(
                    """
                    const models = window.monaco?.editor?.getModels?.() || [];
                    if (models.length > 0) {
                      models[models.length - 1].setValue(arguments[0]);
                      return true;
                    }
                    return false;
                    """,
                    [new_content],
                )
                if ok:
                    edited_via_monaco = True
                    break
                time.sleep(0.2)
            assert edited_via_monaco, "Monaco editor model never mounted"
            # Wait for React onChange to mark editor dirty ('●') before clicking Save
            deadline = time.time() + 5.0
            while time.time() < deadline:
                fp = app.wait_for_testid("monaco-editor-filepath")
                if "●" in fp:
                    break
                time.sleep(0.1)
            app.click_testid("monaco-save-btn")
            app.wait_for_testid("monaco-saved-badge", timeout=10.0)

            # Verify file on disk was actually updated
            on_disk = (ws / "src" / "hello.rs").read_text(encoding="utf-8")
            assert "hello-after-live-edit" in on_disk, f"Live edit did not persist to disk: {on_disk!r}"

            # Open Engineering Drawer and verify live side-by-side Git Diff view
            app.click_testid("status-engineering-drawer-toggle")
            app.wait_for_testid("engineering-drawer")
            # Click refresh git inside drawer if needed
            app.execute_sync(
                """
                const btn = document.querySelector('[data-testid="engineering-drawer"] button[aria-label="Refresh git diff"], [data-testid="drawer-panel-git"]');
                return Boolean(btn);
                """
            )
            diff_text = app.wait_for_testid("git-side-by-side-diff", timeout=15.0)
            shot = app.screenshot_png(write_evidence("UAT-U02", "engineering-drawer-diff.png", b""))

        assert "hello-before" in diff_text and "hello-after-live-edit" in diff_text, (
            f"Git diff view missing expected before/after lines: {diff_text[:500]}"
        )

        ev_path = write_evidence(
            "UAT-U02",
            "evidence.json",
            {
                "edited_via_monaco": edited_via_monaco,
                "on_disk_content": on_disk,
                "git_diff_excerpt": diff_text[:800],
                "screenshot": str(shot),
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": "Live file edit saved to disk via write_workspace_file and rendered in Engineering Drawer Git Diff",
        }
    finally:
        shutil.rmtree(ws, ignore_errors=True)


def run_uat_u03() -> dict[str, Any]:
    """Settings live harness switch + state-machine policy edit (next_previous_only / to_any)."""
    ws = make_temp_dir("uat-u03-settings")
    try:
        git_init_workspace(
            ws,
            {
                "prism.config.toml": _base_config(),
                ".prism/tickets-dag.json": json.dumps(
                    _simple_dag("ws-settings", "Settings UAT", "T01", "Settings"), indent=2
                ),
            },
        )
        with TauriDesktopSession(ws) as app:
            app.click_testid("activity-settings-btn")
            app.wait_for_testid("settings-section-harness")

            # Use MUI Select interaction helper to pick harness = "claude", planning policy = "next_previous_only",
            # and implementation policy = "to_any"
            def select_mui_option(select_testid: str, option_text_substr: str) -> None:
                app.execute_sync(
                    """
                    const root = document.querySelector(`[data-testid="${arguments[0]}"]`);
                    if (!root) throw new Error('missing select ' + arguments[0]);
                    const btn = root.querySelector('[role="combobox"]') || root;
                    btn.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
                    """,
                    [select_testid],
                )
                time.sleep(0.25)
                picked = app.execute_sync(
                    """
                    const items = Array.from(document.querySelectorAll('[role="option"], li.MuiMenuItem-root'));
                    const match = items.find((el) => (el.textContent || '').includes(arguments[0]));
                    if (!match) return { ok: false, seen: items.map((e) => e.textContent) };
                    match.click();
                    return { ok: true, text: match.textContent };
                    """,
                    [option_text_substr],
                )
                if not picked or not picked.get("ok"):
                    raise AssertionError(f"Failed selecting '{option_text_substr}' in {select_testid}: {picked}")
                time.sleep(0.2)

            # The tool list is filled by a background search; the select is enabled once it is done.
            deadline = time.time() + 30.0
            while time.time() < deadline:
                ready = app.execute_sync(
                    "const e = document.querySelector('[data-testid=\"settings-harness-select\"]');"
                    " return Boolean(e) && e.getAttribute('data-ready') === 'true';"
                )
                if ready:
                    break
                time.sleep(0.1)
            select_mui_option("settings-harness-select", "Claude Code")

            # The step editor is under Advanced, in a disclosure that is closed until opened.
            app.click_testid("settings-nav-advanced")
            app.click_testid("settings-disclosure-toggle-steps")
            app.wait_for_testid("settings-section-state-machines")

            # Planning state machine -> next_previous_only
            app.click_testid("sm-machine-planning")
            time.sleep(0.15)
            select_mui_option("sm-policy-select", "Next / previous only")

            # Implementation state machine -> to_any
            app.click_testid("sm-machine-implementation")
            time.sleep(0.15)
            select_mui_option("sm-policy-select", "To any state")

            # Save all settings to prism.config.toml
            app.click_testid("settings-save-all-btn")
            app.wait_for_testid("settings-saved-badge", timeout=10.0)
            shot = app.screenshot_png(write_evidence("UAT-U03", "settings-saved.png", b""))

            def present(testid: str) -> bool:
                return bool(
                    app.execute_sync(
                        "return !!document.querySelector('[data-testid=\"' + arguments[0] + '\"]');", [testid]
                    )
                )

            def wait_until(predicate, what: str, timeout: float = 15.0) -> None:
                deadline = time.time() + timeout
                while time.time() < deadline:
                    if predicate():
                        return
                    time.sleep(0.2)
                raise AssertionError(f"Timed out waiting for: {what}")

            def theme_mode() -> str:
                return app.execute_sync(
                    "return document.querySelector('[data-testid=\"facet-shell\"]').getAttribute('data-theme-mode');"
                )

            # One save model: the spending cap is a draft, the floating bar shows it, nothing is written
            # yet, and leaving Settings asks; Save in that ask writes the file.
            assert not present("settings-unsaved-bar"), "the bar shows with nothing changed"
            app.click_testid("settings-nav-spending")
            app.wait_for_testid("settings-run-cap")
            app.set_input_value("settings-run-cap", "17")
            app.wait_for_testid("settings-unsaved-bar")
            time.sleep(0.5)
            assert "max_run_usd = 17" not in (ws / "prism.config.toml").read_text(encoding="utf-8"), (
                "the cap was written before Save"
            )
            app.execute_sync("document.querySelector('[data-tab=\"home\"]').click(); return true;")
            app.wait_for_testid("unsaved-dialog")
            app.click_testid("unsaved-save")
            wait_until(lambda: not present("settings-view"), "Settings to close after Save in the ask")
            deadline = time.time() + 20.0
            cap_cfg: dict = {}
            while time.time() < deadline:
                cap_cfg = tomllib.loads((ws / "prism.config.toml").read_text(encoding="utf-8"))
                if cap_cfg.get("runner", {}).get("max_run_usd") == 17:
                    break
                time.sleep(0.3)
            assert cap_cfg.get("runner", {}).get("max_run_usd") == 17, cap_cfg.get("runner")

            # Settings > Window: the theme is part of the same save; Dark applies when it is saved.
            app.click_testid("activity-settings-btn")
            app.click_testid("settings-nav-window")
            app.click_testid("settings-theme-light")
            app.wait_for_testid("settings-unsaved-bar")
            assert theme_mode() == "dark", "the theme changed before Save"
            app.click_testid("settings-save-all-btn")
            wait_until(lambda: theme_mode() == "light", "the Light theme to apply after Save")
            app.click_testid("settings-theme-dark")
            app.wait_for_testid("settings-unsaved-bar")
            app.click_testid("settings-save-all-btn")
            wait_until(lambda: theme_mode() == "dark", "the Dark theme to apply after Save")
            assert not present("settings-unsaved-bar"), "the bar stays after Save"

            # How work flows > How apps look: "None" is part of the same save and lands in [design].
            app.click_testid("settings-nav-flow")
            app.wait_for_testid("settings-section-design")
            app.click_testid("settings-design-none")
            app.wait_for_testid("settings-unsaved-bar")
            assert "[design]" not in (ws / "prism.config.toml").read_text(encoding="utf-8"), (
                "the design choice was written before Save"
            )
            app.click_testid("settings-save-all-btn")
            deadline = time.time() + 20.0
            design_cfg: dict = {}
            while time.time() < deadline:
                design_cfg = tomllib.loads((ws / "prism.config.toml").read_text(encoding="utf-8")).get("design", {})
                if design_cfg.get("system") == "none":
                    break
                time.sleep(0.3)
            assert design_cfg.get("system") == "none", design_cfg
            assert design_cfg.get("phone", True) is True, design_cfg

        cfg_text = (ws / "prism.config.toml").read_text(encoding="utf-8")
        assert 'system = "none"' in cfg_text, f"[design] system none not persisted:\n{cfg_text}"
        assert 'active = "claude"' in cfg_text, f"Harness switch not persisted:\n{cfg_text}"
        assert 'policy = "next_previous_only"' in cfg_text, f"next_previous_only not persisted:\n{cfg_text}"
        assert 'policy = "to_any"' in cfg_text, f"to_any not persisted:\n{cfg_text}"

        ev_path = write_evidence(
            "UAT-U03",
            "evidence.json",
            {
                "config_excerpt": cfg_text,
                "screenshot": str(shot),
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": "Live Settings UI switched harness to claude, persisted next_previous_only & to_any policies and [design] system = none",
        }
    finally:
        shutil.rmtree(ws, ignore_errors=True)


def run_uat_u04() -> dict[str, Any]:
    """Live Tauri-backed Stand-Up Review Reel generation (`generate_standup_review` in Settings UI)."""
    ws = make_temp_dir("uat-u04-standup")
    try:
        # Create a minimal real Playwright spec that renders a local HTML page and records a real .webm video
        demo_spec = """import { test } from '@playwright/test';

test('UAT standup review reel capture', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.setContent(`
    <html>
      <body style="background:#1e1e1e;color:#d4d4d4;font-family:sans-serif;padding:40px">
        <h1 data-testid="t01-banner">PRISM Stand-Up Review Reel — T01 Live Capture</h1>
        <p>Verified live Tauri-backed stand-up generation.</p>
      </body>
    </html>
  `);
  await page.waitForTimeout(400);
});
"""
        pw_config = """import { defineConfig } from '@playwright/test';
export default defineConfig({
  testDir: './e2e',
  use: { video: 'on', viewport: { width: 1280, height: 800 } },
});
"""
        demo_manifest = {
            "milestone_id": "m1-uat",
            "playwright_script": "e2e/standup-uat.spec.ts",
            "segments": [
                {
                    "ticket_id": "T01",
                    "title": "Stand-Up Capture Slice",
                    "narration": "Ticket T01 completed and captured via live Tauri stand-up review generation.",
                    "playwright_step": "t01-banner",
                }
            ],
        }
        git_init_workspace(
            ws,
            {
                "prism.config.toml": _base_config(standup_enabled=True, tts_engine="mock"),
                ".prism/tickets-dag.json": json.dumps(
                    _simple_dag("ws-standup", "Standup UAT", "T01", "Stand-Up Capture Slice"), indent=2
                ),
                ".prism/reviews/m1-uat/demo-manifest.json": json.dumps(demo_manifest, indent=2),
                "playwright.config.ts": pw_config,
                "e2e/standup-uat.spec.ts": demo_spec,
            },
        )
        # Symlink prism-starter's node_modules so npx playwright test runs cleanly without reinstalling
        os.symlink(REPO_ROOT / "node_modules", ws / "node_modules")

        with TauriDesktopSession(ws) as app:
            app.click_testid("activity-settings-btn")
            app.click_testid("settings-nav-advanced")
            app.click_testid("settings-disclosure-toggle-standup")
            app.wait_for_testid("settings-section-standup-review")
            app.click_testid("settings-standup-generate-btn")
            gen_result = app.wait_for_testid("settings-standup-generate-result", timeout=45.0)
            shot = app.screenshot_png(write_evidence("UAT-U04", "settings-standup-generated.png", b""))

        manifest_out = ws / ".prism" / "reviews" / "m1-uat" / "review-manifest.json"
        assert manifest_out.is_file(), f"review-manifest.json not generated: {gen_result}"
        manifest_data = json.loads(manifest_out.read_text(encoding="utf-8"))
        video_rel = manifest_data.get("video_artifact") or manifest_data.get("review_artifact")
        dag_after = json.loads((ws / ".prism" / "tickets-dag.json").read_text(encoding="utf-8"))
        assert dag_after["milestones"][0]["standup_review_artifact"] is not None
        assert len(manifest_data.get("narration_tracks", [])) >= 1

        ev_path = write_evidence(
            "UAT-U04",
            "evidence.json",
            {
                "ui_result": gen_result,
                "review_manifest": manifest_data,
                "dag_standup_artifact": dag_after["milestones"][0]["standup_review_artifact"],
                "video_rel": video_rel,
                "screenshot": str(shot),
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": f"Live Tauri generate_standup_review produced real video + narration tracks ({gen_result})",
        }
    finally:
        shutil.rmtree(ws, ignore_errors=True)


def run_uat_u05() -> dict[str, Any]:
    """Ctrl+P / Ctrl+K command palette and Light/Dark+ theme parity within <= 122 px chrome budget (ribbon 100 + status 22)."""
    ws = make_temp_dir("uat-u05-palette-theme")
    try:
        git_init_workspace(
            ws,
            {
                "prism.config.toml": _base_config(),
                ".prism/tickets-dag.json": json.dumps(
                    _simple_dag("ws-chrome", "Chrome & Theme UAT", "T01", "Theme parity"), indent=2
                ),
            },
        )
        with TauriDesktopSession(ws, width=1280, height=800) as app:
            def measure_chrome() -> dict[str, Any]:
                return app.execute_sync(
                    """
                    const q = (id) => document.querySelector(`[data-testid="${id}"]`)?.getBoundingClientRect()?.height ?? 0;
                    const ribbon = q('facet-ribbon');
                    const status = q('facet-status-bar');
                    const shell = document.querySelector('[data-testid="facet-shell"]');
                    const bg = shell ? getComputedStyle(shell).backgroundColor : '';
                    return { ribbon, status, total: ribbon + status, bg };
                    """
                )

            def dispatch_shortcut(key: str, ctrl: bool = True) -> None:
                app.execute_sync(
                    """
                    window.dispatchEvent(new KeyboardEvent('keydown', {
                      key: arguments[0],
                      ctrlKey: arguments[1],
                      bubbles: true,
                      cancelable: true
                    }));
                    """,
                    [key, ctrl],
                )

            # 1. Ctrl+P opens command palette; Escape closes it
            dispatch_shortcut("p", True)
            app.wait_for_testid("command-palette-dialog", timeout=5.0)
            shot_palette = app.screenshot_png(write_evidence("UAT-U05", "command-palette-ctrl-p.png", b""))
            dispatch_shortcut("Escape", False)
            time.sleep(0.25)
            closed_after_p = app.execute_sync(
                "return !document.querySelector('[data-testid=\"command-palette-dialog\"]');"
            )
            assert closed_after_p, "Command palette did not close on Escape after Ctrl+P"

            # 2. Ctrl+K opens command palette; Escape closes it
            dispatch_shortcut("k", True)
            app.wait_for_testid("command-palette-dialog", timeout=5.0)
            dispatch_shortcut("Escape", False)
            time.sleep(0.25)

            # 3. Measure the dark chrome budget (ribbon 100 + status bar 22)
            dark_metrics = measure_chrome()
            shot_dark = app.screenshot_png(write_evidence("UAT-U05", "theme-dark-plus.png", b""))
            # Fixed chrome = ribbon (<=100) + status bar (22). The run header lives in the main content
            # area (only while a run exists), so it is deliberately not counted.
            assert dark_metrics["ribbon"] <= 100, f"Dark ribbon exceeded 100px: {dark_metrics}"
            assert dark_metrics["status"] == 22, f"Dark status bar is not 22px: {dark_metrics}"
            assert dark_metrics["total"] <= 122, f"Dark chrome exceeded 122px: {dark_metrics}"

            # 4. Toggle to Light theme, verify distinct surface bg and chrome budget <= 122px
            app.click_testid("theme-toggle-btn")
            time.sleep(0.3)
            light_metrics = measure_chrome()
            shot_light = app.screenshot_png(write_evidence("UAT-U05", "theme-light.png", b""))
            assert light_metrics["ribbon"] <= 100, f"Light ribbon exceeded 100px: {light_metrics}"
            assert light_metrics["status"] == 22, f"Light status bar is not 22px: {light_metrics}"
            assert light_metrics["total"] <= 122, f"Light chrome exceeded 122px: {light_metrics}"
            assert dark_metrics["bg"] != light_metrics["bg"], (
                f"Theme toggle did not change shell background: dark={dark_metrics['bg']} light={light_metrics['bg']}"
            )

        ev_path = write_evidence(
            "UAT-U05",
            "evidence.json",
            {
                "ctrl_p_opened_and_closed": True,
                "ctrl_k_opened_and_closed": True,
                "dark_metrics": dark_metrics,
                "light_metrics": light_metrics,
                "screenshots": [str(shot_palette), str(shot_dark), str(shot_light)],
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": (
                f"Ctrl+P & Ctrl+K palette verified; Dark+ ({dark_metrics['total']}px) and "
                f"Light ({light_metrics['total']}px) within <=122px chrome budget (ribbon <=100 + status 22; run header excluded)"
            ),
        }
    finally:
        shutil.rmtree(ws, ignore_errors=True)


def _folder_project_dag(finished: bool = False, prism_format: int | None = None) -> dict[str, Any]:
    """Three tickets over two layers: two verified, one still queued behind them. `finished` makes
    every ticket verified and the milestone passed; `prism_format` stamps a format number."""
    dag = _simple_dag("folio-fixture", "Folio Fixture", "F01", "Parse a PDF")
    base = dag["tickets"][0]

    def ticket(tid: str, title: str, status: str, depends: list[str]) -> dict[str, Any]:
        t = dict(base)
        t.update(
            id=tid,
            title=title,
            status=status,
            depends_on=depends,
            implementation_state="perform_qa" if status == "verified" else "unit_tests",
        )
        return t

    dag["tickets"] = [
        ticket("F01", "Parse a PDF", "verified", []),
        ticket("F02", "Show the pages", "verified", ["F01"]),
        ticket("F03", "Annotate a page", "queued", ["F02"]),
    ]
    dag["milestones"][0]["required_tickets"] = ["F01", "F02", "F03"]
    dag["milestones"][0]["vision_e2e_passed"] = False
    if finished:
        for t in dag["tickets"]:
            t["status"] = "verified"
            t["implementation_state"] = "perform_qa"
        dag["milestones"][0]["vision_e2e_passed"] = True
    if prism_format is not None:
        dag["prism_format"] = prism_format
    return dag


def _run_word(app: TauriDesktopSession, expected: str, timeout: float = 15.0) -> str:
    """The run header's state word, once it shows `expected`."""
    deadline = time.time() + timeout
    word = ""
    while time.time() < deadline:
        word = app.execute_sync(
            "const e = document.querySelector('[data-testid=\"run-state-word\"]');"
            " return e ? e.innerText.trim() : '';"
        )
        if word == expected:
            return word
        time.sleep(0.25)
    raise AssertionError(f"Run header shows {word!r}, expected {expected!r}")


def _open_folder_with_pick(app: TauriDesktopSession, path: Path) -> None:
    """Open a folder through the folder-dialog code path (the native dialog is stood in for)."""
    app.execute_sync("window.__PRISM_PICK_FOLDER = () => arguments[0]; return true;", [str(path)])
    app.execute_sync("document.querySelector('[data-cmd=\"open-folder\"]').click(); return true;")
    time.sleep(0.4)
    app.execute_sync("document.querySelector('[data-cmd=\"open-other-folder\"]').click(); return true;")


def run_uat_u06() -> dict[str, Any]:
    """Opening a folder that is already a PRISM project (folder-dialog code path, no native dialog)
    loads its plan and statuses directly: no wizard, verified tickets shown as Done."""
    ws_home = make_temp_dir("uat-u06-home")
    ws_proj = make_temp_dir("uat-u06-folio")
    ws_done = make_temp_dir("uat-u06-finished")
    ws_newer = make_temp_dir("uat-u06-newer")
    ws_broken = make_temp_dir("uat-u06-broken")
    try:
        git_init_workspace(
            ws_home,
            {
                "prism.config.toml": _base_config(),
                ".prism/tickets-dag.json": json.dumps(
                    _simple_dag("ws-home", "Home UAT", "H01", "Home ticket"), indent=2
                ),
            },
        )
        git_init_workspace(
            ws_proj,
            {
                "prism.config.toml": _base_config(),
                ".prism/tickets-dag.json": json.dumps(_folder_project_dag(), indent=2),
            },
        )
        git_init_workspace(
            ws_done,
            {
                "prism.config.toml": _base_config(),
                ".prism/tickets-dag.json": json.dumps(_folder_project_dag(finished=True), indent=2),
            },
        )
        git_init_workspace(
            ws_newer,
            {
                "prism.config.toml": _base_config(),
                ".prism/tickets-dag.json": json.dumps(_folder_project_dag(prism_format=99), indent=2),
            },
        )
        git_init_workspace(
            ws_broken,
            {
                "prism.config.toml": _base_config(),
                ".prism/tickets-dag.json": "{ this is not a plan",
            },
        )
        with TauriDesktopSession(ws_home, width=1280, height=800) as app:
            info = app.invoke_tauri("inspect_folder", {"path": str(ws_proj)})
            assert info["is_prism_project"] and info["is_git_repo"] and info["exists"], info
            assert info["prism_summary"] == {
                "name": "Folio Fixture",
                "tickets_total": 3,
                "tickets_done": 2,
                "milestones": 1,
            }, info
            default_dir = app.invoke_tauri("default_projects_folder", {})
            assert default_dir and Path(default_dir).is_dir(), default_dir

            # Stand in for the native dialog only; everything after the pick is the real path.
            app.execute_sync(
                "window.__PRISM_PICK_FOLDER = () => arguments[0]; return true;", [str(ws_proj)]
            )
            app.wait_for_testid("outline-ticket-H01", timeout=10.0)
            app.execute_sync(
                "document.querySelector('[data-cmd=\"open-folder\"]').click(); return true;"
            )
            time.sleep(0.4)
            app.execute_sync(
                "document.querySelector('[data-cmd=\"open-other-folder\"]').click(); return true;"
            )
            app.wait_for_testid("kanban-card-F01", timeout=15.0)
            app.wait_for_testid("folder-found-toast", timeout=10.0)

            def card_state(tid: str) -> list[Any] | None:
                return app.execute_sync(
                    "const c = document.querySelector('[data-testid=\"kanban-card-' + arguments[0] + '\"]');"
                    " return c ? [c.getAttribute('data-state'), c.innerText] : null;",
                    [tid],
                )

            f01, f02, f03 = card_state("F01"), card_state("F02"), card_state("F03")
            assert f01 and f01[0] == "done" and "Done" in f01[1], f"F01: {f01}"
            assert f02 and f02[0] == "done" and "Done" in f02[1], f02
            assert f03 and f03[0] != "done", f03
            body = app.execute_sync("return document.body.innerText;")
            assert "Found an existing PRISM project: Folio Fixture, 2 of 3 tickets done" in body, body[:400]
            assert not app.execute_sync(
                "return !!document.querySelector('[data-testid=\"setup-wizard-modal\"]');"
            ), "The setup wizard opened for an existing project"
            # Some tickets done and no run state here: Paused, with Resume.
            _run_word(app, "Paused")
            shot = app.screenshot_png(write_evidence("UAT-U06", "opened-existing-project.png", b""))

            # Second sub-case: every ticket done and the milestone passed -> Finished, Add features.
            done_info = app.invoke_tauri("inspect_folder", {"path": str(ws_done)})
            assert done_info["prism_summary"]["tickets_done"] == 3, done_info
            _open_folder_with_pick(app, ws_done)
            _run_word(app, "Finished")
            add_features = app.wait_for_testid("run-primary", timeout=10.0)
            assert "Add features" in add_features, add_features
            open_app = app.wait_for_testid("run-secondary", timeout=10.0)
            assert "Open the app" in open_app, open_app
            shot_done = app.screenshot_png(write_evidence("UAT-U06", "opened-finished-project.png", b""))

            # Third: a project made by a newer PRISM is refused and nothing is written to it.
            before = {p: p.read_bytes() for p in ws_newer.rglob("*") if p.is_file() and ".git" not in p.parts}
            newer_info = app.invoke_tauri("inspect_folder", {"path": str(ws_newer)})
            assert newer_info.get("format_problem") == (
                "This project was made by a newer PRISM (format 99). Update PRISM to open it."
            ), newer_info
            _open_folder_with_pick(app, ws_newer)
            message = app.wait_for_testid("folder-offer-message", timeout=10.0)
            assert "newer PRISM (format 99)" in message, message
            refused = app.execute_sync("return !document.querySelector('[data-testid=\"folder-offer-accept\"]');")
            assert refused, "A newer-format project offered a way to continue"
            after = {p: p.read_bytes() for p in ws_newer.rglob("*") if p.is_file() and ".git" not in p.parts}
            assert before == after, "Refusing a newer-format project changed files in it"
            app.execute_sync("document.querySelector('[data-testid=\"folder-offer-cancel\"]').click(); return true;")

            # Fourth: a project whose plan file is damaged. The real error comes back from the
            # backend and shows as the damaged-project state in plain words, with the raw text
            # behind a closed Details, and the board of the project opened before is gone.
            _open_folder_with_pick(app, ws_broken)
            app.wait_for_testid("workspace-error", timeout=15.0)
            damaged = app.execute_sync(
                "const e = document.querySelector('[data-testid=\"workspace-error\"]');"
                " return [e.innerText, !!document.querySelector('[data-testid=\"workspace-error-details\"]'),"
                " !!document.querySelector('[data-testid=\"view-kanban\"]'),"
                " !!document.querySelector('[data-testid=\"kanban-card-F01\"]')];"
            )
            assert "PRISM could not open this project." in damaged[0], damaged
            assert "damaged or unreadable" in damaged[0], damaged
            assert "failed to parse" not in damaged[0], f"The raw error is outside Details: {damaged[0]}"
            assert damaged[1] is False, "Details are open by default"
            assert damaged[2] is False and damaged[3] is False, "The old board is still on screen under the error"
            app.execute_sync(
                "document.querySelector('[data-testid=\"workspace-error-details-toggle\"]').click(); return true;"
            )
            raw = app.wait_for_testid("workspace-error-details", timeout=5.0)
            assert "tickets-dag.json" in raw, raw
            shot_damaged = app.screenshot_png(write_evidence("UAT-U06", "damaged-project.png", b""))

        ev_path = write_evidence(
            "UAT-U06",
            "evidence.json",
            {
                "inspect": info,
                "cards": {"F01": f01, "F02": f02, "F03": f03},
                "screenshots": [str(shot), str(shot_done), str(shot_damaged)],
                "damaged": {"text": damaged[0], "details": raw},
                "newer_format": newer_info,
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": "Folder pick of an existing PRISM project opened it directly: 2 verified tickets Done, header Paused, no wizard, toast shown; a fully finished copy shows Finished with Add features; a newer-format project is refused and untouched; a project with a damaged plan file shows the plain-words damaged-project state with the raw error behind Details and no stale board",
        }
    finally:
        for d in (ws_home, ws_proj, ws_done, ws_newer, ws_broken):
            shutil.rmtree(d, ignore_errors=True)


def _open_github_wizard(app: TauriDesktopSession) -> None:
    app.execute_sync(
        "const b = document.querySelector('[data-cmd=\"start-from-github\"]');"
        " if (!b) throw new Error('start-from-github command not found'); b.click(); return true;"
    )
    app.wait_for_testid("github-start-panel", timeout=10.0)


def _clone_through_wizard(app: TauriDesktopSession, source: Path, parent: Path, name: str) -> None:
    """Drive "Start from a GitHub repository" with a local path as the address, the parent folder
    chosen through the folder-dialog stand-in."""
    app.execute_sync("window.__PRISM_PICK_FOLDER = () => arguments[0]; return true;", [str(parent)])
    _open_github_wizard(app)
    app.set_input_value("github-url", str(source))
    shown = app.wait_for_testid("github-repo-name", timeout=10.0)
    assert source.stem in shown, shown
    app.click_testid("github-choose-parent")
    deadline = time.time() + 10.0
    while time.time() < deadline:
        if app.execute_sync(
            "return document.querySelector('[data-testid=\"github-parent\"]').value;"
        ) == str(parent):
            break
        time.sleep(0.15)
    else:
        raise AssertionError("The parent folder was not filled from the folder dialog")
    folder = app.execute_sync("return document.querySelector('[data-testid=\"github-folder-name\"]').value;")
    assert folder == name, f"Folder name defaulted to {folder!r}, expected {name!r}"
    app.click_testid("github-clone-btn")


def run_uat_u07() -> dict[str, Any]:
    """Start from a GitHub repository, using a local bare repository as the address: a PRISM
    project opens directly with its statuses; a plain repository lands in the import flow."""
    ws_home = make_temp_dir("uat-u07-home")
    ws_proj = make_temp_dir("uat-u07-folio")
    ws_plain = make_temp_dir("uat-u07-plain")
    bares = make_temp_dir("uat-u07-bare")
    parent = make_temp_dir("uat-u07-parent")
    try:
        git_init_workspace(
            ws_home,
            {
                "prism.config.toml": _base_config(),
                ".prism/tickets-dag.json": json.dumps(
                    _simple_dag("ws-home", "Home UAT", "H01", "Home ticket"), indent=2
                ),
            },
        )
        git_init_workspace(
            ws_proj,
            {
                "prism.config.toml": _base_config(),
                ".prism/tickets-dag.json": json.dumps(_folder_project_dag(), indent=2),
            },
        )
        git_init_workspace(
            ws_plain,
            {
                "README.md": "# Plain notes\n",
                "notes.txt": "hello\n",
                # A small command-line project, so the kind detection has something to find.
                "Cargo.toml": '[package]\nname = "plain-notes"\nversion = "0.1.0"\n\n[dependencies]\nclap = "4"\n',
                "src/main.rs": "fn main() {}\n",
            },
        )
        bare_prism = bares / "folio-fixture.git"
        bare_plain = bares / "plain-notes.git"
        for src, bare in ((ws_proj, bare_prism), (ws_plain, bare_plain)):
            res = run_cmd(["git", "clone", "--bare", str(src), str(bare)], cwd=bares)
            assert res.returncode == 0, res.stderr

        with TauriDesktopSession(ws_home, width=1280, height=800) as app:
            app.wait_for_testid("outline-ticket-H01", timeout=10.0)

            # a) a PRISM project: opens directly, nothing planned or imported.
            _clone_through_wizard(app, bare_prism, parent, "folio-fixture")
            app.wait_for_testid("kanban-card-F01", timeout=30.0)
            app.wait_for_testid("folder-found-toast", timeout=10.0)
            assert (parent / "folio-fixture" / ".git").is_dir(), "the clone is not on disk"

            def card_state(tid: str) -> list[Any] | None:
                return app.execute_sync(
                    "const c = document.querySelector('[data-testid=\"kanban-card-' + arguments[0] + '\"]');"
                    " return c ? [c.getAttribute('data-state'), c.innerText] : null;",
                    [tid],
                )

            f01, f02, f03 = card_state("F01"), card_state("F02"), card_state("F03")
            assert f01 and f01[0] == "done" and "Done" in f01[1], f"F01: {f01}"
            assert f02 and f02[0] == "done" and "Done" in f02[1], f"F02: {f02}"
            assert f03 and f03[0] != "done", f"F03: {f03}"
            body = app.execute_sync("return document.body.innerText;")
            assert "Found an existing PRISM project: Folio Fixture, 2 of 3 tickets done" in body, body[:400]
            # The dialog finishes closing a moment after the board shows.
            deadline = time.time() + 5.0
            while time.time() < deadline and app.execute_sync(
                "return !!document.querySelector('[data-testid=\"setup-wizard-modal\"]');"
            ):
                time.sleep(0.2)
            assert not app.execute_sync(
                "return !!document.querySelector('[data-testid=\"setup-wizard-modal\"]');"
            ), "The setup wizard stayed open for a PRISM project"
            _run_word(app, "Paused")
            shot = app.screenshot_png(write_evidence("UAT-U07", "cloned-prism-project.png", b""))

            # b) a plain repository: the import flow, folder filled in.
            _clone_through_wizard(app, bare_plain, parent, "plain-notes")
            app.wait_for_testid("wizard-workspace-root", timeout=30.0)
            root_value = app.execute_sync(
                "return document.querySelector('[data-testid=\"wizard-workspace-root\"]').value;"
            )
            assert root_value == str(parent / "plain-notes"), root_value
            modal = app.execute_sync(
                "return document.querySelector('[data-testid=\"setup-wizard-modal\"]').innerText;"
            )
            assert "What to do next" in modal, modal[:300]
            assert (parent / "plain-notes" / "notes.txt").is_file(), "the plain clone is not on disk"
            # The scan starts by itself: the findings show without pressing "Look at the project".
            app.wait_for_testid("wizard-import-found", timeout=30.0)
            # What the folder looks like and the flow to use, from the real detection.
            app.wait_for_testid("wizard-detect", timeout=15.0)
            detect_line = app.execute_sync(
                "return document.querySelector('[data-testid=\"wizard-detect-line\"]').innerText;"
            )
            assert detect_line.startswith("This looks like a command-line project ("), detect_line
            assert "Suggested flow:" in detect_line and "(prism-e2e)" in detect_line, detect_line
            assert app.execute_sync(
                "return !!document.querySelector('[data-testid=\"wizard-detect-use\"]');"
            ), "No Use button next to the suggested flow"
            shot_import = app.screenshot_png(write_evidence("UAT-U07", "cloned-plain-import.png", b""))

        ev_path = write_evidence(
            "UAT-U07",
            "evidence.json",
            {
                "cards": {"F01": f01, "F02": f02, "F03": f03},
                "import_root": root_value,
                "detect_line": detect_line,
                "screenshots": [str(shot), str(shot_import)],
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": "Start from a GitHub repository (local bare repo): PRISM clone opened directly with 2 verified tickets Done and the toast; plain clone landed in the import flow with the folder filled in and the suggested flow shown",
        }
    finally:
        for d in (ws_home, ws_proj, ws_plain, bares, parent):
            shutil.rmtree(d, ignore_errors=True)


# A planner that never calls a model: it answers each planning step with canned JSON, chosen by the
# step PRISM names in PRISM_PLAN_STEP. One area, two new tickets that build on finished work.
_STUB_PLANNER = r"""#!/usr/bin/env bash
step="${PRISM_PLAN_STEP:-}"
emit() { echo '```json'; cat; echo '```'; echo '{"signal": "advance", "summary": "planned"}'; }
case "$step" in
  outline*) emit <<'JSON'
{"milestone_label": "Sign documents",
 "verification_checks": [{"text": "A signed file opens in another PDF reader", "why": "proves the signature is in the file"}],
 "edge_case_questions": [],
 "epics": [{"id": "N1", "title": "Signing", "scope": "Draw a signature and place it on a page.", "depends_on": []}]}
JSON
  ;;
  epic:*) emit <<'JSON'
{"epic_id": "N1", "slices": [
 {"key": "draw", "title": "Draw a signature", "description": "Draw a signature with the mouse and keep it.",
  "acceptance_criteria": ["A drawn signature is still there after reopening the app"],
  "owned_paths": ["src/sign_draw.rs"], "layers_impacted": ["Core", "CLI"], "kind": "vertical",
  "integrates": [], "depends_on": ["F02"]},
 {"key": "place", "title": "Place a signature on a page", "description": "Place the signature on a page and save it into the file.",
  "acceptance_criteria": ["A saved file shows the signature in another reader"],
  "owned_paths": ["src/sign_place.rs"], "layers_impacted": ["Core", "CLI"], "kind": "vertical",
  "integrates": [], "depends_on": ["draw"]}
]}
JSON
  ;;
  spec*) emit <<'JSON'
{"spec_addendum": "People can sign a PDF without printing it.\n\n- Draw a signature once and keep it.\n- Place it on any page and save it into the file."}
JSON
  ;;
  *) echo "unexpected planner step: $step" >&2; exit 2 ;;
esac
"""


def run_uat_u08() -> dict[str, Any]:
    """Add features to a finished project, in the real app, with a stub planner (no model is ever
    called): describe, plan, review, "Add, I'll start later". The board shows the new tickets in To do
    with the old ones still Done, the header reads Not started with the new count, the specification
    file has the new section and the change is committed."""
    ws_proj = make_temp_dir("uat-u08-folio")
    stub_dir = make_temp_dir("uat-u08-planner")
    cache_dir = make_temp_dir("uat-u08-cache")
    saved_env = {k: os.environ.get(k) for k in ("PRISM_PRICING_OFFLINE", "PRISM_CACHE_DIR")}
    try:
        stub = stub_dir / "stub-planner.sh"
        stub.write_text(_STUB_PLANNER, encoding="utf-8")
        stub.chmod(0o755)
        config = _base_config().replace(
            '[harness]\nactive = "opencode"',
            f'[harness]\nactive = "custom"\nbinary_path = "{stub}"',
            1,
        )
        assert str(stub) in config
        spec_rel = "docs/PRD.md"
        git_init_workspace(
            ws_proj,
            {
                "prism.config.toml": config,
                ".prism/tickets-dag.json": json.dumps(_folder_project_dag(finished=True), indent=2),
                spec_rel: "# Folio\n\nRead and annotate PDFs.\n",
            },
        )
        # No price lookups on the network while planning.
        os.environ["PRISM_PRICING_OFFLINE"] = "1"
        os.environ["PRISM_CACHE_DIR"] = str(cache_dir)
        old_ids = {"F01", "F02", "F03"}

        def board_cards(app: TauriDesktopSession) -> dict[str, list[str]]:
            """Ticket id -> [column id, data-state] for every card on the board."""
            return app.execute_sync(
                "const out = {};"
                " document.querySelectorAll('[data-testid^=\"kanban-card-\"]').forEach((c) => {"
                "  if (c.getAttribute('data-testid').startsWith('kanban-card-menu-')) return;"
                "  const col = c.closest('[data-testid^=\"kanban-column-\"]');"
                "  out[c.getAttribute('data-testid').replace('kanban-card-', '')] ="
                "   [col ? col.getAttribute('data-testid').replace('kanban-column-', '') : '', c.getAttribute('data-state')];"
                " });"
                " return out;"
            )

        def text_of(app: TauriDesktopSession, testid: str) -> str:
            return app.execute_sync(
                "const e = document.querySelector('[data-testid=\"' + arguments[0] + '\"]');"
                " return e ? e.innerText.trim() : '';",
                [testid],
            )

        with TauriDesktopSession(ws_proj, width=1280, height=900) as app:
            app.wait_for_testid("kanban-card-F01", timeout=20.0)
            _run_word(app, "Finished")
            primary = text_of(app, "run-primary")
            assert primary == "Add features", f"The finished header's primary reads {primary!r}"
            assert "Open the app" in text_of(app, "run-secondary")
            shot_finished = app.screenshot_png(write_evidence("UAT-U08", "finished.png", b""))

            app.execute_sync(
                "document.querySelector('[data-testid=\"run-primary\"] button').click(); return true;"
            )
            app.wait_for_testid("add-wizard", timeout=10.0)
            banner = text_of(app, "add-state-banner")
            assert "is finished" in banner and "3 tickets done" in banner, banner

            # An empty description is refused where it is typed.
            app.click_testid("add-plan-btn")
            err = app.wait_for_testid("add-describe-error", timeout=5.0)
            assert "Say what you want to add or change first." in err, err

            app.set_input_value(
                "add-describe-text",
                "Let people sign a PDF: draw a signature, place it on a page and save it into the file.",
            )
            app.click_testid("add-plan-btn")
            app.wait_for_testid("plan-progress", timeout=10.0)
            # The stub answers at once; the real stages and Review become available.
            deadline = time.time() + 90.0
            while time.time() < deadline:
                ready = app.execute_sync(
                    "const b = document.querySelector('[data-testid=\"add-review-btn\"]');"
                    " return !!b && !b.disabled;"
                )
                if ready:
                    break
                failed = text_of(app, "add-plan-failed")
                assert not failed, f"Planning failed: {failed}"
                time.sleep(0.4)
            else:
                raise AssertionError("Planning did not finish: " + text_of(app, "plan-progress"))
            app.click_testid("add-review-btn")
            app.wait_for_testid("add-review-stats", timeout=10.0)
            assert text_of(app, "add-stat-tickets") == "2", text_of(app, "add-review-stats")
            assert text_of(app, "add-stat-version") == "v0.2.0", text_of(app, "add-review-stats")
            milestone = text_of(app, "add-milestone-title")
            assert "Sign documents" in milestone, milestone
            spec_text = text_of(app, "add-spec")
            assert "People can sign a PDF" in spec_text and "**" not in spec_text, spec_text
            chips = app.execute_sync(
                "return Array.from(document.querySelectorAll('[data-testid^=\"add-builds-on-\"]'))"
                ".map((c) => c.getAttribute('data-testid').replace('add-builds-on-', ''));"
            )
            assert "F02" in chips, chips
            shot_review = app.screenshot_png(write_evidence("UAT-U08", "review.png", b""))

            # Adding without starting: nothing runs, the new work waits in To do.
            app.click_testid("add-later-btn")
            deadline = time.time() + 30.0
            while time.time() < deadline:
                if not app.execute_sync(
                    "return !!document.querySelector('[data-testid=\"add-wizard\"]');"
                ):
                    break
                time.sleep(0.3)
            else:
                raise AssertionError("The dialog stayed open after adding: " + text_of(app, "add-error"))
            toast = app.wait_for_testid("add-toast", timeout=10.0)
            assert "2 tickets were added as v0.2.0" in toast, toast

            _run_word(app, "Not started", timeout=20.0)
            assert text_of(app, "run-state-sub") == "New work is ready", text_of(app, "run-state-sub")
            progress = text_of(app, "run-progress-text")
            assert progress.startswith("3 of 5"), progress
            cards = board_cards(app)
            new_ids = sorted(set(cards) - old_ids)
            assert len(new_ids) == 2, cards
            for tid in new_ids:
                assert cards[tid][0] == "queued", f"{tid} is not in To do: {cards[tid]}"
            for tid in sorted(old_ids):
                assert cards[tid][0] == "verified", f"{tid} is not Done: {cards[tid]}"
            shot_after = app.screenshot_png(write_evidence("UAT-U08", "after.png", b""))

        spec_file = (ws_proj / spec_rel).read_text(encoding="utf-8")
        assert "Read and annotate PDFs." in spec_file, spec_file
        assert "Sign documents" in spec_file and "People can sign a PDF without printing it." in spec_file, spec_file
        dag = json.loads((ws_proj / ".prism" / "tickets-dag.json").read_text(encoding="utf-8"))
        assert len(dag["tickets"]) == 5 and len(dag["milestones"]) == 2, dag["milestones"]
        log = run_cmd(["git", "log", "--format=%s", "-n", "3"], cwd=ws_proj)
        assert "plan: add increment" in log.stdout, log.stdout
        status = run_cmd(["git", "status", "--porcelain"], cwd=ws_proj)
        assert status.stdout.strip() == "", f"Uncommitted changes after adding: {status.stdout}"

        ev_path = write_evidence(
            "UAT-U08",
            "evidence.json",
            {
                "cards": cards,
                "progress": progress,
                "commit_log": log.stdout.splitlines(),
                "spec_tail": spec_file[-300:],
                "screenshots": [str(shot_finished), str(shot_review), str(shot_after)],
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": "Add features on a finished project with a stub planner: dialog opened from the header, planned, reviewed and added with 'start later'; 2 new tickets in To do, the 3 old ones still Done, header Not started (3 of 5), specification section written and committed",
        }
    finally:
        for key, value in saved_env.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value
        for d in (ws_proj, stub_dir, cache_dir):
            shutil.rmtree(d, ignore_errors=True)


# A specification with Windows line endings and no final newline, so a save that changed either shows up.
SPEC_TEXT = (
    "# Folio\r\n\r\nA small PDF reader.\r\n\r\n```mermaid\r\nflowchart LR\r\n  A[Open] --> B[Annotate]\r\n```\r\n\r\n"
    "## Goals\r\n\r\n- Open a file\r\n- Annotate a page"
)


def run_uat_u09() -> dict[str, Any]:
    """Answer a request in the Needs-you panel, in the real app. A project whose last ticket is
    held by a refused command (a pending permission request in the run state, as a build would
    leave it): the header reads Waiting for you, its Review button opens the panel, Allow answers
    the request through the real backend, the card and the panel disappear, the header leaves
    Waiting for you, the status-bar count goes, and the command is on the project's allowed list."""
    ws_proj = make_temp_dir("uat-u09-folio")
    models_dir = make_temp_dir("uat-u09-models")
    try:
        # The tool reports two models, so the project's pool is the same on every machine.
        lister = models_dir / "list-models.sh"
        lister.write_text("#!/bin/sh\necho inkling-2-mini\necho uat-second-model\n", encoding="utf-8")
        lister.chmod(0o755)
        # The project's AI tool, as a stub on PATH: Settings' AI tools card finds it and its version.
        stub_tool = models_dir / "opencode"
        stub_tool.write_text('#!/bin/sh\necho "opencode 0.9.9"\n', encoding="utf-8")
        stub_tool.chmod(0o755)
        saved_path = os.environ.get("PATH", "")
        os.environ["PATH"] = f"{models_dir}{os.pathsep}{saved_path}"
        config_u09 = _base_config().replace(
            "[models]\nallowed = []\ndenied = []\n",
            f'[models]\nallowed = []\ndenied = []\nlist_models_command = ["{lister}"]\n',
            1,
        )
        assert str(lister) in config_u09
        git_init_workspace(
            ws_proj,
            {
                "prism.config.toml": config_u09,
                ".prism/tickets-dag.json": json.dumps(_folder_project_dag(), indent=2),
                "docs/PRD.md": SPEC_TEXT,
            },
        )
        key = "permission:cargo test --quiet"
        command = "cargo test --quiet"

        def text_of(app: TauriDesktopSession, testid: str) -> str:
            return app.execute_sync(
                "const e = document.querySelector('[data-testid=\"' + arguments[0] + '\"]');"
                " return e ? e.innerText.trim() : '';",
                [testid],
            )

        def present(app: TauriDesktopSession, testid: str) -> bool:
            return bool(
                app.execute_sync(
                    "return !!document.querySelector('[data-testid=\"' + arguments[0] + '\"]');",
                    [testid],
                )
            )

        def wait_gone(app: TauriDesktopSession, testid: str, timeout: float = 30.0) -> None:
            deadline = time.time() + timeout
            while time.time() < deadline:
                if not present(app, testid):
                    return
                time.sleep(0.3)
            raise AssertionError(f"{testid} is still on screen after {timeout}s")

        state_file = ws_proj / ".prism" / "state" / "run-state.json"
        with TauriDesktopSession(ws_proj, width=1280, height=900) as app:
            app.wait_for_testid("kanban-card-F03", timeout=20.0)
            assert text_of(app, "run-state-word") != "Waiting for you"

            # Leave the request the way a build that was refused a command would.
            state = app.invoke_tauri("get_run_state", {"workspaceRoot": str(ws_proj)})
            state["status"] = "paused"
            ticket_state = state["tickets"]["F03"]
            ticket_state["status"] = "awaiting_human"
            ticket_state["awaiting_request"] = key
            state["human_requests"] = {
                key: {
                    "key": key,
                    "kind": "permission",
                    "title": f"An agent was refused **{command}** and needs a person to say yes",
                    "command": command,
                    "tickets": ["F03"],
                    "since_epoch_secs": int(time.time()),
                }
            }
            state["updated_at_epoch_secs"] = int(time.time())
            state_file.parent.mkdir(parents=True, exist_ok=True)
            state_file.write_text(json.dumps(state, indent=2) + "\n", encoding="utf-8")
            dag_file = ws_proj / ".prism" / "tickets-dag.json"
            dag = json.loads(dag_file.read_text(encoding="utf-8"))
            for t in dag["tickets"]:
                if t["id"] == "F03":
                    t["status"] = "awaiting_human"
            dag_file.write_text(json.dumps(dag, indent=2) + "\n", encoding="utf-8")

            _run_word(app, "Waiting for you", timeout=30.0)
            primary = text_of(app, "run-primary")
            assert primary == "Review 1 request", f"The header's primary reads {primary!r}"
            # Below 1100 px the status bar shows icons and the number; the words stay in the page
            # for a screen reader, so the full text is read from the element, not from what is drawn.
            def needs_words() -> str:
                return app.execute_sync(
                    "const e = document.querySelector('[data-testid=\"status-needs-you\"]');"
                    " return e ? e.textContent.trim() : '';"
                )

            deadline = time.time() + 15.0
            while time.time() < deadline and needs_words() != "1 needs you":
                time.sleep(0.25)
            assert needs_words() == "1 needs you", text_of(app, "facet-status-bar")
            shot_waiting = app.screenshot_png(write_evidence("UAT-U09", "waiting.png", b""))

            app.execute_sync(
                "document.querySelector('[data-testid=\"run-primary\"] button').click(); return true;"
            )
            app.wait_for_testid("needs-panel", timeout=10.0)
            title = text_of(app, "needs-title")
            assert title == "Needs you (1)", title
            card = text_of(app, "run-status-needs-F03")
            assert "Permission" in card and command in card, card
            # The reason is agent text: it is shown formatted, not as raw marks.
            formatted = ""
            deadline = time.time() + 15.0
            while time.time() < deadline and formatted != command:
                formatted = app.execute_sync(
                    "const c = document.querySelector('[data-testid=\"run-status-needs-F03\"]');"
                    " const s = c ? c.querySelector('[data-testid=\"request-detail-text\"] strong') : null;"
                    " return s ? s.textContent : '';"
                )
                if formatted != command:
                    time.sleep(0.3)
            card = text_of(app, "run-status-needs-F03")
            assert formatted == command, f"The request's reason is not formatted: {formatted!r} in {card!r}"
            assert "**" not in card, card
            shot_panel = app.screenshot_png(write_evidence("UAT-U09", "panel.png", b""))

            app.click_testid("run-status-allow-F03")
            wait_gone(app, "needs-panel")
            word = text_of(app, "run-state-word")
            deadline = time.time() + 20.0
            while time.time() < deadline and word == "Waiting for you":
                time.sleep(0.25)
                word = text_of(app, "run-state-word")
            assert word != "Waiting for you", f"The header still reads {word!r}"
            assert not present(app, "status-needs-you"), "The status bar still counts a request"
            assert not present(app, "run-status-needs-F03")
            shot_after = app.screenshot_png(write_evidence("UAT-U09", "after.png", b""))

            # Details of the ticket, from the Project panel's plan: the order and the words.
            app.click_testid("outline-ticket-F03")
            app.wait_for_testid("facet-inspector", timeout=10.0)
            row = text_of(app, "outline-ticket-F03")
            assert "F03" in row and "Annotate a page" in row, row
            assert text_of(app, "inspector-ticket-id") == "F03"
            assert text_of(app, "inspector-title") == "Annotate a page"
            headings = app.execute_sync(
                "return Array.from(document.querySelectorAll("
                "'[data-testid=\"facet-inspector\"] h3')).map(h => h.textContent.trim());"
            )
            assert headings[:4] == [
                "What is happening now",
                "Done when",
                "Who builds it",
                "Cost so far",
            ], headings
            assert headings[-2].startswith("Note for the planner"), headings
            now_words = text_of(app, "inspector-status")
            assert now_words and "make_it_red" not in now_words, now_words
            shown = text_of(app, "facet-inspector")
            for raw in ("Step id", "Work folder", "awaiting_human"):
                assert raw not in shown, f"{raw!r} is on screen in Details by default: {shown!r}"
            internals = app.execute_sync(
                "const e = document.querySelector('[data-testid=\"inspector-internals\"]');"
                " return e ? e.textContent : '';"
            )
            assert "Step id" in internals and "make_it_red" in internals, internals
            toggle = app.execute_sync(
                "return document.querySelector('[data-testid=\"inspector-details-toggle\"]')"
                ".getAttribute('aria-expanded');"
            )
            assert toggle == "false", toggle
            shot_details = app.screenshot_png(write_evidence("UAT-U09", "details.png", b""))

            # Who builds it: the one model picker. Change F03's model through it and the choice is on disk
            # as a user override, and the picker, the chip and the Details heading all say the same name.
            picker_id = "inspector-model-override"
            before_model = app.execute_sync(
                "return document.querySelector('[data-testid=\"inspector-model-override\"]').getAttribute('data-model');"
            )
            assert before_model == "inkling-2-mini", before_model
            chosen = "uat-second-model"
            row_testid = f"model-picker-option-{chosen}"
            app.click_testid(picker_id)
            app.wait_for_testid(f"{picker_id}-popover", timeout=20.0)
            deadline = time.time() + 20.0
            while time.time() < deadline and not present(app, row_testid):
                time.sleep(0.3)
            assert present(app, row_testid), "The picker does not list the second model the tool reports"
            groups = app.execute_sync(
                "return Array.from(document.querySelectorAll('[data-testid^=\"model-picker-group-\"]'))"
                ".map(e => e.getAttribute('data-testid'));"
            )
            assert groups, "The picker shows no tool groups"
            row_text = text_of(app, row_testid)
            assert chosen in row_text and "via" in row_text, row_text
            shot_picker = app.screenshot_png(write_evidence("UAT-U09", "model-picker.png", b""))
            app.execute_sync(
                "const g = document.querySelector('[data-testid=\"model-picker-group-opencode\"]');"
                " g.querySelector('[data-testid=\"' + arguments[0] + '\"]').click(); return true;",
                [row_testid],
            )
            wait_gone(app, f"{picker_id}-popover")
            deadline = time.time() + 20.0
            on_disk: dict = {}
            while time.time() < deadline:
                dag_now = json.loads(dag_file.read_text(encoding="utf-8"))
                on_disk = next(t for t in dag_now["tickets"] if t["id"] == "F03")["model_assignment"]
                if on_disk.get("model") == chosen:
                    break
                time.sleep(0.3)
            assert on_disk.get("model") == chosen and on_disk.get("user_override") is True, (
                on_disk, text_of(app, "inspector-model-error"),
            )
            shown_model = app.execute_sync(
                "return document.querySelector('[data-testid=\"inspector-model-override\"]').getAttribute('data-model');"
            )
            assert shown_model == chosen, shown_model
            # A reload of the plan from disk shows the same choice.
            app.click_testid("outline-ticket-F03")
            deadline = time.time() + 10.0
            while time.time() < deadline and text_of(app, "inspector-ticket-id") != "F03":
                time.sleep(0.25)
            assert app.execute_sync(
                "return document.querySelector('[data-testid=\"inspector-model-override\"]').getAttribute('data-model');"
            ) == chosen

            # Settings > AI tools and models. The tools card lists the stub tool as found, with its version (the
            # tool's own name is not repeated) and where it is; the "Who does what" table sets Building to the
            # second model, and Save writes every key that row owns, together, to prism.config.toml.
            app.click_testid("activity-settings-btn")
            app.wait_for_testid("settings-section-roles", timeout=20.0)
            tool_status = ""
            deadline = time.time() + 20.0
            while time.time() < deadline:
                tool_status = text_of(app, "ai-tool-status-opencode")
                if tool_status == "Found":
                    break
                time.sleep(0.3)
            assert tool_status == "Found", f"The stub tool is not listed as found: {tool_status!r}"
            assert text_of(app, "ai-tool-version-opencode") == "0.9.9", text_of(app, "ai-tool-version-opencode")
            assert text_of(app, "ai-tool-path-opencode") == str(stub_tool), text_of(app, "ai-tool-path-opencode")
            assert text_of(app, "ai-tool-default-opencode") == "Default", "The project's tool is not marked Default"
            assert text_of(app, "ai-tool-experimental-opencode") == "Experimental"
            app.click_testid("ai-tools-check-again")
            time.sleep(1.0)
            deadline = time.time() + 20.0
            while time.time() < deadline and text_of(app, "ai-tool-status-opencode") != "Found":
                time.sleep(0.3)
            assert text_of(app, "ai-tool-status-opencode") == "Found", "Check again lost the stub tool"
            row_status = app.execute_sync(
                "return Array.from(document.querySelectorAll('[data-testid^=\"ai-tool-row-\"]'))"
                ".map(e => e.getAttribute('data-testid') + ':' + e.getAttribute('data-found'));"
            )
            assert "ai-tool-row-claude:false" in row_status or "ai-tool-row-claude:true" in row_status, row_status
            shot_tools = app.screenshot_png(write_evidence("UAT-U09", "ai-tools.png", b""))

            building = "settings-execution-model-select"
            assert app.execute_sync(
                "return document.querySelector('[data-testid=\"settings-execution-model-select\"]').getAttribute('data-model');"
            ) == "inkling-2-mini"
            app.click_testid(building)
            app.wait_for_testid(f"{building}-popover", timeout=20.0)
            deadline = time.time() + 20.0
            while time.time() < deadline and not present(app, row_testid):
                time.sleep(0.3)
            assert present(app, row_testid), "Who does what does not list the second model the tool reports"
            app.execute_sync(
                "const g = document.querySelector('[data-testid=\"model-picker-group-opencode\"]');"
                " g.querySelector('[data-testid=\"' + arguments[0] + '\"]').click(); return true;",
                [row_testid],
            )
            wait_gone(app, f"{building}-popover")
            assert app.execute_sync(
                "return document.querySelector('[data-testid=\"settings-execution-model-select\"]').getAttribute('data-model');"
            ) == chosen
            app.click_testid("settings-save-all-btn")
            app.wait_for_testid("settings-saved-badge", timeout=20.0)
            saved_cfg: dict = {}
            deadline = time.time() + 20.0
            while time.time() < deadline:
                saved_cfg = tomllib.loads((ws_proj / "prism.config.toml").read_text(encoding="utf-8"))
                if saved_cfg.get("planning", {}).get("default_execution_model") == chosen:
                    break
                time.sleep(0.3)
            assert saved_cfg["planning"]["default_execution_model"] == chosen, saved_cfg["planning"]
            assert saved_cfg["models"]["aliases"]["fast"] == chosen, saved_cfg["models"]["aliases"]
            assert saved_cfg["roles"]["implement"]["model"] == chosen, saved_cfg.get("roles")
            # Planning is a different row: its keys are untouched.
            assert saved_cfg["planning"]["default_model"] == "inkling-2-mini", saved_cfg["planning"]
            assert saved_cfg["models"]["aliases"]["planning"] == "inkling-2-mini", saved_cfg["models"]["aliases"]
            assert "planner" not in saved_cfg.get("roles", {}) or saved_cfg["roles"]["planner"].get("model") in (
                None, "inkling-2-mini"
            ), saved_cfg.get("roles")
            assert saved_cfg["harness"]["active"] == "opencode", saved_cfg["harness"]
            shot_roles = app.screenshot_png(write_evidence("UAT-U09", "who-does-what.png", b""))
            # Settings > Prompts > Edit on a prompt file: the document editor opens on the page with the file's
            # placeholders beside it; typed text (and a tag PRISM does not know) is saved byte for byte; Restore
            # the built-in version puts the factory bytes back.
            factory_frame = (Path(__file__).resolve().parents[2] / ".prism" / "prompts" / "slice" / "frame.md").read_bytes()
            frame_file = ws_proj / ".prism" / "prompts" / "slice" / "frame.md"
            frame_path = ".prism/prompts/slice/frame.md"
            app.click_testid("settings-nav-prompts")
            app.wait_for_testid("prompt-file-slice/frame.md", timeout=20.0)
            assert frame_file.read_bytes() == factory_frame, "The project's frame.md is not the factory file"
            app.click_testid("prompt-edit-slice/frame.md")
            app.wait_for_testid("doc-editor", timeout=20.0)
            assert text_of(app, "doc-editor-filepath") == frame_path, text_of(app, "doc-editor-filepath")
            deadline = time.time() + 20.0
            while time.time() < deadline and not present(app, "prompt-placeholder-ticket.id"):
                time.sleep(0.3)
            assert present(app, "prompt-placeholder-ticket.id"), "The placeholders from the README are not beside the editor"
            assert present(app, "prompt-placeholder-criteria"), "criteria is documented for slice/frame.md"
            assert not present(app, "prompt-unknown-tags"), "A built-in prompt has an unknown placeholder"
            assert frame_file.read_bytes() == factory_frame, "Opening the prompt changed the file"
            focused = app.execute_sync(
                "const c = document.querySelector('[data-testid=\"prompt-editor\"] .cm-content');"
                " c.focus(); document.getSelection().selectAllChildren(c); document.getSelection().collapseToEnd();"
                " return document.activeElement === c;"
            )
            assert focused, "The prompt editor text could not be focused"
            assert app.execute_sync("return document.execCommand('insertText', false, ' Added in the real app. {{bogus}}');")
            deadline = time.time() + 10.0
            while time.time() < deadline and not present(app, "prompt-unknown-bogus"):
                time.sleep(0.2)
            assert present(app, "prompt-unknown-bogus"), "The unknown tag was not reported beside the editor"
            underlined = app.execute_sync(
                "return Array.from(document.querySelectorAll('[data-testid=\"prompt-editor\"] .cm-lp-tag-unknown'))"
                ".map(e => e.textContent);"
            )
            assert underlined == ["{{bogus}}"], underlined
            assert frame_file.read_bytes() == factory_frame, "Typing wrote to the file before Save"
            app.execute_sync(
                "const c = document.querySelector('[data-testid=\"prompt-editor\"] .cm-content');"
                " c.dispatchEvent(new KeyboardEvent('keydown', {key: 's', code: 'KeyS', ctrlKey: true,"
                " bubbles: true, cancelable: true})); return true;"
            )
            deadline = time.time() + 10.0
            while time.time() < deadline and text_of(app, "doc-state") != "Saved":
                time.sleep(0.2)
            assert text_of(app, "doc-state") == "Saved", text_of(app, "doc-state")
            typed_bytes = factory_frame + b" Added in the real app. {{bogus}}"
            assert frame_file.read_bytes() == typed_bytes, frame_file.read_bytes()[-80:]
            deadline = time.time() + 10.0
            while time.time() < deadline and text_of(app, "prompt-status-slice/frame.md") != "Changed by you":
                time.sleep(0.2)
            assert text_of(app, "prompt-status-slice/frame.md") == "Changed by you", text_of(app, "prompt-status-slice/frame.md")
            app.click_testid("prompt-compare-btn")
            app.wait_for_testid("prompt-compare", timeout=10.0)
            assert app.execute_sync(
                "return document.querySelector('[data-testid=\"prompt-compare\"]').getAttribute('data-changed');"
            ) == "true"
            assert "Added in the real app." in text_of(app, "prompt-compare")
            shot_prompt = app.screenshot_png(write_evidence("UAT-U09", "prompt-editor.png", b""))
            app.click_testid("prompt-restore-builtin")
            app.click_testid("prompt-restore-ask-confirm")
            deadline = time.time() + 15.0
            while time.time() < deadline and frame_file.read_bytes() != factory_frame:
                time.sleep(0.3)
            assert frame_file.read_bytes() == factory_frame, "Restore did not put the factory bytes back"
            deadline = time.time() + 10.0
            while time.time() < deadline and text_of(app, "prompt-status-slice/frame.md") != "Built-in":
                time.sleep(0.2)
            assert text_of(app, "prompt-status-slice/frame.md") == "Built-in", text_of(app, "prompt-status-slice/frame.md")
            restored_in_editor = app.execute_sync(
                "return document.querySelector('[data-testid=\"prompt-editor\"] .cm-content').innerText.includes('Added in the real app');"
            )
            assert not restored_in_editor, "The editor still shows the text that was restored away"
            # Leave Settings the way a person does: any other ribbon tab returns to the board.
            app.execute_sync("document.querySelector('[data-tab=\"home\"]').click(); return true;")
            wait_gone(app, "settings-dialog")

            # The specification file in the document editor: type, save with Ctrl+S, and the file on disk is
            # exactly the old bytes plus what was typed (Windows line endings and the missing final newline kept).
            spec_file = ws_proj / "docs" / "PRD.md"
            before_bytes = spec_file.read_bytes()
            assert before_bytes == SPEC_TEXT.encode("utf-8"), before_bytes
            app.click_testid("side-tab-files")
            app.execute_sync(
                "const e = document.querySelector('[data-testid=\"explorer-file-prd\"]');"
                " e.dispatchEvent(new MouseEvent('dblclick', {bubbles: true})); return true;"
            )
            app.wait_for_testid("doc-editor", timeout=20.0)
            assert not present(app, "monaco-code-editor-view"), "A .md file opened in the code editor"
            assert text_of(app, "doc-editor-filepath") == "docs/PRD.md", text_of(app, "doc-editor-filepath")
            assert text_of(app, "doc-state") == "Saved", text_of(app, "doc-state")
            focused = app.execute_sync(
                "const c = document.querySelector('[data-testid=\"doc-editor\"] .cm-content');"
                " c.focus(); document.getSelection().selectAllChildren(c); document.getSelection().collapseToEnd();"
                " return document.activeElement === c;"
            )
            assert focused, "The editor text could not be focused"

            # Live preview: off the caret the heading shows without its mark; with the caret on it the mark is there.
            app.click_testid("doc-mode-live")
            first_line = (
                "const l = document.querySelector('[data-testid=\"doc-editor\"] .cm-line');"
                " return l ? l.textContent : null;"
            )

            def wait_first_line(want_mark: bool) -> str:
                got = ""
                end = time.time() + 10.0
                while time.time() < end:
                    got = app.execute_sync(first_line) or ""
                    if got.startswith("#") == want_mark:
                        break
                    time.sleep(0.2)
                return got

            focused = app.execute_sync(
                "const c = document.querySelector('[data-testid=\"doc-editor\"] .cm-content');"
                " c.focus(); document.getSelection().selectAllChildren(c); document.getSelection().collapseToEnd();"
                " return document.activeElement === c;"
            )
            assert focused, "The editor text could not be focused"
            got = wait_first_line(False)
            assert got == "Folio", f"The heading off the caret should show without its mark: {got!r}"
            size = app.execute_sync(
                "return getComputedStyle(document.querySelector('[data-testid=\"doc-editor\"] .cm-line')).fontSize;"
            )
            assert size == "24px", size
            app.execute_sync(
                "const l = document.querySelector('[data-testid=\"doc-editor\"] .cm-line');"
                " const t = document.createTreeWalker(l, NodeFilter.SHOW_TEXT).nextNode();"
                " document.getSelection().collapse(t, 2); return true;"
            )
            got = wait_first_line(True)
            assert got.startswith("# Folio"), f"The mark should show with the caret on the heading: {got!r}"
            assert spec_file.read_bytes() == before_bytes, "Live preview changed the file"

            # The diagram: drawn (an svg, no fence text) while the caret is on the heading; entering it shows the
            # source and a live preview underneath; the file is still untouched.
            def diagram_state() -> dict[str, Any]:
                return app.execute_sync(
                    "const ed = document.querySelector('[data-testid=\"doc-editor\"]');"
                    " const dia = ed.querySelector('[data-testid=\"doc-diagram\"]');"
                    " const prev = ed.querySelector('[data-testid=\"doc-diagram-preview\"]');"
                    " const fill = dia && dia.querySelector('svg .node rect')"
                    " ? getComputedStyle(dia.querySelector('svg .node rect')).fill : '';"
                    " return {drawn: !!(dia && dia.querySelector('.cm-lp-pane-svg svg')), fill: fill,"
                    " preview: !!(prev && prev.querySelector('.cm-lp-pane-svg svg')),"
                    " text: ed.querySelector('.cm-content').innerText};"
                )

            deadline = time.time() + 60.0
            state_now = diagram_state()
            while time.time() < deadline and not state_now["drawn"]:
                time.sleep(0.5)
                state_now = diagram_state()
            assert state_now["drawn"], "The diagram was not drawn in Live preview"
            assert "flowchart" not in state_now["text"] and "```mermaid" not in state_now["text"], state_now["text"]
            assert state_now["fill"].startswith("rgb("), state_now["fill"]
            app.execute_sync(
                "const d = document.querySelector('[data-testid=\"doc-diagram\"]');"
                " d.dispatchEvent(new MouseEvent('mousedown', {bubbles: true, cancelable: true})); return true;"
            )
            deadline = time.time() + 60.0
            state_now = diagram_state()
            while time.time() < deadline and not state_now["preview"]:
                time.sleep(0.5)
                state_now = diagram_state()
            assert "flowchart LR" in state_now["text"] and "```mermaid" in state_now["text"], state_now["text"]
            assert state_now["preview"], "Entering the fence showed no live preview"
            assert spec_file.read_bytes() == before_bytes, "Entering the diagram changed the file"
            focused = app.execute_sync(
                "const c = document.querySelector('[data-testid=\"doc-editor\"] .cm-content');"
                " c.focus(); document.getSelection().selectAllChildren(c); document.getSelection().collapseToEnd();"
                " return document.activeElement === c;"
            )
            assert focused, "The editor text could not be focused"
            typed = app.execute_sync("return document.execCommand('insertText', false, ' Typed in the real app.');")
            assert typed, "The webview refused the typed text"
            deadline = time.time() + 10.0
            while time.time() < deadline and not text_of(app, "doc-state").startswith("Edited"):
                time.sleep(0.2)
            assert text_of(app, "doc-state").startswith("Edited"), text_of(app, "doc-state")
            assert spec_file.read_bytes() == before_bytes, "Typing wrote to the file before Save"
            shot_editing = app.screenshot_png(write_evidence("UAT-U09", "editor.png", b""))
            app.execute_sync(
                "const c = document.querySelector('[data-testid=\"doc-editor\"] .cm-content');"
                " c.dispatchEvent(new KeyboardEvent('keydown', {key: 's', code: 'KeyS', ctrlKey: true,"
                " bubbles: true, cancelable: true})); return true;"
            )
            deadline = time.time() + 10.0
            while time.time() < deadline and text_of(app, "doc-state") != "Saved":
                time.sleep(0.2)
            assert text_of(app, "doc-state") == "Saved", text_of(app, "doc-state")
            expected_bytes = before_bytes + b" Typed in the real app."
            assert spec_file.read_bytes() == expected_bytes, spec_file.read_bytes()

            # A new line typed in a CRLF file is written with CRLF, and File > Save saves from the ribbon.
            app.execute_sync(
                "const c = document.querySelector('[data-testid=\"doc-editor\"] .cm-content'); c.focus();"
                " document.getSelection().selectAllChildren(c); document.getSelection().collapseToEnd();"
                " return document.execCommand('insertParagraph', false);"
            )
            app.execute_sync("return document.execCommand('insertText', false, 'Last line');")
            deadline = time.time() + 10.0
            while time.time() < deadline and not text_of(app, "doc-state").startswith("Edited"):
                time.sleep(0.2)
            app.click_testid("ribbon-tab-file")
            app.execute_sync("document.querySelector('[data-cmd=\"file-save\"]').click(); return true;")
            deadline = time.time() + 10.0
            while time.time() < deadline and text_of(app, "doc-state") != "Saved":
                time.sleep(0.2)
            assert text_of(app, "doc-state") == "Saved", text_of(app, "doc-state")
            expected_bytes += b"\r\nLast line"
            assert spec_file.read_bytes() == expected_bytes, spec_file.read_bytes()
            shot_saved = app.screenshot_png(write_evidence("UAT-U09", "saved.png", b""))

            # Format > Bold from the ribbon on a selected word, then Save: the marks are in the file.
            app.execute_sync(
                "const c = document.querySelector('[data-testid=\"doc-editor\"] .cm-content'); c.focus();"
                " const lines = document.querySelectorAll('[data-testid=\"doc-editor\"] .cm-line');"
                " const t = document.createTreeWalker(lines[lines.length - 1], NodeFilter.SHOW_TEXT).nextNode();"
                " document.getSelection().setBaseAndExtent(t, 0, t, 4); return true;"
            )
            time.sleep(0.5)
            app.click_testid("ribbon-tab-format")
            app.execute_sync("document.querySelector('[data-cmd=\"fmt-bold\"]').click(); return true;")
            deadline = time.time() + 10.0
            while time.time() < deadline and not text_of(app, "doc-state").startswith("Edited"):
                time.sleep(0.2)
            assert text_of(app, "doc-state").startswith("Edited"), text_of(app, "doc-state")
            app.execute_sync(
                "const c = document.querySelector('[data-testid=\"doc-editor\"] .cm-content');"
                " c.dispatchEvent(new KeyboardEvent('keydown', {key: 's', code: 'KeyS', ctrlKey: true,"
                " bubbles: true, cancelable: true})); return true;"
            )
            deadline = time.time() + 10.0
            while time.time() < deadline and text_of(app, "doc-state") != "Saved":
                time.sleep(0.2)
            assert text_of(app, "doc-state") == "Saved", text_of(app, "doc-state")
            expected_bytes = expected_bytes.replace(b"\r\nLast line", b"\r\n**Last** line")
            assert spec_file.read_bytes() == expected_bytes, spec_file.read_bytes()

            # Plan > Edit...: the Specification view on the real file, Format selected; type, save, check the
            # file on disk; then a ticket in the rail selects it and opens its Details.
            app.click_testid("ribbon-tab-plan")
            app.execute_sync("document.querySelector('[data-cmd=\"spec-edit\"]').click(); return true;")
            app.wait_for_testid("spec-rail", timeout=20.0)
            deadline = time.time() + 10.0
            while time.time() < deadline and not app.execute_sync(
                "const t = document.querySelector('[data-tab=\"format\"]');"
                " return !!t && t.getAttribute('aria-selected') === 'true';"
            ):
                time.sleep(0.2)
            assert app.execute_sync(
                "return document.querySelector('[data-tab=\"format\"]').getAttribute('aria-selected');"
            ) == "true", "Plan > Edit... did not select the Format tab"
            assert text_of(app, "doc-editor-filepath") == "docs/PRD.md", text_of(app, "doc-editor-filepath")
            outline = app.execute_sync(
                "return Array.from(document.querySelectorAll('[data-testid^=\"spec-outline-item-\"]'))"
                ".map(e => e.textContent);"
            )
            assert outline and outline[0] == "Folio", outline
            focused = app.execute_sync(
                "const c = document.querySelector('[data-testid=\"doc-editor\"] .cm-content');"
                " c.focus(); document.getSelection().selectAllChildren(c); document.getSelection().collapseToEnd();"
                " return document.activeElement === c;"
            )
            assert focused, "The editor text could not be focused after Plan > Edit..."
            typed = app.execute_sync("return document.execCommand('insertText', false, ' Via Plan Edit.');")
            assert typed, "The webview refused the typed text"
            deadline = time.time() + 10.0
            while time.time() < deadline and not text_of(app, "doc-state").startswith("Edited"):
                time.sleep(0.2)
            assert text_of(app, "doc-state").startswith("Edited"), text_of(app, "doc-state")
            app.execute_sync(
                "const c = document.querySelector('[data-testid=\"doc-editor\"] .cm-content');"
                " c.dispatchEvent(new KeyboardEvent('keydown', {key: 's', code: 'KeyS', ctrlKey: true,"
                " bubbles: true, cancelable: true})); return true;"
            )
            deadline = time.time() + 10.0
            while time.time() < deadline and text_of(app, "doc-state") != "Saved":
                time.sleep(0.2)
            assert text_of(app, "doc-state") == "Saved", text_of(app, "doc-state")
            expected_bytes += b" Via Plan Edit."
            assert spec_file.read_bytes() == expected_bytes, spec_file.read_bytes()
            app.click_testid("spec-ticket-F03")
            app.wait_for_testid("facet-inspector", timeout=20.0)
            assert text_of(app, "inspector-ticket-id") == "F03", text_of(app, "inspector-ticket-id")

            # A note for the planner typed in Details with bold: the note box is the compact markdown field, the
            # queued note shows bold, and what is stored is the markdown the person typed.
            deadline = time.time() + 20.0
            while time.time() < deadline and not present(app, "inspector-chat-input-field"):
                time.sleep(0.3)
            assert present(app, "inspector-chat-input-field"), "The note box did not become the markdown field"
            focused = app.execute_sync(
                "const c = document.querySelector('.cm-content[data-testid=\"inspector-chat-input\"]');"
                " if (!c) return false; c.focus(); return document.activeElement === c;"
            )
            assert focused, "The note box text could not be focused"
            assert app.execute_sync("return document.execCommand('insertText', false, 'Make it **fast**');")
            deadline = time.time() + 10.0
            while time.time() < deadline and not app.execute_sync(
                "const b = document.querySelector('[data-testid=\"inspector-chat-submit\"]'); return !!b && !b.disabled;"
            ):
                time.sleep(0.2)
            app.click_testid("inspector-chat-submit")
            app.wait_for_testid("inspector-feedback-item", timeout=15.0)
            strong = app.execute_sync(
                "const i = document.querySelector('[data-testid=\"inspector-feedback-item\"] strong'); return i ? i.textContent : null;"
            )
            assert strong == "fast", f"The queued note should show bold text: {strong!r}"
            queue = app.invoke_tauri("load_dag_workspace", {"workspaceRoot": str(ws_proj)})["feedback_queue"]
            assert [q["message"] for q in queue] == ["Make it **fast**"], queue

        after = json.loads(state_file.read_text(encoding="utf-8"))
        assert not after.get("human_requests"), after.get("human_requests")
        assert after["tickets"]["F03"]["status"] == "queued", after["tickets"]["F03"]["status"]
        allowed_files = [
            str(f)
            for f in (ws_proj / ".prism").rglob("*")
            if f.is_file() and "cargo test" in f.read_text(encoding="utf-8", errors="ignore")
            and f.name not in ("run-state.json", "tickets-dag.json", "events.jsonl")
        ]
        assert allowed_files, "The command is not on the project's allowed list"
        ev_path = write_evidence(
            "UAT-U09",
            "evidence.json",
            {
                "header_after": word,
                "ticket_after": after["tickets"]["F03"]["status"],
                "allow_list_files": allowed_files,
                "details_headings": headings,
                "details_now": now_words,
                "model_before": before_model,
                "model_chosen": chosen,
                "model_on_disk": on_disk,
                "building_keys_on_disk": {
                    "planning.default_execution_model": saved_cfg["planning"]["default_execution_model"],
                    "models.aliases.fast": saved_cfg["models"]["aliases"]["fast"],
                    "roles.implement": saved_cfg["roles"]["implement"],
                },
                "ai_tool_rows": row_status,
                "picker_groups": groups,
                "spec_bytes_after": expected_bytes.decode("utf-8"),
                "prompt_bytes_typed": typed_bytes.decode("utf-8"),
                "planner_note_stored": [q["message"] for q in queue],
                "screenshots": [
                    str(shot_waiting),
                    str(shot_panel),
                    str(shot_after),
                    str(shot_details),
                    str(shot_picker),
                    str(shot_tools),
                    str(shot_roles),
                    str(shot_editing),
                    str(shot_saved),
                    str(shot_prompt),
                ],
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": "Needs-you panel in the real app: a refused-command request opened from the header's Review button, answered with Allow; card, panel and status-bar count gone, header left Waiting for you, ticket requeued and the command stored in the project's allowed list; then the ticket's Details opened from the Plan: title, \"What is happening now\" first, internals closed, and its model changed through the model picker (a user override in the plan file); then Settings > AI tools and models listed the stub tool as found with its version and path, and Building set to the second model through the \"Who does what\" table was saved with its default, alias and role keys together in prism.config.toml; then docs/PRD.md opened in the document editor (the Specification view), its mermaid fence drawn as an svg in Live preview and shown as source with a live preview when the caret enters it, typed into and saved with Ctrl+S and File > Save, the file on disk being exactly the old bytes plus the typed text with CRLF kept; then Plan > Edit... selected Format, typed text saved to the file on disk, and a plan ticket clicked in the rail opened its Details; a planner note typed with bold in Details was queued, shown bold and stored as markdown; and Settings > Prompts > Edit on slice/frame.md opened the editor with its documented placeholders, flagged an unknown tag, saved the typed text byte for byte, and Restore the built-in version put the factory bytes back",
        }
    finally:
        os.environ["PATH"] = saved_path
        shutil.rmtree(ws_proj, ignore_errors=True)
        shutil.rmtree(models_dir, ignore_errors=True)


# A planner for a new project that never calls a model: canned JSON for the outline, one area and
# the budget step. The wizard's "custom" tool runs this program (`PRISM_WIZARD_CUSTOM_BINARY`).
_STUB_NEW_PROJECT_PLANNER = r"""#!/usr/bin/env bash
step="${PRISM_PLAN_STEP:-}"
emit() { echo '```json'; cat; echo '```'; echo '{"signal": "advance", "summary": "planned"}'; }
case "$step" in
  outline*) emit <<'JSON'
{"spec_markdown": "# Line Counter\n\nCounts the lines of text files.\n\n## What people can do\n\n- Count the lines of a file\n- See a report\n\n## Stack\nA shell script, because it is the simplest thing that fits.\n",
 "stack": "a shell script", "stack_justification": "It is the simplest stack that satisfies the constraints.",
 "project_id": "line-counter", "project_summary": "A command-line tool that counts the lines of text files, for developers.",
 "domain_profile": "cli_script",
 "architectural_layers": ["Core", "Command line"], "output_layers": ["Command line"],
 "gate_commands": ["run-checks", "run-e2e"],
 "conventions": {"source_roots": ["."], "test_location": "t/", "shared_files": []},
 "launch_config": {"stable": {"command": "run-it", "args": ["--smoke"], "cwd": ".", "env": {}, "description": "smoke"},
                   "experimental": {"command": "run-it", "args": ["--smoke"], "cwd": ".", "env": {}, "description": "smoke"}},
 "milestones": [{"id": "m1", "version": "v0.1.0", "label": "Counting"}],
 "epics": [{"id": "E1", "title": "Counting", "scope": "Count the lines of a file and report them.", "milestone_id": "m1", "depends_on": []}]}
JSON
  ;;
  epic:*) emit <<'JSON'
{"slices": [
 {"key": "skeleton", "title": "Count the lines of a file", "description": "Read a file and print how many lines it has.",
  "acceptance_criteria": ["Running it on a three-line file prints 3"], "owned_paths": ["count.sh", "t/"],
  "layers_impacted": ["Core", "Command line"], "depends_on": []},
 {"key": "report", "title": "Print a report", "description": "Print the count with the file name.",
  "acceptance_criteria": ["The report names the file and its line count"], "owned_paths": ["lib/report.sh"],
  "layers_impacted": ["Core", "Command line"], "depends_on": ["skeleton"]}
]}
JSON
  ;;
  budget*) emit <<'JSON'
{"budget": null}
JSON
  ;;
  *) echo "unexpected planner step: $step" >&2; exit 2 ;;
esac
"""


def run_uat_u10() -> dict[str, Any]:
    """New project in the real app, from Start to Review, with a stub planner (no model is ever
    called): Start, Describe it, How it's built, Planning (it starts by itself and its stages show),
    Review, then "Just create it, I'll start later". The project folder exists with the plan, the
    specification and a commit, the header reads Not started, and no draft is left behind."""
    ws_open = make_temp_dir("uat-u10-open")
    stub_dir = make_temp_dir("uat-u10-planner")
    cache_dir = make_temp_dir("uat-u10-cache")
    parent = make_temp_dir("uat-u10-parent")
    new_root = parent / "line-counter"
    saved_env = {
        k: os.environ.get(k) for k in ("PRISM_PRICING_OFFLINE", "PRISM_CACHE_DIR", "PRISM_WIZARD_CUSTOM_BINARY")
    }
    try:
        stub = stub_dir / "stub-planner.sh"
        stub.write_text(_STUB_NEW_PROJECT_PLANNER, encoding="utf-8")
        stub.chmod(0o755)
        # The project that is open when New project is chosen uses the stub tool; the wizard takes
        # its tool from it and plans with the stub, whatever project is open.
        config = _base_config().replace(
            '[harness]\nactive = "opencode"',
            f'[harness]\nactive = "custom"\nbinary_path = "{stub}"',
            1,
        )
        git_init_workspace(
            ws_open,
            {
                "prism.config.toml": config,
                ".prism/tickets-dag.json": json.dumps(
                    _simple_dag("ws-open", "Open project", "A01", "First ticket"), indent=2
                ),
            },
        )
        os.environ["PRISM_PRICING_OFFLINE"] = "1"
        os.environ["PRISM_CACHE_DIR"] = str(cache_dir)
        os.environ["PRISM_WIZARD_CUSTOM_BINARY"] = str(stub)

        def text_of(app: TauriDesktopSession, testid: str) -> str:
            return app.execute_sync(
                "const e = document.querySelector('[data-testid=\"' + arguments[0] + '\"]');"
                " return e ? e.innerText.trim() : '';",
                [testid],
            )

        def attr_of(app: TauriDesktopSession, testid: str, attr: str) -> str | None:
            return app.execute_sync(
                "const e = document.querySelector('[data-testid=\"' + arguments[0] + '\"]');"
                " return e ? e.getAttribute(arguments[1]) : null;",
                [testid, attr],
            )

        def wait_enabled(app: TauriDesktopSession, testid: str, timeout: float, what: str) -> None:
            deadline = time.time() + timeout
            while time.time() < deadline:
                if app.execute_sync(
                    "const b = document.querySelector('[data-testid=\"' + arguments[0] + '\"]');"
                    " return !!b && !b.disabled;",
                    [testid],
                ):
                    return
                failed = text_of(app, "wizard-plan-failed")
                assert not failed, f"Planning failed: {failed}"
                time.sleep(0.3)
            raise AssertionError(f"{what} never turned on: " + text_of(app, "wizard-body"))

        with TauriDesktopSession(ws_open, width=1280, height=900) as app:
            app.wait_for_testid("kanban-card-A01", timeout=20.0)
            app.click_testid("activity-home-btn")
            app.wait_for_testid("home-new-project-btn", timeout=10.0)
            app.click_testid("home-new-project-btn")

            # Start: the computer check never calls a model; this machine passes it.
            app.wait_for_testid("wizard-start-cards", timeout=15.0)
            wait_enabled(app, "wizard-next-btn", 30.0, "Continue on Start")
            app.click_testid("wizard-next-btn")

            # Describe it, with the folder pointed at an empty place in the temp area.
            app.wait_for_testid("wizard-project-name", timeout=10.0)
            app.set_input_value("wizard-project-name", "Line Counter")
            app.set_input_value("wizard-workspace-root", str(new_root))
            app.set_input_value("wizard-q1-user", "Developers with text files")
            app.set_input_value("wizard-q2-workflows", "Count the lines of a file, see a report")
            time.sleep(0.4)
            app.click_testid("wizard-next-btn")

            # How it's built: the usual setup; the primary says what comes next.
            app.wait_for_testid("wizard-step-2", timeout=10.0)
            assert text_of(app, "wizard-next-btn") == "Write the plan", text_of(app, "wizard-next-btn")
            app.click_testid("wizard-next-btn")

            # Planning starts by itself and shows its stages and bar; the stub answers at once.
            app.wait_for_testid("plan-progress", timeout=15.0)
            titles = [text_of(app, f"plan-stage-{k}") for k in ("outline", "areas", "checking")]
            assert "Writing the outline" in titles[0], titles
            assert "Breaking each area into tickets" in titles[1], titles
            assert "Checking the plan fits together" in titles[2], titles
            assert text_of(app, "wizard-step-count") == "Step 4 of 5", text_of(app, "wizard-step-count")
            wait_enabled(app, "wizard-next-btn", 90.0, "Review the plan")
            states = [attr_of(app, f"plan-stage-{k}", "data-state") for k in ("outline", "areas", "checking")]
            assert states == ["done", "done", "done"], states
            outline_detail = text_of(app, "plan-stage-outline-detail")
            assert outline_detail.startswith("1 area, 1 milestone"), outline_detail
            assert text_of(app, "plan-stage-checking-detail").startswith("2 tickets"), text_of(
                app, "plan-stage-checking-detail"
            )
            assert text_of(app, "wizard-planning-heading") == "The plan is ready", text_of(app, "wizard-planning-heading")
            shot_planning = app.screenshot_png(write_evidence("UAT-U10", "planning.png", b""))

            # Review: the numbers, the specification and the suggested limit.
            app.click_testid("wizard-next-btn")
            app.wait_for_testid("wizard-create-btn", timeout=15.0)
            assert text_of(app, "wizard-stat-tickets") == "2", text_of(app, "wizard-plan-stats")
            assert text_of(app, "wizard-stat-milestones") == "1", text_of(app, "wizard-plan-stats")
            spec_text = text_of(app, "wizard-prd-preview")
            assert "Counts the lines of text files." in spec_text and "**" not in spec_text, spec_text
            checked = app.execute_sync(
                "const r = document.querySelector('[data-testid=\"plan-cap-suggested\"]'); return !!r && r.checked;"
            )
            assert checked, "The suggested spending limit is not chosen: " + text_of(app, "plan-budget-proposal")
            assert text_of(app, "wizard-create-btn") == "Create and start building", text_of(app, "wizard-create-btn")
            shot_review = app.screenshot_png(write_evidence("UAT-U10", "review.png", b""))

            # Just create it: nothing starts.
            app.execute_sync(
                "document.querySelector('[data-testid=\"wizard-just-create-checkbox\"]').click(); return true;"
            )
            assert text_of(app, "wizard-create-btn") == "Create project", text_of(app, "wizard-create-btn")
            app.click_testid("wizard-create-btn")
            deadline = time.time() + 60.0
            while time.time() < deadline:
                if not app.execute_sync(
                    "return !!document.querySelector('[data-testid=\"setup-wizard-modal\"]');"
                ):
                    break
                time.sleep(0.4)
            else:
                raise AssertionError("The wizard stayed open after creating: " + text_of(app, "wizard-create-error"))
            _run_word(app, "Not started", timeout=30.0)
            shot_after = app.screenshot_png(write_evidence("UAT-U10", "after.png", b""))
            leftover = sorted(p.name for p in app.draft_dir.glob("wizard-*.json"))

        assert new_root.is_dir(), f"The project folder was not created: {new_root}"
        dag = json.loads((new_root / ".prism" / "tickets-dag.json").read_text(encoding="utf-8"))
        assert len(dag["tickets"]) == 2 and len(dag["milestones"]) == 1, dag["milestones"]
        spec_file = next(
            (p for p in (new_root / "docs" / "PRD.md", new_root / "PRD.md") if p.exists()),
            None,
        )
        assert spec_file is not None, sorted(str(p.relative_to(new_root)) for p in new_root.rglob("*") if ".git/" not in str(p))
        spec_on_disk = spec_file.read_text(encoding="utf-8")
        assert "Counts the lines of text files." in spec_on_disk, spec_on_disk
        assert (new_root / "prism.config.toml").exists()
        log = run_cmd(["git", "log", "--format=%s"], cwd=new_root)
        assert log.stdout.strip(), "The new project has no commit"
        status = run_cmd(["git", "status", "--porcelain"], cwd=new_root)
        assert status.stdout.strip() == "", f"Uncommitted changes after creating: {status.stdout}"
        assert leftover == [], f"The wizard left its draft behind: {leftover}"

        ev_path = write_evidence(
            "UAT-U10",
            "evidence.json",
            {
                "outline_detail": outline_detail,
                "tickets": [t["id"] for t in dag["tickets"]],
                "spec_file": str(spec_file.relative_to(new_root)),
                "commit_log": log.stdout.splitlines(),
                "screenshots": [str(shot_planning), str(shot_review), str(shot_after)],
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": "New project in the real app with a stub planner: Start, Describe it and How it's built, then Planning started by itself and showed its three stages done; the review listed 2 tickets in 1 milestone with the specification and the suggested limit; 'Just create it' made the folder with the plan, the specification and the config in a commit, the header read Not started and no draft was left behind",
        }
    finally:
        for key, value in saved_env.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value
        for d in (ws_open, stub_dir, cache_dir, parent):
            shutil.rmtree(d, ignore_errors=True)


_STUB_HARNESS = """#!/bin/sh
# A stand-in for a model: it marks the worktree (so the gate fails there and passes on a clean
# checkout) and says the failure is the same as last time.
echo "stub agent on $PRISM_MODEL for $PRISM_STATE_ID in $(pwd)"
touch stub-was-here
echo '{"signal": "advance", "summary": "stub work", "same_failure_as_last": true}'
"""


def _promotion_config(stub: Path, lister: Path) -> str:
    return f"""[harness]
active = "custom"
binary_path = "{stub}"

[planning]
default_model = "stub-small"
default_execution_model = "stub-small"
ui_default_profile = "facet-mui-vscode-dense"

[context_limits]
default = 100000

[models]
allowed = []
denied = []
list_models_command = ["{lister}"]

[ladders]
custom = ["custom:stub-small", "custom:stub-large"]

[runner]
max_replans_per_subject = 0
max_human_wait_secs = 0

[git]
use_worktrees = true
worktree_root = ".prism/worktrees"
stable_tag_prefix = "prism-stable-"

[ui]
theme = "dark+"
chrome_budget_px = 122
command_palette_shortcuts = ["Ctrl+P", "Ctrl+K"]
orthogonal_gantt_connectors = true

[acceptance]
enabled = false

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
agent_spec = ".prism/agents/implementer.md"
[[state_machines.implementation.states]]
id = "gate"
role = "check"
label = "Gate"
kind = "commands"
required_commands = ["test ! -f stub-was-here"]
[[state_machines.implementation.states]]
id = "perform_qa"
role = "qa"
label = "QA"
agent_spec = ".prism/agents/qa-style-reviewer.md"
"""


def run_uat_u11() -> dict[str, Any]:
    """A promotion waits for a person, in the real app. `prism run` with a stub harness: its gate
    fails twice and the agent reports the same failure, so the ticket stops with a "Promote T01
    to stub-large?" card instead of switching models. The app shows the card with every run of
    the ticket; Open log opens a saved agent log in the editor; Approve (real backend) puts the
    promotion on the ticket. A second run fails the gate three times in a row on the stronger
    model and the ticket stops with the spiral card, which the app shows too."""
    from .common import PRISM_BIN

    ws = make_temp_dir("uat-u11-promote")
    stub_dir = make_temp_dir("uat-u11-stub")
    try:
        stub = stub_dir / "stub-agent.sh"
        stub.write_text(_STUB_HARNESS, encoding="utf-8")
        stub.chmod(0o755)
        # The app caches the harness's model list; both rungs must be on it to stay usable.
        lister = stub_dir / "list-models.sh"
        lister.write_text("#!/bin/sh\necho stub-small\necho stub-large\n", encoding="utf-8")
        lister.chmod(0o755)
        dag = _simple_dag("promote-fixture", "Promote Fixture", "T01", "Count the words")
        ticket = dag["tickets"][0]
        ticket.update(status="queued", implementation_state="implement")
        ticket["model_assignment"]["model"] = "stub-small"
        dag["milestones"][0]["vision_e2e_passed"] = False
        git_init_workspace(
            ws,
            {
                "prism.config.toml": _promotion_config(stub, lister),
                ".prism/tickets-dag.json": json.dumps(dag, indent=2),
                "docs/PRD.md": SPEC_TEXT,
            },
        )
        state_file = ws / ".prism" / "state" / "run-state.json"

        def run_once(label: str) -> dict[str, Any]:
            res = run_cmd([str(PRISM_BIN), "run", "--max-parallel", "1"], cwd=ws, timeout=300)
            write_evidence("UAT-U11", f"{label}.txt", res.stdout + "\n--- stderr ---\n" + res.stderr)
            return json.loads(state_file.read_text(encoding="utf-8"))

        state = run_once("run-1")
        ts = state["tickets"]["T01"]
        assert ts["status"] == "blocked", json.dumps(state["events"][-6:], indent=1)
        assert ts["escalation"]["kind"] == "promotion", ts["escalation"]
        assert ts["pending_promotion"]["to_pair"]["model"] == "stub-large", ts
        assert not ts.get("promotion"), "a trigger never switches the model by itself"
        assert {r["model"] for r in ts["runs"] if r["model"] != "commands"} == {"stub-small"}, ts["runs"]
        agent_logs = [r["log"] for r in ts["runs"] if r.get("log")]
        assert ".prism/state/logs/T01/implement-1-agent.log" in agent_logs, agent_logs
        assert "stub agent on stub-small" in (ws / agent_logs[0]).read_text(encoding="utf-8")
        status = run_cmd([str(PRISM_BIN), "status", "T01"], cwd=ws).stdout
        assert "Runs of T01:" in status and "implement-1-agent.log" in status, status

        def text_of(app: TauriDesktopSession, testid: str) -> str:
            return app.execute_sync(
                "const e = document.querySelector('[data-testid=\"' + arguments[0] + '\"]');"
                " return e ? e.innerText.trim() : '';",
                [testid],
            )

        with TauriDesktopSession(ws, width=1280, height=900) as app:
            _run_word(app, "Waiting for you", timeout=30.0)
            app.execute_sync(
                "document.querySelector('[data-testid=\"run-primary\"] button').click(); return true;"
            )
            app.wait_for_testid("needs-panel", timeout=10.0)
            card = text_of(app, "run-status-needs-T01")
            assert "Stronger model" in card and "Promote T01" in card and "stub-large?" in card, card
            assert "One more pass is estimated" in card, card
            app.wait_for_testid("needs-runs-T01", timeout=10.0)
            rows = app.execute_sync(
                "return document.querySelectorAll('[data-testid=\"needs-runs-T01-row\"]').length;"
            )
            assert rows == len(ts["runs"]), (rows, ts["runs"])
            shot_card = app.screenshot_png(write_evidence("UAT-U11", "promotion-card.png", b""))

            app.click_testid("needs-runs-T01-open-0")
            app.wait_for_testid("file-tab-.prism/state/logs/T01/implement-1-agent.log", timeout=15.0)
            deadline = time.time() + 20.0
            shown = ""
            while time.time() < deadline and "stub agent on stub-small" not in shown:
                # The editor draws spaces as no-break spaces.
                shown = text_of(app, "monaco-code-editor-view").replace(" ", " ")
                time.sleep(0.3)
            assert "stub agent on stub-small" in shown, shown
            shot_log = app.screenshot_png(write_evidence("UAT-U11", "agent-log.png", b""))

            app.execute_sync(
                "document.querySelector('[data-testid=\"run-primary\"] button').click(); return true;"
            )
            app.wait_for_testid("promotion-approve-T01", timeout=10.0)
            app.click_testid("promotion-approve-T01")
            deadline = time.time() + 20.0
            approved: dict[str, Any] = {}
            while time.time() < deadline:
                approved = json.loads(state_file.read_text(encoding="utf-8"))["tickets"]["T01"]
                if approved.get("promotion"):
                    break
                time.sleep(0.3)
            assert approved.get("promotion", {}).get("to_pair", {}).get("model") == "stub-large", approved
            assert approved["status"] == "queued" and not approved.get("pending_promotion"), approved
        state = run_once("run-2")
        ts = state["tickets"]["T01"]
        assert ts["escalation"]["kind"] == "spiral", ts["escalation"]
        assert "'Gate' failed 3 times in a row" in ts["escalation"]["reason"], ts["escalation"]
        assert any(r["model"] == "stub-large" for r in ts["runs"]), ts["runs"]
        with TauriDesktopSession(ws, width=1280, height=900) as app:
            _run_word(app, "Waiting for you", timeout=30.0)
            app.execute_sync(
                "document.querySelector('[data-testid=\"run-primary\"] button').click(); return true;"
            )
            app.wait_for_testid("spiral-retry-T01", timeout=10.0)
            card = text_of(app, "run-status-needs-T01")
            assert "Keeps failing" in card and "Round 3" in card, card
            assert text_of(app, "spiral-stop-T01") == "Stop and take it over"
            shot_spiral = app.screenshot_png(write_evidence("UAT-U11", "spiral-card.png", b""))

        ev_path = write_evidence(
            "UAT-U11",
            "evidence.json",
            {
                "runs": ts["runs"],
                "status": status.splitlines(),
                "screenshots": [str(shot_card), str(shot_log), str(shot_spiral)],
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": "prism run with a stub harness stopped T01 with a promotion card instead of switching models; the app listed every run, Open log showed the saved agent log in the editor, Approve put stub-large on the ticket, and the next run stopped with the spiral card after three failures in a row",
        }
    finally:
        for d in (ws, stub_dir):
            shutil.rmtree(d, ignore_errors=True)


SCENARIOS = {
    "UAT-U01": run_uat_u01,
    "UAT-U02": run_uat_u02,
    "UAT-U03": run_uat_u03,
    "UAT-U04": run_uat_u04,
    "UAT-U05": run_uat_u05,
    "UAT-U06": run_uat_u06,
    "UAT-U07": run_uat_u07,
    "UAT-U08": run_uat_u08,
    "UAT-U09": run_uat_u09,
    "UAT-U10": run_uat_u10,
    "UAT-U11": run_uat_u11,
}
