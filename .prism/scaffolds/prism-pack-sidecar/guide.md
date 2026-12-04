# prism-pack-sidecar

An add-on pack for PRISM in `.prism/packs/{{project_slug}}/`. Read `docs/PACKS.md` of the PRISM repository for the protocol.

- `pack.sh` answers four messages (`describe`, `detect`, `digest`, `run`); the message is `$1`, the request is JSON on stdin and the reply is one JSON object on stdout. An unknown message answers `{"unsupported":true}`.
- A pack never starts agents, models or tools: PRISM runs every command. The pack only describes (flows, experts, lint texts), reads logs and evidence, and answers tools through `run`.
- The `digest` turns a tool's log into findings (`file`, `line`, `rule`, `severity`, `message`) and a summary. It can only make a check stricter: PRISM fails a non-zero exit whatever the digest says.
- Fill in `pack.sh` (replace the example `ERROR` parser with your tool's real log format), the flow in `flows/{{project_slug}}-block/workflow.toml`, the fragments and the fixtures.
- Fixtures: `fixtures/clean.log` must report nothing blocking; `fixtures/seeded-bug.log` holds a real defect with the tool exiting 0 and the digest must catch it.
- Then run `prism pack check .prism/packs/{{project_slug}}` until every line passes. A person then approves the pack in Settings (Add-ons) or with `prism pack approve {{project_slug}}`. You never approve it yourself, and any later edit asks again.
