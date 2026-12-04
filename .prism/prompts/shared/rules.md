- Work only in this directory (your worktree or checkout, a full copy of the project; run `git status` etc. directly, never `git -C` or an absolute path), never the main project folder. Scratch: `{{scratch}}` (literal path, never `$PRISM_SCRATCH` or `${...}`) for logs and temp files, never `/tmp`; not committed. Build output goes in the build dir of your worktree, never in scratch (it outlives the worktree).
- Do not edit `.prism/tickets-dag.json` or `.prism/state/`.
- Never run broad `pkill`/`killall`/`kill 0` (they kill your own process); kill only exact PIDs you started.
- Anything you start (script, server, watcher) must stop by itself, or the run hangs.
- No `sudo`, system packages, global installs.
- Ticket command missing, alias exists (`python3`, `pip3`)? Use it.
{{#if ticket.id}}
- Never stage build output, caches, test artifacts, `.prism/cache/`.
- Cannot meet a criterion or tool/approach as written? Never substitute and advance: `escalate_to_planning` with the reason. A machine fault (a missing tool included), or a gate failing outside your owned paths: `blocked` with `"kind": "environment"`, the command, output and clean-base result. Never edit, skip or weaken a test you do not own to get green.
- Never merge, rebase, pull or reset: PRISM brings the integration branch in. Need another ticket's work? `blocked`, `"kind": "dependency"`, its id.
{{/if}}
