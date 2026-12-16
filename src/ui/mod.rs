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
    widgets::{Block, Clear, Paragraph},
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
    if matches!(app.mode, Mode::Hot) {
        render_hot(frame, app, images, anim_elapsed);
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
    if let Mode::Channels { filter, idx } = app.mode.clone() {
        let options = app.channel_options(&filter);
        render_channel_picker(frame, chat, &filter, &options, idx, &app.channel.name);
    }
}

/// Okno wyboru kanału nad czatem: filtr u góry, lista z zaznaczeniem, bieżący kanał oznaczony `●`.
fn render_channel_picker(frame: &mut Frame, area: Rect, filter: &str, options: &[String], idx: usize, current: &str) {
    let width = area.width.min(48);
    let rows = options.len().clamp(1, POPUP_MAX_ROWS);
    let height = area.height.min(u16::try_from(rows).unwrap_or(1) + 3);
    if width < 4 || height < 4 {
        return;
    }
    let rect = Rect::new(area.x + (area.width - width) / 2, area.y + 1.min(area.height - height), width, height);
    let block = Block::bordered().title(" Kanały · Enter przejdź · Esc zamknij ");
    let inner = block.inner(rect);
    frame.render_widget(Clear, rect);
    frame.render_widget(block, rect);
    frame.render_widget(
        Paragraph::new(format!("filtr: {filter}")).style(Style::default().fg(Color::Yellow)),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
    let list = Rect::new(inner.x, inner.y + 1, inner.width, inner.height.saturating_sub(1));
    let first = if idx < list.height as usize { 0 } else { idx + 1 - list.height as usize };
    let lines: Vec<Line> = if options.is_empty() {
        vec![Line::from(" brak pasujących kanałów (wpisz pełną nazwę i Enter)")]
    } else {
        options
            .iter()
            .enumerate()
            .skip(first)
            .take(list.height as usize)
            .map(|(i, name)| {
                let mark = if name.eq_ignore_ascii_case(current) { "● " } else { "  " };
                let style = if i == idx {
                    Style::default().bg(Color::Cyan).fg(Color::Black).add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                Line::from(format!("{mark}{name}")).style(style)
            })
            .collect()
    };
    frame.render_widget(Paragraph::new(lines), list);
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

/// Pełnoekranowy widok parzących wiadomości z ostatnich 24h (`/hot`, `Ctrl+T`).
fn render_hot(frame: &mut Frame, app: &mut App, images: &mut ImageStore, anim_elapsed: Duration) {
    let parts = Layout::vertical([Constraint::Length(1), Constraint::Fill(1), Constraint::Length(1)])
        .split(frame.area());
    let body = parts[1];
    app.opts.width = body.width;
    app.view_height = body.height;

    let (header, error, empty_note) = if let Some(hot) = app.hot.as_mut() {
        let mut hdr = if hot.total > 0 {
            format!(
                " Parzące {}h · {} · strona {}/{} ({})",
                app::HOT_RANGE_HOURS,
                hot.channel,
                hot.page,
                hot.last_page.max(1),
                hot.total
            )
        } else {
            format!(" Parzące {}h · {} · strona {}", app::HOT_RANGE_HOURS, hot.channel, hot.page)
        };
        if hot.is_loading() {
            hdr.push_str(" · ładowanie…");
        }
        let err = hot.error.clone();
        let note = if hot.timeline.is_empty() {
            if hot.is_loading() {
                Some((" ładowanie parzących wiadomości…".to_string(), Color::Gray))
            } else if let Some(e) = &err {
                Some((format!(" błąd: {e}"), Color::Yellow))
            } else if hot.total > 0 && hot.page > hot.last_page {
                Some((
                    format!(" strona poza zakresem (ostatnia: {}, naciśnij ←)", hot.last_page),
                    Color::Yellow,
                ))
            } else {
                Some((" brak parzących wiadomości w ostatnich 24h".to_string(), Color::Gray))
            }
        } else {
            let scroll = hot.scroll.clone();
            let selected = hot.selected.clone();
            let rows = hot.layout.rows(&hot.timeline, &app.channel.emotes, &app.opts, &app.channel.my_nick);
            ChatView { rows, scroll: &scroll, images, selected: selected.as_deref(), anim_elapsed }
                .render(body, frame.buffer_mut());
            None
        };
        (hdr, err, note)
    } else {
        (
            format!(" Parzące {}h · {}", app::HOT_RANGE_HOURS, app.channel.name),
            None,
            Some((" brak danych".to_string(), Color::Gray)),
        )
    };

    frame.render_widget(
        Paragraph::new(header).style(
            Style::default()
                .bg(Color::Rgb(58, 34, 16))
                .fg(Color::Rgb(255, 200, 120))
                .add_modifier(Modifier::BOLD),
        ),
        parts[0],
    );
    if let Some((text, color)) = empty_note {
        frame.render_widget(Paragraph::new(text).style(Style::default().fg(color)), body);
    }
    let hints = "↑/↓ wybór · ←/→ strona · Enter podgląd · o link · p wideo · s spoiler · g odśwież · Esc zamknij";
    let footer = if let Some(err) = error {
        format!(" błąd: {err} · g odśwież · Esc zamknij")
    } else if !app.status.is_empty() {
        format!(" {} · {hints}", app.status)
    } else {
        format!(" {hints}")
    };
    frame.render_widget(
        Paragraph::new(footer).style(Style::default().bg(Color::DarkGray).fg(Color::White)),
        parts[2],
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        api::{HistoryItem, HotPage},
        model::Channel,
        ui::layout::LayoutOpts,
    };
    use ratatui::{Terminal, backend::TestBackend};

    fn buf_text(buf: &ratatui::buffer::Buffer) -> String {
        let mut out = String::new();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                out.push_str(buf[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    #[test]
    fn render_hot_shows_header_scores_error_and_survives_tiny_terminal() {
        let ch = Channel::new("#pancernik".into());
        let opts = LayoutOpts { width: 80, font: (8, 16), images: false, emotes_as_images: false };
        let mut app = App::new(ch, opts);
        let mut images = ImageStore::new(1024);
        app.open_hot(1);
        app.apply_hot_page(
            "#pancernik",
            1,
            Ok(HotPage {
                page: 1,
                last_page: 3,
                total: 55,
                items: vec![HistoryItem {
                    id: "h1".into(),
                    is_notice: false,
                    text: "testowa parząca".into(),
                    nick: Some("nick1".into()),
                    user_id: Some(1),
                    color: Some((255, 140, 0)),
                    user_status: String::new(),
                    created_at: chrono::Utc::now(),
                    reply_to: None,
                    reply: None,
                    subscription: None,
                    gifter: None,
                    attachments: vec![],
                    embeds: vec![],
                    score: Some(22),
                    votes: vec![],
                }],
            }),
        );
        if let Some(hot) = app.hot.as_mut() {
            hot.error = Some("timeout".into());
        }

        let mut term = Terminal::new(TestBackend::new(80, 10)).unwrap();
        term.draw(|f| draw(f, &mut app, &mut images, None, Duration::ZERO)).unwrap();
        let text = buf_text(term.backend().buffer());
        assert!(text.contains("Parzące 24h · #pancernik · strona 1/3 (55)"), "{text}");
        assert!(text.contains("+22") && text.contains("nick1: testowa parząca"), "{text}");
        assert!(text.contains("błąd: timeout"), "{text}");

        // Małe okno 20x2 (0 wierszy na body) nie może panikować.
        let mut tiny = Terminal::new(TestBackend::new(20, 2)).unwrap();
        tiny.draw(|f| draw(f, &mut app, &mut images, None, Duration::ZERO)).unwrap();

        // Strona poza zakresem przy niezerowej liczbie wyników pokazuje podpowiedź powrotu.
        app.open_hot(999);
        app.apply_hot_page(
            "#pancernik",
            999,
            Ok(HotPage { page: 999, last_page: 32, total: 783, items: Vec::new() }),
        );
        term.draw(|f| draw(f, &mut app, &mut images, None, Duration::ZERO)).unwrap();
        let oob = buf_text(term.backend().buffer());
        assert!(oob.contains("strona 999/32 (783)"), "{oob}");
        assert!(oob.contains("strona poza zakresem (ostatnia: 32"), "{oob}");
    }
}
