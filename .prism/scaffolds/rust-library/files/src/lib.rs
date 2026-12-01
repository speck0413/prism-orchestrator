//! Public API of `{{project_slug}}`.
//!
//! Each capability lives in its own module file; declare it here (the one registration point).

/// Name of this crate.
pub const NAME: &str = env!("CARGO_PKG_NAME");

/// Version of this crate.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
