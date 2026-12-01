//! The one module list: every feature crate is registered here.

use {{project_snake}}_core::Registry;

/// The registry with every feature of the app.
pub fn build() -> Registry {
    let mut registry = Registry::new();
{{#each areas}}
    {{project_snake}}_feature_{{snake}}::register(&mut registry);
{{/each}}
    registry
}
