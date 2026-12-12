//! Interfejs terminala: układ ekranu i rysowanie.

pub mod app;
pub mod badges;
pub mod chat_view;
pub mod input;
pub mod layout;
pub mod preview;

use std::time::Duration;

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Clear, Paragraph},
};

use app::{App, Mode};
use chat_view::ChatView;

use crate::media::{AnimatedProtocol, ImageStore};

/// Rysuje cały ekran. Ustawia też szerokość i wysokość widoku dla logiki przewijania.
pub fn draw(
    frame: &mut Frame,
    app: &mut App,
    images: &mut ImageStore,
    preview: Option<&AnimatedProtocol>,
    anim_elapsed: Duration,
) {
    let area = frame.area();
    if let Mode::Preview { key, error, .. } = app.mode.clone() {
        let title = format!("podgląd · {key}");
        let proto = preview.map(|p| p.frame_at(anim_elapsed));
        preview::render_preview(area, frame.buffer_mut(), proto, &title, error.as_deref());
        return;
    }

    let reply = app.reply_bar();
    let mut constraints = vec![Constraint::Fill(1), Constraint::Length(1)];
    if reply.is_some() {
        constraints.push(Constraint::Length(1));
    }
    constraints.push(Constraint::Length(1));
    let parts = Layout::vertical(constraints).split(area);
    let chat = parts[0];
    app.opts.width = chat.width;
    app.view_height = chat.height;

    let selected = match &app.mode {
        Mode::Select { msg_id } => Some(msg_id.clone()),
        _ => None,
    };
    let scroll = app.scroll.clone();
    let rows = app.layout.rows(&app.channel.timeline, &app.channel.emotes, &app.opts, &app.channel.my_nick);
    ChatView { rows, scroll: &scroll, images, selected: selected.as_deref(), anim_elapsed }
        .render(chat, frame.buffer_mut());

    frame.render_widget(
        Paragraph::new(app.status_line()).style(Style::default().bg(Color::DarkGray).fg(Color::White)),
        parts[1],
    );
    let mut idx = 2;
    if let Some(bar) = reply {
        frame.render_widget(Paragraph::new(bar).style(Style::default().fg(Color::Gray)), parts[idx]);
        idx += 1;
    }
    let input = parts[idx];
    let avail = input.width.saturating_sub(2);
    let (visible, cursor_rel) = app.editor.visible_slice(avail);
    frame.render_widget(Paragraph::new(format!("› {visible}")), input);
    let cursor_x = input.x + 2 + cursor_rel;
    frame.set_cursor_position((cursor_x.min(input.x + input.width.saturating_sub(1)), input.y));
    if let Some((matches, idx)) = app.completer.popup() {
        render_completion_popup(frame, input, matches, idx);
    }
}

/// Maksymalna liczba pozycji widocznych naraz na liście podpowiedzi.
const POPUP_MAX_ROWS: usize = 10;

/// Lista podpowiedzi nad polem wpisywania; zaznaczony kandydat jest odwrócony, a długa lista przewijana.
fn render_completion_popup(frame: &mut Frame, input: Rect, matches: &[String], idx: usize) {
    let rows = matches.len().min(POPUP_MAX_ROWS);
    let height = u16::try_from(rows).unwrap_or(u16::MAX).min(input.y);
    if height == 0 {
        return;
    }
    let widest = matches.iter().map(|m| m.chars().count()).max().unwrap_or(0);
    let width = u16::try_from(widest + 4).unwrap_or(u16::MAX).min(input.width);
    let area = Rect::new(input.x, input.y - height, width, height);
    let first = if idx < rows { 0 } else { idx + 1 - rows };
    let lines: Vec<Line> = matches
        .iter()
        .enumerate()
        .skip(first)
        .take(rows)
        .map(|(i, m)| {
            let style = if i == idx {
                Style::default().bg(Color::Cyan).fg(Color::Black).add_modifier(Modifier::BOLD)
            } else {
                Style::default().bg(Color::DarkGray).fg(Color::White)
            };
            Line::from(format!(" {m} ")).style(style)
        })
        .collect();
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines), area);
}
