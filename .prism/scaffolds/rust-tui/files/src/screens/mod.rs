//! The screen registry: the one place a screen is registered.

{{#each areas_sorted}}
pub mod {{snake}};
{{/each}}

/// One screen of the app.
pub trait Screen {
    fn title(&self) -> String;
    /// The text shown inside the frame.
    fn body(&self) -> String;
    /// A key press that is not handled by the app itself.
    fn key(&mut self, _key: char) {}
}

/// Every screen, in the order `n` and `p` walk through them.
pub fn all() -> Vec<Box<dyn Screen>> {
    vec![
{{#each areas}}
        Box::new({{snake}}::{{pascal}}Screen),
{{/each}}
    ]
}
