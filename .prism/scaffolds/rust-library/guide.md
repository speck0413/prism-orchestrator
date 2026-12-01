# rust-library

A single crate `{{project_slug}}` (edition 2021, no dependencies; add them to `Cargo.toml` as needed).

- `src/lib.rs` is the only registration point: declare `pub mod <capability>;` and re-export the public items there. Each capability lives in its own `src/<capability>.rs`.
- `tests/public_api.rs` shows the pattern: integration tests use the public API as a user of the crate would. Add one `tests/<capability>.rs` per capability.
- `Cargo.lock` is not committed (library convention).
- Gates: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`.
- Tested with Rust 1.93; nothing outside the standard library.
