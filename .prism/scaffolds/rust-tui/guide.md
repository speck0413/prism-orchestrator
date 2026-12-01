# rust-tui

Crate and binary `{{project_slug}}` on ratatui 0.30.2 (pinned with `=`; its `crossterm` re-export is used, so there is no second terminal dependency). Edition 2021; tested with Rust 1.93. `Cargo.lock` is committed.

- `src/app.rs`: `App` holds the screens and the current one; `key(char)` is the whole input model (`q` quit, `n`/`p` next/previous screen, anything else goes to the current screen). It draws without any terminal, so it is testable.
- `src/screens/mod.rs`: the `Screen` trait and the registration point: one `pub mod <area>;` and one `Box::new(...)` per screen in `all()`. One screen per file in `src/screens/`.
- `src/main.rs`: terminal loop. `--script <keys>` runs the same `App` headless on an in-memory 60x12 terminal and prints the final screen; use it for end-to-end tests and for the launch smoke check (it always ends).
- `tests/headless.rs` runs the real binary with `--script`; `tests/screens.rs` renders each registered screen into a `TestBackend`. Add one `tests/<screen>.rs` per screen.
- Gates: fmt, clippy with warnings denied, `cargo test`. Nothing needs a real terminal.
