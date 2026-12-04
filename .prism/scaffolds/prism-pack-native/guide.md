# prism-pack-native

A native add-on pack for PRISM in `packs/{{project_slug}}/`. Read `docs/PACKS.md` of the PRISM repository for the protocol.

- `src/lib.rs` implements `handle(message, input) -> Vec<u8>` and exports it with `prism_pack_sdk::export_pack!`. A panic becomes an error reply; an unknown message answers `prism_pack_sdk::unsupported()`.
- A pack never starts agents, models or tools: PRISM runs every command. The digest can only make a check stricter.
- Build: `cargo build --release --manifest-path packs/{{project_slug}}/Cargo.toml`. Copy the library (`target/release/lib{{project_snake}}.so`, `.dylib` or `{{project_snake}}.dll`) next to `pack.toml` and set `native = "<that file name>"` in `pack.toml`.
- Native code is never loaded from a project folder. Install the folder (without `target/`) in your user packs folder (Settings, Add-ons, shows where), then run `prism pack check <folder>` until it passes. A person then approves it. You never approve it yourself, and any later edit asks again.
- Fixtures: `fixtures/clean.log` must report nothing blocking; `fixtures/seeded-bug.log` is a real defect the digest must catch.
