//! Component test: the feature through its public API.

use serde_json::{json, Value};

use {{project_snake}}_core::Registry;

#[test]
fn ping_answers_and_unknown_commands_fail() {
    let mut registry = Registry::new();
    {{project_snake}}_feature_{{area.snake}}::register(&mut registry);
    let answer = registry.call("{{area.slug}}", "ping", Value::Null).unwrap();
    assert_eq!(answer, json!({ "feature": "{{area.slug}}", "pong": true }));
    assert!(registry.call("{{area.slug}}", "nope", Value::Null).is_err());
}
