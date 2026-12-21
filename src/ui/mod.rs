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
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph},
};

use app::{App, Mode};
use chat_view::{ChatView, Osc8Link};
use unicode_width::UnicodeWidthStr;

use crate::media::{AnimatedProtocol, ImageStore};

/// Dodatkowe dane klatki (poza buforem `ratatui`): klikalne linki OSC 8 i pozycja kursora.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawOutput {
    pub links: Vec<Osc8Link>,
    pub cursor: Option<(u16, u16)>,
}

fn link_overlaps_rect(link: &Osc8Link, rect: Rect) -> bool {
    let w = u16::try_from(UnicodeWidthStr::width(link.text.as_str())).unwrap_or(u16::MAX);
    link.y >= rect.y
        && link.y < rect.y + rect.height
        && link.x < rect.x + rect.width
        && link.x.saturating_add(w) > rect.x
}

/// Rysuje cały ekran. Ustawia też szerokość i wysokość widoku dla logiki przewijania.
pub fn draw(
    frame: &mut Frame,
    app: &mut App,
    images: &mut ImageStore,
    preview: Option<&AnimatedProtocol>,
    anim_elapsed: Duration,
) -> DrawOutput {
    let area = frame.area();
    if let Mode::Preview { key, error, .. } = app.mode.clone() {
        let title = format!("podgląd · {key}");
        let proto = preview.map(|p| p.frame_at(anim_elapsed));
        preview::render_preview(area, frame.buffer_mut(), proto, &title, error.as_deref());
        return DrawOutput::default();
    }
    if matches!(app.mode, Mode::Hot) {
        let links = render_hot(frame, app, images, anim_elapsed);
        return DrawOutput { links, cursor: None };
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
    // Na najnowszych = ostatni wiersz układu jest widoczny (także przy `Scroll::Anchored`).
    let at_latest = chat_view::visible_range(&scroll, rows, chat.height).end >= rows.len();
    let mut links = ChatView { rows, scroll: &scroll, images, selected: selected.as_deref(), anim_elapsed }
        .render(chat, frame.buffer_mut());

    frame.render_widget(
        Paragraph::new(app.status_line()).style(Style::default().bg(Color::DarkGray).fg(Color::White)),
        parts[1],
    );
    if !at_latest {
        render_latest_chip(frame, parts[1], app.new_since_scroll);
    }
    let mut idx = 2;
    if let Some(bar) = reply {
        frame.render_widget(Paragraph::new(bar).style(Style::default().fg(Color::Gray)), parts[idx]);
        idx += 1;
    }
    let input = parts[idx];
    let avail = input.width.saturating_sub(2);
    let (visible, cursor_rel) = app.editor.visible_slice(avail);
    frame.render_widget(Paragraph::new(format!("› {visible}")), input);
    let cursor_x = (input.x + 2 + cursor_rel).min(input.x + input.width.saturating_sub(1));
    let cursor = (cursor_x, input.y);
    frame.set_cursor_position(cursor);
    let mut overlays = Vec::new();
    if let Some((matches, idx)) = app.completer.popup()
        && let Some(rect) = render_completion_popup(frame, input, matches, idx)
    {
        overlays.push(rect);
    }
    if let Mode::Channels { filter, idx } = app.mode.clone() {
        let options = app.channel_options(&filter);
        if let Some(rect) = render_channel_picker(frame, chat, &filter, &options, idx, &app.channel.name) {
            overlays.push(rect);
        }
    }
    if let Mode::Ignored { idx } = app.mode {
        let entries = app.ignored_entries();
        if let Some(rect) = render_ignored_popup(frame, chat, &entries, idx) {
            overlays.push(rect);
        }
    }
    if !overlays.is_empty() {
        links.retain(|l| !overlays.iter().any(|r| link_overlaps_rect(l, *r)));
    }
    DrawOutput { links, cursor: Some(cursor) }
}

/// Tło znacznika „nie jesteś na najnowszych” — stonowany niebieski, odróżnia się od szarego paska.
const LATEST_CHIP_BG: Color = Color::Rgb(45, 85, 150);

/// Tekst znacznika pozycji (ADR-0016): liczba nowych wiadomości albo informacja o przewinięciu
/// oraz podpowiedź gestu `←←`.
pub fn latest_chip(new_count: usize) -> String {
    if new_count > 0 {
        format!(" ↓ {new_count} nowych · ←← na dół ")
    } else {
        String::from(" ↑ wyżej w historii · ←← na dół ")
    }
}

/// Rysuje znacznik pozycji przy prawej krawędzi paska stanu (przykrywa koniec tekstu statusu).
/// W bardzo wąskim oknie zostaje sama podpowiedź `←←`, a gdy i ona się nie mieści — nic.
fn render_latest_chip(frame: &mut Frame, bar: Rect, new_count: usize) {
    let full = latest_chip(new_count);
    let text = [full, String::from(" ←← ")]
        .into_iter()
        .find(|t| UnicodeWidthStr::width(t.as_str()) <= usize::from(bar.width));
    let Some(text) = text.filter(|_| bar.height > 0) else {
        return;
    };
    let width = u16::try_from(UnicodeWidthStr::width(text.as_str())).unwrap_or(bar.width);
    let rect = Rect::new(bar.x + bar.width - width, bar.y, width, 1);
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Paragraph::new(text).style(Style::default().bg(LATEST_CHIP_BG).fg(Color::White).add_modifier(Modifier::BOLD)),
        rect,
    );
}

/// Okno wyboru kanału nad czatem: filtr u góry, lista z zaznaczeniem, bieżący kanał oznaczony `●`.
fn render_channel_picker(
    frame: &mut Frame,
    area: Rect,
    filter: &str,
    options: &[String],
    idx: usize,
    current: &str,
) -> Option<Rect> {
    let width = area.width.min(48);
    let rows = options.len().clamp(1, POPUP_MAX_ROWS);
    let height = area.height.min(u16::try_from(rows).unwrap_or(1) + 3);
    if width < 4 || height < 4 {
        return None;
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
    Some(rect)
}

/// Okno listy ignorowanych (ADR-0017): nick i wygaśnięcie w kolumnach, zaznaczenie jak w oknie kanałów.
fn render_ignored_popup(frame: &mut Frame, area: Rect, entries: &[(String, String)], idx: usize) -> Option<Rect> {
    const TITLE: &str = " Ignorowani · Del/u usuń · Esc zamknij ";
    let name_width = entries.iter().map(|(n, _)| UnicodeWidthStr::width(n.as_str())).max().unwrap_or(0);
    let expiry_width = entries.iter().map(|(_, e)| UnicodeWidthStr::width(e.as_str())).max().unwrap_or(0);
    let content = (name_width + expiry_width + 5).max(UnicodeWidthStr::width(TITLE) + 2).max(44);
    let width = area.width.min(u16::try_from(content).unwrap_or(u16::MAX));
    let rows = entries.len().clamp(1, POPUP_MAX_ROWS);
    let height = area.height.min(u16::try_from(rows).unwrap_or(1) + 2);
    if width < 4 || height < 3 {
        return None;
    }
    let rect = Rect::new(area.x + (area.width - width) / 2, area.y + 1.min(area.height - height), width, height);
    let block = Block::bordered().title(TITLE);
    let list = block.inner(rect);
    frame.render_widget(Clear, rect);
    frame.render_widget(block, rect);
    let idx = idx.min(entries.len().saturating_sub(1));
    let first = if idx < list.height as usize { 0 } else { idx + 1 - list.height as usize };
    let lines: Vec<Line> = if entries.is_empty() {
        vec![Line::from(" lista jest pusta — /ignore nick [1h|1d|7d|30d] dodaje")]
    } else {
        entries
            .iter()
            .enumerate()
            .skip(first)
            .take(list.height as usize)
            .map(|(i, (name, expiry))| {
                let pad = name_width.saturating_sub(UnicodeWidthStr::width(name.as_str()));
                let style = if i == idx {
                    Style::default().bg(Color::Cyan).fg(Color::Black).add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                Line::from(vec![
                    Span::raw(format!(" {name}{}   ", " ".repeat(pad))),
                    Span::styled(expiry.clone(), if i == idx { style } else { Style::default().fg(Color::Gray) }),
                ])
                .style(style)
            })
            .collect()
    };
    frame.render_widget(Paragraph::new(lines), list);
    Some(rect)
}

/// Maksymalna liczba pozycji widocznych naraz na liście podpowiedzi.
const POPUP_MAX_ROWS: usize = 10;

/// Lista podpowiedzi nad polem wpisywania; zaznaczony kandydat jest odwrócony, a długa lista przewijana.
fn render_completion_popup(frame: &mut Frame, input: Rect, matches: &[String], idx: usize) -> Option<Rect> {
    let rows = matches.len().min(POPUP_MAX_ROWS);
    let height = u16::try_from(rows).unwrap_or(u16::MAX).min(input.y);
    if height == 0 {
        return None;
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
    Some(area)
}

/// Pełnoekranowy widok parzących wiadomości z ostatnich 24h (`/hot`, `Ctrl+T`).
fn render_hot(frame: &mut Frame, app: &mut App, images: &mut ImageStore, anim_elapsed: Duration) -> Vec<Osc8Link> {
    let parts = Layout::vertical([Constraint::Length(1), Constraint::Fill(1), Constraint::Length(1)])
        .split(frame.area());
    let body = parts[1];
    app.opts.width = body.width;
    app.view_height = body.height;

    let mut links = Vec::new();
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
            links = ChatView { rows, scroll: &scroll, images, selected: selected.as_deref(), anim_elapsed }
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
    let hints = "↑/↓ wybór · ←/→ strona · Enter podgląd · +/- ocena · o link · p wideo · s spoiler · g odśwież · Esc zamknij";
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
    links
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
        term.draw(|f| {
            draw(f, &mut app, &mut images, None, Duration::ZERO);
        })
        .unwrap();
        let text = buf_text(term.backend().buffer());
        assert!(text.contains("Parzące 24h · #pancernik · strona 1/3 (55)"), "{text}");
        assert!(text.contains("+22") && text.contains("nick1: testowa parząca"), "{text}");
        assert!(text.contains("błąd: timeout"), "{text}");

        // Małe okno 20x2 (0 wierszy na body) nie może panikować.
        let mut tiny = Terminal::new(TestBackend::new(20, 2)).unwrap();
        tiny.draw(|f| {
            draw(f, &mut app, &mut images, None, Duration::ZERO);
        })
        .unwrap();

        // Strona poza zakresem przy niezerowej liczbie wyników pokazuje podpowiedź powrotu.
        app.open_hot(999);
        app.apply_hot_page(
            "#pancernik",
            999,
            Ok(HotPage { page: 999, last_page: 32, total: 783, items: Vec::new() }),
        );
        term.draw(|f| {
            draw(f, &mut app, &mut images, None, Duration::ZERO);
        })
        .unwrap();
        let oob = buf_text(term.backend().buffer());
        assert!(oob.contains("strona 999/32 (783)"), "{oob}");
        assert!(oob.contains("strona poza zakresem (ostatnia: 32"), "{oob}");
    }

    #[test]
    fn draw_collects_wrapped_osc8_links_and_drops_popup_overlaps() {
        use crate::model::{Badges, Message, MessageState};
        use chrono::Utc;

        let url = "https://botland.com.pl/moduly-i-tagi-rfid/6765-modul-rfid-mf-rc522-1356mhz-spi-karta-i-brelok-5904422335014.html";
        let mut ch = Channel::new("#pancernik".into());
        for i in 0..4 {
            ch.timeline.push(Message {
                id: Some(format!("pre{i}")),
                label: None,
                time: Utc::now(),
                nick: "a".into(),
                color: None,
                badges: Badges::default(),
                text: "x".into(),
                reply: None,
                attachments: vec![],
                embeds: vec![],
                state: MessageState::Confirmed,
                is_notice: false,
                spoiler_revealed: false,
                score: None,
                rev: 0,
            });
        }
        ch.timeline.push(Message {
            id: Some("m1".into()),
            label: None,
            time: Utc::now(),
            nick: "nick1".into(),
            color: None,
            badges: Badges::default(),
            text: url.into(),
            reply: None,
            attachments: vec![],
            embeds: vec![],
            state: MessageState::Confirmed,
            is_notice: false,
            spoiler_revealed: false,
            score: None,
            rev: 0,
        });
        let opts = LayoutOpts { width: 55, font: (8, 16), images: false, emotes_as_images: false };
        let mut app = App::new(ch, opts);
        let mut images = ImageStore::new(1024);

        let mut term = Terminal::new(TestBackend::new(55, 10)).unwrap();
        let mut out = DrawOutput::default();
        term.draw(|f| {
            out = draw(f, &mut app, &mut images, None, Duration::ZERO);
        })
        .unwrap();
        assert!(out.links.len() >= 2, "oczekiwano zawiniętych segmentów OSC 8: {:?}", out.links);
        assert!(out.links.iter().all(|l| l.url == url && l.id == out.links[0].id));
        assert!(out.cursor.is_some());

        // Okno kanałów zasłaniające czat nie może zostawić linków pod sobą.
        app.choices = vec!["#a".into(), "#b".into(), "#c".into(), "#d".into()];
        app.mode = Mode::Channels { filter: String::new(), idx: 0 };
        term.draw(|f| {
            out = draw(f, &mut app, &mut images, None, Duration::ZERO);
        })
        .unwrap();
        assert!(out.links.is_empty(), "linki przykryte popupem kanałów nie powinny być nadpisywane: {:?}", out.links);

        // Popup podpowiedzi Tab zasłaniający lewy dolny róg czatu też wycina zasłonięte segmenty.
        app.mode = Mode::Normal;
        app.editor.insert_str("ni");
        app.completer.complete(&mut app.editor, &["nick1", "nick2"], true);
        assert!(app.completer.popup().is_some());
        term.draw(|f| {
            out = draw(f, &mut app, &mut images, None, Duration::ZERO);
        })
        .unwrap();
        assert!(
            out.links.len() == 2 && out.links.iter().all(|l| l.y < 7),
            "segment przykryty popupem Tab (y=7) powinien zostać odfiltrowany: {:?}",
            out.links
        );
        app.completer.reset();
        app.editor.take();

        // Widok parzących również zwraca linki OSC 8.
        app.open_hot(1);
        app.apply_hot_page(
            "#pancernik",
            1,
            Ok(HotPage {
                page: 1,
                last_page: 1,
                total: 1,
                items: vec![HistoryItem {
                    id: "h1".into(),
                    is_notice: false,
                    text: url.into(),
                    nick: Some("nick1".into()),
                    user_id: Some(1),
                    color: None,
                    user_status: String::new(),
                    created_at: Utc::now(),
                    reply_to: None,
                    reply: None,
                    subscription: None,
                    gifter: None,
                    attachments: vec![],
                    embeds: vec![],
                    score: Some(10),
                    votes: vec![],
                }],
            }),
        );
        term.draw(|f| {
            out = draw(f, &mut app, &mut images, None, Duration::ZERO);
        })
        .unwrap();
        assert!(out.links.len() >= 2, "w Mode::Hot linki również powinny być klikalne: {:?}", out.links);
        assert!(out.links.iter().all(|l| l.url == url && l.id == out.links[0].id));
        assert_eq!(out.cursor, None);
    }

    #[test]
    fn latest_chip_shows_only_when_not_at_newest_messages() {
        use crate::{
            model::{Badges, Message, MessageState},
            ui::chat_view::Scroll,
        };
        use chrono::Utc;

        let mut ch = Channel::new("#pancernik".into());
        for i in 0..30 {
            ch.timeline.push(Message {
                id: Some(format!("m{i}")),
                label: None,
                time: Utc::now(),
                nick: format!("n{i}"),
                color: None,
                badges: Badges::default(),
                text: format!("wiadomość {i}"),
                reply: None,
                attachments: vec![],
                embeds: vec![],
                state: MessageState::Confirmed,
                is_notice: false,
                spoiler_revealed: false,
                score: None,
                rev: 0,
            });
        }
        let opts = LayoutOpts { width: 60, font: (8, 16), images: false, emotes_as_images: false };
        let mut app = App::new(ch, opts);
        let mut images = ImageStore::new(1024);
        let mut term = Terminal::new(TestBackend::new(60, 10)).unwrap();
        let mut render = |app: &mut App| {
            term.draw(|f| {
                draw(f, app, &mut images, None, Duration::ZERO);
            })
            .unwrap();
            buf_text(term.backend().buffer())
        };

        // Na dole: brak znacznika.
        let text = render(&mut app);
        assert!(!text.contains("na dół"), "{text}");

        // Przewinięte w górę bez nowych wiadomości.
        app.scroll = Scroll::Anchored { msg_id: "m3".into(), row_offset: 0 };
        let text = render(&mut app);
        assert!(text.contains("↑ wyżej w historii · ←← na dół"), "{text}");

        // Nowe wiadomości przy przewiniętym widoku: licznik w znaczniku, nie w tekście paska.
        app.new_since_scroll = 5;
        let text = render(&mut app);
        assert!(text.contains("↓ 5 nowych · ←← na dół"), "{text}");
        assert_eq!(text.matches("nowych").count(), 1, "{text}");

        // Zakotwiczenie, które i tak pokazuje ostatni wiersz, liczy się jako „na najnowszych”.
        app.scroll = Scroll::Anchored { msg_id: "m29".into(), row_offset: 0 };
        let text = render(&mut app);
        assert!(!text.contains("na dół"), "{text}");

        // Wąskie okno: zostaje sama podpowiedź gestu, bez paniki.
        let mut narrow = Terminal::new(TestBackend::new(12, 6)).unwrap();
        app.scroll = Scroll::Anchored { msg_id: "m3".into(), row_offset: 0 };
        narrow
            .draw(|f| {
                draw(f, &mut app, &mut images, None, Duration::ZERO);
            })
            .unwrap();
        let text = buf_text(narrow.backend().buffer());
        assert!(text.contains("←←") && !text.contains("na dół"), "{text}");
    }

    #[test]
    fn ignored_window_shows_full_names_and_expiry() {
        use crate::poorchat::decoder::{BlockEntry, ServerEvent};
        let opts = LayoutOpts { width: 70, font: (8, 16), images: false, emotes_as_images: false };
        let mut app = App::new(Channel::new("#pancernik3".into()), opts);
        let soon = chrono::Utc::now() + chrono::TimeDelta::hours(1);
        app.channel.apply(
            &ServerEvent::Blocks(vec![
                BlockEntry { name: "Masta_czarny".into(), expires_at: Some(soon) },
                BlockEntry { name: "FxK".into(), expires_at: Some(soon) },
                BlockEntry { name: "BloodDeath".into(), expires_at: None },
            ]),
            std::time::Instant::now(),
        );
        app.mode = Mode::Ignored { idx: 0 };
        let mut images = ImageStore::new(1024);
        let mut term = Terminal::new(TestBackend::new(70, 12)).unwrap();
        term.draw(|f| {
            draw(f, &mut app, &mut images, None, Duration::ZERO);
        })
        .unwrap();
        let text = buf_text(term.backend().buffer());
        assert!(text.contains("Ignorowani"), "{text}");
        assert!(text.contains("BloodDeath") && text.contains("na zawsze"), "{text}");
        assert!(text.contains("FxK") && text.contains("Masta_czarny"), "{text}");
        assert_eq!(text.matches("do ").count(), 2, "{text}");

        // Pusta lista i bardzo małe okno: bez paniki.
        app.channel.apply(&ServerEvent::Blocks(Vec::new()), std::time::Instant::now());
        let mut tiny = Terminal::new(TestBackend::new(10, 4)).unwrap();
        tiny.draw(|f| {
            draw(f, &mut app, &mut images, None, Duration::ZERO);
        })
        .unwrap();
    }
}
