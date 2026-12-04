#!/usr/bin/env python3
"""Category 1: Harnesses & Endpoints Matrix (UAT-H01..H06, UAT-E01..E03)."""

from __future__ import annotations

import http.server
import json
import os
import shutil
import socketserver
import stat
import threading
import time
from pathlib import Path
from typing import Any

from .common import (
    PRISM_BIN,
    TauriDesktopSession,
    find_free_port,
    git_init_workspace,
    make_temp_dir,
    run_cmd,
    write_evidence,
)


def _smoke_dag(project_id: str, model: str, ticket_desc: str) -> dict[str, Any]:
    return {
        "project_id": project_id,
        "project_name": f"PRISM Harness Smoke ({project_id})",
        "domain_profile": "cli_script",
        "architectural_layers": ["Core", "CLI"],
        "output_layers": ["CLI"],
        "tickets": [
            {
                "id": "T01",
                "title": "Emit AgentSignal advance without modifying files",
                "description": ticket_desc,
                "status": "queued",
                "depends_on": [],
                "layers_impacted": ["Core", "CLI"],
                "implementation_state": "make_it_green",
                "model_assignment": {
                    "model": model,
                    "rationale": "1-turn live harness smoke",
                    "user_override": False,
                    "context_tokens": 0,
                },
                "worktree_branch": None,
                "milestone_id": None,
            }
        ],
        "milestones": [],
    }


def _smoke_config(
    harness_active: str,
    model: str,
    binary_path: str | None = None,
    extra_toml: str = "",
) -> str:
    bin_line = f'binary_path = "{binary_path}"\n' if binary_path else ""
    return f"""[harness]
active = "{harness_active}"
{bin_line}skills = ["prism-orchestrator-cli"]
mcp_servers = []

[planning]
default_model = "{model}"
default_execution_model = "{model}"
generic_prompt_due_diligence = false
ui_default_profile = "facet-mui-vscode-dense"

[context_limits]
default = 100000

[models]
allowed = []
denied = []

[models.aliases]
fast = "{model}"
planning = "{model}"
e2e_vision = "{model}"

{extra_toml}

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

[state_machines.implementation]
policy = "back_any_forward_one"
[[state_machines.implementation.states]]
id = "make_it_green"
label = "Make it green"
agent_spec = ".prism/agents/implementer.md"
"""


def _run_harness_smoke(
    scenario_id: str,
    harness_active: str,
    model: str,
    binary_path: str | None = None,
    extra_toml: str = "",
    timeout: int = 150,
) -> dict[str, Any]:
    ws = make_temp_dir(f"{scenario_id.lower()}-{harness_active}")
    try:
        desc = (
            "1-turn live smoke test. Do NOT run commands or edit files. "
            "Respond immediately with ONLY this exact single-line JSON on its own line: "
            f'{{"signal": "advance", "summary": "{harness_active} 1-turn smoke ok"}}'
        )
        dag = _smoke_dag(f"smoke-{harness_active}", model, desc)
        cfg = _smoke_config(harness_active, model, binary_path=binary_path, extra_toml=extra_toml)
        git_init_workspace(
            ws,
            {
                "prism.config.toml": cfg,
                ".prism/tickets-dag.json": json.dumps(dag, indent=2),
                "README.md": f"# {scenario_id} {harness_active} smoke\n",
            },
        )
        t0 = time.time()
        res = run_cmd(
            [str(PRISM_BIN), "run", "--max-parallel", "1"],
            cwd=ws,
            env={"PRISM_HARNESS_TIMEOUT_SECS": str(timeout)},
            timeout=timeout + 20,
        )
        elapsed = round(time.time() - t0, 2)

        run_state_file = ws / ".prism" / "state" / "run-state.json"
        run_state = (
            json.loads(run_state_file.read_text(encoding="utf-8"))
            if run_state_file.exists()
            else None
        )
        dag_after = json.loads((ws / ".prism" / "tickets-dag.json").read_text(encoding="utf-8"))
        t01_status = dag_after["tickets"][0]["status"]
        skill_generated = (ws / ".prism" / "skills" / "prism-orchestrator-cli" / "SKILL.md").exists()

        evidence = {
            "scenario_id": scenario_id,
            "harness": harness_active,
            "model": model,
            "returncode": res.returncode,
            "elapsed_secs": elapsed,
            "ticket_status": t01_status,
            "run_status": run_state.get("status") if run_state else None,
            "skill_generated": skill_generated,
            "stdout": res.stdout[-3000:],
            "stderr": res.stderr[-3000:],
            "events": run_state.get("events", []) if run_state else [],
        }
        ev_path = write_evidence(scenario_id, "evidence.json", evidence)

        if res.returncode != 0:
            raise AssertionError(
                f"{harness_active} smoke failed (exit {res.returncode}): {res.stderr or res.stdout}"
            )
        if t01_status != "verified":
            raise AssertionError(f"Expected T01 status 'verified', got '{t01_status}'")
        if not run_state or run_state.get("status") != "completed":
            raise AssertionError(f"Expected run_state.status == 'completed', got {run_state}")

        return {
            "status": "PASS",
            "elapsed_secs": elapsed,
            "evidence": str(ev_path),
            "summary": f"{harness_active} ({model}) completed 1-turn AgentSignal round-trip in {elapsed}s",
        }
    finally:
        shutil.rmtree(ws, ignore_errors=True)


def run_uat_h01() -> dict[str, Any]:
    extra = """[models.endpoints.inkling-2-mini]
provider = "openai_compatible"
display_name = "Inkling 2 Mini (Tailnet)"
base_url = "https://local-llm.example:18753/v1"
model = "inkling-2-mini"
family = "inkling"
api_key_file = "~/.config/prism/local-llm-key"
context_window = 131072
max_output = 32768
vision = true
reasoning = true
tools = true
"""
    return _run_harness_smoke("UAT-H01", "opencode", "inkling-2-mini", extra_toml=extra)


def run_uat_h02() -> dict[str, Any]:
    return _run_harness_smoke("UAT-H02", "claude", "haiku")


def run_uat_h03() -> dict[str, Any]:
    return _run_harness_smoke("UAT-H03", "codex", "gpt-5.6-luna")


def run_uat_h04() -> dict[str, Any]:
    return _run_harness_smoke("UAT-H04", "pi", "local/halogen-qwen3.8-flash-next")


def run_uat_h05() -> dict[str, Any]:
    return _run_harness_smoke("UAT-H05", "antigravity", "Gemini 4 Neon (Medium)")


def run_uat_h06() -> dict[str, Any]:
    script_dir = make_temp_dir("custom-harness-bin")
    try:
        script_path = script_dir / "prism-custom-harness.sh"
        script_path.write_text(
            """#!/usr/bin/env bash
set -euo pipefail
if [[ -z "${PRISM_BIN:-}" ]]; then
  echo "missing PRISM_BIN" >&2
  exit 2
fi
if [[ -z "${PRISM_SKILL_FILE:-}" || ! -f "${PRISM_SKILL_FILE}" ]]; then
  echo "missing PRISM_SKILL_FILE" >&2
  exit 3
fi
echo "custom-harness invoked with args: $*"
echo '{"signal": "advance", "summary": "custom CLI harness verified PRISM_BIN and PRISM_SKILL_FILE"}'
""",
            encoding="utf-8",
        )
        script_path.chmod(script_path.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
        return _run_harness_smoke(
            "UAT-H06",
            "custom",
            "custom-smoke-model",
            binary_path=str(script_path),
            timeout=60,
        )
    finally:
        shutil.rmtree(script_dir, ignore_errors=True)


def _start_401_server() -> tuple[socketserver.TCPServer, int]:
    class AuthHandler(http.server.BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            if self.headers.get("Authorization") != "Bearer valid-secret-key":
                self.send_response(401)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(b'{"error": {"message": "Invalid API key provided"}}')
                return
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(b'{"data": [{"id": "auth-test-model"}]}')

        def do_POST(self) -> None:
            self.do_GET()

        def log_message(self, format: str, *args: Any) -> None:
            pass

    port = find_free_port()
    srv = socketserver.TCPServer(("127.0.0.1", port), AuthHandler)
    t = threading.Thread(target=srv.serve_forever, daemon=True)
    t.start()
    return srv, port


def run_uat_e01() -> dict[str, Any]:
    """Unreachable URL timeout/error handling in CLI and live prism-desktop Settings UI."""
    ws = make_temp_dir("uat-e01")
    dead_port = find_free_port()  # nothing listening on this port
    try:
        extra = f"""[models.endpoints.dead-ep]
provider = "openai_compatible"
display_name = "Unreachable Local Endpoint"
base_url = "http://127.0.0.1:{dead_port}/v1"
model = "dead-model"
context_window = 32768
max_output = 4096
"""
        dag = _smoke_dag("uat-e01", "dead-ep", "Endpoint unreachable test")
        cfg = _smoke_config("opencode", "dead-ep", extra_toml=extra)
        git_init_workspace(
            ws,
            {
                "prism.config.toml": cfg,
                ".prism/tickets-dag.json": json.dumps(dag, indent=2),
            },
        )
        # 1. CLI check
        cli_res = run_cmd([str(PRISM_BIN), "models", "check", "dead-ep"], cwd=ws, timeout=30)
        if cli_res.returncode == 0:
            raise AssertionError(f"Expected non-zero exit for unreachable endpoint, got 0: {cli_res.stdout}")

        # 2. Live prism-desktop Settings UI check via tauri-driver
        with TauriDesktopSession(ws) as app:
            app.click_testid("activity-settings-btn")
            app.wait_for_testid("settings-section-roles")
            app.click_testid("settings-check-endpoint-dead-ep")
            ui_result = app.wait_for_testid("settings-endpoint-check-result", timeout=20.0)
            shot = app.screenshot_png(
                write_evidence("UAT-E01", "settings-unreachable.png", b"")
            )

        if "FAIL" not in ui_result.upper() and "ERROR" not in ui_result.upper() and "FAILED" not in ui_result.upper():
            raise AssertionError(f"Settings UI did not surface endpoint failure: {ui_result}")

        ev_path = write_evidence(
            "UAT-E01",
            "evidence.json",
            {
                "cli_returncode": cli_res.returncode,
                "cli_stdout": cli_res.stdout,
                "cli_stderr": cli_res.stderr,
                "desktop_ui_result": ui_result,
                "screenshot": str(shot),
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": f"CLI exit={cli_res.returncode} and live Settings UI surfaced unreachable endpoint error",
        }
    finally:
        shutil.rmtree(ws, ignore_errors=True)


def run_uat_e02() -> dict[str, Any]:
    """Invalid API key (HTTP 401) error surfacing in CLI and live prism-desktop Settings UI."""
    ws = make_temp_dir("uat-e02")
    srv, port = _start_401_server()
    try:
        bad_key_file = ws / "bad-api.key"
        bad_key_file.write_text("wrong-key-12345\n", encoding="utf-8")
        extra = f"""[models.endpoints.auth-ep]
provider = "openai_compatible"
display_name = "Auth 401 Endpoint"
base_url = "http://127.0.0.1:{port}/v1"
model = "auth-test-model"
api_key_file = "{bad_key_file}"
context_window = 32768
max_output = 4096
"""
        dag = _smoke_dag("uat-e02", "auth-ep", "Invalid API key test")
        cfg = _smoke_config("opencode", "auth-ep", extra_toml=extra)
        git_init_workspace(
            ws,
            {
                "prism.config.toml": cfg,
                ".prism/tickets-dag.json": json.dumps(dag, indent=2),
            },
        )
        # 1. CLI check
        cli_res = run_cmd([str(PRISM_BIN), "models", "check", "auth-ep"], cwd=ws, timeout=30)
        cli_combined = cli_res.stdout + "\n" + cli_res.stderr
        if cli_res.returncode == 0 or "401" not in cli_combined:
            raise AssertionError(
                f"Expected non-zero exit with 401 in CLI check, got exit={cli_res.returncode}: {cli_combined}"
            )

        # 2. Live prism-desktop Settings UI check
        with TauriDesktopSession(ws) as app:
            app.click_testid("activity-settings-btn")
            app.wait_for_testid("settings-section-roles")
            app.click_testid("settings-check-endpoint-auth-ep")
            ui_result = app.wait_for_testid("settings-endpoint-check-result", timeout=20.0)
            shot = app.screenshot_png(write_evidence("UAT-E02", "settings-401.png", b""))

        if "401" not in ui_result:
            raise AssertionError(f"Expected HTTP 401 in Settings UI result, got: {ui_result}")

        ev_path = write_evidence(
            "UAT-E02",
            "evidence.json",
            {
                "cli_returncode": cli_res.returncode,
                "cli_output": cli_combined,
                "desktop_ui_result": ui_result,
                "screenshot": str(shot),
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": "CLI and live prism-desktop Settings UI both surfaced HTTP 401 invalid API key error",
        }
    finally:
        srv.shutdown()
        srv.server_close()
        shutil.rmtree(ws, ignore_errors=True)


def run_uat_e03() -> dict[str, Any]:
    """[models].allowed / denied policy rejection in CLI and live prism-desktop Settings UI."""
    ws = make_temp_dir("uat-e03")
    try:
        cfg = """[harness]
# The tool is pointed at a path with nothing there, so the model list is what the config names and
# does not depend on which AI tools this computer has.
active = "opencode"
binary_path = "/nonexistent/prism-uat/opencode"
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
allowed = ["inkling-2-mini", "blocked-model"]
denied = ["blocked-model"]

[models.aliases]
fast = "inkling-2-mini"

[models.endpoints.inkling-2-mini]
provider = "openai_compatible"
display_name = "Inkling 2 Mini"
base_url = "https://local-llm.example:18753/v1"
model = "inkling-2-mini"
api_key_file = "~/.config/prism/local-llm-key"

[models.endpoints.blocked-model]
provider = "openai_compatible"
display_name = "Denied Model"
base_url = "http://127.0.0.1:9/v1"
model = "blocked-model"

[models.endpoints.unlisted-model]
provider = "openai_compatible"
display_name = "Not In Allowlist"
base_url = "http://127.0.0.1:9/v1"
model = "unlisted-model"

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

[state_machines.implementation]
policy = "back_any_forward_one"
[[state_machines.implementation.states]]
id = "make_it_green"
label = "Make it green"
agent_spec = ".prism/agents/implementer.md"
"""
        dag = _smoke_dag("uat-e03", "inkling-2-mini", "Policy rejection test")
        git_init_workspace(
            ws,
            {
                "prism.config.toml": cfg,
                ".prism/tickets-dag.json": json.dumps(dag, indent=2),
            },
        )
        # 1. CLI checks
        denied_res = run_cmd([str(PRISM_BIN), "models", "check", "blocked-model"], cwd=ws, timeout=20)
        unlisted_res = run_cmd([str(PRISM_BIN), "models", "check", "unlisted-model"], cwd=ws, timeout=20)
        if denied_res.returncode == 0:
            raise AssertionError("Expected denied model check to fail with non-zero exit")
        if unlisted_res.returncode == 0:
            raise AssertionError("Expected unlisted model check to fail with non-zero exit")

        # 2. Live prism-desktop Settings UI check
        with TauriDesktopSession(ws) as app:
            app.click_testid("activity-settings-btn")
            # The model list rules are under Advanced, the endpoint checks under AI tools and models.
            app.click_testid("settings-nav-advanced")
            app.click_testid("settings-disclosure-toggle-models")
            app.wait_for_testid("settings-section-models")
            pool_text = app.wait_for_testid("settings-effective-models-pool")
            app.click_testid("settings-nav-ai")
            app.wait_for_testid("settings-section-roles")
            app.click_testid("settings-check-endpoint-blocked-model")
            denied_ui = app.wait_for_testid("settings-endpoint-check-result", timeout=15.0)
            app.click_testid("settings-check-endpoint-unlisted-model")
            time.sleep(0.5)
            unlisted_ui = app.wait_for_testid("settings-endpoint-check-result", timeout=15.0)
            shot = app.screenshot_png(write_evidence("UAT-E03", "settings-policy.png", b""))

        if "blocked-model" in pool_text or "unlisted-model" in pool_text:
            raise AssertionError(f"Denied/unlisted model leaked into effective pool: {pool_text}")
        if "inkling-2-mini" not in pool_text:
            raise AssertionError(f"Allowed model missing from effective pool: {pool_text}")
        if not any(w in denied_ui.upper() for w in ("FAIL", "DENIED", "DISALLOWED")):
            raise AssertionError(f"Settings UI did not surface denied rejection: {denied_ui}")
        if not any(w in unlisted_ui.upper() for w in ("FAIL", "ALLOW", "DISALLOWED")):
            raise AssertionError(f"Settings UI did not surface allowlist rejection: {unlisted_ui}")

        ev_path = write_evidence(
            "UAT-E03",
            "evidence.json",
            {
                "cli_denied_exit": denied_res.returncode,
                "cli_denied_out": denied_res.stdout + denied_res.stderr,
                "cli_unlisted_exit": unlisted_res.returncode,
                "cli_unlisted_out": unlisted_res.stdout + unlisted_res.stderr,
                "ui_pool": pool_text,
                "ui_denied_check": denied_ui,
                "ui_unlisted_check": unlisted_ui,
                "screenshot": str(shot),
            },
        )
        return {
            "status": "PASS",
            "evidence": str(ev_path),
            "summary": "CLI and live prism-desktop Settings UI enforced [models].allowed and [models].denied",
        }
    finally:
        shutil.rmtree(ws, ignore_errors=True)


SCENARIOS = {
    "UAT-H01": run_uat_h01,
    "UAT-H02": run_uat_h02,
    "UAT-H03": run_uat_h03,
    "UAT-H04": run_uat_h04,
    "UAT-H05": run_uat_h05,
    "UAT-H06": run_uat_h06,
    "UAT-E01": run_uat_e01,
    "UAT-E02": run_uat_e02,
    "UAT-E03": run_uat_e03,
}
