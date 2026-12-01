//! Application state: the registered screens and which one is current.

use crate::screens::{self, Screen};
use ratatui::{
    layout::Rect,
    widgets::{Block, Borders, Paragraph},
    Frame,
};

pub struct App {
    screens: Vec<Box<dyn Screen>>,
    current: usize,
    pub quit: bool,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        Self {
            screens: screens::all(),
            current: 0,
            quit: false,
        }
    }

    /// Handle one key press: `q` quits, `n`/`p` switch screen, the rest goes to the screen.
    pub fn key(&mut self, key: char) {
        let count = self.screens.len();
        match key {
            'q' => self.quit = true,
            'n' if count > 0 => self.current = (self.current + 1) % count,
            'p' if count > 0 => self.current = (self.current + count - 1) % count,
            other => {
                if let Some(screen) = self.screens.get_mut(self.current) {
                    screen.key(other);
                }
            }
        }
    }

    pub fn draw(&self, frame: &mut Frame) {
        let area: Rect = frame.area();
        let (title, body) = match self.screens.get(self.current) {
            Some(screen) => (screen.title(), screen.body()),
            None => ("(no screens)".to_string(), String::new()),
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .title(format!(" {title} (n/p: switch, q: quit) "));
        frame.render_widget(Paragraph::new(body).block(block), area);
    }
}
