#!/usr/bin/env python3
"""Phase 3 smoke test of the real compiled desktop app.

Drives `target/release/prism-desktop` through tauri-driver on Xvfb against a temporary workspace
with a small hand-written DAG, board entries and run state. No agent runs: the workspace's harness
is `custom` with `/bin/false`. Opens every new view, posts a comment, changes an assignee, resolves
a "needs you" ticket and saves screenshots under `.prism/uat-results/phase3-smoke/`.

Usage: python3 scripts/uat/phase3_smoke.py [--workspace-parent <dir>]
"""

from __future__ import annotations

import argparse
import json
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))

from scripts.uat.common import (  # noqa: E402
    RESULTS_ROOT,
    TauriDesktopSession,
    git_init_workspace,
)

OUT = RESULTS_ROOT / "phase3-smoke"

CONFIG = """
[harness]
active = "custom"
binary_path = "/bin/false"
claude_permission_mode = "acceptEdits"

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
agent_spec = ".prism/agents/discovery-grill-me.md"

[state_machines.implementation]
policy = "back_any_forward_one"

[[state_machines.implementation.states]]
id = "implement"
role = "implement"
label = "Implement + E2E tests"
agent_spec = ".prism/agents/e2e-implementer.md"

[[state_machines.implementation.states]]
id = "perform_qa"
role = "qa"
label = "QA"
agent_spec = ".prism/agents/e2e-qa-reviewer.md"
model = "planning"
required_commands = ["./check.sh"]

[[state_machines.implementation.states]]
id = "vision_e2e"
role = "milestone_e2e"
label = "Milestone E2E"
agent_spec = ".prism/agents/vision-e2e.md"
"""


def ticket(tid, title, status, deps=(), assignee="model", criteria=(), paths=()):
    return {
        "id": tid,
        "title": title,
        "description": f"{title}.",
        "status": status,
        "depends_on": list(deps),
        "layers_impacted": ["Core", "Command line"],
        "implementation_state": "implement",
        "model_assignment": {
            "model": "small-model",
            "rationale": "Small slice for the fast model.",
            "user_override": False,
            "context_tokens": 0,
        },
        "worktree_branch": f"prism/{tid.lower()}",
        "milestone_id": "m1",
        "assignee": assignee,
        "acceptance_criteria": list(criteria),
        "owned_paths": list(paths),
    }


DAG = {
    "project_id": "line-counter",
    "project_name": "Line Counter",
    "domain_profile": "cli_script",
    "architectural_layers": ["Core", "Command line"],
    "output_layers": ["Command line"],
    "tickets": [
        ticket("T01", "Walking skeleton: count lines of one file", "verified",
               criteria=["`count notes.txt` prints the number of lines"], paths=["count.pl", "t/"]),
        ticket("T02", "Report a missing file clearly", "in_qa", deps=["T01"],
               criteria=["A missing file prints an error and exits 2"], paths=["lib/errors.pl"]),
        ticket("T03", "Write the usage text", "awaiting_human", deps=["T01"], assignee="human",
               criteria=["`count --help` prints the usage text"], paths=["lib/usage.pl"]),
        ticket("T04", "Count words as well as lines", "blocked", deps=["T01"],
               criteria=["`count -w notes.txt` prints the number of words"], paths=["lib/words.pl"]),
        ticket("T05", "Support many files and totals", "superseded", deps=["T01"],
               criteria=["Totals are printed"], paths=["lib/multi.pl"]),
        ticket("T06", "Accept several files", "queued", deps=["T01"],
               criteria=["`count a.txt b.txt` prints one line per file"], paths=["lib/multi.pl"]),
        ticket("T07", "Print a total line", "queued", deps=["T06"],
               criteria=["A final `total` line sums all files"], paths=["lib/total.pl"]),
    ],
    "milestones": [
        {"id": "m1", "version": "v0.1.0", "label": "Counts lines and words",
         "required_tickets": ["T01", "T02", "T03", "T04", "T06", "T07"],
         "vision_e2e_passed": False, "stable_git_tag": None, "standup_review_artifact": None}
    ],
}


def usage(tokens, cost_micro):
    return {"input_tokens": tokens, "output_tokens": tokens // 10,
            "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0,
            "cost_micro_usd": cost_micro, "dispatches": 1, "estimated": False, "turns": 3}


def usage_event(ts, tid, state, model, tokens, cost, resumed=False):
    return {"timestamp_epoch_secs": ts, "ticket_id": tid, "milestone_id": "m1" if tid else None,
            "event_type": "usage", "state": state, "model": model, "command": None,
            "exit_code": None, "tokens": tokens, "usage": usage(tokens, cost), "estimated": False,
            "session": {"resumed": resumed, "idle_secs": 40 if resumed else None, "session_id": "s1"},
            "message": f"{tid or 'plan'} ({state}) on {model} used {tokens} tokens"}


def board_entry(n, ts, subject, kind, role, body, model=None, state=None, **meta):
    entry = {"id": f"b{n:03d}", "timestamp_epoch_secs": ts, "subject": subject, "kind": kind,
             "author_role": role, "body": body}
    if model:
        entry["author_model"] = model
    if state:
        entry["state_id"] = state
    if meta:
        entry["metadata"] = meta
    return entry


def build_workspace(parent: Path) -> Path:
    ws = parent / "line-counter"
    git_init_workspace(ws, {
        "prism.config.toml": CONFIG,
        ".prism/tickets-dag.json": json.dumps(DAG, indent=2) + "\n",
        "docs/PRD.md": "# Line Counter\n\nCounts lines and words of text files.\n\n## Stack\nA single script.\n",
        "count.pl": "#!/usr/bin/perl\nprint \"0\\n\";\n",
        "check.sh": "#!/bin/sh\nexit 0\n",
    })
    return ws


def seed_state(app: TauriDesktopSession, ws: Path) -> None:
    """Take the run state the real app builds for this DAG and add history to it."""
    now = int(time.time())
    state = app.invoke_tauri("get_run_state", {"workspaceRoot": str(ws)})
    state["status"] = "blocked"
    state["needs_human"] = {
        "T04": "the planner used all 3 interventions allowed for it; QA still finds that words separated by tabs are not counted"
    }
    state["replan_attempts"] = {"T04": 3}
    state["tickets"]["T04"]["escalation"] = {
        "ticket_id": "T04", "kind": "rework_loop", "target_planning_state": "decomposition",
        "reason": "QA sent the slice back 3 times: tab-separated words are not counted.",
        "resolved": False, "resolution_note": None,
    }
    state["tickets"]["T05"]["escalation"] = {
        "ticket_id": "T05", "kind": "step_cap", "target_planning_state": "decomposition",
        "reason": "Too large for one session.", "resolved": True,
        "resolution_note": "Superseded by T06, T07",
    }
    (ws / ".prism/worktrees/t03").mkdir(parents=True, exist_ok=True)
    state["tickets"]["T03"]["worktree_path"] = ".prism/worktrees/t03"
    state["tickets"]["T02"]["sessions"] = {
        "implement": {"session_id": "s1", "last_used_epoch_secs": now - 120, "dispatches": 2,
                      "last_context_tokens": 21000, "model": "small-model", "board_cursor": None}
    }
    state["tickets"]["T02"]["qa_rounds"] = 1

    events = [
        usage_event(now - 900, None, "planner", "big-model", 9000, 54000),
        usage_event(now - 800, "T01", "implement", "small-model", 42000, 21000),
        usage_event(now - 700, "T01", "perform_qa", "big-model", 15000, 90000),
        usage_event(now - 500, "T02", "implement", "small-model", 38000, 19000),
        usage_event(now - 400, "T02", "perform_qa", "big-model", 12000, 72000),
        usage_event(now - 300, "T02", "implement", "small-model", 6000, 3000, resumed=True),
    ]
    events[0]["milestone_id"] = None
    by_model: dict = {}
    by_role: dict = {}
    for ev in events:
        role = {"perform_qa": "qa"}.get(ev["state"], ev["state"])
        for bucket, key in ((by_model, ev["model"]), (by_role, role)):
            acc = bucket.setdefault(key, usage(0, 0) | {"dispatches": 0, "turns": 0})
            for field in ("input_tokens", "output_tokens", "cost_micro_usd", "dispatches", "turns"):
                acc[field] += ev["usage"][field]
    state["usage_by_model"] = by_model
    state["usage_by_role"] = by_role
    extra = [
        {"timestamp_epoch_secs": now - 650, "ticket_id": "T01", "milestone_id": "m1",
         "event_type": "command_exit", "state": "perform_qa", "model": "big-model",
         "command": "./check.sh", "exit_code": 0, "tokens": None, "estimated": False,
         "message": "required_command `./check.sh` passed (exit 0)"},
        {"timestamp_epoch_secs": now - 200, "ticket_id": "T04", "milestone_id": "m1",
         "event_type": "planner", "state": "planner", "model": "big-model", "command": None,
         "exit_code": None, "tokens": None, "estimated": False,
         "message": "Planner handed T04 to a human after 3 interventions"},
    ]
    all_events = sorted(events + extra, key=lambda e: e["timestamp_epoch_secs"])
    state["events"] = all_events
    state_dir = ws / ".prism/state"
    state_dir.mkdir(parents=True, exist_ok=True)
    (state_dir / "run-state.json").write_text(json.dumps(state, indent=2) + "\n")
    (state_dir / "events.jsonl").write_text("".join(json.dumps(e) + "\n" for e in all_events))

    board = [
        board_entry(1, now - 900, "general", "decision", "planner",
                    "Plan created: 1 milestone, 5 slices. Stack: a single script, because the task is one small tool.",
                    model="big-model"),
        board_entry(2, now - 800, "T01", "attempt", "implement",
                    "advance: count.pl prints the line count; end-to-end test added in t/count.t.",
                    model="small-model", state="implement", changed_files=["count.pl", "t/count.t"]),
        board_entry(3, now - 705, "T01", "gate", "orchestrator", "./check.sh passed.",
                    state="perform_qa", command="./check.sh", exit_code=0,
                    output_tail="t/count.t .. ok\nAll tests successful.\nFiles=1, Tests=3"),
        board_entry(4, now - 700, "T01", "review", "qa",
                    "Approved: every criterion is covered by an end-to-end test.",
                    model="big-model", state="perform_qa", outcome="approved"),
        board_entry(5, now - 690, "T01", "handoff", "orchestrator",
                    "Merged T01. count.pl takes a file name and prints its line count; tests run with ./check.sh.",
                    changed_files=["count.pl", "t/count.t"]),
        board_entry(6, now - 500, "T02", "attempt", "implement",
                    "advance: a missing file now prints `count: no such file` and exits 2.",
                    model="small-model", state="implement", changed_files=["lib/errors.pl", "count.pl"]),
        board_entry(7, now - 400, "T02", "review", "qa",
                    "Changes requested: the error goes to standard output; it must go to standard error.",
                    model="big-model", state="perform_qa", outcome="changes_requested"),
        board_entry(8, now - 300, "T02", "attempt", "implement",
                    "advance: the error is written to standard error; test updated.",
                    model="small-model", state="implement", changed_files=["lib/errors.pl", "t/errors.t"]),
        board_entry(9, now - 260, "T05", "plan_change", "planner",
                    "Planner split T05 into T06, T07.", model="big-model", replacements=["T06", "T07"]),
        board_entry(10, now - 220, "T04", "gate", "orchestrator", "./check.sh failed.",
                    state="perform_qa", command="./check.sh", exit_code=1,
                    output_tail="t/words.t .. 2/4\n#   Failed test 'tab separated words'\n#          got: '1'\n#     expected: '3'"),
        board_entry(11, now - 200, "T04", "decision", "planner",
                    "Handing T04 to a human: three attempts did not fix tab-separated words.",
                    model="big-model", outcome="needs_human"),
        board_entry(12, now - 150, "T07", "comment", "orchestrator",
                    "Rejected assignment for T07: model 'huge-model' is not in the workspace's allowed models.",
                    outcome="rejected"),
        board_entry(13, now - 100, "milestone:m1", "comment", "orchestrator",
                    "Milestone v0.1.0 waits for T02, T03, T04, T06, T07."),
    ]
    (state_dir / "board.jsonl").write_text("".join(json.dumps(e) + "\n" for e in board))


SET_SELECT = """
const el = document.querySelector(`[data-testid="${arguments[0]}"]`);
if (!el) return false;
const setter = Object.getOwnPropertyDescriptor(window.HTMLSelectElement.prototype, 'value').set;
setter.call(el, arguments[1]);
el.dispatchEvent(new Event('change', { bubbles: true }));
return true;
"""


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--workspace-parent", default=None)
    args = parser.parse_args()
    parent = Path(args.workspace_parent) if args.workspace_parent else Path(tempfile.mkdtemp(prefix="prism-p3-smoke-"))
    parent.mkdir(parents=True, exist_ok=True)
    ws = build_workspace(parent)
    OUT.mkdir(parents=True, exist_ok=True)
    for old in OUT.glob("*.png"):
        old.unlink()
    shots: list[str] = []
    checks: list[str] = []

    def check(condition: bool, what: str) -> None:
        if not condition:
            raise AssertionError(what)
        checks.append(what)

    with TauriDesktopSession(ws, width=1440, height=900) as app:
        def shot(name: str) -> None:
            time.sleep(0.6)
            app.screenshot_png(OUT / name)
            shots.append(name)

        def text(testid: str, timeout: float = 15.0) -> str:
            return app.wait_for_testid(testid, timeout=timeout)

        def exists(testid: str) -> bool:
            return bool(app.execute_sync(
                "return Boolean(document.querySelector(`[data-testid=\"${arguments[0]}\"]`));", [testid]))

        def wait_until(predicate, what: str, timeout: float = 15.0) -> None:
            deadline = time.time() + timeout
            while time.time() < deadline:
                if predicate():
                    return
                time.sleep(0.25)
            raise AssertionError(f"timed out: {what}")

        def select(testid: str, value: str) -> None:
            check(bool(app.execute_sync(SET_SELECT, [testid, value])), f"select {testid} = {value}")

        seed_state(app, ws)
        app.click_testid("exec-reload-dag-btn") if exists("exec-reload-dag-btn") else None
        wait_until(lambda: exists("kanban-superseded"), "kanban shows the seeded workspace")

        # 1. Kanban: awaiting_human column, superseded tickets with replacement links, late rejection.
        check("T03" in text("kanban-column-awaiting_human"), "T03 is in the 'Waiting for you' column")
        check(not exists("kanban-column-blocked"), "there is no Blocked column any more")
        check("Needs you" in text("kanban-card-T03"), "the human ticket card says it needs you")
        app.click_testid("kanban-superseded-toggle")
        wait_until(lambda: exists("kanban-replacement-T05-T06"), "the app picked up the seeded board")
        check("T05" in text("kanban-superseded-T05"), "superseded T05 is listed with a badge")
        check(exists("kanban-replacement-T05-T06") and exists("kanban-replacement-T05-T07"),
              "T05 links to its replacements T06 and T07")
        check("Rejected assignment" in text("kanban-card-error-T07"),
              "a rejection that arrived as a board entry shows inline on the card")
        shot("01-kanban-awaiting-human-superseded.png")

        # 2. Run status: needs you vs waiting on you, with a resolve action.
        check("Needs you" in text("run-status-headline"), "run status says it needs the user")
        app.click_testid("ribbon-bell")
        check("tab" in text("run-status-needs-T04"), "T04 is listed with the reason it needs a human")
        check("T03" in text("run-status-waiting-T03"), "T03 is listed as waiting on the user")
        shot("02-run-status-needs-you.png")

        # 3. Agent Chat (the board): feed, expand, filters, post a comment.
        app.click_testid("view-tab-board")
        text("view-board")
        check("13 of 13" in text("board-count"), "the board lists all 13 entries")
        app.click_testid("board-entry-toggle-b010")
        details = text("board-entry-details-b010")
        check("./check.sh" in details and "exit 1" in details and "tab separated words" in details,
              "a gate entry expands to its command, exit code and output tail")
        app.click_testid("board-entry-toggle-b006")
        details = text("board-entry-details-b006")
        check("small-model" in details and "lib/errors.pl" in details and "tokens" in details
              and "$0.02" in details,
              "an attempt expands to model, changed files, tokens and cost")
        shot("03-board-feed-expanded.png")
        select("board-filter-role", "qa")
        wait_until(lambda: "2 of 13" in text("board-count"), "QA filter leaves the two reviews")
        shot("04-board-filter-qa.png")
        select("board-filter-role", "all")
        select("board-filter-subject", "T04")
        wait_until(lambda: "2 of 13" in text("board-count"), "ticket filter leaves T04's entries")
        select("board-filter-subject", "all")
        select("board-filter-kind", "plan_change")
        wait_until(lambda: "1 of 13" in text("board-count"), "kind filter leaves the plan change")
        select("board-filter-kind", "all")

        select("board-comment-subject", "T04")
        app.set_input_value("board-comment-input", "Tabs count as separators too: split on any whitespace.")
        app.click_testid("board-comment-send")
        wait_until(lambda: "14 of 14" in text("board-count"), "the posted comment appears in the feed")
        check("Comment posted" in text("board-notice"), "the comment is confirmed as posted")
        board_lines = (ws / ".prism/state/board.jsonl").read_text().strip().splitlines()
        last = json.loads(board_lines[-1])
        check(last["author_role"] == "human" and last["subject"] == "T04" and "any whitespace" in last["body"],
              "the comment is on disk as a human entry on T04")
        shot("05-board-comment-posted.png")

        # 4. Kanban: change an assignee to "Me".
        app.click_testid("view-tab-kanban")
        text("view-kanban")
        app.click_testid("kanban-card-menu-T06")
        wait_until(lambda: exists("card-menu-model"), "the card menu offers 'Change who builds it'")
        app.click_testid("card-menu-model")
        wait_until(lambda: exists("kanban-assignee-T06"), "the who-builds picker opened")
        app.click_testid("kanban-assign-me-T06")

        def t06_is_human() -> bool:
            dag = json.loads((ws / ".prism/tickets-dag.json").read_text())
            return next(t for t in dag["tickets"] if t["id"] == "T06").get("assignee") == "human"

        wait_until(t06_is_human, "T06 is assigned to a human in the DAG file")
        checks.append("assigning T06 to 'Me' wrote assignee=human to the DAG")
        shot("06-kanban-assignee-me.png")

        # 5. Inspector of the human ticket: criteria, paths, worktree, Submit for QA.
        app.click_testid("kanban-card-T03")
        text("facet-inspector")
        check("--help" in text("inspector-acceptance-criteria"), "inspector shows acceptance criteria")
        check("lib/usage.pl" in text("inspector-owned-paths"), "inspector shows owned paths")
        check(str(ws / ".prism/worktrees/t03") in text("inspector-worktree-path"),
              "inspector shows the worktree path of the human ticket")
        check(exists("inspector-submit-for-qa-btn") and exists("inspector-submit-summary"),
              "inspector offers Submit for QA with a summary field")
        check("Merged T01" in text("inspector-handoff-T01"), "inspector shows the parent handoff")
        shot("07-inspector-human-ticket.png")
        app.click_testid("kanban-card-T02")
        wait_until(lambda: "T02" == text("inspector-ticket-id").strip(), "inspector switched to T02")
        check("2 new, 1 continued" in text("inspector-sessions"), "inspector counts new and continued runs")
        check("tokens" in text("inspector-usage-total"), "inspector shows tokens and cost")
        check("Conversation (3)" in text("inspector-thread"), "inspector shows the ticket's conversation")
        shot("08-inspector-thread-usage.png")
        app.click_testid("inspector-close-btn")

        # 6. Usage panel.
        check("tokens" in text("status-usage-summary"), "status bar summarises usage")
        app.click_testid("status-usage-summary")
        text("usage-panel")
        check(exists("usage-row-model-big-model") and exists("usage-row-model-small-model"),
              "usage is listed per model")
        check(exists("usage-row-role-planner") and exists("usage-row-role-qa"),
              "usage is listed per role, planner included")
        check("%" in text("usage-share-model-small-model"), "each model shows its share of the total")
        check("1" in text("usage-resumed") and "5" in text("usage-fresh"),
              "usage shows continued vs new sessions")
        shot("09-usage-panel.png")
        app.click_testid("usage-panel-close")

        # 7. Engineering drawer: real events only.
        app.click_testid("status-engineering-drawer-toggle")
        app.click_testid("drawer-tab-audit")
        logs = text("audit-logs-panel")
        check("[COST]" in logs and "[PLAN]" in logs, "usage and planner events are shown readably")
        check("Validated ticket DAG" not in logs and "0 warnings" not in logs and "git-audit" not in logs,
              "no invented rows in the drawer")
        shot("10-engineering-drawer-events.png")
        app.click_testid("engineering-drawer-close-btn")

        # 8. Resolve the ticket that needs the user (no run is active, so it applies at once).
        app.set_input_value("run-status-note-T04", "Split on any whitespace, not only spaces.")
        app.click_testid("run-status-resolve-T04")
        wait_until(lambda: "T04" in text("kanban-column-queued"), "T04 is queued again after resolving")
        checks.append("resolving T04 from the run status banner requeued it")
        shot("11-resolved-needs-you.png")

        # 9. Settings: the new unattended-run options.
        app.click_testid("activity-settings-btn")
        app.click_testid("settings-nav-spending")
        text("settings-section-automation")
        app.execute_sync(
            "document.querySelector('[data-testid=\"settings-section-automation\"]').scrollIntoView({block:'start'});")
        check(app.execute_sync(
            "return document.querySelector('[data-testid=\"settings-harness-permission-mode\"]').value;")
            == "acceptEdits", "settings show the workspace's permission mode")
        shot("12-settings-unattended-runs.png")
        app.execute_sync(
            "[...document.querySelectorAll('[data-testid=\"settings-view\"] button')].find(b => b.innerText.trim() === 'Close').click();")

        # 10. Setup wizard: three plain-language steps (no plan is generated here: that needs an agent).
        app.click_testid("activity-home-btn")
        app.click_testid("home-new-project-btn")
        text("setup-wizard-modal")
        wait_until(lambda: not app.execute_sync(
            "return document.querySelector('[data-testid=\"wizard-next-btn\"]').disabled;"),
            "the computer check finishes")
        app.click_testid("wizard-next-btn")  # Start -> Describe it
        text("wizard-step-1")
        app.set_input_value("wizard-project-name", "Recipe Box")
        app.set_input_value("wizard-q1-user", "Home cooks who lose track of family recipes")
        app.set_input_value("wizard-q2-workflows", "Save a recipe, search by ingredient, print a shopping list")
        app.set_input_value("wizard-q3-constraints", "Works without internet")
        check("Grill me" not in text("setup-wizard-modal"), "the wizard has no 'Grill me' wording")
        folder = app.execute_sync(
            "return document.querySelector('[data-testid=\"wizard-workspace-root\"]').value;")
        check(folder == str(parent / "recipe-box"), f"the project folder is suggested next to the open one ({folder})")
        shot("13-wizard-describe.png")
        app.click_testid("wizard-next-btn")
        text("wizard-step-2")
        check("run its tests, build, format and lint" in text("wizard-permission-card"),
              "the project's own commands is the default and says what that means")
        app.click_testid("wizard-permission-everything")
        wait_until(lambda: "any command" in text("wizard-permission-explanation"),
                   "choosing everything explains what it allows")
        shot("14-wizard-who-builds.png")
        app.click_testid("wizard-next-btn")
        text("wizard-step-3")
        check("Build the plan first" in text("wizard-create-hint"),
              "a project cannot be created before the plan is built")
        check(bool(app.execute_sync(
            "return document.querySelector('[data-testid=\"wizard-create-btn\"]').disabled;")),
            "Create project is disabled without a generated plan")
        shot("15-wizard-review-plan.png")

    report = {"workspace": str(ws), "screenshots": shots, "checks": checks}
    (OUT / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"phase3 smoke: {len(checks)} checks passed, {len(shots)} screenshots in {OUT}")
    for name in shots:
        print(f"  {name}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
