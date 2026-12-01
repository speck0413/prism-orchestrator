//! Every registered feature answers `ping`. Nothing here depends on the list of areas.

use serde_json::Value;

#[test]
fn every_feature_is_registered_and_answers() {
    let registry = {{project_snake}}_registry::build();
    let ids = registry.ids();
    assert!(!ids.is_empty());
    for id in ids {
        let answer = registry.call(id, "ping", Value::Null).unwrap();
        assert_eq!(answer["pong"], true);
    }
}
