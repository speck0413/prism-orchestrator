# Writing a PRISM add-on pack

A pack teaches PRISM a domain (SystemVerilog, firmware, a game engine) with data, markdown and four JSON
messages. A pack never starts agents, models or tools: PRISM runs every command. A pack describes flows,
reads logs and evidence, and answers tool questions. PRISM's core knows nothing about any one domain.

## The quick way: scaffold, fill in, check, approve

PRISM's own AI flow (or you) authors a pack like this:

1. **Scaffold.** `prism scaffold apply prism-pack-sidecar --dir . --param project_name="Acme Lint"` writes
   `.prism/packs/acme-lint/` (a shell sidecar). For a Rust library use `prism-pack-native`; it writes
   `packs/acme-lint/` (a `cdylib` on `prism-pack-sdk`).
2. **Fill in.** Replace the example `ERROR <file>:<line> <rule> <message>` log parser with your tool's real
   format, write the flow (`flows/<id>/workflow.toml`), the planner and interview fragments, the gate-lint
   texts and the fixtures.
3. **Check.** `prism pack check .prism/packs/acme-lint` until every line says PASS.
4. **A person approves.** Settings, AI tools, Add-ons, Approve (or `prism pack approve acme-lint` in a terminal).
   An agent cannot approve: the command refuses without a terminal. Any later change to the folder, by anyone,
   changes its SHA-256 and asks again.

## Where packs live and how they run

| Where | What it may hold |
| --- | --- |
| `<PRISM folder>/packs/<id>/` | shipped with PRISM |
| your user packs folder (`$PRISM_PACKS_DIR`, else your data folder) | any pack, native too |
| `.prism/packs/<id>/` in a project | data and scripts only; **native code is never loaded from a project folder** |

An earlier folder wins when ids clash. The folder name equals the pack id (`a-z`, `0-9`, `-`, `_`).
`pack.toml` has `id`, `version`, and either `sidecar = ["sh", "pack.sh"]` or `native = "lib.so"`, plus
optional `timeout_secs` and `[[fixture]]` tables.

**Transport: one process per call.** The message name is the last argument, the JSON request is on stdin and
the reply is one JSON object on stdout, under a timeout. A native library runs as `prism pack-host <lib>
<message>`: one call, then exit, so a crash never reaches PRISM. Three failures in one run switch the pack to
its file defaults and raise one "failing" card; the run goes on.

**Trust.** A pack runs only after a person pinned the SHA-256 of its whole folder. New or changed packs raise
a card in Needs you (and `prism pack approve`). Until then PRISM behaves as if the pack were not installed.
A signature, when present, only names the publisher.

## The four messages

An unknown message returns `{"unsupported":true}` and the file default applies. Fields are only ever added.

| Message | Request | Reply |
| --- | --- | --- |
| `describe` | `{}` | id, version, `protocol_min`/`protocol_max`, one-sentence `summary`, `flows`, `gate_lint`, `layers`, `planner_fragment`, `interview_fragment`, and any extra fields (experts, scaffolds, prechecks...) |
| `detect` | `{"root": "<folder>"}` | `score` (0..100), `reasons`, `globs` |
| `digest` | `{"kind": "log"\|"evidence"\|"brief", "exit_code": n, "paths": [...]}` | `findings` (`file`, `line`, `rule`, `severity`, `message`) and a `summary` |
| `run` | `{"tool": "...", "args": [...], "cwd": "...", "env": {...}}` | the tool's output: `{exit_code, stdout, stderr}`; `prism pack run <pack> <tool> <args>` calls it |

`describe.flows` is a list of `{id, domain, globs, workflow}`: the flow id (`[state_machines.flows.<id>]`),
its domain (default: the pack id), the file globs that belong to it, and the folder of its `workflow.toml`
inside the pack. Flow ids use lowercase letters, digits and hyphens.

## `prism pack run <pack> <tool> [args...]`

Runs one tool of a pack (`run` message). The request is `{tool, args, cwd, env}`: `cwd` is the folder the tool
works in (the project, or a ticket's folder; the pack itself runs in its own folder) and `env` holds the
caller's `PRISM_*` variables. A reply of `{exit_code, stdout, stderr}` is printed as such (stdout to stdout,
stderr to stderr) and `prism` exits with `exit_code`, so a tool works in a gate command or as
`eval "$(prism pack run sv ticket-env)"`. Any other reply is printed as JSON. A pack that is not approved, or
has no such tool, exits 2 with a plain sentence. Agents may run `prism pack run <pack> ...` without asking, only
for packs a person approved and the project uses (next to `prism nav` in the command allowlist).

## `prism pack install <pack> [--param name=value]...`

A pack ships its flows as workflow template folders (`workflow.toml` written as
`[state_machines.implementation]`, with `{{parameters}}` and an `agents/` folder). Install renders each one
with the setup answers and places it: the pack's `default = true` flow becomes the project's default flow, every
other flow becomes `[state_machines.flows.<id>]`. A flow with `installed_when = { key = "value" }` is installed
only when that setup answer matches. A question that `also_sets` other parameters passes its answer on. The
pack's experts get `[roles."<expert>"]` entries on their tier (`fast`, `planning` or `high_stakes`; an entry a
person wrote is kept), and the `high_stakes` alias resolves to the `high_stakes_review` role's model, else the
planning model. The pack is added to `[packs] active`. Per-state `expert` and `timeout_secs` are honoured as for
any flow. The pack must be approved first.

## Flows

A flow is an ordinary state machine, `[state_machines.flows.<id>]` of `prism.config.toml` (or a template with
a `[state_machines.flows.<id>]` table: its `{{parameter}}` placeholders are expanded like the default flow's).
A ticket whose `flow` names it runs that machine and starts at its first state; every other ticket runs the
default flow, `[state_machines.implementation]`. Only the default flow may hold the milestone-scope state, and
the default flow need not have one (a pure-RTL project has none). A flow id nobody configured is refused: by
plan lint, and at run start with a plain message.

State keys a pack uses: `expert = "pack.role"` (the `[roles."pack.role"]` entry, else the base role's),
`timeout_secs`, `digest = { pack = "acme-lint", kind = "log" }` on a commands step, and `brief = "path"` on a
human gate. A flow may also set `app_gates = true` (default: only the default flow has them) to keep the
app-only gates (the fake-backend lint and the milestone screenshot), and list `[[...evidence]]` files:

```toml
[[state_machines.flows.acme-block.evidence]]
name = "Coverage"
path = ".prism/evidence/{ticket}/coverage.txt"
digest = { pack = "acme-lint", kind = "evidence" }
```

## Commands get ticket variables

Every command a ticket's steps and gates run gets these environment variables (so no shell quoting is
needed):

| Variable | Value |
| --- | --- |
| `PRISM_TICKET_ID` | the ticket id |
| `PRISM_FLOW` | its flow id, empty for the default flow |
| `PRISM_DOMAIN` | its domain (the pack id), empty without one |
| `PRISM_OWNED_PATHS` | the ticket's owned paths, one per line |

## Digests: only ever stricter

A commands step with a `digest` hands the command's output to the pack. The findings and a summary of **at
most 40 lines** replace the raw log in the agent's next prompt and in the ticket thread.

- A non-zero exit **always** fails, whatever the digest says.
- A zero exit fails only when the digest reports an unwaived finding whose severity is not `warning`, `info`,
  `note`, `advisory` or `style` (an empty severity counts as an error).
- **Waivers** are the reviewer's: `.prism/waivers/<pack>.toml` in the project's main folder,
  `[[waiver]] rule = "..." file = "glob" reason = "..."`. A waiver without a rule or a reason does not count.
  A ticket's write boundary always rejects a change to that folder, and plan lint refuses an owned path that
  covers it. A waiver removes a finding; it never turns a failed exit into a pass.
- **Gate lint.** `describe.gate_lint` lists texts (case-insensitive, like `lint_off`) that must not appear in
  files a ticket owns and changed. The merge gate fails a ticket that silences the tools the gate runs.

## Planning

A project names the packs it uses in `[packs] active = ["acme-lint"]` (and a digest names them too). Used and
approved packs add to the planner's and the discovery interview's prompts: the `planner_fragment` and
`interview_fragment` markdown files (inside the pack) and the `layers` vocabulary for `layers_impacted`.

Plan lint assigns each ticket's **domain and flow by file glob**: the globs of `describe.flows`, the most
specific glob wins (more literal characters), and a project's own `[domains."<glob>"]` table
(`domain = "acme"`, optional `flow = "..."`) overrides every pack. The globs, not a model's guess, set
`Ticket.flow` and `Ticket.domain`. A ticket whose owned paths fall in two domains is rejected: split it.
`prism status` and `prism plan generate --dry-run` list every flow.

## The app

With no pack installed the app is unchanged. With one: Needs you shows a card when a pack is new, changed or
failing; Settings, AI tools, Add-ons lists each pack (name, version, signed, on or off) with Approve; a human
gate shows its brief above the buttons; Details shows the flow's required evidence with the digest's
one-line summaries.

## `prism pack check <folder>`: the conformance suite

Every pack must pass it. It runs the pack as written (approval is not needed to check your own folder) and
reports PASS or FAIL per line:

- `pack.toml` loads and the folder is named by the id.
- `describe` is a valid manifest: matching id, protocol range, a one-sentence summary, flow ids, each flow's
  `workflow.toml` parses and validates, fragments are non-empty files inside the pack, no empty lint text.
  A second `describe` is identical (a pack keeps no state between calls).
- `detect` answers (or is unsupported) for an empty folder.
- An unknown message is `unsupported`, never an error or crash.
- `digest` answers for each kind `log`, `evidence` and `brief` (or is unsupported).
- Each `[[fixture]]` of `pack.toml` is digested and judged: `expect = "clean"` must report nothing blocking;
  `expect = "findings"` is a **seeded bug** the pack's checks must catch. A pack that digests at all must have
  at least one seeded-bug fixture: a digest nobody has seen fail proves nothing.
- `run` with an unknown tool is `unsupported` or a JSON object, and all calls finish within their time limit.

```toml
[[fixture]]
name = "a log with a seeded bug (the tool exited 0 but the log shows a defect)"
kind = "log"
path = "fixtures/seeded-bug.log"
exit_code = 0
expect = "findings"
```

## Native packs (`prism-pack-sdk`)

A native pack is a `cdylib` with three C exports (`prism_pack_abi`, `prism_pack_call`, `prism_pack_free`)
that `prism_pack_sdk::export_pack!(handle)` generates around `fn handle(message: &str, input: &[u8]) -> Vec<u8>`.
The SDK has the typed `Describe`, `FlowDecl`, `DigestRequest`, `DigestReply`, `Finding` and `RunRequest`, and
turns a panic into an error reply. Build it, copy the library next to `pack.toml`, set `native = "<file>"`,
install the folder in your user packs folder, then `prism pack check` and approve.

## Tiers, not models

A pack names tiers (`fast`, `planning`, `high_stakes`) for its experts, never models. The project's "Who does
what" table maps tiers to models.
