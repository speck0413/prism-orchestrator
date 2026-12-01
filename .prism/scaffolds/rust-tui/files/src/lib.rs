//! `{{project_slug}}`: a terminal app. `app` holds the state and the drawing, `screens` one
//! screen per capability.

pub mod app;
pub mod screens;

use ratatui::{backend::TestBackend, Terminal};

/// Replay `keys` (one character per key press, stopping at `q`) on an in-memory terminal and
/// return what the last frame shows, one line per row.
pub fn run_script(keys: &str, width: u16, height: u16) -> String {
    let mut app = app::App::new();
    for key in keys.chars() {
        app.key(key);
        if app.quit {
            break;
        }
    }
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("in-memory terminal");
    terminal.draw(|frame| app.draw(frame)).expect("draw");
    let buffer = terminal.backend().buffer();
    let mut lines = Vec::new();
    for y in 0..height {
        let line: String = (0..width).map(|x| buffer[(x, y)].symbol()).collect();
        lines.push(line.trim_end().to_string());
    }
    lines.join("\n")
}
