//! Core of `{{project_slug}}`: the `Feature` trait and the `Registry`. No UI and no I/O here.

use serde_json::Value;

/// One capability of the app, implemented by its own crate.
pub trait Feature: Send + Sync {
    /// Stable id, equal to the capability's slug.
    fn id(&self) -> &'static str;
    /// Run `command` with JSON `args`; the error is a message for the user.
    fn call(&self, command: &str, args: Value) -> Result<Value, String>;
}

/// Every registered feature.
#[derive(Default)]
pub struct Registry {
    features: Vec<Box<dyn Feature>>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, feature: Box<dyn Feature>) {
        self.features.push(feature);
    }

    pub fn ids(&self) -> Vec<&'static str> {
        self.features.iter().map(|f| f.id()).collect()
    }

    /// Route a call to the feature named `feature`.
    pub fn call(&self, feature: &str, command: &str, args: Value) -> Result<Value, String> {
        match self.features.iter().find(|f| f.id() == feature) {
            Some(found) => found.call(command, args),
            None => Err(format!("unknown feature `{feature}`")),
        }
    }
}
