//! Punkt wejścia: na razie pusty ekran, `q` kończy (szkielet z planu v1, zadanie 1).
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::widgets::{Block, Borders, Paragraph};

fn main() -> std::io::Result<()> {
    // ratatui::init() instaluje hook paniki przywracający terminal.
    let mut terminal = ratatui::init();
    let result = (|| -> std::io::Result<()> {
        loop {
            terminal.draw(|frame| {
                let block = Block::default()
                    .borders(Borders::ALL)
                    .title(" poorterm — q kończy ");
                frame.render_widget(Paragraph::new("").block(block), frame.area());
            })?;
            if event::poll(Duration::from_millis(250))?
                && let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
                && key.code == KeyCode::Char('q')
            {
                return Ok(());
            }
        }
    })();
    ratatui::restore();
    result
}
