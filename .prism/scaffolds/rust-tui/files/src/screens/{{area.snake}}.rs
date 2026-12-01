//! Screen: {{area.slug}}.

use super::Screen;

pub struct {{area.pascal}}Screen;

impl Screen for {{area.pascal}}Screen {
    fn title(&self) -> String {
        "{{area.lit}}".to_string()
    }

    fn body(&self) -> String {
        "{{area.lit}}: not built yet".to_string()
    }
}
