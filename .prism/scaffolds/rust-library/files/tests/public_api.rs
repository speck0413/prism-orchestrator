//! Integration tests use the public API only.

use {{project_snake}}::{version, NAME};

#[test]
fn exposes_its_name_and_version() {
    assert_eq!(NAME, "{{project_slug}}");
    assert!(!version().is_empty());
}
