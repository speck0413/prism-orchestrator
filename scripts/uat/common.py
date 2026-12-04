#!/usr/bin/env python3
"""Shared real-runtime helpers for PRISM UAT Matrix execution.

Every helper executes the real compiled `target/release/prism` CLI and
`target/release/prism-desktop` Tauri binary (via `tauri-driver` on `Xvfb` + `dbus-run-session`).
Zero browser-mock fallbacks and zero `PRISM_MOCK_*` flags are ever used.
"""

from __future__ import annotations

import atexit
import json
import os
import signal
import shutil
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parents[2]
PRISM_BIN = REPO_ROOT / "target" / "release" / "prism"
PRISM_DESKTOP_BIN = REPO_ROOT / "target" / "release" / "prism-desktop"
TAURI_DRIVER_BIN = Path(
    shutil.which("tauri-driver") or os.path.expanduser("~/.cargo/bin/tauri-driver")
)
RESULTS_ROOT = REPO_ROOT / ".prism" / "uat-results"


# --- Process-tree ownership -------------------------------------------------------------------
# Every tree this harness starts (xvfb-run -> Xvfb, dbus-run-session -> tauri-driver -> app) runs
# in its own process group, is killed by that group's handle and waited for. Nothing is killed by
# name, and nothing this harness did not start is ever signalled.

_STARTED_GROUPS: dict[int, "subprocess.Popen[Any]"] = {}


def _children_of(pid: int) -> list[int]:
    """All live descendants of `pid`, read from /proc (Linux only; empty elsewhere)."""
    parent_of: dict[int, int] = {}
    try:
        names = os.listdir("/proc")
    except OSError:
        return []
    for name in names:
        if not name.isdigit():
            continue
        try:
            with open(f"/proc/{name}/stat", encoding="utf-8", errors="replace") as f:
                stat = f.read()
            fields = stat[stat.rindex(")") + 2 :].split()
            if fields[0] == "Z":
                continue
            parent_of[int(name)] = int(fields[1])
        except (OSError, ValueError, IndexError):
            continue
    found: list[int] = []
    frontier = [pid]
    while frontier:
        cur = frontier.pop()
        for child, parent in parent_of.items():
            if parent == cur and child not in found:
                found.append(child)
                frontier.append(child)
    return found


def _group_members(pgid: int) -> list[int]:
    out: list[int] = []
    try:
        names = os.listdir("/proc")
    except OSError:
        return out
    for name in names:
        if not name.isdigit():
            continue
        try:
            with open(f"/proc/{name}/stat", encoding="utf-8", errors="replace") as f:
                stat = f.read()
            fields = stat[stat.rindex(")") + 2 :].split()
            if fields[0] != "Z" and int(fields[2]) == pgid:
                out.append(int(name))
        except (OSError, ValueError, IndexError):
            continue
    return out


def start_group(cmd: list[str], **kwargs: Any) -> "subprocess.Popen[Any]":
    """Start `cmd` as the leader of a new process group that this harness owns."""
    kwargs["start_new_session"] = True
    proc = subprocess.Popen(cmd, **kwargs)
    _STARTED_GROUPS[proc.pid] = proc
    return proc


def kill_group(proc: "subprocess.Popen[Any]", grace: float = 5.0) -> None:
    """Stop the whole tree started by `start_group`: TERM the group, wait, KILL what is left."""
    pgid = proc.pid
    # Members that moved to a session or group of their own (still our descendants) go too.
    stragglers = _children_of(pgid)
    # INT first: it lets `xvfb-run` run its exit trap (it removes its Xauthority folder); TERM and
    # KILL follow for whatever ignores it.
    for sig in (signal.SIGINT, signal.SIGTERM, signal.SIGKILL):
        try:
            os.killpg(pgid, sig)
        except (ProcessLookupError, PermissionError):
            pass
        deadline = time.time() + (5.0 if sig == signal.SIGKILL else grace / 2)
        while time.time() < deadline:
            if proc.poll() is not None and not _group_members(pgid):
                break
            time.sleep(0.05)
        else:
            continue
        break
    for pid in stragglers:
        if pid in _children_of(os.getpid()) or os.path.exists(f"/proc/{pid}"):
            try:
                os.kill(pid, signal.SIGKILL)
            except (ProcessLookupError, PermissionError):
                pass
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        pass
    for stream in (proc.stdout, proc.stderr, proc.stdin):
        try:
            if stream:
                stream.close()
        except Exception:
            pass
    _STARTED_GROUPS.pop(pgid, None)


def kill_all_started_groups() -> None:
    for proc in list(_STARTED_GROUPS.values()):
        kill_group(proc)
    # Anything else this process started and left behind (by its own pid, never by name).
    for pid in _children_of(os.getpid()):
        try:
            os.kill(pid, signal.SIGKILL)
        except (ProcessLookupError, PermissionError):
            pass
    try:
        while True:
            if os.waitpid(-1, os.WNOHANG) == (0, 0):
                break
    except ChildProcessError:
        pass


def leaked_processes() -> list[str]:
    """Processes this harness started that are still alive: members of its groups or its descendants."""
    leaks: dict[int, str] = {}
    pids = set(_children_of(os.getpid()))
    for pgid in list(_STARTED_GROUPS):
        pids.update(_group_members(pgid))
    for pid in pids:
        try:
            with open(f"/proc/{pid}/cmdline", "rb") as f:
                cmd = f.read().replace(b"\0", b" ").decode("utf-8", "replace").strip()
        except OSError:
            continue
        leaks[pid] = f"{pid}: {cmd[:120] or '(no command line)'}"
    return list(leaks.values())


atexit.register(kill_all_started_groups)


def _terminate(signum: int, _frame: Any) -> None:
    raise SystemExit(128 + signum)


# A plain TERM would skip atexit; turn it into a normal exit so the trees above are stopped.
for _sig in (signal.SIGTERM, signal.SIGHUP):
    try:
        signal.signal(_sig, _terminate)
    except (ValueError, OSError):
        pass


def ensure_binaries_exist() -> None:
    if not PRISM_BIN.is_file():
        raise RuntimeError(f"Compiled prism CLI binary not found: {PRISM_BIN}")
    if not PRISM_DESKTOP_BIN.is_file():
        raise RuntimeError(f"Compiled prism-desktop binary not found: {PRISM_DESKTOP_BIN}")
    if not TAURI_DRIVER_BIN.is_file():
        raise RuntimeError(f"tauri-driver not found: {TAURI_DRIVER_BIN}")


def scenario_dir(scenario_id: str) -> Path:
    d = RESULTS_ROOT / scenario_id
    d.mkdir(parents=True, exist_ok=True)
    return d


def write_evidence(scenario_id: str, filename: str, data: Any) -> Path:
    p = scenario_dir(scenario_id) / filename
    if isinstance(data, (dict, list)):
        p.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    elif isinstance(data, bytes):
        p.write_bytes(data)
    else:
        p.write_text(str(data), encoding="utf-8")
    return p


def run_cmd(
    cmd: list[str],
    cwd: Path | str | None = None,
    env: dict[str, str] | None = None,
    timeout: int = 180,
    stdin_text: str | None = None,
) -> subprocess.CompletedProcess[str]:
    merged_env = os.environ.copy()
    # Explicitly strip any PRISM_MOCK_* env vars to guarantee real-runtime execution
    for k in list(merged_env.keys()):
        if k.startswith("PRISM_MOCK"):
            merged_env.pop(k, None)
    if env:
        merged_env.update(env)
    return subprocess.run(
        cmd,
        cwd=str(cwd) if cwd else None,
        env=merged_env,
        input=stdin_text,
        text=True,
        capture_output=True,
        timeout=timeout,
    )


def git_init_workspace(ws: Path, initial_files: dict[str, str] | None = None) -> None:
    ws.mkdir(parents=True, exist_ok=True)
    (ws / ".prism" / "agents").mkdir(parents=True, exist_ok=True)
    # Copy real agent specs from prism-starter
    src_agents = REPO_ROOT / ".prism" / "agents"
    if src_agents.is_dir():
        for md in src_agents.glob("*.md"):
            shutil.copy2(md, ws / ".prism" / "agents" / md.name)
    if initial_files:
        for rel, content in initial_files.items():
            target = ws / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(content, encoding="utf-8")
    # Ensure gitignore excludes .prism/state, .prism/worktrees, .prism/cache
    gi = ws / ".gitignore"
    base_ignore = ".prism/state/\n.prism/worktrees/\n.prism/cache/\ntarget/\nnode_modules/\n"
    if gi.exists():
        existing = gi.read_text(encoding="utf-8")
        if ".prism/state/" not in existing:
            gi.write_text(existing.rstrip() + "\n" + base_ignore, encoding="utf-8")
    else:
        gi.write_text(base_ignore, encoding="utf-8")

    run_cmd(["git", "init", "-b", "master"], cwd=ws)
    run_cmd(["git", "config", "user.email", "prism-uat@local.dev"], cwd=ws)
    run_cmd(["git", "config", "user.name", "PRISM UAT"], cwd=ws)
    run_cmd(["git", "add", "-A"], cwd=ws)
    res = run_cmd(["git", "commit", "-m", "chore: initial UAT workspace"], cwd=ws)
    if res.returncode != 0:
        raise RuntimeError(f"git commit failed in {ws}: {res.stderr}")


def find_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def make_temp_dir(prefix: str) -> Path:
    return Path(tempfile.mkdtemp(prefix=f"prism-uat-{prefix}-"))


# The one session-start error that is retried (once); any other error fails the scenario at once.
RETRYABLE_START_ERROR = "Remote end closed connection without response"
START_ATTEMPTS = 3


class TauriDesktopSession:
    """Drives the real compiled `prism-desktop` binary via `tauri-driver` on `Xvfb` + `dbus-run-session`."""

    def __init__(self, workspace_root: Path, width: int = 1280, height: int = 800):
        self.workspace_root = workspace_root
        self.width = width
        self.height = height
        self.port = find_free_port()
        self.native_port = find_free_port()
        self._proc: subprocess.Popen[str] | None = None
        self.session_id: str | None = None
        self.start_retries = 0
        # Where the new-project wizard keeps its draft, so a run never touches the person's own.
        self.draft_dir = Path(tempfile.mkdtemp(prefix="prism-uat-draft-"))
        # Where the app keeps its list of recent projects (app-settings.json), likewise.
        self.settings_dir = Path(tempfile.mkdtemp(prefix="prism-uat-settings-"))
        # xvfb-run makes a folder for its X authority file with mktemp and leaves it behind when it
        # is stopped from outside; pointing it here lets the session remove it.
        self.x_tmp_dir = Path(tempfile.mkdtemp(prefix="prism-uat-xvfb-"))

    def recent_projects(self) -> list[str]:
        """The project folders the app remembers, read from its app-settings.json."""
        path = self.settings_dir / "app-settings.json"
        if not path.is_file():
            return []
        return list(json.loads(path.read_text(encoding="utf-8")).get("recent_projects", []))

    def _wd_req(
        self, method: str, path: str, body: dict[str, Any] | None = None, timeout: int = 30
    ) -> dict[str, Any]:
        url = f"http://127.0.0.1:{self.port}{path}"
        data = json.dumps(body).encode("utf-8") if body is not None else None
        headers = {"Content-Type": "application/json"} if data is not None else {}
        req = urllib.request.Request(url, data=data, headers=headers, method=method)
        try:
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                raw = resp.read().decode("utf-8")
                return json.loads(raw) if raw else {}
        except urllib.error.HTTPError as e:
            err_body = e.read().decode("utf-8", errors="replace")
            raise RuntimeError(f"WebDriver {method} {path} HTTP {e.code}: {err_body}") from e

    def __enter__(self) -> "TauriDesktopSession":
        # `with` never calls __exit__ when __enter__ raises, so a failed start cleans up itself.
        # Under heavy machine load (parallel builds, benchmarks) the driver sometimes drops the
        # first connection. That one error, and only that one, is retried on a clean tree (the
        # failed one is already stopped), up to START_ATTEMPTS times with a growing pause.
        attempt = 0
        while True:
            attempt += 1
            try:
                return self._start()
            except BaseException as err:
                self.__exit__(None, None, None)
                retryable = isinstance(err, Exception) and RETRYABLE_START_ERROR in str(err)
                if not retryable or attempt >= START_ATTEMPTS:
                    raise
                print(
                    f"[uat] session start failed with '{RETRYABLE_START_ERROR}' "
                    f"(attempt {attempt} of {START_ATTEMPTS}); stopped the failed tree, retrying",
                    flush=True,
                )
                self.start_retries += 1
                time.sleep(2.0 * attempt)
                for d in (self.draft_dir, self.settings_dir, self.x_tmp_dir):
                    d.mkdir(parents=True, exist_ok=True)
                self.port = find_free_port()
                self.native_port = find_free_port()

    def _start(self) -> "TauriDesktopSession":
        ensure_binaries_exist()
        env = os.environ.copy()
        for k in list(env.keys()):
            if k.startswith("PRISM_MOCK"):
                env.pop(k, None)
        env["WEBKIT_DISABLE_DMABUF_RENDERER"] = "1"
        env["GIO_USE_VFS"] = "local"
        env["TAURI_WEBVIEW_AUTOMATION"] = "true"
        env["TAURI_AUTOMATION"] = "true"
        env["PRISM_WORKSPACE"] = str(self.workspace_root)
        # Off in the real app; the UAT clones from local bare repositories (no network).
        env["PRISM_ALLOW_LOCAL_CLONE"] = "1"
        env["PRISM_WIZARD_DRAFT_DIR"] = str(self.draft_dir)
        env["PRISM_APP_SETTINGS_DIR"] = str(self.settings_dir)
        env["TMPDIR"] = str(self.x_tmp_dir)

        cmd = [
            "xvfb-run",
            "-a",
            "-s",
            f"-screen 0 {self.width}x{self.height}x24",
            "dbus-run-session",
            "--",
            str(TAURI_DRIVER_BIN),
            "--port",
            str(self.port),
            "--native-port",
            str(self.native_port),
        ]
        self._proc = start_group(
            cmd,
            cwd=str(self.workspace_root),
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )

        # Wait for tauri-driver /status
        deadline = time.time() + 15.0
        while time.time() < deadline:
            try:
                st = self._wd_req("GET", "/status", timeout=2)
                if st.get("value", {}).get("ready"):
                    break
            except Exception:
                time.sleep(0.2)
        else:
            raise RuntimeError("tauri-driver did not become ready in time")

        res = self._wd_req(
            "POST",
            "/session",
            {
                "capabilities": {
                    "alwaysMatch": {
                        "tauri:options": {
                            "application": str(PRISM_DESKTOP_BIN),
                        }
                    }
                }
            },
            timeout=25,
        )
        self.session_id = res["value"]["sessionId"]

        # Wait for React + Tauri runtime to mount
        deadline = time.time() + 15.0
        while time.time() < deadline:
            info = self.execute_sync(
                "return { hasTauri: Boolean(window.__TAURI_INTERNALS__), "
                "hasRoot: Boolean(document.querySelector('[data-testid=\"facet-ribbon\"]')) };"
            )
            if info and info.get("hasTauri") and info.get("hasRoot"):
                break
            time.sleep(0.25)
        else:
            raise RuntimeError("prism-desktop failed to mount real Tauri UI")

        # Verify we are truly in Tauri runtime (never browser fallback)
        has_tauri = self.execute_sync("return Boolean(window.__TAURI_INTERNALS__);")
        if not has_tauri:
            raise RuntimeError("window.__TAURI_INTERNALS__ is missing; refusing browser mock mode")
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        if self.session_id:
            try:
                self._wd_req("DELETE", f"/session/{self.session_id}", timeout=5)
            except Exception:
                pass
            self.session_id = None
        if self._proc:
            kill_group(self._proc)
            self._proc = None
        shutil.rmtree(self.draft_dir, ignore_errors=True)
        shutil.rmtree(self.settings_dir, ignore_errors=True)
        shutil.rmtree(self.x_tmp_dir, ignore_errors=True)

    def execute_sync(self, script: str, args: list[Any] | None = None) -> Any:
        assert self.session_id
        res = self._wd_req(
            "POST",
            f"/session/{self.session_id}/execute/sync",
            {"script": script, "args": args or []},
            timeout=30,
        )
        return res.get("value")

    def execute_async(self, script: str, args: list[Any] | None = None, timeout: int = 60) -> Any:
        assert self.session_id
        self._wd_req(
            "POST",
            f"/session/{self.session_id}/timeouts",
            {"script": timeout * 1000},
            timeout=10,
        )
        res = self._wd_req(
            "POST",
            f"/session/{self.session_id}/execute/async",
            {"script": script, "args": args or []},
            timeout=timeout + 5,
        )
        return res.get("value")

    def invoke_tauri(self, command: str, payload: dict[str, Any] | None = None, timeout: int = 60) -> Any:
        """Invoke a real Tauri backend command inside the live prism-desktop WebView."""
        res = self.execute_async(
            """
            const cmd = arguments[0];
            const args = arguments[1] || {};
            const done = arguments[arguments.length - 1];
            window.__TAURI_INTERNALS__.invoke(cmd, args)
              .then((val) => done({ ok: true, value: val }))
              .catch((err) => done({ ok: false, error: String(err) }));
            """,
            [command, payload or {}],
            timeout=timeout,
        )
        if not res or not res.get("ok"):
            raise RuntimeError(f"Tauri invoke('{command}') failed: {res}")
        return res["value"]

    def click_testid(self, testid: str, timeout: float = 10.0) -> None:
        deadline = time.time() + timeout
        while time.time() < deadline:
            ok = self.execute_sync(
                """
                const el = document.querySelector(`[data-testid="${arguments[0]}"]`);
                if (!el) return false;
                el.scrollIntoView({ block: 'center', inline: 'center' });
                el.click();
                return true;
                """,
                [testid],
            )
            if ok:
                return
            time.sleep(0.15)
        raise RuntimeError(f"Could not find/click data-testid='{testid}' within {timeout}s")

    def click_button_in(self, testid: str, timeout: float = 15.0) -> None:
        """Press the enabled button inside (or at) a testid, as a person does. The run header keeps the old
        exec-* testids on a wrapper around its one button."""
        deadline = time.time() + timeout
        while time.time() < deadline:
            ok = self.execute_sync(
                """
                const root = document.querySelector(`[data-testid="${arguments[0]}"]`);
                if (!root) return false;
                const btn = root.matches('button') ? root : root.querySelector('button');
                if (!btn || btn.disabled || btn.getAttribute('aria-disabled') === 'true') return false;
                btn.scrollIntoView({ block: 'center', inline: 'center' });
                btn.click();
                return true;
                """,
                [testid],
            )
            if ok:
                return
            time.sleep(0.15)
        raise RuntimeError(f"Could not find/press an enabled button in data-testid='{testid}' within {timeout}s")

    def wait_for_testid(self, testid: str, timeout: float = 15.0) -> str:
        deadline = time.time() + timeout
        while time.time() < deadline:
            txt = self.execute_sync(
                """
                const el = document.querySelector(`[data-testid="${arguments[0]}"]`);
                return el ? (el.innerText || el.textContent || el.value || 'PRESENT') : null;
                """,
                [testid],
            )
            if txt is not None:
                return str(txt)
            time.sleep(0.2)
        raise RuntimeError(f"Timed out waiting for data-testid='{testid}'")

    def set_input_value(self, testid: str, value: str, timeout: float = 10.0) -> None:
        deadline = time.time() + timeout
        while time.time() < deadline:
            ok = self.execute_sync(
                """
                const root = document.querySelector(`[data-testid="${arguments[0]}"]`);
                if (!root) return false;
                // A note box is a MarkdownField: once its editor has loaded the text goes in through the field.
                const field = window.__prismFields && window.__prismFields[arguments[0]];
                if (field) { field.set(arguments[1]); return true; }
                const el = (root.tagName === 'INPUT' || root.tagName === 'TEXTAREA')
                  ? root : root.querySelector('input, textarea');
                if (!el) return false;
                const proto = el.tagName === 'TEXTAREA'
                  ? window.HTMLTextAreaElement.prototype
                  : window.HTMLInputElement.prototype;
                const setter = Object.getOwnPropertyDescriptor(proto, 'value').set;
                setter.call(el, arguments[1]);
                el.dispatchEvent(new Event('input', { bubbles: true }));
                el.dispatchEvent(new Event('change', { bubbles: true }));
                return true;
                """,
                [testid, value],
            )
            if ok:
                return
            time.sleep(0.15)
        raise RuntimeError(f"Could not set value on data-testid='{testid}'")

    def screenshot_png(self, dest: Path) -> Path:
        assert self.session_id
        import base64

        res = self._wd_req("GET", f"/session/{self.session_id}/screenshot", timeout=15)
        raw = base64.b64decode(res["value"])
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(raw)
        return dest
