# prism-pack-sidecar

An add-on pack for PRISM in `.prism/packs/{{project_slug}}/`. Read `docs/PACKS.md` of the PRISM repository for the protocol.

- `pack.sh` answers three messages (`describe`, `detect`, `run`); the message is `$1`, the request is JSON on stdin and the reply is one JSON object on stdout. An unknown message answers `{"unsupported":true}`.
- A pack never starts agents, models or tools: PRISM runs every command. The pack only describes (flows, experts, lint texts), and answers tools through `run`: the tools an agent calls with `prism pack run`.
- Fill in `pack.sh`, the flow in `flows/{{project_slug}}-block/workflow.toml` and the fragments.
- Then run `prism pack check .prism/packs/{{project_slug}}` until every line passes. A person then approves the pack in Settings (Add-ons) or with `prism pack approve {{project_slug}}`. You never approve it yourself, and any later edit asks again.
