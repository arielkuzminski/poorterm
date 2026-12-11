//! Podgląd pełnoekranowy obrazka z wiadomości.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
    widgets::{Block, Borders, Widget},
};
use ratatui_image::{Image, protocol::Protocol};

/// Rysuje ramkę z tytułem, obrazek w środku i podpowiedź klawiszy. Gdy pobranie się nie udało
/// (`error`), zamiast „ładowanie…" widać komunikat błędu.
pub fn render_preview(area: Rect, buf: &mut Buffer, image: Option<&Protocol>, title: &str, error: Option<&str>) {
    let block = Block::default().borders(Borders::ALL).title(title.to_string());
    let inner = block.inner(area);
    block.render(area, buf);
    match image {
        Some(p) => {
            let picture_area = Rect::new(inner.x, inner.y, inner.width, inner.height.saturating_sub(1));
            Image::new(p).render(picture_area, buf);
        }
        None => match error {
            Some(msg) => {
                let text = format!("błąd pobierania: {msg}");
                buf.set_stringn(inner.x, inner.y, &text, usize::from(inner.width), Style::default().fg(Color::Red));
            }
            None => {
                buf.set_stringn(inner.x, inner.y, "ładowanie obrazka…", usize::from(inner.width), Style::default());
            }
        },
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered(error: Option<&str>) -> Buffer {
        let area = Rect::new(0, 0, 50, 6);
        let mut buf = Buffer::empty(area);
        render_preview(area, &mut buf, None, "podgląd · m1", error);
        buf
    }

    fn text_row(buf: &Buffer, y: u16) -> String {
        (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect()
    }

    #[test]
    fn shows_loading_without_error() {
        let buf = rendered(None);
        assert!(text_row(&buf, 1).contains("ładowanie"));
    }

    #[test]
    fn shows_error_instead_of_loading() {
        let buf = rendered(Some("HTTP 404"));
        let row = text_row(&buf, 1);
        assert!(row.contains("błąd pobierania: HTTP 404"), "{row}");
        assert!(!row.contains("ładowanie"));
        // Komunikat jest czerwony, a podpowiedź klawiszy nadal widoczna na dole.
        assert_eq!(buf[(1, 1)].fg, Color::Red);
        assert!(text_row(&buf, 4).contains("Esc zamyka"));
    }
}
