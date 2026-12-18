//! Układ: wiadomość × szerokość → wiersze ekranu (tekst, emotki 2×1, miniatury z kartą, cytat).

use chrono::Local;
use ratatui::style::{Color, Modifier, Style};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::{
    emotes::EmoteSet,
    media::{FontSize, thumb_cells},
    model::{Message, MessageState, Timeline},
    net::host_allowed,
    poorchat::tags::{Attachment, AttachmentKind, Embed},
    text::{Inline, TextStyle, irc_color_rgb, nick_eq, plain_text, strip_controls, tokenize},
};

/// Najwyżej tyle wierszy zajmuje miniatura.
pub const MAX_THUMB_ROWS: u16 = 6;
/// Wiadomości od tego samego autora w tym odstępie dostają `›` zamiast odznak i nicka.
const CONTINUATION_SECS: i64 = 300;
/// Wcięcie zawiniętych wierszy (szerokość `HH:MM `).
const INDENT: u16 = 6;

#[derive(Clone, Debug, PartialEq)]
pub enum RowSpan {
    Text { x: u16, text: String, style: Style },
    /// Fragment klikalnego linku (wszystkie zawinięte części dzielą ten sam `url` i `id` dla OSC 8).
    Link { x: u16, text: String, style: Style, url: String, id: String },
    Emote { x: u16, file: String, name: String },
    Block { x: u16, key: String, url: String, cols: u16, rows: u16, row_in_block: u16 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct VisualRow {
    pub msg_id: Option<String>,
    pub msg_index: usize,
    /// Wiersz należy do wiadomości skierowanej do aktualnego użytkownika (wzmianka lub odpowiedź).
    pub highlighted: bool,
    pub spans: Vec<RowSpan>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutOpts {
    pub width: u16,
    pub font: FontSize,
    pub images: bool,
    pub emotes_as_images: bool,
}

/// Klucz unieważniający cache układu. Porównywany bez klonowania: `my_nick` jest kopiowany
/// tylko przy przebudowie.
#[derive(Clone, Debug)]
struct Signature {
    revision: u64,
    opts: LayoutOpts,
    egen: u64,
    my_nick: String,
}

impl Signature {
    fn matches(&self, revision: u64, opts: &LayoutOpts, egen: u64, my_nick: &str) -> bool {
        self.revision == revision && self.egen == egen && self.opts == *opts && self.my_nick == my_nick
    }
}

/// Cache całej listy wierszy; przebudowa tylko po zmianie wiadomości, szerokości, nicka lub emotek.
#[derive(Default)]
pub struct LayoutCache {
    rows: Vec<VisualRow>,
    signature: Option<Signature>,
    rebuilds: u64,
}

impl LayoutCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn rows(
        &mut self,
        timeline: &Timeline,
        emotes: &EmoteSet,
        opts: &LayoutOpts,
        my_nick: &str,
    ) -> &[VisualRow] {
        let revision = timeline.revision();
        let egen = emotes.generation();
        let fresh = self.signature.as_ref().is_some_and(|s| s.matches(revision, opts, egen, my_nick));
        if !fresh {
            self.rows = build_rows(timeline, emotes, opts, my_nick);
            self.signature = Some(Signature { revision, opts: *opts, egen, my_nick: my_nick.to_string() });
            self.rebuilds += 1;
        }
        &self.rows
    }

    /// Ile razy przebudowano układ (do testów cache).
    pub fn rebuilds(&self) -> u64 {
        self.rebuilds
    }
}

fn build_rows(timeline: &Timeline, emotes: &EmoteSet, opts: &LayoutOpts, my_nick: &str) -> Vec<VisualRow> {
    let mut out = Vec::new();
    let mut prev: Option<(&str, i64)> = None;
    for (index, m) in timeline.iter().enumerate() {
        let continuation = match prev {
            Some((nick, t)) => {
                !m.is_notice
                    && m.score.is_none()
                    && nick == m.nick
                    && (m.time.timestamp() - t).abs() < CONTINUATION_SECS
            }
            None => false,
        };
        prev = Some((m.nick.as_str(), m.time.timestamp()));
        out.extend(layout_message(m, index, continuation, emotes, opts, my_nick));
    }
    out
}

/// Czy tekst zawiera wzmiankę `my_nick` na granicach słowa (bez rozróżniania wielkości liter).
pub fn mentions_nick(text: &str, my_nick: &str) -> bool {
    if my_nick.is_empty() {
        return false;
    }
    let needle = my_nick.to_lowercase();
    // Tylko zwykły tekst: adresy i emotki (np. `https://x.pl/Wotan91`) nie są wzmiankami.
    for token in tokenize(text, &EmoteSet::new()) {
        let Inline::Text { text: segment, .. } = token else { continue };
        let hay = segment.to_lowercase();
        let mut from = 0;
        while let Some(rel) = hay[from..].find(&needle) {
            let start = from + rel;
            let end = start + needle.len();
            let before_ok = hay[..start]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric() && c != '_');
            let after_ok = hay[end..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric() && c != '_');
            if before_ok && after_ok {
                return true;
            }
            from = start + hay[start..].chars().next().map_or(1, char::len_utf8);
        }
    }
    false
}

/// Czy wiadomość od innej osoby jest skierowana do aktualnego użytkownika (odpowiedź lub wzmianka).
pub fn is_addressed_to(m: &Message, my_nick: &str) -> bool {
    if my_nick.is_empty() || nick_eq(&m.nick, my_nick) {
        return false;
    }
    let reply_to_me = m
        .reply
        .as_ref()
        .and_then(|r| r.nick.as_deref())
        .is_some_and(|n| nick_eq(n, my_nick));
    reply_to_me || mentions_nick(&m.text, my_nick)
}

/// Kawałek treści przed zawinięciem.
#[derive(Clone, Debug)]
enum Piece {
    Word(String, Style),
    Link { url: String, style: Style, id: String },
    Space(Style),
    Emote { file: String, name: String },
    Break,
}

fn style_of(ts: TextStyle, base: Style) -> Style {
    let mut s = base;
    if ts.bold {
        s = s.add_modifier(Modifier::BOLD);
    }
    if ts.italic {
        s = s.add_modifier(Modifier::ITALIC);
    }
    if ts.underline {
        s = s.add_modifier(Modifier::UNDERLINED);
    }
    if ts.strikethrough {
        s = s.add_modifier(Modifier::CROSSED_OUT);
    }
    if let Some(fg) = ts.fg {
        let (r, g, b) = irc_color_rgb(fg);
        s = s.fg(Color::Rgb(r, g, b));
    }
    if let Some(bg) = ts.bg {
        let (r, g, b) = irc_color_rgb(bg);
        s = s.bg(Color::Rgb(r, g, b));
    }
    s
}

fn push_text_pieces(out: &mut Vec<Piece>, text: &str, style: Style) {
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut Vec<Piece>| {
        if !word.is_empty() {
            out.push(Piece::Word(std::mem::take(word), style));
        }
    };
    for c in text.chars() {
        match c {
            '\n' => {
                flush(&mut word, out);
                out.push(Piece::Break);
            }
            ' ' => {
                flush(&mut word, out);
                out.push(Piece::Space(style));
            }
            c => word.push(c),
        }
    }
    flush(&mut word, out);
}

/// Jasny niebieski kolor linków o wysokim kontraście na ciemnym tle (zamiast ciemnego ANSI Blue).
const LINK_COLOR: Color = Color::Rgb(110, 185, 255);

/// Tekst wiadomości → kawałki (z emotkami, adresami i spoilerami).
fn message_pieces(
    m: &Message,
    msg_index: usize,
    emotes: &EmoteSet,
    opts: &LayoutOpts,
    base: Style,
) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut link_idx = 0usize;
    for token in tokenize(&m.text, emotes) {
        match token {
            Inline::Text { text, style } => {
                if style.spoiler && !m.spoiler_revealed {
                    push_text_pieces(&mut out, &mask_by_width(&text), style_of(style, base));
                } else {
                    push_text_pieces(&mut out, &text, style_of(spoiler_cleared(style), base));
                }
            }
            Inline::Url { url, style } => {
                if style.spoiler && !m.spoiler_revealed {
                    out.push(Piece::Word(mask_by_width(&url), style_of(style, base)));
                } else {
                    let link = style_of(spoiler_cleared(style), base)
                        .fg(LINK_COLOR)
                        .add_modifier(Modifier::UNDERLINED);
                    let id = format!("pt-{msg_index}-{link_idx}");
                    link_idx += 1;
                    out.push(Piece::Link { url, style: link, id });
                }
            }
            Inline::Emote { name, file, style } => {
                if style.spoiler && !m.spoiler_revealed {
                    out.push(Piece::Word(mask_by_width(&name), style_of(style, base)));
                } else if opts.emotes_as_images {
                    out.push(Piece::Emote { file, name });
                } else {
                    out.push(Piece::Word(name, style_of(spoiler_cleared(style), base)));
                }
            }
        }
    }
    out
}

/// Odsłonięty spoiler traci kolory `14,14` (szary na szarym); zostaje lekki wyróżnik (kursywa).
fn spoiler_cleared(mut style: TextStyle) -> TextStyle {
    if style.spoiler {
        style.fg = None;
        style.bg = None;
        style.italic = true;
    }
    style
}

/// Zastępuje tekst blokami `█` o tej samej szerokości w kolumnach (znak szeroki = 2 bloki,
/// znak zerowej szerokości pomijany). `█` (U+2588) ma szerokość 1 jak w `Wrap::put_char`.
fn mask_by_width(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().filter(|c| *c != '\n') {
        for _ in 0..UnicodeWidthChar::width(c).unwrap_or(0) {
            out.push('█');
        }
    }
    out
}

/// Składacz wierszy: pilnuje szerokości i wcięcia.
struct Wrap {
    width: u16,
    rows: Vec<Vec<RowSpan>>,
    cur: Vec<RowSpan>,
    x: u16,
    line_start: u16,
}

impl Wrap {
    fn new(width: u16) -> Self {
        Self { width, rows: Vec::new(), cur: Vec::new(), x: 0, line_start: 0 }
    }

    fn newline(&mut self) {
        let row = std::mem::take(&mut self.cur);
        self.rows.push(row);
        self.x = INDENT;
        self.line_start = INDENT;
    }

    fn at_line_start(&self) -> bool {
        self.x == self.line_start
    }

    fn place_char_width(&mut self, c: char) -> Option<u16> {
        let cw = UnicodeWidthChar::width(c).unwrap_or(0) as u16;
        if cw == 0 {
            return None;
        }
        if self.x + cw > self.width && !self.at_line_start() {
            self.newline();
        }
        // Wąski obszar: nie zapisujemy poza szerokość.
        (self.x + cw <= self.width).then_some(cw)
    }

    fn put_char(&mut self, c: char, style: Style) {
        let Some(cw) = self.place_char_width(c) else {
            return;
        };
        if let Some(RowSpan::Text { x, text, style: s }) = self.cur.last_mut()
            && *s == style
            && *x + UnicodeWidthStr::width(text.as_str()) as u16 == self.x
        {
            text.push(c);
            self.x += cw;
            return;
        }
        self.cur.push(RowSpan::Text { x: self.x, text: c.to_string(), style });
        self.x += cw;
    }

    fn put_word(&mut self, word: &str, style: Style) {
        let w = UnicodeWidthStr::width(word) as u16;
        if !self.at_line_start() && self.x + w > self.width {
            self.newline();
        }
        for c in word.chars() {
            self.put_char(c, style);
        }
    }

    fn put_link_char(&mut self, c: char, style: Style, url: &str, id: &str) {
        let Some(cw) = self.place_char_width(c) else {
            return;
        };
        if let Some(RowSpan::Link { x, text, style: s, id: cur_id, .. }) = self.cur.last_mut()
            && *s == style
            && cur_id == id
            && *x + UnicodeWidthStr::width(text.as_str()) as u16 == self.x
        {
            text.push(c);
            self.x += cw;
            return;
        }
        self.cur.push(RowSpan::Link {
            x: self.x,
            text: c.to_string(),
            style,
            url: url.to_string(),
            id: id.to_string(),
        });
        self.x += cw;
    }

    fn put_link(&mut self, url: &str, style: Style, id: &str) {
        let w = UnicodeWidthStr::width(url) as u16;
        if !self.at_line_start() && self.x + w > self.width {
            self.newline();
        }
        for c in url.chars() {
            self.put_link_char(c, style, url, id);
        }
    }

    fn put_emote(&mut self, file: &str, name: &str) {
        if !self.at_line_start() && self.x + 2 > self.width {
            self.newline();
        }
        if self.x + 2 > self.width {
            return;
        }
        self.cur.push(RowSpan::Emote { x: self.x, file: file.to_string(), name: name.to_string() });
        self.x += 2;
    }

    fn put_space(&mut self, style: Style) {
        if !self.at_line_start() && self.x < self.width {
            self.put_char(' ', style);
        }
    }

    fn run(&mut self, pieces: &[Piece]) {
        for p in pieces {
            match p {
                Piece::Word(w, s) => self.put_word(w, *s),
                Piece::Link { url, style, id } => self.put_link(url, *style, id),
                Piece::Space(s) => self.put_space(*s),
                Piece::Emote { file, name } => self.put_emote(file, name),
                Piece::Break => self.newline(),
            }
        }
    }

    /// Kończy składanie; pusty bufor nie tworzy dodatkowego wiersza.
    fn finish(mut self) -> Vec<Vec<RowSpan>> {
        if !self.cur.is_empty() || self.rows.is_empty() {
            let row = std::mem::take(&mut self.cur);
            self.rows.push(row);
        }
        self.rows
    }
}

/// Przycina tekst do `max` kolumn, dodając `…` gdy trzeba.
pub fn truncate_width(s: &str, max: usize) -> String {
    if UnicodeWidthStr::width(s) <= max {
        return s.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut w = 0;
    for c in s.chars() {
        let cw = UnicodeWidthChar::width(c).unwrap_or(0);
        if w + cw + 1 > max {
            break;
        }
        out.push(c);
        w += cw;
    }
    out.push('…');
    out
}

/// `1234` → `1,2 kB` (polski przecinek).
pub fn format_size(bytes: u64) -> String {
    if bytes < 1000 {
        format!("{bytes} B")
    } else if bytes < 1_000_000 {
        format!("{},{} kB", bytes / 1000, (bytes % 1000) / 100)
    } else {
        format!("{},{} MB", bytes / 1_000_000, (bytes % 1_000_000) / 100_000)
    }
}

/// Minimalna postrzegana jasność (Rec.709, 0–255) gwarantująca czytelność nicka na ciemnym tle.
const MIN_NICK_LUMA: f64 = 105.0;

fn perceived_luma((r, g, b): (u8, u8, u8)) -> f64 {
    0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b)
}

/// Rozjaśnia zbyt ciemne kolory nicków (np. ciemna czerwień, czysty niebieski, czerń),
/// zachowując odcień i nie zmieniając już jasnych kolorów.
pub fn ensure_nick_contrast((r, g, b): (u8, u8, u8)) -> (u8, u8, u8) {
    let luma = perceived_luma((r, g, b));
    if luma >= MIN_NICK_LUMA {
        return (r, g, b);
    }
    let max_ch = r.max(g).max(b);
    let (mut rf, mut gf, mut bf) = (f64::from(r), f64::from(g), f64::from(b));
    if max_ch > 0 && luma > 0.0 {
        let scale = (MIN_NICK_LUMA / luma).min(255.0 / f64::from(max_ch));
        rf = (rf * scale).min(255.0);
        gf = (gf * scale).min(255.0);
        bf = (bf * scale).min(255.0);
    }
    let scaled_luma = 0.2126 * rf + 0.7152 * gf + 0.0722 * bf;
    if scaled_luma < MIN_NICK_LUMA {
        let t = ((MIN_NICK_LUMA - scaled_luma) / (255.0 - scaled_luma)).clamp(0.0, 1.0);
        rf += (255.0 - rf) * t;
        gf += (255.0 - gf) * t;
        bf += (255.0 - bf) * t;
    }
    (rf.round() as u8, gf.round() as u8, bf.round() as u8)
}

fn gray() -> Style {
    Style::default().fg(Color::DarkGray)
}

/// Linie karty (dostawca, tytuł, opis) do wyświetlenia obok miniatury albo samodzielnie.
fn card_lines(provider: Option<&str>, title: Option<&str>, description: Option<&str>) -> Vec<(String, Style)> {
    let mut out = Vec::new();
    if let Some(p) = provider {
        out.push((strip_controls(p), gray()));
    }
    if let Some(t) = title {
        out.push((strip_controls(t), Style::default().add_modifier(Modifier::BOLD)));
    }
    if let Some(d) = description {
        out.push((strip_controls(d), gray()));
    }
    out
}

fn embed_card(e: &Embed) -> Vec<(String, Style)> {
    let mut lines = card_lines(e.provider.as_deref(), e.title.as_deref(), e.description.as_deref());
    if let Some(q) = &e.quoted {
        let who = q.user_name.as_deref().map(strip_controls).unwrap_or_default();
        lines.push((format!("↩ {who}: {}", plain_text(&q.text)), gray()));
    }
    lines
}

fn attachment_card(a: &Attachment) -> Vec<(String, Style)> {
    vec![(format!("[{}] {}", kind_label(&a.kind), strip_controls(&a.name)), gray())]
}

fn kind_label(kind: &AttachmentKind) -> &'static str {
    match kind {
        AttachmentKind::Image => "obraz",
        AttachmentKind::Video => "wideo",
        AttachmentKind::Audio => "audio",
        AttachmentKind::File => "plik",
    }
}

/// Prefiks kluczy wiadomości bez `id` i `label`; znak sterujący nie może przyjść z serwera.
pub const SYNTHETIC_KEY_PREFIX: char = '\u{1}';

/// Klucz kotwicy przewijania: `id`, `label`, a dla wiadomości bez obu (np. lokalne) stabilny
/// skrót z czasu, nicka i treści. Nie zależy od indeksu, więc przycięcie osi czasu albo
/// dołożenie starszej historii nie przesuwa kotwicy; identyczne duplikaty kotwiczą się na pierwszym.
pub fn message_key(m: &Message) -> String {
    if let Some(key) = m.id.as_ref().or(m.label.as_ref()) {
        return key.clone();
    }
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (m.time.timestamp_nanos_opt(), &m.nick, &m.text, m.is_notice).hash(&mut h);
    format!("{SYNTHETIC_KEY_PREFIX}{:016x}", h.finish())
}

/// Wszystkie wiersze jednej wiadomości (cytat, treść, miniatury z kartami).
pub fn layout_message(
    m: &Message,
    msg_index: usize,
    continuation: bool,
    emotes: &EmoteSet,
    opts: &LayoutOpts,
    my_nick: &str,
) -> Vec<VisualRow> {
    let width = opts.width.max(4);
    let pending = matches!(m.state, MessageState::Pending { .. });
    let is_own = !my_nick.is_empty() && nick_eq(&m.nick, my_nick);
    let highlighted = is_addressed_to(m, my_nick);
    let base = if pending { gray() } else { Style::default() };
    let msg_id = Some(message_key(m));
    let mut rows: Vec<VisualRow> = Vec::new();
    let push_rows = |rows: &mut Vec<VisualRow>, spans: Vec<Vec<RowSpan>>| {
        for spans in spans {
            rows.push(VisualRow { msg_id: msg_id.clone(), msg_index, highlighted, spans });
        }
    };

    // Cytat: jeden wiersz, ucięty z `…`.
    if let Some(reply) = &m.reply {
        let text = if reply.deleted {
            String::from("↩ [usunięta]")
        } else {
            let who = reply.nick.as_deref().map(strip_controls).unwrap_or_default();
            truncate_width(&format!("↩ {who}: {}", plain_text(&reply.text)), usize::from(width))
        };
        let spans = vec![RowSpan::Text { x: 0, text, style: gray() }];
        rows.push(VisualRow { msg_id: msg_id.clone(), msg_index, highlighted, spans });
    }

    // Nagłówek: czas, odznaki i nick (podkreślony dla aktualnego użytkownika), albo `›`.
    let mut wrap = Wrap::new(width);
    wrap.line_start = 0;
    wrap.x = 0;
    let time = m.time.with_timezone(&Local).format("%H:%M").to_string();
    wrap.put_word(&time, gray());
    wrap.put_space(base);
    if let Some(score) = m.score {
        let score_style = if score > 0 {
            Style::default().fg(Color::Rgb(255, 145, 45)).add_modifier(Modifier::BOLD)
        } else if score < 0 {
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
        } else {
            gray()
        };
        let label = if score > 0 { format!("+{score}") } else { score.to_string() };
        wrap.put_word(&label, score_style);
        wrap.put_space(base);
    }
    if continuation {
        let marker_style = if is_own { gray().add_modifier(Modifier::UNDERLINED) } else { gray() };
        wrap.put_word("›", marker_style);
        wrap.put_space(base);
    } else {
        for (text, style) in crate::ui::badges::badge_spans(&m.badges) {
            wrap.put_word(&text, style);
            wrap.put_space(base);
        }
        let mut nick_style = match m.color {
            Some(rgb) => {
                let (r, g, b) = ensure_nick_contrast(rgb);
                Style::default().fg(Color::Rgb(r, g, b)).add_modifier(Modifier::BOLD)
            }
            None => Style::default().add_modifier(Modifier::BOLD),
        };
        if is_own {
            nick_style = nick_style.add_modifier(Modifier::UNDERLINED);
        }
        let effective = if pending {
            if is_own { base.add_modifier(Modifier::UNDERLINED) } else { base }
        } else {
            nick_style
        };
        wrap.put_word(&format!("{}:", strip_controls(&m.nick)), effective);
        wrap.put_space(base);
    }
    wrap.line_start = INDENT;
    let mut pieces = message_pieces(m, msg_index, emotes, opts, base);
    if let MessageState::Failed = m.state {
        pieces.push(Piece::Space(base));
        pieces.push(Piece::Word(String::from("(nie wysłano)"), Style::default().fg(Color::Red)));
    }
    wrap.run(&pieces);
    push_rows(&mut rows, wrap.finish());

    // Załączniki i osadzenia: miniatura (≤ 6 wierszy) z kartą obok albo sama karta.
    // Element: (obrazek: adres, szerokość, wysokość) i linie karty.
    type Block = (Option<(String, u32, u32)>, Vec<(String, Style)>);
    let mut blocks: Vec<Block> = Vec::new();
    for a in &m.attachments {
        let hidden_spoiler = a.name.starts_with("SPOILER_") && !m.spoiler_revealed;
        match (&a.kind, &a.image) {
            (AttachmentKind::Image, Some(img)) if !hidden_spoiler => {
                blocks.push((Some((img.best_url().to_string(), img.width, img.height)), attachment_card(a)));
            }
            _ => {
                let label = if hidden_spoiler {
                    String::from("[spoiler]")
                } else {
                    format!("[{}] {} ({})", kind_label(&a.kind), strip_controls(&a.name), format_size(a.size))
                };
                blocks.push((None, vec![(label, gray())]));
            }
        }
    }
    for e in &m.embeds {
        let image = e.image.as_ref().map(|img| (img.best_url().to_string(), img.width, img.height));
        blocks.push((image, embed_card(e)));
    }
    for (image, card) in blocks {
        match image {
            Some((url, w, h)) if opts.images && host_allowed(&url) => {
                let (w, h) = if w > 0 && h > 0 { (w, h) } else { (320, 180) };
                let max_cols = ((u32::from(width) * 40) / 100).max(8) as u16;
                let (cols, rows_n) = thumb_cells(w, h, opts.font, MAX_THUMB_ROWS, max_cols);
                let card_x = INDENT + cols + 2;
                let card_w = width.saturating_sub(card_x) as usize;
                let key = format!("thumb:{url}");
                let mut block_rows: Vec<Vec<RowSpan>> = Vec::new();
                for i in 0..rows_n {
                    let mut spans = vec![RowSpan::Block {
                        x: INDENT,
                        key: key.clone(),
                        url: url.clone(),
                        cols,
                        rows: rows_n,
                        row_in_block: i,
                    }];
                    if card_w >= 8 && let Some((text, style)) = card.get(usize::from(i)) {
                        spans.push(RowSpan::Text {
                            x: card_x,
                            text: truncate_width(text, card_w),
                            style: *style,
                        });
                    }
                    block_rows.push(spans);
                }
                push_rows(&mut rows, block_rows);
            }
            _ => {
                // Sama karta (bez miniatury): każda linia osobno, z wcięciem.
                let mut card_rows: Vec<Vec<RowSpan>> = Vec::new();
                for (text, style) in &card {
                    let mut wrap = Wrap::new(width);
                    wrap.x = INDENT;
                    wrap.line_start = INDENT;
                    wrap.put_word(text, *style);
                    card_rows.extend(wrap.finish());
                }
                push_rows(&mut rows, card_rows);
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{Badges, Message, ReplyRef},
        poorchat::tags::{EmoteDef, ImageRef},
    };
    use chrono::{TimeZone, Utc};

    fn opts(width: u16) -> LayoutOpts {
        LayoutOpts { width, font: (10, 20), images: true, emotes_as_images: true }
    }

    fn base_msg(text: &str) -> Message {
        Message {
            id: Some("m1".into()),
            label: None,
            time: Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
            nick: "nick1".into(),
            color: Some((255, 0, 0)),
            badges: Badges::default(),
            text: text.into(),
            reply: None,
            attachments: vec![],
            embeds: vec![],
            state: MessageState::Confirmed,
            is_notice: false,
            spoiler_revealed: false,
            score: None,
            rev: 0,
        }
    }

    fn set_with(names: &[&str]) -> EmoteSet {
        let mut set = EmoteSet::new();
        set.set_global(
            names
                .iter()
                .map(|n| EmoteDef { name: (*n).into(), file: format!("{n}.png"), subscribers_only: false })
                .collect(),
        );
        set
    }

    fn text_of(rows: &[VisualRow]) -> Vec<String> {
        rows.iter()
            .map(|r| {
                r.spans
                    .iter()
                    .map(|s| match s {
                        RowSpan::Text { text, .. } | RowSpan::Link { text, .. } => text.clone(),
                        RowSpan::Emote { name, .. } => format!("<{name}>"),
                        RowSpan::Block { .. } => "[blok]".into(),
                    })
                    .collect::<String>()
            })
            .collect()
    }

    fn width_ok(rows: &[VisualRow], width: u16) -> bool {
        rows.iter().all(|r| {
            r.spans.iter().all(|s| match s {
                RowSpan::Text { x, text, .. } | RowSpan::Link { x, text, .. } => {
                    x + UnicodeWidthStr::width(text.as_str()) as u16 <= width
                }
                RowSpan::Emote { x, .. } => x + 2 <= width,
                RowSpan::Block { x, cols, .. } => x + cols <= width,
            })
        })
    }

    #[test]
    fn simple_message_row() {
        let rows = layout_message(&base_msg("hej"), 0, false, &EmoteSet::new(), &opts(60), "");
        assert_eq!(rows.len(), 1);
        let text = text_of(&rows).remove(0);
        assert!(text.contains("nick1:"), "{text}");
        assert!(text.ends_with("hej"), "{text}");
    }

    #[test]
    fn continuation_uses_marker() {
        let rows = layout_message(&base_msg("dalej"), 0, true, &EmoteSet::new(), &opts(60), "");
        let text = text_of(&rows).remove(0);
        assert!(text.contains('›'));
        assert!(!text.contains("nick1"));
    }

    #[test]
    fn reply_quote_row_truncated() {
        let mut m = base_msg("odp");
        m.reply = Some(ReplyRef {
            id: "x".into(),
            nick: Some("nick2".into()),
            text: "bardzo długi cytat, który na pewno się nie zmieści w jednym wierszu".into(),
            deleted: false,
        });
        let rows = layout_message(&m, 0, false, &EmoteSet::new(), &opts(30), "");
        let quote = text_of(&rows).remove(0);
        assert!(quote.starts_with("↩ nick2:"));
        assert!(quote.ends_with('…'));
        assert!(UnicodeWidthStr::width(quote.as_str()) <= 30);
    }

    #[test]
    fn emote_is_two_columns() {
        let set = set_with(&["Kappa"]);
        let rows = layout_message(&base_msg("a Kappa b"), 0, false, &set, &opts(60), "");
        let has_emote = rows.iter().flat_map(|r| &r.spans).any(|s| matches!(s, RowSpan::Emote { file, .. } if file == "Kappa.png"));
        assert!(has_emote);
    }

    #[test]
    fn wraps_with_indent() {
        let text = "słowo ".repeat(20);
        let rows = layout_message(&base_msg(text.trim()), 0, false, &EmoteSet::new(), &opts(30), "");
        assert!(rows.len() > 2);
        for r in &rows[1..] {
            if let Some(RowSpan::Text { x, .. }) = r.spans.first() {
                assert!(*x >= INDENT);
            }
        }
    }

    #[test]
    fn layout_never_exceeds_width() {
        let long_word = "x".repeat(300);
        let names: Vec<String> = (0..100).map(|i| format!("E{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let set = set_with(&refs);
        let spam: String = names.iter().map(|n| format!("{n} ")).collect::<String>() + &long_word + " żółw 😀😀 漢字漢字";
        for width in [20u16, 37, 80] {
            let rows = layout_message(&base_msg(&spam), 0, false, &set, &opts(width), "");
            assert!(width_ok(&rows, width), "szerokość {width}");
        }
    }

    #[test]
    fn thumbnail_block_and_card() {
        let mut m = base_msg("");
        m.embeds = vec![Embed {
            kind: "link".into(),
            url: "https://youtu.be/x".into(),
            title: Some("Tytuł filmu".into()),
            description: None,
            provider: Some("YouTube".into()),
            color: None,
            image: Some(ImageRef {
                url: "https://i.ytimg.com/x.jpg".into(),
                signed_url: Some("https://external-1.poorchat.net/x.jpg".into()),
                width: 704,
                height: 332,
            }),
            player_url: None,
            video_url: None,
            audio_url: None,
            quoted: None,
        }];
        let rows = layout_message(&m, 0, false, &EmoteSet::new(), &opts(80), "");
        let blocks: Vec<&RowSpan> = rows.iter().flat_map(|r| &r.spans).filter(|s| matches!(s, RowSpan::Block { .. })).collect();
        assert!(!blocks.is_empty());
        assert!(blocks.len() <= usize::from(MAX_THUMB_ROWS));
        assert!(text_of(&rows).iter().any(|t| t.contains("YouTube")));
        assert!(text_of(&rows).iter().any(|t| t.contains("Tytuł filmu")));
    }

    #[test]
    fn file_attachment_line() {
        let mut m = base_msg("");
        m.attachments = vec![Attachment {
            id: "a".into(),
            kind: AttachmentKind::File,
            name: "utwor.mid".into(),
            size: 1200,
            url: "https://cdn.poorchat.net/u".into(),
            image: None,
        }];
        let rows = layout_message(&m, 0, false, &EmoteSet::new(), &opts(80), "");
        assert!(text_of(&rows).iter().any(|t| t.contains("[plik] utwor.mid (1,2 kB)")));
    }

    #[test]
    fn pending_is_grey_failed_marked() {
        let mut m = base_msg("test");
        m.state = MessageState::Failed;
        let rows = layout_message(&m, 0, false, &EmoteSet::new(), &opts(80), "");
        assert!(text_of(&rows).iter().any(|t| t.contains("(nie wysłano)")));
        m.state = MessageState::Pending { sent: std::time::Instant::now() };
        let rows = layout_message(&m, 0, false, &EmoteSet::new(), &opts(80), "");
        let grey = rows
            .iter()
            .flat_map(|r| &r.spans)
            .any(|s| matches!(s, RowSpan::Text { style, text, .. } if text.contains("test") && style.fg == Some(Color::DarkGray)));
        assert!(grey);
    }

    #[test]
    fn spoiler_hidden_and_revealed() {
        let mut m = base_msg("\x0314,14tajna\x03");
        let rows = layout_message(&m, 0, false, &EmoteSet::new(), &opts(80), "");
        let text = text_of(&rows).remove(0);
        assert!(text.contains("█████"), "{text}");
        assert!(!text.contains("tajna"));
        m.spoiler_revealed = true;
        let rows = layout_message(&m, 0, false, &EmoteSet::new(), &opts(80), "");
        let text = text_of(&rows).remove(0);
        assert!(text.contains("tajna"), "{text}");
    }

    #[test]
    fn embed_quoted_message_renders_in_card() {
        let mut m = base_msg("");
        m.embeds = vec![Embed {
            kind: "message".into(),
            url: "https://poorchat.net/m/1".into(),
            title: None,
            description: None,
            provider: None,
            color: None,
            image: None,
            player_url: None,
            video_url: None,
            audio_url: None,
            quoted: Some(crate::poorchat::tags::QuotedMessage {
                user_name: Some("nick9".into()),
                text: "stara treść".into(),
            }),
        }];
        let rows = layout_message(&m, 0, false, &EmoteSet::new(), &opts(80), "");
        assert!(text_of(&rows).iter().any(|t| t.contains("↩ nick9: stara treść")));
    }

    #[test]
    fn own_message_underlines_nick_and_is_not_mention_highlighted() {
        let mut m = base_msg("hej Wotan91");
        m.nick = "Wotan91".into();
        let rows = layout_message(&m, 0, false, &EmoteSet::new(), &opts(80), "wotan91");
        assert!(!rows[0].highlighted);
        let underlined = rows[0].spans.iter().any(|s| {
            matches!(s, RowSpan::Text { text, style, .. }
                if text == "Wotan91:" && style.add_modifier.contains(Modifier::UNDERLINED))
        });
        assert!(underlined, "własny nick powinien być podkreślony");
    }

    #[test]
    fn mention_and_reply_to_me_are_highlighted() {
        let m_mention = base_msg("hej @wotan91, patrz!");
        assert!(is_addressed_to(&m_mention, "Wotan91"));
        let rows = layout_message(&m_mention, 0, false, &EmoteSet::new(), &opts(80), "Wotan91");
        assert!(rows.iter().all(|r| r.highlighted));

        let m_color = base_msg("\x0304Wotan91\x0f: halo");
        assert!(is_addressed_to(&m_color, "Wotan91"));

        let m_partial = base_msg("hej SuperWotan91 i Wotan91_bot oraz Wotan912");
        assert!(!is_addressed_to(&m_partial, "Wotan91"));

        let mut m_reply = base_msg("zgadzam się");
        m_reply.reply = Some(ReplyRef {
            id: "r1".into(),
            nick: Some("Wotan91".into()),
            text: "moja wiadomość".into(),
            deleted: false,
        });
        let rows = layout_message(&m_reply, 0, false, &EmoteSet::new(), &opts(80), "Wotan91");
        assert!(rows.len() == 2 && rows.iter().all(|r| r.highlighted));
    }

    #[test]
    fn cache_reuses_until_rev_or_nick_changes() {
        let mut tl = Timeline::new();
        tl.push(base_msg("a"));
        let set = EmoteSet::new();
        let mut cache = LayoutCache::new();
        cache.rows(&tl, &set, &opts(40), "");
        cache.rows(&tl, &set, &opts(40), "");
        assert_eq!(cache.rebuilds(), 1);
        tl.get_mut("m1").unwrap().touch();
        cache.rows(&tl, &set, &opts(40), "");
        assert_eq!(cache.rebuilds(), 2);
        cache.rows(&tl, &set, &opts(41), "");
        assert_eq!(cache.rebuilds(), 3);
        cache.rows(&tl, &set, &opts(41), "Wotan91");
        assert_eq!(cache.rebuilds(), 4);
    }

    #[test]
    fn dark_nick_colors_are_brightened_for_contrast() {
        for dark in [(0, 0, 0), (80, 0, 0), (0, 0, 255), (20, 20, 20), (60, 10, 80)] {
            let fixed = ensure_nick_contrast(dark);
            assert!(
                perceived_luma(fixed) >= MIN_NICK_LUMA - 1.0,
                "{dark:?} -> {fixed:?} (luma={})",
                perceived_luma(fixed)
            );
        }
        // Ciemna czerwień zachowuje czerwony odcień (R > G, B).
        let red = ensure_nick_contrast((90, 0, 0));
        assert!(red.0 > red.1 && red.0 > red.2, "{red:?}");
        // Już jasne kolory pozostają bez zmian.
        assert_eq!(ensure_nick_contrast((0, 255, 0)), (0, 255, 0));
        assert_eq!(ensure_nick_contrast((255, 220, 80)), (255, 220, 80));
    }


    fn text_spans(rows: &[VisualRow]) -> Vec<(String, Style)> {
        rows.iter()
            .flat_map(|r| &r.spans)
            .filter_map(|s| match s {
                RowSpan::Text { text, style, .. } => Some((text.clone(), *style)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn revealed_spoiler_is_not_grey_on_grey() {
        let mut m = base_msg("\x0314,14tajna\x03");
        let hidden = text_spans(&layout_message(&m, 0, false, &EmoteSet::new(), &opts(80), ""));
        let (_, s) = hidden.iter().find(|(t, _)| t.contains('█')).unwrap();
        assert_eq!(s.fg, s.bg, "ukryty spoiler: blok w kolorze tła");
        m.spoiler_revealed = true;
        let shown = text_spans(&layout_message(&m, 0, false, &EmoteSet::new(), &opts(80), ""));
        let (_, s) = shown.iter().find(|(t, _)| t.contains("tajna")).unwrap();
        assert!(s.fg.is_none() && s.bg.is_none(), "odsłonięty spoiler wraca do kolorów bazowych: {s:?}");
        assert!(s.add_modifier.contains(Modifier::ITALIC));
        assert_ne!(s.fg, Some(Color::Rgb(0x7F, 0x7F, 0x7F)));
        assert_ne!(s.bg, Some(Color::Rgb(0x7F, 0x7F, 0x7F)));
    }

    #[test]
    fn spoiler_masks_urls_and_emotes() {
        let set = set_with(&["Kappa"]);
        let mut m = base_msg("\x0314,14https://x.pl/sekret Kappa\x03");
        let rows = layout_message(&m, 0, false, &set, &opts(80), "");
        let joined = text_of(&rows).join(" ");
        assert!(!joined.contains("sekret") && !joined.contains("Kappa"), "{joined}");
        assert!(!rows.iter().flat_map(|r| &r.spans).any(|s| matches!(s, RowSpan::Emote { .. })));
        assert!(!rows.iter().flat_map(|r| &r.spans).any(|s| matches!(s, RowSpan::Link { .. })));
        // Zamaskowany adres nie jest podkreślonym linkiem.
        let spans = text_spans(&rows);
        assert!(spans.iter().all(|(_, s)| !s.add_modifier.contains(Modifier::UNDERLINED)));
        m.spoiler_revealed = true;
        let rows = layout_message(&m, 0, false, &set, &opts(80), "");
        assert!(text_of(&rows).join(" ").contains("https://x.pl/sekret"));
        assert!(rows.iter().flat_map(|r| &r.spans).any(|s| matches!(s, RowSpan::Emote { .. })));
        assert!(
            rows.iter()
                .flat_map(|r| &r.spans)
                .any(|s| matches!(s, RowSpan::Link { url, .. } if url == "https://x.pl/sekret"))
        );
    }

    #[test]
    fn spoiler_mask_keeps_display_width() {
        let m = base_msg("\x0314,14漢字 żółw 👍\x03");
        let rows = layout_message(&m, 0, false, &EmoteSet::new(), &opts(80), "");
        let masked: String = text_spans(&rows)
            .into_iter()
            .filter(|(t, _)| t.contains('█'))
            .map(|(t, _)| t)
            .collect();
        let original = "漢字 żółw 👍";
        assert_eq!(UnicodeWidthStr::width(masked.as_str()), UnicodeWidthStr::width(original));
        assert!(width_ok(&rows, 80));
    }

    #[test]
    fn cache_updates_after_timeline_cap() {
        let mut tl = Timeline::new();
        for i in 0..crate::model::timeline::TIMELINE_CAP {
            let mut m = base_msg(&format!("t{i}"));
            m.id = Some(format!("m{i}"));
            tl.push(m);
        }
        let set = EmoteSet::new();
        let mut cache = LayoutCache::new();
        cache.rows(&tl, &set, &opts(40), "");
        let mut last = base_msg("NOWA-OSTATNIA");
        last.id = Some("m-last".into());
        tl.push(last);
        assert_eq!(tl.len(), crate::model::timeline::TIMELINE_CAP);
        let rows = cache.rows(&tl, &set, &opts(40), "");
        assert!(text_of(rows).last().unwrap().contains("NOWA-OSTATNIA"));
        assert_eq!(cache.rebuilds(), 2);
    }

    #[test]
    fn mentions_ignore_urls_and_partial_words() {
        assert!(!mentions_nick("zobacz https://x.pl/Wotan91/profil", "Wotan91"));
        assert!(mentions_nick("zobacz https://x.pl/a i Wotan91!", "Wotan91"));
        assert!(!mentions_nick("superWotan91", "Wotan91"));
        // Wielkość liter nie ma znaczenia także dla polskich liter.
        assert!(mentions_nick("hej żółw", "Żółw"));
        let mut m = base_msg("hej");
        m.nick = "żółw".into();
        assert!(!is_addressed_to(&m, "Żółw"), "własna wiadomość mimo różnicy wielkości Ż/ż");
        let rows = layout_message(&m, 0, false, &EmoteSet::new(), &opts(80), "Żółw");
        assert!(rows[0].spans.iter().any(|s| matches!(s, RowSpan::Text { style, text, .. }
            if text == "żółw:" && style.add_modifier.contains(Modifier::UNDERLINED))));
    }

    #[test]
    fn reply_quote_has_no_color_digits() {
        let mut m = base_msg("odp");
        m.reply = Some(ReplyRef {
            id: "x".into(),
            nick: Some("nick2".into()),
            text: "\x0304czerwony\x0f tekst".into(),
            deleted: false,
        });
        let rows = layout_message(&m, 0, false, &EmoteSet::new(), &opts(60), "");
        assert_eq!(text_of(&rows).remove(0), "↩ nick2: czerwony tekst");
    }

    #[test]
    fn keyless_message_gets_stable_synthetic_key() {
        let mut m = base_msg("lokalna");
        m.id = None;
        let a = layout_message(&m, 0, false, &EmoteSet::new(), &opts(60), "");
        let b = layout_message(&m, 7, false, &EmoteSet::new(), &opts(60), "");
        let key = a[0].msg_id.clone().unwrap();
        assert!(key.starts_with(SYNTHETIC_KEY_PREFIX));
        assert_eq!(b[0].msg_id.as_deref(), Some(key.as_str()), "klucz nie zależy od indeksu");
    }

    #[test]
    fn keyless_messages_get_distinct_keys_that_survive_trim() {
        use crate::model::timeline::TIMELINE_CAP;
        let keyless = |i: usize| {
            let mut m = base_msg(&format!("lokalna {i}"));
            m.id = None;
            m.time = Utc.timestamp_opt(1_700_000_000 + i as i64, 0).unwrap();
            m
        };
        // Różne wiadomości (czas, treść, nick, notice) dostają różne klucze.
        let mut keys = std::collections::HashSet::new();
        for i in 0..50 {
            assert!(keys.insert(message_key(&keyless(i))), "kolizja klucza dla {i}");
        }
        let mut other_nick = keyless(0);
        other_nick.nick = "inny".into();
        let mut notice = keyless(0);
        notice.is_notice = true;
        assert_ne!(message_key(&other_nick), message_key(&keyless(0)));
        assert_ne!(message_key(&notice), message_key(&keyless(0)));

        // Klucz wiersza ostatniej wiadomości przetrwa przycięcie osi czasu (zmienia się indeks, nie klucz).
        let mut tl = Timeline::new();
        for i in 0..TIMELINE_CAP {
            tl.push(keyless(i));
        }
        let set = EmoteSet::new();
        let mut cache = LayoutCache::new();
        let key_of = |rows: &[VisualRow], text: &str| {
            rows.iter()
                .find(|r| r.spans.iter().any(|s| matches!(s, RowSpan::Text { text: t, .. } if t.contains(text))))
                .and_then(|r| r.msg_id.clone())
        };
        let before = key_of(cache.rows(&tl, &set, &opts(60), ""), &format!("lokalna {}", TIMELINE_CAP - 1)).unwrap();
        assert!(before.starts_with(SYNTHETIC_KEY_PREFIX));
        tl.push(keyless(TIMELINE_CAP));
        assert_eq!(tl.len(), TIMELINE_CAP, "najstarsza wiadomość została przycięta");
        let after = key_of(cache.rows(&tl, &set, &opts(60), ""), &format!("lokalna {}", TIMELINE_CAP - 1)).unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn format_size_polish() {
        assert_eq!(format_size(12), "12 B");
        assert_eq!(format_size(1200), "1,2 kB");
        assert_eq!(format_size(2_500_000), "2,5 MB");
    }

    #[test]
    fn hot_score_renders_and_disables_continuation() {
        let mut m1 = base_msg("pierwsza");
        m1.id = Some("h1".into());
        m1.score = Some(22);
        let mut m2 = base_msg("druga");
        m2.id = Some("h2".into());
        m2.score = Some(-3);
        let mut m3 = base_msg("trzecia");
        m3.id = Some("h3".into());
        m3.score = Some(0);
        let mut tl = Timeline::new();
        tl.push(m1);
        tl.push(m2);
        tl.push(m3);
        let rows = build_rows(&tl, &EmoteSet::new(), &opts(80), "");
        let texts = text_of(&rows);
        assert_eq!(texts.len(), 3);
        assert!(texts[0].contains("+22") && texts[0].contains("nick1:"), "{}", texts[0]);
        assert!(texts[1].contains("-3") && texts[1].contains("nick1:"), "{}", texts[1]);
        assert!(!texts[1].contains('›'), "parzące wiadomości nie zlewają się w kontynuację: {}", texts[1]);
        assert!(texts[2].contains(" 0 nick1:") && !texts[2].contains("+0"), "{}", texts[2]);
    }

    #[test]
    fn wrapped_url_keeps_single_id_and_full_url() {
        let long_url = "https://botland.com.pl/moduly-i-tagi-rfid/6765-modul-rfid-mf-rc522-1356mhz-spi-karta-i-brelok-5904422335014.html";
        let m = base_msg(&format!("sprawdź {long_url} oraz https://example.org"));
        let rows = layout_message(&m, 7, false, &EmoteSet::new(), &opts(50), "");
        assert!(width_ok(&rows, 50));
        let links: Vec<(&str, &str, &str)> = rows
            .iter()
            .flat_map(|r| &r.spans)
            .filter_map(|s| match s {
                RowSpan::Link { text, url, id, .. } => Some((text.as_str(), url.as_str(), id.as_str())),
                _ => None,
            })
            .collect();
        let first_id = "pt-7-0";
        let second_id = "pt-7-1";
        let first_chunks: Vec<_> = links.iter().filter(|(_, _, id)| *id == first_id).collect();
        assert!(first_chunks.len() >= 2, "długi URL powinien zawinąć się na >= 2 wiersze: {first_chunks:?}");
        let joined: String = first_chunks.iter().map(|(t, _, _)| *t).collect();
        assert_eq!(joined, long_url);
        assert!(first_chunks.iter().all(|(_, u, _)| *u == long_url));
        assert!(links.iter().any(|(t, u, id)| *id == second_id && *u == "https://example.org" && *t == "https://example.org"));
    }
}
