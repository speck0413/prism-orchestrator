#!/usr/bin/env python3
"""Retrospective over a finished PRISM run: which prompt lines helped or hurt.

A developer tool, outside PRISM core (PRISM itself never parses agent output). It reads what a
run left in a workspace and prints one row per prompt hash and role:

    python3 scripts/retro.py <workspace> [--json]

Inputs (all written by PRISM, read-only here):
- `.prism/state/events.jsonl`: the `usage` event of every dispatch, with its `config.prompts`
  hash (the prompt and agent files it read) and `config.shown` (the optional pieces it showed).
- `.prism/state/run-state.json`: each ticket's step runs, with the saved agent log of each.
- `.prism/state/logs/<ticket>/<step>-<n>-agent.log`: the harness output. Claude's JSON result
  carries `num_turns`, `usage` and `permission_denials`; a stream-json log also carries every
  tool call (repeated commands, whole-file reads, turns after the check passed).
- `.prism/tickets-dag.json`: ticket status and `gate_commands` (the check).

Counters per dispatch, then summed per (prompt hash, role):
- denials by cause (`&&`, `;`, pipe, `$VAR`, `/tmp`, heredoc, other);
- repeated identical Bash commands;
- turns after the last passing run of a check command (stream logs only);
- signal retries (a run that ended without a valid signal);
- whole-file reads (a Read with no offset/limit; stream logs only);
- input tokens per resolved (verified) ticket.

Retro rule (see the council notes): a line whose counter stays near zero with it shown is a
candidate to cut (confirm with a small ablation); a counter that stays high despite the line
means the line does not work: enforce it elsewhere or rewrite it, do not add text.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from collections import defaultdict
from pathlib import Path

CAUSES = [
    ("&&", re.compile(r"&&")),
    ("heredoc", re.compile(r"<<")),
    (";", re.compile(r";")),
    ("pipe", re.compile(r"(?<!\|)\|(?!\|)")),
    ("$VAR", re.compile(r"\$\{?[A-Za-z_]")),
    ("/tmp", re.compile(r"(^|[\s'\"=])/tmp(/|\b)")),
]


def denial_cause(command: str) -> str:
    for name, pattern in CAUSES:
        if pattern.search(command):
            return name
    return "other"


def json_objects(text: str) -> list[dict]:
    """Every JSON object in a log: the whole text, else one per line."""
    text = text.split("\n--- stderr ---\n", 1)[0]
    try:
        value = json.loads(text)
        return [value] if isinstance(value, dict) else [v for v in value if isinstance(v, dict)]
    except (json.JSONDecodeError, TypeError):
        pass
    out = []
    for line in text.splitlines():
        line = line.strip()
        if line.startswith("{"):
            try:
                value = json.loads(line)
            except json.JSONDecodeError:
                continue
            if isinstance(value, dict):
                out.append(value)
    return out


def tool_calls(objects: list[dict]):
    """(tool name, input, ok) per tool call of a stream-json log, in order; ok is None unknown."""
    results: dict[str, bool] = {}
    calls = []
    for obj in objects:
        content = (obj.get("message") or {}).get("content")
        if not isinstance(content, list):
            continue
        for part in content:
            if not isinstance(part, dict):
                continue
            if part.get("type") == "tool_use":
                calls.append((part.get("id"), part.get("name", ""), part.get("input") or {}))
            elif part.get("type") == "tool_result":
                results[part.get("tool_use_id")] = not part.get("is_error", False)
    return [(name, inp, results.get(cid)) for cid, name, inp in calls]


def analyse_log(path: Path, checks: set[str]) -> dict:
    row = {
        "turns": 0,
        "input_tokens": 0,
        "denials": defaultdict(int),
        "repeated_commands": 0,
        "whole_file_reads": 0,
        "turns_after_check_passed": None,
    }
    try:
        objects = json_objects(path.read_text(errors="replace"))
    except OSError:
        return row
    for obj in objects:
        if obj.get("type") == "result":
            row["turns"] = int(obj.get("num_turns") or 0)
            usage = obj.get("usage") or {}
            row["input_tokens"] = sum(
                int(usage.get(k) or 0)
                for k in ("input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens")
            )
            for denial in obj.get("permission_denials") or []:
                tool_input = denial.get("tool_input") or {}
                command = str(tool_input.get("command", ""))
                if command:
                    cause = denial_cause(command)
                elif str(tool_input.get("file_path", "")).startswith("/tmp"):
                    cause = "/tmp"
                else:
                    cause = str(denial.get("tool_name", "other"))
                row["denials"][cause] += 1
    calls = tool_calls(objects)
    if calls:
        seen: dict[str, int] = defaultdict(int)
        last_pass = None
        for i, (name, inp, ok) in enumerate(calls):
            if name == "Bash":
                command = str(inp.get("command", "")).strip()
                seen[command] += 1
                if command in checks and ok:
                    last_pass = i
            elif name == "Read" and "offset" not in inp and "limit" not in inp:
                row["whole_file_reads"] += 1
        row["repeated_commands"] = sum(n - 1 for n in seen.values() if n > 1)
        if last_pass is not None:
            row["turns_after_check_passed"] = len(calls) - 1 - last_pass
    return row


def load_jsonl(path: Path) -> list[dict]:
    out = []
    try:
        for line in path.read_text(errors="replace").splitlines():
            try:
                out.append(json.loads(line))
            except json.JSONDecodeError:
                continue
    except OSError:
        pass
    return out


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("workspace", type=Path)
    parser.add_argument("--json", action="store_true", help="print the rows as JSON")
    args = parser.parse_args()
    ws: Path = args.workspace
    state = ws / ".prism/state"
    try:
        run_state = json.loads((state / "run-state.json").read_text())
    except (OSError, json.JSONDecodeError) as err:
        print(f"no run state in {ws}: {err}", file=sys.stderr)
        return 1
    try:
        dag = json.loads((ws / ".prism/tickets-dag.json").read_text())
    except (OSError, json.JSONDecodeError):
        dag = {"tickets": []}
    tickets = {t["id"]: t for t in dag.get("tickets", [])}

    # Usage events per (ticket, step), in order: one per agent dispatch.
    usage: dict[tuple[str, str], list[dict]] = defaultdict(list)
    for event in load_jsonl(state / "events.jsonl"):
        if event.get("event_type") == "usage" and event.get("ticket_id") and event.get("state"):
            usage[(event["ticket_id"], event["state"])].append(event)

    groups: dict[tuple[str, str], dict] = {}
    for ticket_id, ts in (run_state.get("tickets") or {}).items():
        ticket = tickets.get(ticket_id, {})
        checks = {c.strip() for c in ticket.get("gate_commands", [])}
        resolved = ticket.get("status") == "verified"
        seen: dict[str, int] = defaultdict(int)
        for run in ts.get("runs", []):
            if run.get("model") == "commands":
                continue
            step = run.get("state_id", "")
            index = seen[step]
            seen[step] += 1
            events = usage.get((ticket_id, step), [])
            config = (events[index].get("config") if index < len(events) else None) or {}
            key = (config.get("prompts", "unknown"), step)
            g = groups.setdefault(
                key,
                {
                    "prompt_hash": key[0],
                    "role": step,
                    "shown": set(),
                    "dispatches": 0,
                    "turns": 0,
                    "denials": defaultdict(int),
                    "repeated_commands": 0,
                    "whole_file_reads": 0,
                    "turns_after_check_passed": [],
                    "signal_retries": 0,
                    "input_tokens": 0,
                    "resolved_input_tokens": 0,
                    "resolved_tickets": set(),
                },
            )
            g["dispatches"] += 1
            g["shown"].update(config.get("shown", []))
            if run.get("result") == "error":
                g["signal_retries"] += 1
            log = run.get("log")
            if not log:
                continue
            row = analyse_log(ws / log, checks)
            g["turns"] += row["turns"]
            g["input_tokens"] += row["input_tokens"]
            for cause, n in row["denials"].items():
                g["denials"][cause] += n
            g["repeated_commands"] += row["repeated_commands"]
            g["whole_file_reads"] += row["whole_file_reads"]
            if row["turns_after_check_passed"] is not None:
                g["turns_after_check_passed"].append(row["turns_after_check_passed"])
            if resolved:
                g["resolved_input_tokens"] += row["input_tokens"]
                g["resolved_tickets"].add(ticket_id)

    rows = []
    for g in sorted(groups.values(), key=lambda g: (g["role"], g["prompt_hash"])):
        after = g["turns_after_check_passed"]
        rows.append(
            {
                "prompt_hash": g["prompt_hash"],
                "role": g["role"],
                "shown": sorted(g["shown"]),
                "dispatches": g["dispatches"],
                "turns": g["turns"],
                "denials": dict(g["denials"]),
                "repeated_commands": g["repeated_commands"],
                "whole_file_reads": g["whole_file_reads"],
                "turns_after_check_passed_median": sorted(after)[len(after) // 2] if after else None,
                "signal_retries": g["signal_retries"],
                "input_tokens": g["input_tokens"],
                "input_tokens_per_resolved_ticket": (
                    g["resolved_input_tokens"] // len(g["resolved_tickets"]) if g["resolved_tickets"] else None
                ),
            }
        )
    if args.json:
        json.dump(rows, sys.stdout, indent=2)
        print()
        return 0
    if not rows:
        print("no agent dispatches found")
        return 0
    for r in rows:
        denials = ", ".join(f"{k} {v}" for k, v in sorted(r["denials"].items())) or "none"
        print(f"{r['role']}  prompts {r['prompt_hash']}  shown [{', '.join(r['shown'])}]")
        print(
            f"  dispatches {r['dispatches']}  turns {r['turns']}  signal retries {r['signal_retries']}"
            f"  denials: {denials}"
        )
        print(
            f"  repeated commands {r['repeated_commands']}  whole-file reads {r['whole_file_reads']}"
            f"  turns after check passed (median) {r['turns_after_check_passed_median']}"
        )
        print(
            f"  input tokens {r['input_tokens']}"
            f"  per resolved ticket {r['input_tokens_per_resolved_ticket']}"
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
