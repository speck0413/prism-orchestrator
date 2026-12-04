#!/usr/bin/env python3
"""Category 2: Remaining Domain Modalities (UAT-M01..M03) — fast 1-slice micro-projects
executed end-to-end through PRISM's 3-tier pipeline (make_it_red -> make_it_green ->
perform_qa with required_commands -> milestone vision_e2e) via compiled `prism run`."""

from __future__ import annotations

import json
import os
import pty
import select
import shutil
import subprocess
import time
from pathlib import Path
from typing import Any

from .common import (
    PRISM_BIN,
    git_init_workspace,
    make_temp_dir,
    run_cmd,
    write_evidence,
)


def _modality_config(qa_commands: list[str]) -> str:
    qa_toml = json.dumps(qa_commands)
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
inkling-2-mini = 90000

[models]
allowed = []
denied = []

[models.aliases]
planning = "inkling-2-mini"
fast = "inkling-2-mini"
e2e_vision = "inkling-2-mini"

[models.endpoints.inkling-2-mini]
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
id = "make_it_red"
label = "Make it red (TDD)"
agent_spec = ".prism/agents/tdd-author.md"

[[state_machines.implementation.states]]
id = "make_it_green"
label = "Make it green"
agent_spec = ".prism/agents/implementer.md"

[[state_machines.implementation.states]]
id = "perform_qa"
label = "Perform QA"
agent_spec = ".prism/agents/qa-style-reviewer.md"
required_commands = {qa_toml}

[[state_machines.implementation.states]]
id = "vision_e2e"
label = "Milestone E2E & Stable release"
agent_spec = ".prism/agents/vision-e2e.md"
"""


def _modality_dag(
    project_id: str,
    project_name: str,
    domain_profile: str,
    layers: list[str],
    output_layers: list[str],
    ticket_title: str,
    ticket_desc: str,
) -> dict[str, Any]:
    return {
        "project_id": project_id,
        "project_name": project_name,
        "domain_profile": domain_profile,
        "architectural_layers": layers,
        "output_layers": output_layers,
        "tickets": [
            {
                "id": "T01",
                "title": ticket_title,
                "description": ticket_desc,
                "status": "queued",
                "depends_on": [],
                "layers_impacted": layers,
                "implementation_state": "make_it_red",
                "model_assignment": {
                    "model": "inkling-2-mini",
                    "rationale": "Fast 1-slice modality micro-project",
                    "user_override": False,
                    "context_tokens": 0,
                },
                "worktree_branch": None,
                "milestone_id": "m1-core",
            }
        ],
        "milestones": [
            {
                "id": "m1-core",
                "version": "v0.1.0",
                "label": f"{domain_profile} v0.1.0",
                "required_tickets": ["T01"],
                "vision_e2e_passed": False,
                "stable_git_tag": None,
                "standup_review_artifact": None,
            }
        ],
    }


def run_uat_m01() -> dict[str, Any]:
    """cli_script: 1-slice Rust CLI micro-project (`wordstat`) through 3-tier pipeline,
    proved by executing the compiled release binary in a clean temp directory."""
    ws = make_temp_dir("uat-m01-cli")
    clean_dir = make_temp_dir("uat-m01-clean-exec")
    try:
        cargo_toml = """[package]
name = "wordstat"
version = "0.1.0"
edition = "2021"
"""
        stub_main = """fn main() {
    println!("stub");
}
"""
        desc = (
            "Implement a zero-dependency Rust CLI tool `wordstat` in `src/main.rs` with unit/integration tests in `tests/cli.rs`:\n"
            "1. Reads text from stdin (or from a file path passed via `--file <path>`).\n"
            "2. Outputs word count, line count, and byte count.\n"
            "3. Supports `--json` flag printing JSON `{\"lines\":N,\"words\":N,\"bytes\":N}` to stdout.\n"
            "4. Supports `--upper` flag converting the echoed summary/input mode or printing `LINES=N WORDS=N BYTES=N` (uppercase keys).\n"
            "5. Exits with non-zero exit code (e.g. 2) and writes an error message to stderr on unknown flags (e.g. `--bogus`) or missing `--file` path.\n"
            "Keep everything in Rust stdlib only (no external crates). Commit your changes before advancing."
        )
        dag = _modality_dag(
            "uat-cli-wordstat",
            "WordStat CLI Micro-Project",
            "cli_script",
            ["Core", "CLI Output"],
            ["CLI Output"],
            "Implement wordstat CLI with flags, stdin/stdout, and error exit codes",
            desc,
        )
        git_init_workspace(
            ws,
            {
                "Cargo.toml": cargo_toml,
                "src/main.rs": stub_main,
                "prism.config.toml": _modality_config(["cargo test"]),
                ".prism/tickets-dag.json": json.dumps(dag, indent=2),
                "docs/PRD.md": f"# PRD: wordstat CLI\n\n{desc}\n",
            },
        )

        t0 = time.time()
        run_res = run_cmd(
            [str(PRISM_BIN), "run", "--max-parallel", "1"],
            cwd=ws,
            env={"PRISM_HARNESS_TIMEOUT_SECS": "240"},
            timeout=600,
        )
        elapsed = round(time.time() - t0, 2)
        if run_res.returncode != 0:
            write_evidence(
                "UAT-M01",
                "run_failure.json",
                {"returncode": run_res.returncode, "stdout": run_res.stdout, "stderr": run_res.stderr},
            )
            raise AssertionError(f"prism run failed for cli_script: {run_res.stderr or run_res.stdout}")

        dag_after = json.loads((ws / ".prism" / "tickets-dag.json").read_text(encoding="utf-8"))
        assert dag_after["tickets"][0]["status"] == "verified", f"T01 not verified: {dag_after}"
        assert dag_after["milestones"][0]["vision_e2e_passed"] is True, "Milestone E2E did not pass"

        # Compile release binary and copy to clean temp dir to prove standalone execution
        build_res = run_cmd(["cargo", "build", "--release"], cwd=ws, timeout=180)
        if build_res.returncode != 0:
            raise AssertionError(f"cargo build --release failed: {build_res.stderr}")
        bin_src = ws / "target" / "release" / "wordstat"
        bin_dst = clean_dir / "wordstat"
        shutil.copy2(bin_src, bin_dst)

        # Prove 1: stdin + --json
        p_json = run_cmd([str(bin_dst), "--json"], cwd=clean_dir, stdin_text="hello world\nprism cli\n")
        assert p_json.returncode == 0, f"--json failed: {p_json.stderr}"
        parsed = json.loads(p_json.stdout.strip())
        assert parsed["lines"] == 2 and parsed["words"] == 4, f"Unexpected JSON stats: {parsed}"

        # Prove 2: --file + --upper
        sample_file = clean_dir / "sample.txt"
        sample_file.write_text("one two three\n", encoding="utf-8")
        p_file = run_cmd([str(bin_dst), "--file", str(sample_file), "--upper"], cwd=clean_dir)
        assert p_file.returncode == 0 and "3" in p_file.stdout, f"--file/--upper failed: {p_file.stdout} {p_file.stderr}"

        # Prove 3: unknown flag -> non-zero exit code + stderr
        p_bad = run_cmd([str(bin_dst), "--unknown-flag-xyz"], cwd=clean_dir)
        assert p_bad.returncode != 0 and len(p_bad.stderr.strip()) > 0, (
            f"Expected non-zero exit & stderr for unknown flag, got rc={p_bad.returncode} err={p_bad.stderr!r}"
        )

        # Prove 4: missing file -> non-zero exit code
        p_missing = run_cmd([str(bin_dst), "--file", str(clean_dir / "does-not-exist.txt")], cwd=clean_dir)
        assert p_missing.returncode != 0, "Expected non-zero exit for missing file"

        ev_path = write_evidence(
            "UAT-M01",
            "evidence.json",
            {
                "elapsed_secs": elapsed,
                "dag_status": dag_after["tickets"][0]["status"],
                "milestone_e2e_passed": dag_after["milestones"][0]["vision_e2e_passed"],
                "json_probe": {"rc": p_json.returncode, "stdout": p_json.stdout.strip(), "parsed": parsed},
                "file_upper_probe": {"rc": p_file.returncode, "stdout": p_file.stdout.strip()},
                "bad_flag_probe": {"rc": p_bad.returncode, "stderr": p_bad.stderr.strip()},
                "missing_file_probe": {"rc": p_missing.returncode, "stderr": p_missing.stderr.strip()},
            },
        )
        return {
            "status": "PASS",
            "elapsed_secs": elapsed,
            "evidence": str(ev_path),
            "summary": f"cli_script built via 3-tier pipeline in {elapsed}s and proved in clean temp dir",
        }
    finally:
        shutil.rmtree(ws, ignore_errors=True)
        shutil.rmtree(clean_dir, ignore_errors=True)


def run_uat_m02() -> dict[str, Any]:
    """tui_app: 1-slice Python stdlib raw-TTY TUI micro-project (`taskpick.py`) through 3-tier pipeline,
    proved over a real Linux PTY with keystrokes, navigation, selection, and clean quit."""
    ws = make_temp_dir("uat-m02-tui")
    try:
        desc = (
            "Implement a tiny zero-dependency Python 3 TUI application in `taskpick.py` with unit tests in `test_taskpick.py`:\n"
            "1. Renders a 3-item menu (`Alpha`, `Beta`, `Gamma`) to stdout using ANSI screen output, marking the active item with `> ` (initially `> Alpha`).\n"
            "2. Reads single keystrokes from stdin using `tty`/`termios` raw mode when stdin is a TTY (with fallback to `sys.stdin.read(1)`):\n"
            "   - `j` or Down arrow (`\\x1b[B`): moves cursor down (clamped at last item) and re-renders.\n"
            "   - `k` or Up arrow (`\\x1b[A`): moves cursor up (clamped at first item) and re-renders.\n"
            "   - Enter (`\\r` or `\\n`): prints `SELECTED:<item>` and exits with code 0.\n"
            "   - `q`: prints `QUIT` and exits cleanly with code 0.\n"
            "3. Ensure `termios` settings are restored in a `finally` block so the terminal is never left corrupted.\n"
            "4. `python3 -m unittest test_taskpick.py` must pass. Commit all changes before advancing."
        )
        dag = _modality_dag(
            "uat-tui-taskpick",
            "TaskPick TUI Micro-Project",
            "tui_app",
            ["State", "TUI Screen"],
            ["TUI Screen"],
            "Implement interactive ANSI/PTY task picker TUI with navigation and quit",
            desc,
        )
        git_init_workspace(
            ws,
            {
                "taskpick.py": "#!/usr/bin/env python3\nprint('stub')\n",
                "prism.config.toml": _modality_config(["python3 -m unittest discover -s . -p 'test_*.py'"]),
                ".prism/tickets-dag.json": json.dumps(dag, indent=2),
                "docs/PRD.md": f"# PRD: taskpick TUI\n\n{desc}\n",
            },
        )

        t0 = time.time()
        run_res = run_cmd(
            [str(PRISM_BIN), "run", "--max-parallel", "1"],
            cwd=ws,
            env={"PRISM_HARNESS_TIMEOUT_SECS": "240"},
            timeout=600,
        )
        elapsed = round(time.time() - t0, 2)
        if run_res.returncode != 0:
            write_evidence(
                "UAT-M02",
                "run_failure.json",
                {"returncode": run_res.returncode, "stdout": run_res.stdout, "stderr": run_res.stderr},
            )
            raise AssertionError(f"prism run failed for tui_app: {run_res.stderr or run_res.stdout}")

        dag_after = json.loads((ws / ".prism" / "tickets-dag.json").read_text(encoding="utf-8"))
        assert dag_after["tickets"][0]["status"] == "verified", f"T01 not verified: {dag_after}"
        assert dag_after["milestones"][0]["vision_e2e_passed"] is True, "Milestone E2E did not pass"

        # Drive taskpick.py over a REAL PTY: navigate down ('j') -> Beta, select ('\r') -> SELECTED:Beta
        def drive_pty(keys: list[bytes]) -> tuple[int, str]:
            master_fd, slave_fd = pty.openpty()
            proc = subprocess.Popen(
                ["python3", str(ws / "taskpick.py")],
                stdin=slave_fd,
                stdout=slave_fd,
                stderr=slave_fd,
                cwd=str(ws),
                close_fds=True,
            )
            os.close(slave_fd)
            chunks: list[bytes] = []
            try:
                def drain(wait_s: float = 0.25) -> None:
                    end = time.time() + wait_s
                    while time.time() < end:
                        r, _, _ = select.select([master_fd], [], [], 0.05)
                        if not r:
                            continue
                        try:
                            data = os.read(master_fd, 4096)
                            if not data:
                                break
                            chunks.append(data)
                        except OSError:
                            break

                drain(0.4)
                for k in keys:
                    os.write(master_fd, k)
                    drain(0.25)
                rc = proc.wait(timeout=5)
                drain(0.2)
                return rc, b"".join(chunks).decode("utf-8", errors="replace")
            finally:
                if proc.poll() is None:
                    proc.kill()
                os.close(master_fd)

        rc_sel, screen_sel = drive_pty([b"j", b"\r"])
        assert rc_sel == 0, f"PTY select exited with {rc_sel}: {screen_sel!r}"
        assert "Alpha" in screen_sel and "Beta" in screen_sel, f"Menu items missing on PTY: {screen_sel!r}"
        assert "SELECTED:Beta" in screen_sel, f"Expected SELECTED:Beta after 'j'+Enter, got: {screen_sel!r}"

        rc_quit, screen_quit = drive_pty([b"q"])
        assert rc_quit == 0 and "QUIT" in screen_quit, f"Expected clean QUIT on 'q', got rc={rc_quit} out={screen_quit!r}"

        ev_path = write_evidence(
            "UAT-M02",
            "evidence.json",
            {
                "elapsed_secs": elapsed,
                "dag_status": dag_after["tickets"][0]["status"],
                "milestone_e2e_passed": dag_after["milestones"][0]["vision_e2e_passed"],
                "pty_select": {"rc": rc_sel, "screen": screen_sel},
                "pty_quit": {"rc": rc_quit, "screen": screen_quit},
            },
        )
        return {
            "status": "PASS",
            "elapsed_secs": elapsed,
            "evidence": str(ev_path),
            "summary": f"tui_app built via 3-tier pipeline in {elapsed}s and proved over real PTY",
        }
    finally:
        shutil.rmtree(ws, ignore_errors=True)


def run_uat_m03() -> dict[str, Any]:
    """library_full_repo: 1-slice Rust library crate (`semver_mini`) through 3-tier pipeline,
    proved via a separate consumer crate importing ONLY the public API."""
    ws = make_temp_dir("uat-m03-lib")
    consumer_dir = make_temp_dir("uat-m03-consumer")
    try:
        cargo_toml = """[package]
name = "semver_mini"
version = "0.1.0"
edition = "2021"
"""
        stub_lib = """// Placeholder library stub
"""
        desc = (
            "Implement a zero-dependency Rust library crate `semver_mini` in `src/lib.rs` with thorough unit tests:\n"
            "Public API contract:\n"
            "1. `#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)] pub struct Version { pub major: u64, pub minor: u64, pub patch: u64 }`\n"
            "2. `#[derive(Debug, Clone, PartialEq, Eq)] pub enum ParseError { InvalidFormat, InvalidNumber }` (implementing `Display` and `std::error::Error`)\n"
            "3. `pub fn parse_version(input: &str) -> Result<Version, ParseError>` parsing strict `MAJOR.MINOR.PATCH` (rejecting empty, missing parts, extra parts, negative/non-numeric parts).\n"
            "4. `pub fn is_compatible(required: &Version, candidate: &Version) -> bool`: true iff `candidate.major == required.major && candidate >= required` (for major >= 1), or exact `major==0 && minor==required.minor && patch>=required.patch`.\n"
            "Keep internal helper functions private. Commit all changes before advancing."
        )
        dag = _modality_dag(
            "uat-lib-semver-mini",
            "SemverMini Library Micro-Project",
            "library_full_repo",
            ["Parser", "Public API"],
            ["Public API"],
            "Implement semver_mini public API and unit tests",
            desc,
        )
        git_init_workspace(
            ws,
            {
                "Cargo.toml": cargo_toml,
                "src/lib.rs": stub_lib,
                "prism.config.toml": _modality_config(["cargo test"]),
                ".prism/tickets-dag.json": json.dumps(dag, indent=2),
                "docs/PRD.md": f"# PRD: semver_mini library\n\n{desc}\n",
            },
        )

        t0 = time.time()
        run_res = run_cmd(
            [str(PRISM_BIN), "run", "--max-parallel", "1"],
            cwd=ws,
            env={"PRISM_HARNESS_TIMEOUT_SECS": "240"},
            timeout=600,
        )
        elapsed = round(time.time() - t0, 2)
        if run_res.returncode != 0:
            write_evidence(
                "UAT-M03",
                "run_failure.json",
                {"returncode": run_res.returncode, "stdout": run_res.stdout, "stderr": run_res.stderr},
            )
            raise AssertionError(f"prism run failed for library_full_repo: {run_res.stderr or run_res.stdout}")

        dag_after = json.loads((ws / ".prism" / "tickets-dag.json").read_text(encoding="utf-8"))
        assert dag_after["tickets"][0]["status"] == "verified", f"T01 not verified: {dag_after}"
        assert dag_after["milestones"][0]["vision_e2e_passed"] is True, "Milestone E2E did not pass"

        # Prove via a completely separate consumer crate importing ONLY the public API
        (consumer_dir / "src").mkdir(parents=True, exist_ok=True)
        (consumer_dir / "Cargo.toml").write_text(
            f"""[package]
name = "semver_mini_consumer"
version = "0.1.0"
edition = "2021"

[dependencies]
semver_mini = {{ path = "{ws}" }}
""",
            encoding="utf-8",
        )
        (consumer_dir / "src" / "lib.rs").write_text(
            """use semver_mini::{is_compatible, parse_version, ParseError, Version};

#[test]
fn public_api_parse_order_and_compatibility() {
    let v1 = parse_version("1.2.3").expect("valid semver");
    assert_eq!(v1, Version { major: 1, minor: 2, patch: 3 });
    let v2 = parse_version("1.5.0").expect("valid semver");
    let v3 = parse_version("2.0.0").expect("valid semver");
    assert!(v1 < v2 && v2 < v3);
    assert!(is_compatible(&v1, &v2));
    assert!(!is_compatible(&v1, &v3));

    let v01 = parse_version("0.2.1").expect("valid 0.x");
    let v02 = parse_version("0.2.5").expect("valid 0.x");
    let v03 = parse_version("0.3.0").expect("valid 0.x");
    assert!(is_compatible(&v01, &v02));
    assert!(!is_compatible(&v01, &v03));

    assert!(matches!(parse_version("1.2"), Err(ParseError::InvalidFormat)));
    assert!(matches!(parse_version("1.x.3"), Err(ParseError::InvalidNumber)));
}
""",
            encoding="utf-8",
        )
        consumer_res = run_cmd(["cargo", "test"], cwd=consumer_dir, timeout=180)
        if consumer_res.returncode != 0:
            raise AssertionError(
                f"Separate consumer crate test failed:\n{consumer_res.stdout}\n{consumer_res.stderr}"
            )

        ev_path = write_evidence(
            "UAT-M03",
            "evidence.json",
            {
                "elapsed_secs": elapsed,
                "dag_status": dag_after["tickets"][0]["status"],
                "milestone_e2e_passed": dag_after["milestones"][0]["vision_e2e_passed"],
                "consumer_test_rc": consumer_res.returncode,
                "consumer_test_stdout": consumer_res.stdout,
            },
        )
        return {
            "status": "PASS",
            "elapsed_secs": elapsed,
            "evidence": str(ev_path),
            "summary": f"library_full_repo built via 3-tier pipeline in {elapsed}s and proved by separate consumer crate",
        }
    finally:
        shutil.rmtree(ws, ignore_errors=True)
        shutil.rmtree(consumer_dir, ignore_errors=True)


SCENARIOS = {
    "UAT-M01": run_uat_m01,
    "UAT-M02": run_uat_m02,
    "UAT-M03": run_uat_m03,
}
