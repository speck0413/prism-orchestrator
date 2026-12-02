# rust-cli

Crate and binary `{{project_slug}}` (edition 2021, standard library only; add an argument parser to `Cargo.toml` only if the brief needs one).

- `src/main.rs` is thin: it passes the arguments to `{{project_snake}}::run` and exits with its code. Keep it that way so everything is testable.
- `src/lib.rs` holds `run` (dispatch, usage text, exit codes: 0 ok, 2 usage error).
- `src/commands/mod.rs` is the registration point: one `pub mod <name>;` and one entry in `table()` per command. A command is one file `src/commands/<name>.rs` exporting `COMMAND`.
- `tests/cli.rs` runs the real binary (`CARGO_BIN_EXE_{{project_slug}}`); add one `tests/<command>.rs` per command.
- `Cargo.lock` is committed (binary). Gates: fmt, clippy with warnings denied, `cargo test`.
- Tested with Rust 1.93.
- Documented behaviour (asserted by `tests/cli.rs`): no arguments or `--help`/`-h`/`help` print usage and exit 0; `version` prints `<name> <version>`; any other first argument is an error ("unknown command" on stderr, usage, exit 2). A feature that changes this must also change that test.
