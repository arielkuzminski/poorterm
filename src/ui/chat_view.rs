//! Widok listy wiadomości: przewijanie z kotwicą, rysowanie wierszy i brakujących obrazków.

use std::{collections::HashSet, io::{self, Write}, ops::Range, time::Duration};

use crossterm::{
    cursor::{Hide, MoveTo, Show},
    queue,
    style::{Attribute, Color as CColor, SetAttribute, SetBackgroundColor, SetForegroundColor},
};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    widgets::Widget,
};
use ratatui_image::Image;
use unicode_width::UnicodeWidthChar;

use super::layout::{RowSpan, VisualRow};
use crate::{api::emote_url_for_height, media::ImageStore};

/// Przewijanie: na dole (najnowsze) albo od wiersza wiadomości `msg_id` + przesunięcie.
#[derive(Clone, Debug, PartialEq)]
pub enum Scroll {
    Bottom,
    Anchored { msg_id: String, row_offset: u16 },
}

/// Klucz kotwicy wiersza: `msg_id`, a bez niego (wiersze budowane ręcznie) klucz z indeksu wiadomości.
/// `layout_message` zawsze nadaje `msg_id`, więc w praktyce to ścieżka zapasowa, nigdy `""`.
fn anchor_of(row: &VisualRow) -> String {
    row.msg_id.clone().unwrap_or_else(|| format!("{}#{}", super::layout::SYNTHETIC_KEY_PREFIX, row.msg_index))
}

fn row_has_key(row: &VisualRow, key: &str) -> bool {
    match &row.msg_id {
        Some(id) => id == key,
        None => anchor_of(row) == key,
    }
}

/// Zakres widocznych wierszy.
pub fn visible_range(scroll: &Scroll, rows: &[VisualRow], height: u16) -> Range<usize> {
    let h = usize::from(height);
    let max_top = rows.len().saturating_sub(h);
    let top = match scroll {
        Scroll::Bottom => max_top,
        Scroll::Anchored { msg_id, row_offset } => match rows.iter().position(|r| row_has_key(r, msg_id)) {
            Some(first) => (first + usize::from(*row_offset)).min(max_top),
            None => max_top,
        },
    };
    top..(top + h).min(rows.len())
}

/// Przewija o `delta` wierszy. Dojście do dołu wraca do `Bottom`.
pub fn scroll_by(scroll: &Scroll, rows: &[VisualRow], delta: i32, height: u16) -> Scroll {
    let max_top = rows.len().saturating_sub(usize::from(height));
    let current = visible_range(scroll, rows, height).start as i64;
    let target = (current + i64::from(delta)).clamp(0, max_top as i64) as usize;
    if target >= max_top {
        return Scroll::Bottom;
    }
    let row = &rows[target];
    let first = rows.iter().position(|r| r.msg_index == row.msg_index).unwrap_or(target);
    Scroll::Anchored {
        msg_id: anchor_of(row),
        row_offset: (target - first) as u16,
    }
}

/// Przesuwa widok tak, aby wiersze wybranej wiadomości `msg_id` mieściły się na ekranie.
pub fn scroll_to_msg(scroll: &Scroll, rows: &[VisualRow], msg_id: &str, height: u16) -> Scroll {
    let Some(first) = rows.iter().position(|r| row_has_key(r, msg_id)) else {
        return scroll.clone();
    };
    let last = rows
        .iter()
        .rposition(|r| row_has_key(r, msg_id))
        .unwrap_or(first);
    let range = visible_range(scroll, rows, height);
    let h = usize::from(height.max(1));
    let max_top = rows.len().saturating_sub(h);
    let target_top = if first < range.start {
        first
    } else if last >= range.end {
        (last + 1).saturating_sub(h)
    } else {
        return scroll.clone();
    }
    .min(max_top);
    if target_top >= max_top {
        return Scroll::Bottom;
    }
    let row = &rows[target_top];
    let row_first = rows.iter().position(|r| r.msg_index == row.msg_index).unwrap_or(target_top);
    Scroll::Anchored {
        msg_id: anchor_of(row),
        row_offset: (target_top - row_first) as u16,
    }
}

/// Klucze obrazków widocznych w `range`, których jeszcze nie ma (emotki i miniatury).
pub fn missing_images(
    rows: &[VisualRow],
    range: Range<usize>,
    images: &ImageStore,
    cell_height: u16,
) -> Vec<(String, String)> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for row in &rows[range] {
        for span in &row.spans {
            match span {
                RowSpan::Emote { file, .. } if !images.has_emote(file) => {
                    let key = format!("emote:{file}");
                    if !images.is_failed(&key) && seen.insert(key.clone()) {
                        out.push((key, emote_url_for_height(file, cell_height)));
                    }
                }
                RowSpan::Block { key, url, row_in_block: 0, .. }
                    if !images.has_thumb(key) && !images.is_failed(key) && !seen.contains(key) =>
                {
                    seen.insert(key.clone());
                    out.push((key.clone(), url.clone()));
                }
                _ => {}
            }
        }
    }
    out
}

/// Najkrótszy czas do następnej zmiany klatki wśród animacji widocznych w `range` (`None`, gdy brak animacji).
pub fn next_anim_delay(
    rows: &[VisualRow],
    range: Range<usize>,
    images: &ImageStore,
    elapsed: Duration,
) -> Option<Duration> {
    let mut min_delay: Option<Duration> = None;
    let mut consider = |d: Option<Duration>| {
        if let Some(d) = d {
            min_delay = Some(match min_delay {
                Some(cur) => cur.min(d),
                None => d,
            });
        }
    };
    for idx in range.clone() {
        for span in &rows[idx].spans {
            match span {
                RowSpan::Emote { file, .. } => {
                    if let Some(anim) = images.emote(file) {
                        consider(anim.next_change_in(elapsed));
                    }
                }
                RowSpan::Block { key, rows: block_rows, row_in_block: 0, .. } => {
                    let fully_visible = idx >= range.start && idx + usize::from(*block_rows) <= range.end;
                    if fully_visible
                        && let Some(anim) = images.peek_thumb(key)
                    {
                        consider(anim.next_change_in(elapsed));
                    }
                }
                _ => {}
            }
        }
    }
    min_delay
}

/// Widoczny fragment klikalnego linku na ekranie do zapisania jako hiperłącze OSC 8.
#[derive(Clone, Debug, PartialEq)]
pub struct Osc8Link {
    pub x: u16,
    pub y: u16,
    pub text: String,
    pub style: Style,
    pub url: String,
    pub id: String,
}

/// Maksymalna długość zakodowanego URL-a w parametrze OSC 8 (ochrona bufora terminala).
pub const MAX_OSC8_URL_BYTES: usize = 2048;

/// Waliduje i koduje URL do postaci bezpiecznego ASCII URI dla sekwencji OSC 8
/// (`validate_url` odrzuca schemat inny niż `http(s)://`, spacje oraz znaki sterujące C0/DEL/C1;
/// bajty spoza ASCII `>= 0x7F` są kodowane procentowo do `%XX`, z limitem długości).
pub fn encode_osc8_url(url: &str) -> Option<String> {
    let valid = crate::opener::validate_url(url)?;
    let mut out = String::with_capacity(valid.len());
    for b in valid.as_bytes() {
        // `validate_url` wykluczył już `<= 0x20` oraz znaki sterujące (w tym DEL i C1).
        if *b >= 0x7F {
            out.push_str(&format!("%{b:02X}"));
        } else {
            out.push(*b as char);
        }
        if out.len() > MAX_OSC8_URL_BYTES {
            return None;
        }
    }
    Some(out)
}

fn valid_osc8_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn clip_to_cols(text: &str, max_cols: usize) -> String {
    let mut out = String::new();
    let mut w = 0usize;
    for c in text.chars() {
        let cw = UnicodeWidthChar::width(c).unwrap_or(0);
        if w + cw > max_cols {
            break;
        }
        out.push(c);
        w += cw;
    }
    out
}

fn to_crossterm_color(c: Color) -> CColor {
    match c {
        Color::Reset => CColor::Reset,
        Color::Black => CColor::Black,
        Color::Red => CColor::DarkRed,
        Color::Green => CColor::DarkGreen,
        Color::Yellow => CColor::DarkYellow,
        Color::Blue => CColor::DarkBlue,
        Color::Magenta => CColor::DarkMagenta,
        Color::Cyan => CColor::DarkCyan,
        Color::Gray => CColor::Grey,
        Color::DarkGray => CColor::DarkGrey,
        Color::LightRed => CColor::Red,
        Color::LightGreen => CColor::Green,
        Color::LightYellow => CColor::Yellow,
        Color::LightBlue => CColor::Blue,
        Color::LightMagenta => CColor::Magenta,
        Color::LightCyan => CColor::Cyan,
        Color::White => CColor::White,
        Color::Rgb(r, g, b) => CColor::Rgb { r, g, b },
        Color::Indexed(n) => CColor::AnsiValue(n),
    }
}

fn queue_style(out: &mut impl Write, style: Style) -> io::Result<()> {
    if let Some(fg) = style.fg.map(to_crossterm_color) {
        queue!(out, SetForegroundColor(fg))?;
    }
    if let Some(bg) = style.bg.map(to_crossterm_color) {
        queue!(out, SetBackgroundColor(bg))?;
    }
    let m = style.add_modifier;
    for (flag, attr) in [
        (Modifier::BOLD, Attribute::Bold),
        (Modifier::DIM, Attribute::Dim),
        (Modifier::ITALIC, Attribute::Italic),
        (Modifier::UNDERLINED, Attribute::Underlined),
        (Modifier::CROSSED_OUT, Attribute::CrossedOut),
        (Modifier::REVERSED, Attribute::Reverse),
    ] {
        if m.contains(flag) {
            queue!(out, SetAttribute(attr))?;
        }
    }
    Ok(())
}

/// Nadpisuje widoczne fragmenty linków sekwencjami OSC 8 (`ESC ] 8 ; id=… ; URL ESC \`).
/// Wszystkie zawinięte części tego samego URL-a dostają ten sam `id`, dzięki czemu terminal
/// (np. Konsole) podświetla i otwiera cały adres mimo zawinięcia wierszy.
pub fn write_osc8_links(
    out: &mut impl Write,
    links: &[Osc8Link],
    cursor: Option<(u16, u16)>,
) -> io::Result<()> {
    if links.is_empty() {
        return Ok(());
    }
    if cursor.is_some() {
        queue!(out, Hide)?;
    }
    for link in links {
        if !valid_osc8_id(&link.id)
            || link.text.is_empty()
            || link.text.chars().any(char::is_control)
        {
            continue;
        }
        let Some(encoded) = encode_osc8_url(&link.url) else {
            continue;
        };
        queue!(out, MoveTo(link.x, link.y), SetAttribute(Attribute::Reset))?;
        queue_style(out, link.style)?;
        write!(out, "\x1b]8;id={};{}\x1b\\{}\x1b]8;;\x1b\\", link.id, encoded, link.text)?;
        queue!(out, SetAttribute(Attribute::Reset))?;
    }
    if let Some((cx, cy)) = cursor {
        queue!(out, MoveTo(cx, cy), Show)?;
    }
    out.flush()
}

pub struct ChatView<'a> {
    pub rows: &'a [VisualRow],
    pub scroll: &'a Scroll,
    pub images: &'a mut ImageStore,
    pub selected: Option<&'a str>,
    pub anim_elapsed: Duration,
}

const MIN_WIDTH: u16 = 20;
const MIN_HEIGHT: u16 = 5;
/// Delikatne tło dla wiadomości skierowanych do aktualnego użytkownika (wzmianka lub odpowiedź).
pub const MENTION_BG: Color = Color::Rgb(46, 40, 26);
/// Tło zaznaczonej wiadomości: ciemny granat, odróżnia się od szarego tekstu (`DarkGray`, `Gray`).
pub const SELECTED_BG: Color = Color::Rgb(55, 60, 75);
/// Jawny jasny kolor tekstu bez własnego koloru na wierszach z tłem (wzmianka, zaznaczenie),
/// żeby treść była czytelna także w terminalu o jasnym motywie (domyślny fg byłby ciemny).
pub const ROW_FG: Color = Color::Rgb(225, 225, 225);

impl ChatView<'_> {
    pub fn render(mut self, area: Rect, buf: &mut Buffer) -> Vec<Osc8Link> {
        let mut links = Vec::new();
        if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
            buf.set_stringn(
                area.x,
                area.y,
                "okno za małe",
                usize::from(area.width),
                Style::default().fg(Color::Yellow),
            );
            return links;
        }
        let rows = self.rows;
        let range = visible_range(self.scroll, rows, area.height);
        for (dy, idx) in range.clone().enumerate() {
            let y = area.y + dy as u16;
            let row = &rows[idx];
            let selected = self.selected.is_some() && row.msg_id.as_deref() == self.selected;
            let row_bg = if selected {
                Some(SELECTED_BG)
            } else if row.highlighted {
                Some(MENTION_BG)
            } else {
                None
            };
            if let Some(color) = row_bg {
                buf.set_style(Rect::new(area.x, y, area.width, 1), Style::default().bg(color));
            }
            for span in &row.spans {
                self.draw_span(span, area, y, idx, &range, row_bg, selected, buf, &mut links);
            }
        }
        links
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_span(
        &mut self,
        span: &RowSpan,
        area: Rect,
        y: u16,
        idx: usize,
        range: &Range<usize>,
        row_bg: Option<Color>,
        selected: bool,
        buf: &mut Buffer,
        links: &mut Vec<Osc8Link>,
    ) {
        let bg = |s: Style| match row_bg {
            Some(color) => {
                let ours = selected || s.bg.is_none();
                let mut s = if ours { s.bg(color) } else { s };
                // DarkGray zlewa się z tłem zaznaczenia; brak koloru = jasny, nie domyślny.
                match s.fg {
                    None if ours => s.fg = Some(ROW_FG),
                    Some(Color::DarkGray) if selected => s.fg = Some(Color::Gray),
                    _ => {}
                }
                s
            }
            None => s,
        };
        match span {
            RowSpan::Text { x, text, style } => {
                if *x < area.width {
                    buf.set_stringn(area.x + x, y, text, usize::from(area.width - x), bg(*style));
                }
            }
            RowSpan::Link { x, text, style, url, id } => {
                if *x < area.width {
                    let eff_style = bg(*style);
                    let max_cols = usize::from(area.width - x);
                    buf.set_stringn(area.x + x, y, text, max_cols, eff_style);
                    let visible = clip_to_cols(text, max_cols);
                    if !visible.is_empty() {
                        links.push(Osc8Link {
                            x: area.x + x,
                            y,
                            text: visible,
                            style: eff_style,
                            url: url.clone(),
                            id: id.clone(),
                        });
                    }
                }
            }
            RowSpan::Emote { x, file, .. } => {
                if x + 2 > area.width {
                    return;
                }
                let rect = Rect::new(area.x + x, y, 2, 1);
                match self.images.emote(file) {
                    Some(anim) => Image::new(anim.frame_at(self.anim_elapsed)).render(rect, buf),
                    None => {
                        buf.set_stringn(rect.x, y, "··", 2, bg(Style::default().fg(Color::DarkGray)));
                    }
                }
            }
            RowSpan::Block { x, key, cols, rows, row_in_block, .. } => {
                if x + cols > area.width {
                    return;
                }
                let first = idx - usize::from(*row_in_block);
                let fully_visible = first >= range.start && first + usize::from(*rows) <= range.end;
                if fully_visible {
                    // Obrazek rysujemy raz, na pierwszym wierszu bloku.
                    if *row_in_block != 0 {
                        return;
                    }
                    let rect = Rect::new(area.x + x, y, *cols, *rows);
                    match self.images.thumb(key) {
                        Some(anim) => Image::new(anim.frame_at(self.anim_elapsed)).render(rect, buf),
                        None => {
                            let label = if self.images.is_failed(key) { "[obraz niedostępny]" } else { "[obraz]" };
                            draw_placeholder(buf, rect, label);
                        }
                    }
                } else {
                    // Blok przycięty przez krawędź: zamiast obrazka ramka (ryzyko z planu).
                    let rect = Rect::new(area.x + x, y, *cols, 1);
                    draw_placeholder(buf, rect, "");
                }
            }
        }
    }
}

fn draw_placeholder(buf: &mut Buffer, rect: Rect, label: &str) {
    let gray = Style::default().fg(Color::DarkGray);
    let width = usize::from(rect.width);
    for dy in 0..rect.height {
        let fill = "░".repeat(width);
        buf.set_stringn(rect.x, rect.y + dy, &fill, width, gray);
    }
    if !label.is_empty() {
        let text: String = label.chars().take(width).collect();
        buf.set_stringn(rect.x, rect.y, &text, width, gray);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::layout::VisualRow;
    use ratatui::{Terminal, backend::TestBackend, style::Style};

    fn row(id: &str, index: usize) -> VisualRow {
        VisualRow {
            msg_id: Some(id.into()),
            msg_index: index,
            highlighted: false,
            spans: vec![RowSpan::Text { x: 0, text: format!("wiersz {id}"), style: Style::default() }],
        }
    }

    fn rows(n: usize) -> Vec<VisualRow> {
        (0..n).map(|i| row(&format!("m{i}"), i)).collect()
    }

    #[test]
    fn bottom_shows_newest() {
        let r = rows(50);
        assert_eq!(visible_range(&Scroll::Bottom, &r, 10), 40..50);
    }

    #[test]
    fn anchored_view_stable_when_new_rows_arrive() {
        let mut r = rows(50);
        let scroll = scroll_by(&Scroll::Bottom, &r, -15, 10);
        let before: Vec<String> = visible_range(&scroll, &r, 10)
            .map(|i| r[i].msg_id.clone().unwrap())
            .collect();
        r.push(row("nowa", 50));
        let after: Vec<String> = visible_range(&scroll, &r, 10)
            .map(|i| r[i].msg_id.clone().unwrap())
            .collect();
        assert_eq!(before, after);
    }

    #[test]
    fn scroll_up_then_back_to_bottom() {
        let r = rows(50);
        let up = scroll_by(&Scroll::Bottom, &r, -5, 10);
        assert!(matches!(up, Scroll::Anchored { .. }));
        let back = scroll_by(&up, &r, 100, 10);
        assert_eq!(back, Scroll::Bottom);
    }

    #[test]
    fn missing_images_only_visible() {
        let mut r = rows(30);
        r[25].spans.push(RowSpan::Emote { x: 10, file: "Kappa.png".into(), name: "Kappa".into() });
        r[2].spans.push(RowSpan::Emote { x: 10, file: "Daleko.png".into(), name: "Daleko".into() });
        let mut store = ImageStore::new(1024);
        let missing = missing_images(&r, 20..30, &store, 20);
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].0, "emote:Kappa.png");
        // Emotka oznaczona jako failed nie jest ponownie żądana przy kolejnych zdarzeniach.
        store.failed("emote:Kappa.png");
        assert!(missing_images(&r, 20..30, &store, 20).is_empty());
    }

    #[test]
    fn scroll_to_msg_brings_offscreen_row_into_view() {
        let r = rows(30);
        let s = scroll_to_msg(&Scroll::Bottom, &r, "m5", 10);
        let vis = visible_range(&s, &r, 10);
        assert!(vis.contains(&5), "{vis:?}");
    }

    #[test]
    fn tiny_area_shows_notice() {
        let r = rows(5);
        let mut store = ImageStore::new(1024);
        let mut terminal = Terminal::new(TestBackend::new(10, 3)).unwrap();
        terminal
            .draw(|f| {
                let scroll = Scroll::Bottom;
                ChatView {
                    rows: &r,
                    scroll: &scroll,
                    images: &mut store,
                    selected: None,
                    anim_elapsed: Duration::ZERO,
                }
                .render(f.area(), f.buffer_mut());
            })
            .unwrap();
        let text: String = terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(text.contains("okno"));
    }

    #[test]
    fn selected_row_highlighted() {
        let r = rows(3);
        let mut store = ImageStore::new(1024);
        let mut terminal = Terminal::new(TestBackend::new(30, 6)).unwrap();
        terminal
            .draw(|f| {
                let scroll = Scroll::Bottom;
                ChatView {
                    rows: &r,
                    scroll: &scroll,
                    images: &mut store,
                    selected: Some("m1"),
                    anim_elapsed: Duration::ZERO,
                }
                .render(f.area(), f.buffer_mut());
            })
            .unwrap();
        let buf = terminal.backend().buffer();
        // Wiersz "m1" to drugi wiersz widoku (y = 1, bo widok przewija się do dołu, a obszar ma 6 wierszy).
        let highlighted = (0..30).any(|x| buf[(x, 1)].bg == SELECTED_BG);
        assert!(highlighted);
    }

    #[test]
    fn mentioned_row_gets_subtle_background() {
        let mut r = rows(3);
        r[1].highlighted = true;
        let mut store = ImageStore::new(1024);
        let mut terminal = Terminal::new(TestBackend::new(30, 6)).unwrap();
        terminal
            .draw(|f| {
                let scroll = Scroll::Bottom;
                ChatView {
                    rows: &r,
                    scroll: &scroll,
                    images: &mut store,
                    selected: None,
                    anim_elapsed: Duration::ZERO,
                }
                .render(f.area(), f.buffer_mut());
            })
            .unwrap();
        let buf = terminal.backend().buffer();
        assert_eq!(buf[(0, 1)].bg, MENTION_BG);
        assert_ne!(buf[(0, 0)].bg, MENTION_BG);
    }
    fn render_rows(r: &[VisualRow], selected: Option<&str>) -> Buffer {
        let mut store = ImageStore::new(1024);
        let mut terminal = Terminal::new(TestBackend::new(30, 6)).unwrap();
        terminal
            .draw(|f| {
                let scroll = Scroll::Bottom;
                ChatView { rows: r, scroll: &scroll, images: &mut store, selected, anim_elapsed: Duration::ZERO }
                    .render(f.area(), f.buffer_mut());
            })
            .unwrap();
        terminal.backend().buffer().clone()
    }

    #[test]
    fn selected_row_keeps_grey_text_readable() {
        let mut r = rows(3);
        // Typowe szare elementy: godzina, karty, pending (DarkGray) i tekst bez koloru.
        r[1].spans = vec![
            RowSpan::Text { x: 0, text: "12:00".into(), style: Style::default().fg(Color::DarkGray) },
            RowSpan::Text { x: 6, text: "pending".into(), style: Style::default().fg(Color::DarkGray) },
            RowSpan::Text { x: 14, text: "zwykly".into(), style: Style::default() },
        ];
        let buf = render_rows(&r, Some("m1"));
        for x in 0..20 {
            let cell = &buf[(x, 1)];
            if cell.symbol().trim().is_empty() {
                continue;
            }
            assert_eq!(cell.bg, SELECTED_BG, "x={x}");
            assert_ne!(cell.fg, cell.bg, "x={x}");
            assert_ne!(cell.fg, Color::DarkGray, "x={x}: DarkGray na zaznaczeniu");
            assert_ne!(cell.fg, Color::Reset, "x={x}: jawny fg też na jasnym motywie");
        }
    }

    #[test]
    fn mentioned_row_sets_explicit_light_foreground() {
        let mut r = rows(3);
        r[1].highlighted = true;
        let buf = render_rows(&r, None);
        assert_eq!(buf[(0, 1)].bg, MENTION_BG);
        assert_eq!(buf[(0, 1)].fg, ROW_FG);
        assert_ne!(buf[(0, 0)].fg, ROW_FG, "inne wiersze bez zmian");
    }

    #[test]
    fn keyless_messages_anchor_via_message_key_without_jumping_to_bottom() {
        use crate::{
            emotes::EmoteSet,
            model::{Badges, Message, MessageState},
            ui::layout::{LayoutOpts, layout_message},
        };
        use chrono::{TimeZone, Utc};
        let opts = LayoutOpts { width: 60, font: (10, 20), images: true, emotes_as_images: true };
        let set = EmoteSet::new();
        let mut r: Vec<VisualRow> = Vec::new();
        for i in 0..50usize {
            let m = Message {
                id: None,
                label: None,
                time: Utc.timestamp_opt(1_700_000_000 + i as i64, 0).unwrap(),
                nick: "n".into(),
                color: None,
                badges: Badges::default(),
                text: format!("lokalna {i}"),
                reply: None,
                attachments: vec![],
                embeds: vec![],
                state: MessageState::Confirmed,
                is_notice: false,
                spoiler_revealed: false,
                score: None,
                rev: 0,
            };
            r.extend(layout_message(&m, i, false, &set, &opts, ""));
        }
        assert_eq!(r.len(), 50, "po jednym wierszu na wiadomość");
        let s = scroll_by(&Scroll::Bottom, &r, -15, 10);
        let Scroll::Anchored { msg_id, .. } = &s else { panic!("{s:?}") };
        assert!(msg_id.starts_with(crate::ui::layout::SYNTHETIC_KEY_PREFIX), "{msg_id}");
        assert_eq!(visible_range(&s, &r, 10), 25..35, "widok zostaje w miejscu zamiast skoczyć na dół");
        // Wiersze mają klucz z `message_key`, więc odnajdujemy po nim konkretną wiadomość.
        let key5 = r[5].msg_id.clone().unwrap();
        assert_ne!(key5, r[6].msg_id.clone().unwrap());
        let back = scroll_to_msg(&Scroll::Bottom, &r, &key5, 10);
        assert!(visible_range(&back, &r, 10).contains(&5));
    }

    #[test]
    fn rows_without_any_key_still_anchor_with_index_fallback() {
        let mut r = rows(50);
        for row in &mut r {
            row.msg_id = None;
        }
        let s = scroll_by(&Scroll::Bottom, &r, -15, 10);
        let Scroll::Anchored { msg_id, .. } = &s else { panic!("{s:?}") };
        assert!(!msg_id.is_empty(), "kotwica nie może być pusta");
        let vis = visible_range(&s, &r, 10);
        assert_eq!(vis, 25..35, "widok zostaje w miejscu zamiast skoczyć na dół");
        let back = scroll_to_msg(&Scroll::Bottom, &r, &anchor_of(&r[5]), 10);
        assert!(visible_range(&back, &r, 10).contains(&5));
    }

    #[test]
    fn encode_osc8_url_validates_and_percent_encodes() {
        assert_eq!(
            encode_osc8_url("https://botland.com.pl/moduly-i-tagi"),
            Some("https://botland.com.pl/moduly-i-tagi".to_string())
        );
        let unicode = encode_osc8_url("https://example.org/żółć").unwrap();
        assert!(unicode.is_ascii() && unicode.contains("%C5%BC"), "{unicode}");
        assert_eq!(encode_osc8_url("javascript:alert(1)"), None);
        assert_eq!(encode_osc8_url("https://x.pl/a\x1b]8;;"), None);
        assert_eq!(encode_osc8_url("https://x.pl/a\u{009C}b"), None);
        let too_long = format!("https://example.org/{}", "a".repeat(MAX_OSC8_URL_BYTES));
        assert_eq!(encode_osc8_url(&too_long), None);
    }

    #[test]
    fn write_osc8_links_emits_id_grouped_hyperlinks_and_restores_cursor() {
        let links = vec![
            Osc8Link {
                x: 6,
                y: 2,
                text: "https://botland.com.pl/moduly-i-".into(),
                style: Style::default().fg(Color::Rgb(110, 185, 255)).add_modifier(Modifier::UNDERLINED),
                url: "https://botland.com.pl/moduly-i-tagi-rfid/6765.html".into(),
                id: "pt-1-0".into(),
            },
            Osc8Link {
                x: 6,
                y: 3,
                text: "tagi-rfid/6765.html".into(),
                style: Style::default().fg(Color::Rgb(110, 185, 255)).add_modifier(Modifier::UNDERLINED),
                url: "https://botland.com.pl/moduly-i-tagi-rfid/6765.html".into(),
                id: "pt-1-0".into(),
            },
            Osc8Link {
                x: 0,
                y: 4,
                text: "zły".into(),
                style: Style::default(),
                url: "https://x.pl/\x07bad".into(),
                id: "pt-1-1".into(),
            },
            Osc8Link {
                x: 0,
                y: 5,
                text: "https://x.pl/\x1bbadtxt".into(),
                style: Style::default(),
                url: "https://x.pl/ok".into(),
                id: "pt-1-2".into(),
            },
        ];
        let mut buf = Vec::new();
        write_osc8_links(&mut buf, &links, Some((4, 9))).unwrap();
        let out = String::from_utf8(buf).unwrap();
        assert!(out.starts_with("\x1b[?25l"), "ukrywa kursor na czas rysowania: {out:?}");
        assert!(out.contains(
            "\x1b]8;id=pt-1-0;https://botland.com.pl/moduly-i-tagi-rfid/6765.html\x1b\\https://botland.com.pl/moduly-i-\x1b]8;;\x1b\\"
        ));
        assert!(out.contains(
            "\x1b]8;id=pt-1-0;https://botland.com.pl/moduly-i-tagi-rfid/6765.html\x1b\\tagi-rfid/6765.html\x1b]8;;\x1b\\"
        ));
        assert!(!out.contains("bad") && !out.contains("badtxt"), "niebezpieczny link musi zostać pominięty");
        assert!(out.ends_with("\x1b[10;5H\x1b[?25h"), "kursor powinien wrócić na (4, 9) i zostać pokazany: {out:?}");
    }
}
