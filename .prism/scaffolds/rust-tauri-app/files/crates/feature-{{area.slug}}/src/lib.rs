//! Feature `{{area.slug}}`.

use serde_json::{json, Value};

use {{project_snake}}_core::{Feature, Registry};

pub struct {{area.pascal}}Feature;

impl Feature for {{area.pascal}}Feature {
    fn id(&self) -> &'static str {
        "{{area.slug}}"
    }

    fn call(&self, command: &str, _args: Value) -> Result<Value, String> {
        match command {
            "ping" => Ok(json!({ "feature": "{{area.slug}}", "pong": true })),
            other => Err(format!("unknown command `{other}`")),
        }
    }
}

/// Add this feature to `registry` (called once, from the registry crate).
pub fn register(registry: &mut Registry) {
    registry.register(Box::new({{area.pascal}}Feature));
}
