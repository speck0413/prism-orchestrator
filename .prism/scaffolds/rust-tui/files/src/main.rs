use {{project_snake}}::app::App;
use {{project_snake}}::run_script;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind};

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--script") {
        let keys = args.get(1).map(String::as_str).unwrap_or("q");
        println!("{}", run_script(keys, 60, 12));
        return Ok(());
    }
    let mut terminal = ratatui::init();
    let mut app = App::new();
    let result = (|| -> std::io::Result<()> {
        while !app.quit {
            terminal.draw(|frame| app.draw(frame))?;
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    if let KeyCode::Char(c) = key.code {
                        app.key(c);
                    }
                }
            }
        }
        Ok(())
    })();
    ratatui::restore();
    result
}
