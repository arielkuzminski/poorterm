//! Podgląd pełnoekranowy obrazka z wiadomości.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
    widgets::{Block, Borders, Widget},
};
use ratatui_image::{Image, protocol::Protocol};

/// Rysuje ramkę z tytułem, obrazek w środku i podpowiedź klawiszy.
pub fn render_preview(area: Rect, buf: &mut Buffer, image: Option<&Protocol>, title: &str) {
    let block = Block::default().borders(Borders::ALL).title(title.to_string());
    let inner = block.inner(area);
    block.render(area, buf);
    match image {
        Some(p) => {
            let picture_area = Rect::new(inner.x, inner.y, inner.width, inner.height.saturating_sub(1));
            Image::new(p).render(picture_area, buf);
        }
        None => {
            buf.set_stringn(inner.x, inner.y, "ładowanie obrazka…", usize::from(inner.width), Style::default());
        }
    }
    if inner.height > 1 {
        let hint = "Esc zamyka · o przeglądarka · p odtwarzacz";
        buf.set_stringn(
            inner.x,
            inner.y + inner.height - 1,
            hint,
            usize::from(inner.width),
            Style::default().fg(Color::DarkGray),
        );
    }
}
