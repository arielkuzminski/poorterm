//! Układ wiadomości w wiersze ekranu.
//!
//! Wiersz: `HH:MM ` (szary) + odznaki + nick (pogrubiony, w swoim kolorze) + `: ` + treść.
//! Kolejna wiadomość tego samego autora w ciągu 5 minut zamiast odznak i nicka ma znak `›`.
//! Zawinięte wiersze i dodatki (pliki, miniatury, karty) mają wcięcie 6 kolumn.
//! Szerokość liczona po grafemach tak jak w ratatui (`unicode-width`); U+FE0F jest usuwany,
//! bo Windows Terminal rysuje znak z nim na 2 kolumny (research 08, „Spike v1”).
use std::collections::HashMap;

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use unicode_width::UnicodeWidthStr;

use crate::emotes::EmoteSet;
use crate::media::{FontSize, thumb_cells};
use crate::model::message::{Message, MessageState, ReplyRef};
use crate::model::timeline::Timeline;
use crate::poorchat::tags::{Attachment, AttachmentKind, Embed, ImageRef, QuotedMessage, Rgb};
use crate::text::{Inline, TextStyle, irc_color_rgb, parse_irc_formatting, tokenize};
use crate::ui::badges::badge_spans;

/// Fragment wiersza ekranu; `x` to kolumna od lewej krawędzi listy wiadomości.
#[derive(Clone, Debug, PartialEq)]
pub enum RowSpan {
    Text {
        x: u16,
        text: String,
        style: Style,
    },
    /// Emotka: prostokąt 2 kolumny × 1 wiersz.
    Emote {
        x: u16,
        file: String,
        name: String,
    },
    /// Wiersz `row_in_block` miniatury `cols`×`rows`; `key` = `best_url` obrazka.
    Block {
        x: u16,
        key: String,
        url: String,
        cols: u16,
        rows: u16,
        row_in_block: u16,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct VisualRow {
    pub msg_id: Option<String>,
    pub msg_index: usize,
    pub spans: Vec<RowSpan>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutOpts {
    pub width: u16,
    pub font: FontSize,
    /// Miniatury jako bloki obrazków (bez — tylko opis tekstem).
    pub images: bool,
    /// Emotki jako obrazki 2×1 (bez — nazwa tekstem, fallback półblokami).
    pub emotes_as_images: bool,
}

/// Wcięcie zawiniętych wierszy i dodatków (szerokość `HH:MM `).
pub const INDENT: u16 = 6;
/// Kolejna wiadomość tego samego autora najwyżej tyle sekund później dostaje znacznik `›`.
pub const CONTINUATION_SECS: i64 = 300;
/// Miniatura: najwyżej 6 wierszy i 40% szerokości listy.
const THUMB_MAX_ROWS: u16 = 6;
const THUMB_MAX_WIDTH_PERCENT: u32 = 40;
/// Węższa miniatura nie ma sensu — wtedy opis tekstem.
const MIN_BLOCK_COLS: u16 = 4;
/// Węższej karty obok miniatury nie rysujemy.
const MIN_CARD_COLS: u16 = 4;
/// Wymiary 0 oznaczają „nieznane” — przyjmujemy 16:9.
const UNKNOWN_IMAGE_SIZE: (u32, u32) = (1280, 720);
const TITLE_MAX_LINES: usize = 2;
/// Najniższa jasność nicka (0–255) czytelna na ciemnym tle.
const MIN_NICK_BRIGHTNESS: f64 = 100.0;
const GREY: Color = Color::DarkGray;
const VS16: char = '\u{FE0F}';
/// Znaki, które Windows Terminal rysuje jako kolorowe emoji na 2 komórki, choć `unicode-width`
/// liczy im 1 (research 08). Dostają spację, żeby następny znak nie wszedł pod emoji.
const WIDE_IN_WT: [&str; 1] = ["⚔"];

fn grey() -> Style {
    Style::default().fg(GREY)
}

fn red() -> Style {
    Style::default().fg(Color::Red)
}

fn emote_text_style() -> Style {
    Style::default().fg(Color::Yellow)
}

fn url_style() -> Style {
    Style::default()
        .fg(Color::LightBlue)
        .add_modifier(Modifier::UNDERLINED)
}

/// Usuwa U+FE0F i znaki sterujące (poza `\n`); tabulator zamienia na spację.
fn clean(s: &str) -> String {
    s.chars()
        .filter_map(|c| match c {
            VS16 => None,
            '\t' => Some(' '),
            '\n' => Some('\n'),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// Jak `clean`, ale w jednej linii.
fn one_line(s: &str) -> String {
    clean(s).replace('\n', " ")
}

/// Wywołuje `f` dla każdego grafemu z jego szerokością w komórkach, jak dzieli tekst ratatui.
/// Grafemy zerowej szerokości są pomijane, znaki z `WIDE_IN_WT` dostają dopełnienie.
fn for_each_cell(s: &str, mut f: impl FnMut(&str, u16)) {
    let span = Span::raw(s);
    for g in span.styled_graphemes(Style::default()) {
        let symbol = g.symbol;
        let w = symbol.width();
        if w == 0 {
            continue;
        }
        if w == 1 && WIDE_IN_WT.contains(&symbol) {
            f(symbol, 1);
            f(" ", 1);
        } else {
            f(symbol, w.min(u16::MAX as usize) as u16);
        }
    }
}

fn text_width(s: &str) -> usize {
    let mut w = 0usize;
    for_each_cell(s, |_, cw| w += cw as usize);
    w
}

/// Tekst z dopełnieniem jak w `for_each_cell`, najwyżej `max` kolumn; `true`, gdy ucięty.
fn pad_limited(s: &str, max: usize) -> (String, bool) {
    let mut out = String::new();
    let mut w = 0usize;
    let mut cut = false;
    for_each_cell(s, |g, cw| {
        if cut || w + cw as usize > max {
            cut = true;
            return;
        }
        out.push_str(g);
        w += cw as usize;
    });
    (out, cut)
}

/// Skraca tekst tak, by z `…` na końcu miał najwyżej `max` kolumn.
fn add_ellipsis(s: &mut String, max: usize) {
    if max == 0 {
        s.clear();
        return;
    }
    s.truncate(s.trim_end().len());
    while s.width() > max - 1 {
        s.pop();
    }
    s.push('…');
}

/// Jedna linia przycięta do `max` kolumn, ucięta kończy się `…`.
fn fit_line(s: &str, max: usize) -> String {
    let (mut out, cut) = pad_limited(s, max);
    if cut {
        add_ellipsis(&mut out, max);
    }
    out
}

/// Zakrywa spoiler: każda niebiała komórka to `█`, odstępy i podziały wierszy zostają.
fn mask(s: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    let flush = |out: &mut String, word: &mut String| {
        out.push_str(&"█".repeat(text_width(word)));
        word.clear();
    };
    for c in s.chars() {
        if c.is_whitespace() {
            flush(&mut out, &mut word);
            out.push(c);
        } else {
            word.push(c);
        }
    }
    flush(&mut out, &mut word);
    out
}

/// Tekst bez kodów IRC, w jednej linii, ze spoilerami zakrytymi.
fn plain(s: &str) -> String {
    parse_irc_formatting(s)
        .into_iter()
        .map(|(t, st)| {
            let t = one_line(&t);
            if st.spoiler { mask(&t) } else { t }
        })
        .collect()
}

fn irc_style(t: TextStyle) -> Style {
    let rgb = |code: u8| {
        let (r, g, b) = irc_color_rgb(code);
        Color::Rgb(r, g, b)
    };
    let mut s = Style::default();
    // 99 to w mIRC „kolor domyślny”
    if let Some(fg) = t.fg.filter(|c| *c < 99) {
        s = s.fg(rgb(fg));
    }
    if let Some(bg) = t.bg.filter(|c| *c < 99) {
        s = s.bg(rgb(bg));
    }
    if t.bold {
        s = s.add_modifier(Modifier::BOLD);
    }
    if t.italic {
        s = s.add_modifier(Modifier::ITALIC);
    }
    if t.underline {
        s = s.add_modifier(Modifier::UNDERLINED);
    }
    s
}

/// Rozjaśnia zbyt ciemny kolor nicka (ciemne tło), zachowując odcień — jak klient WWW.
fn readable_color((r, g, b): Rgb) -> Color {
    let (rf, gf, bf) = (f64::from(r), f64::from(g), f64::from(b));
    let brightness = 0.299 * rf + 0.587 * gf + 0.114 * bf;
    if brightness >= MIN_NICK_BRIGHTNESS {
        return Color::Rgb(r, g, b);
    }
    let k = (MIN_NICK_BRIGHTNESS - brightness) / (255.0 - brightness);
    let lift = |c: f64| (c + (255.0 - c) * k).round().clamp(0.0, 255.0) as u8;
    Color::Rgb(lift(rf), lift(gf), lift(bf))
}

fn nick_style(color: Option<Rgb>) -> Style {
    let s = Style::default().add_modifier(Modifier::BOLD);
    match color {
        Some(rgb) => s.fg(readable_color(rgb)),
        None => s,
    }
}

/// Rozmiar pliku w jednostkach dziesiętnych z przecinkiem: `512 B`, `1,2 kB`, `2,5 MB`.
fn format_size(n: u64) -> String {
    const UNITS: [&str; 4] = ["kB", "MB", "GB", "TB"];
    if n < 1000 {
        return format!("{n} B");
    }
    let mut v = n as f64 / 1000.0;
    let mut unit = 0;
    while v >= 999.95 && unit < UNITS.len() - 1 {
        v /= 1000.0;
        unit += 1;
    }
    format!("{v:.1} {}", UNITS[unit]).replace('.', ",")
}

/// Wspólne dane wierszy jednej wiadomości.
struct Ctx<'a> {
    width: u16,
    indent: u16,
    /// `Pending` — cała wiadomość szara.
    pending: bool,
    msg_id: &'a Option<String>,
    msg_index: usize,
}

impl Ctx<'_> {
    fn style(&self, s: Style) -> Style {
        if self.pending { s.fg(GREY) } else { s }
    }

    fn row(&self, spans: Vec<RowSpan>) -> VisualRow {
        VisualRow {
            msg_id: self.msg_id.clone(),
            msg_index: self.msg_index,
            spans,
        }
    }
}

/// Układanie tekstu i emotek z zawijaniem słów. Słowo dłuższe niż wiersz jest łamane po
/// grafemach; odstępy na początku wiersza są pomijane. Żaden fragment nie wychodzi poza szerokość.
struct Flow<'a> {
    ctx: &'a Ctx<'a>,
    rows: Vec<VisualRow>,
    spans: Vec<RowSpan>,
    x: u16,
    row_start: u16,
}

impl<'a> Flow<'a> {
    fn new(ctx: &'a Ctx<'a>, start_x: u16) -> Self {
        let start_x = start_x.min(ctx.width);
        Self {
            ctx,
            rows: Vec::new(),
            spans: Vec::new(),
            x: start_x,
            row_start: start_x,
        }
    }

    fn fresh(&self) -> bool {
        self.x == self.row_start
    }

    fn break_line(&mut self) {
        let spans = std::mem::take(&mut self.spans);
        self.rows.push(self.ctx.row(spans));
        self.x = self.ctx.indent;
        self.row_start = self.ctx.indent;
    }

    /// Dopisuje tekst w bieżącej kolumnie (wywołujący sprawdził, że się mieści).
    fn put(&mut self, text: &str, w: u16, style: Style) {
        let style = self.ctx.style(style);
        // fragmenty stykają się zawsze z końcem ostatniego, więc wystarczy zgodny styl
        match self.spans.last_mut() {
            Some(RowSpan::Text {
                text: t, style: s, ..
            }) if *s == style => t.push_str(text),
            _ => self.spans.push(RowSpan::Text {
                x: self.x,
                text: text.to_string(),
                style,
            }),
        }
        self.x += w;
    }

    fn put_cells(&mut self, s: &str, style: Style) {
        for_each_cell(s, |g, w| self.put(g, w, style));
    }

    /// Jeden grafem przy łamaniu słowa; za szeroki na cały wiersz jest pomijany.
    fn cell(&mut self, g: &str, w: u16, style: Style) {
        if u32::from(self.x) + u32::from(w) > u32::from(self.ctx.width) {
            if self.fresh() {
                return;
            }
            self.break_line();
            if u32::from(self.x) + u32::from(w) > u32::from(self.ctx.width) {
                return;
            }
        }
        self.put(g, w, style);
    }

    fn word(&mut self, s: &str, style: Style) {
        let w = text_width(s);
        if w == 0 {
            return;
        }
        let width = usize::from(self.ctx.width);
        if usize::from(self.x) + w <= width {
            self.put_cells(s, style);
            return;
        }
        let full = width - usize::from(self.ctx.indent);
        if w <= full && !self.fresh() {
            self.break_line();
            self.put_cells(s, style);
            return;
        }
        for_each_cell(s, |g, cw| self.cell(g, cw, style));
    }

    fn space(&mut self, s: &str, style: Style) {
        if self.fresh() {
            return;
        }
        let w = text_width(s);
        if usize::from(self.x) + w <= usize::from(self.ctx.width) {
            self.put_cells(s, style);
        } else {
            self.break_line();
        }
    }

    /// Tekst ze spacjami i podziałami wierszy (`\n`).
    fn text(&mut self, s: &str, style: Style) {
        for (i, line) in s.split('\n').enumerate() {
            if i > 0 {
                self.break_line();
            }
            let mut rest = line;
            while let Some(first) = rest.chars().next() {
                let ws = first.is_whitespace();
                let end = rest
                    .find(|c: char| c.is_whitespace() != ws)
                    .unwrap_or(rest.len());
                let (run, tail) = rest.split_at(end);
                if ws {
                    self.space(run, style);
                } else {
                    self.word(run, style);
                }
                rest = tail;
            }
        }
    }

    fn emote(&mut self, name: &str, file: &str, as_image: bool) {
        let full = self.ctx.width - self.ctx.indent;
        if !as_image || full < 2 {
            self.word(name, emote_text_style());
            return;
        }
        if self.x + 2 > self.ctx.width {
            self.break_line();
        }
        self.spans.push(RowSpan::Emote {
            x: self.x,
            file: file.to_string(),
            name: name.to_string(),
        });
        self.x += 2;
    }

    fn finish(mut self) -> Vec<VisualRow> {
        let spans = std::mem::take(&mut self.spans);
        self.rows.push(self.ctx.row(spans));
        self.rows
    }
}

/// Co zakrył spoiler w treści.
#[derive(Default)]
struct Spoilers {
    any: bool,
    urls: Vec<String>,
}

fn push_content(
    flow: &mut Flow<'_>,
    text: &str,
    emotes: &EmoteSet,
    as_image: bool,
    base: Style,
) -> Spoilers {
    let mut spoilers = Spoilers::default();
    for (seg, ts) in parse_irc_formatting(text) {
        let seg = clean(&seg);
        if ts.spoiler {
            // bez tokenizacji: emotki i adresy w spoilerze też są zakryte
            spoilers.any = true;
            spoilers.urls.extend(
                seg.split_whitespace()
                    .filter(|w| w.starts_with("http://") || w.starts_with("https://"))
                    .map(str::to_string),
            );
            flow.text(&mask(&seg), grey());
            continue;
        }
        let style = base.patch(irc_style(ts));
        for inline in tokenize(&seg, emotes) {
            match inline {
                Inline::Text { text, .. } => flow.text(&text, style),
                Inline::Url { url, .. } => flow.text(&url, style.patch(url_style())),
                Inline::Emote { name, file } => flow.emote(&name, &file, as_image),
            }
        }
    }
    spoilers
}

/// Wiersz cytatu nad odpowiedzią: `↩ nick: tekst…`, szary, ucięty do szerokości.
fn quote_row(ctx: &Ctx<'_>, r: &ReplyRef) -> VisualRow {
    let body = if r.deleted {
        "[usunięta]".to_string()
    } else if r.text.is_empty() {
        "…".to_string()
    } else {
        plain(&r.text)
    };
    let line = match r.nick.as_deref().map(one_line) {
        Some(nick) if !nick.is_empty() => format!("↩ {nick}: {body}"),
        _ => format!("↩ {body}"),
    };
    marker_row(ctx, &line)
}

/// Osadzenie cytowanej wiadomości: `» nick: tekst…`.
fn quoted_row(ctx: &Ctx<'_>, q: &QuotedMessage) -> VisualRow {
    let body = if q.text.is_empty() {
        "…".to_string()
    } else {
        plain(&q.text)
    };
    let line = match q.user_name.as_deref().map(one_line) {
        Some(nick) if !nick.is_empty() => format!("» {nick}: {body}"),
        _ => format!("» {body}"),
    };
    marker_row(ctx, &line)
}

fn marker_row(ctx: &Ctx<'_>, line: &str) -> VisualRow {
    let text = fit_line(line, usize::from(ctx.width - ctx.indent));
    let spans = if text.is_empty() {
        Vec::new()
    } else {
        vec![RowSpan::Text {
            x: ctx.indent,
            text,
            style: ctx.style(grey()),
        }]
    };
    ctx.row(spans)
}

/// Fragment karty: tekst, styl i najwięcej wierszy (`usize::MAX` — do wysokości bloku).
struct CardPart {
    text: String,
    style: Style,
    max_lines: usize,
}

/// Zawija tekst do `width` kolumn, najwyżej `max_lines` wierszy; ucięty kończy się `…`.
fn wrap_lines(text: &str, width: u16, max_lines: usize) -> Vec<String> {
    if max_lines == 0 || width == 0 {
        return Vec::new();
    }
    let no_id = None;
    let ctx = Ctx {
        width,
        indent: 0,
        pending: false,
        msg_id: &no_id,
        msg_index: 0,
    };
    let mut flow = Flow::new(&ctx, 0);
    flow.text(&one_line(text), Style::default());
    let mut lines: Vec<String> = flow
        .finish()
        .iter()
        .map(|row| {
            row.spans
                .iter()
                .filter_map(|s| match s {
                    RowSpan::Text { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() > max_lines {
        lines.truncate(max_lines);
        if let Some(last) = lines.last_mut() {
            add_ellipsis(last, usize::from(width));
        }
    }
    lines
}

fn card_lines(parts: &[CardPart], width: u16, max_rows: usize) -> Vec<(String, Style)> {
    let mut out = Vec::new();
    for p in parts {
        let left = max_rows.saturating_sub(out.len());
        if left == 0 {
            break;
        }
        for line in wrap_lines(&p.text, width, p.max_lines.min(left)) {
            out.push((line, p.style));
        }
    }
    out
}

/// Miniatura (≤ 6 wierszy, ≤ 40% szerokości) z kartą po prawej; `None`, gdy się nie mieści.
fn image_rows(
    ctx: &Ctx<'_>,
    font: FontSize,
    img: &ImageRef,
    card: &[CardPart],
) -> Option<Vec<VisualRow>> {
    let by_percent = u32::from(ctx.width) * THUMB_MAX_WIDTH_PERCENT / 100;
    let max_cols = (by_percent as u16).min(ctx.width - ctx.indent);
    if max_cols < MIN_BLOCK_COLS {
        return None;
    }
    let (w, h) = if img.width == 0 || img.height == 0 {
        UNKNOWN_IMAGE_SIZE
    } else {
        (img.width, img.height)
    };
    let (cols, rows) = thumb_cells(w, h, font, THUMB_MAX_ROWS, max_cols);
    let card_x = ctx.indent + cols + 1;
    let card_width = ctx.width.saturating_sub(card_x);
    let lines = if card_width >= MIN_CARD_COLS {
        card_lines(card, card_width, usize::from(rows))
    } else {
        Vec::new()
    };
    let url = img.best_url().to_string();
    Some(
        (0..rows)
            .map(|r| {
                let mut spans = vec![RowSpan::Block {
                    x: ctx.indent,
                    key: url.clone(),
                    url: url.clone(),
                    cols,
                    rows,
                    row_in_block: r,
                }];
                if let Some((text, style)) = lines.get(usize::from(r)) {
                    spans.push(RowSpan::Text {
                        x: card_x,
                        text: text.clone(),
                        style: ctx.style(*style),
                    });
                }
                ctx.row(spans)
            })
            .collect(),
    )
}

/// Karta tekstem (bez miniatury), od wcięcia.
fn text_card(ctx: &Ctx<'_>, parts: &[CardPart]) -> Vec<VisualRow> {
    card_lines(parts, ctx.width - ctx.indent, usize::MAX)
        .into_iter()
        .map(|(text, style)| {
            ctx.row(vec![RowSpan::Text {
                x: ctx.indent,
                text,
                style: ctx.style(style),
            }])
        })
        .collect()
}

fn embed_parts(e: &Embed, with_description: bool) -> Vec<CardPart> {
    let mut parts = Vec::new();
    let mut add = |text: &Option<String>, style: Style, max_lines: usize| {
        if let Some(t) = text.as_deref().map(one_line)
            && !t.trim().is_empty()
        {
            parts.push(CardPart {
                text: t,
                style,
                max_lines,
            });
        }
    };
    add(&e.provider, grey(), 1);
    add(
        &e.title,
        Style::default().add_modifier(Modifier::BOLD),
        TITLE_MAX_LINES,
    );
    if with_description {
        add(&e.description, Style::default(), usize::MAX);
    }
    parts
}

fn attachment_label(a: &Attachment) -> &'static str {
    match a.kind {
        AttachmentKind::Image => "[obraz]",
        AttachmentKind::Video => "[wideo]",
        AttachmentKind::File => "[plik]",
    }
}

fn attachment_rows(
    ctx: &Ctx<'_>,
    a: &Attachment,
    opts: &LayoutOpts,
    hide_images: bool,
) -> Vec<VisualRow> {
    let label = attachment_label(a);
    let name = one_line(&a.name);
    let size = (a.size > 0).then(|| format_size(a.size));
    if let Some(img) = a.image.as_ref().filter(|_| opts.images && !hide_images) {
        let info = match (&a.kind, &size) {
            (AttachmentKind::Image, Some(s)) => s.clone(),
            (_, Some(s)) => format!("{label} {s}"),
            (_, None) => label.to_string(),
        };
        let card = [
            CardPart {
                text: name.clone(),
                style: Style::default().add_modifier(Modifier::BOLD),
                max_lines: TITLE_MAX_LINES,
            },
            CardPart {
                text: info,
                style: grey(),
                max_lines: 1,
            },
        ];
        if let Some(rows) = image_rows(ctx, opts.font, img, &card) {
            return rows;
        }
    }
    // tekstem: `[plik] nazwa (1,2 kB)`
    let mut flow = Flow::new(ctx, ctx.indent);
    flow.word(label, grey());
    flow.space(" ", Style::default());
    flow.text(&name, Style::default());
    if let Some(s) = size {
        flow.text(&format!(" ({s})"), grey());
    }
    flow.finish()
}

fn embed_rows(ctx: &Ctx<'_>, e: &Embed, opts: &LayoutOpts, hide_images: bool) -> Vec<VisualRow> {
    if let Some(q) = &e.quoted {
        return vec![quoted_row(ctx, q)];
    }
    if let Some(img) = e.image.as_ref().filter(|_| opts.images && !hide_images)
        && let Some(rows) = image_rows(ctx, opts.font, img, &embed_parts(e, true))
    {
        return rows;
    }
    text_card(ctx, &embed_parts(e, false))
}

/// Czy `m` kontynuuje wiadomość `prev`: ten sam autor (bez względu na wielkość liter)
/// najwyżej `CONTINUATION_SECS` sekund później; powiadomienia nigdy.
pub fn continues(prev: Option<&Message>, m: &Message) -> bool {
    let Some(p) = prev else {
        return false;
    };
    if p.is_notice || m.is_notice || m.nick.is_empty() {
        return false;
    }
    let same_nick = p
        .nick
        .chars()
        .flat_map(char::to_lowercase)
        .eq(m.nick.chars().flat_map(char::to_lowercase));
    let dt = (m.time - p.time).num_seconds();
    same_nick && (0..=CONTINUATION_SECS).contains(&dt)
}

pub fn layout_message(
    m: &Message,
    msg_index: usize,
    continuation: bool,
    emotes: &EmoteSet,
    opts: &LayoutOpts,
) -> Vec<VisualRow> {
    let width = opts.width;
    let ctx = Ctx {
        width,
        indent: if width >= 2 * INDENT { INDENT } else { 0 },
        pending: matches!(m.state, MessageState::Pending { .. }),
        msg_id: &m.id,
        msg_index,
    };
    let mut rows = Vec::new();
    if let Some(r) = &m.reply {
        rows.push(quote_row(&ctx, r));
    }

    let mut flow = Flow::new(&ctx, 0);
    let time = m
        .time
        .with_timezone(&chrono::Local)
        .format("%H:%M")
        .to_string();
    flow.word(&time, grey());
    flow.space(" ", grey());
    if continuation && !m.is_notice {
        flow.word("›", grey());
        flow.space(" ", Style::default());
    } else {
        if !m.is_notice {
            let badges = badge_spans(&m.badges);
            for (text, style) in &badges {
                flow.word(text, *style);
            }
            if !badges.is_empty() {
                flow.space(" ", Style::default());
            }
        }
        let nick = one_line(&m.nick);
        if !nick.trim().is_empty() {
            flow.word(&nick, nick_style(m.color));
            flow.word(":", Style::default());
            flow.space(" ", Style::default());
        }
    }
    let base = if m.is_notice {
        Style::default().add_modifier(Modifier::ITALIC)
    } else {
        Style::default()
    };
    let spoilers = push_content(&mut flow, &m.text, emotes, opts.emotes_as_images, base);
    if m.state == MessageState::Failed {
        flow.text(" (nie wysłano)", red());
    }
    rows.extend(flow.finish());

    // spoiler: bez miniatur; osadzenia adresów ze spoilera pomijamy całkiem
    for a in &m.attachments {
        rows.extend(attachment_rows(&ctx, a, opts, spoilers.any));
    }
    for e in &m.embeds {
        if spoilers.urls.contains(&e.url) {
            continue;
        }
        rows.extend(embed_rows(&ctx, e, opts, spoilers.any));
    }
    rows
}

/// Klucz wiadomości w pamięci układu: msgid, a bez niego etykieta wysyłki albo treść.
/// Wiadomość bez msgid i etykiety (np. komunikat serwera) rozpoznajemy po czasie, nicku
/// i tekście, nie po indeksie — indeksy przesuwa usunięcie wiadomości i limit bufora.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum MsgKey {
    Id(String),
    Label(String),
    Anon {
        time: chrono::DateTime<chrono::Utc>,
        nick: String,
        text: String,
    },
}

impl MsgKey {
    fn of(m: &Message) -> Self {
        match (&m.id, &m.label) {
            (Some(id), _) => Self::Id(id.clone()),
            (None, Some(label)) => Self::Label(label.clone()),
            (None, None) => Self::Anon {
                time: m.time,
                nick: m.nick.clone(),
                text: m.text.clone(),
            },
        }
    }

    fn matches(&self, m: &Message) -> bool {
        match self {
            Self::Id(id) => m.id.as_deref() == Some(id.as_str()),
            Self::Label(label) => m.id.is_none() && m.label.as_deref() == Some(label.as_str()),
            Self::Anon { time, nick, text } => {
                m.id.is_none()
                    && m.label.is_none()
                    && m.time == *time
                    && m.nick == *nick
                    && m.text == *text
            }
        }
    }
}

#[derive(Debug)]
struct CacheEntry {
    key: MsgKey,
    rev: u64,
    continuation: bool,
    rows: Vec<VisualRow>,
}

/// Zapamiętany układ całej osi czasu. Wiadomość jest liczona ponownie tylko, gdy zmieni się
/// jej `rev` albo znacznik kontynuacji; zmiana szerokości, opcji lub zestawu emotek liczy wszystko.
/// Przesunięte indeksy (usunięcie wiadomości) są poprawiane bez liczenia układu.
#[derive(Debug, Default)]
pub struct LayoutCache {
    entries: Vec<CacheEntry>,
    rows: Vec<VisualRow>,
    opts: Option<LayoutOpts>,
    generation: u64,
    /// Liczba policzonych układów wiadomości (do testów).
    computed: usize,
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
    ) -> &[VisualRow] {
        if self.opts != Some(*opts) || self.generation != emotes.generation() {
            self.entries.clear();
            self.opts = Some(*opts);
            self.generation = emotes.generation();
        } else if self.is_current(timeline) {
            return &self.rows;
        }
        let mut old: HashMap<MsgKey, CacheEntry> =
            self.entries.drain(..).map(|e| (e.key.clone(), e)).collect();
        let mut prev: Option<&Message> = None;
        for (i, m) in timeline.iter().enumerate() {
            let key = MsgKey::of(m);
            let continuation = continues(prev, m);
            let entry = match old.remove(&key) {
                Some(mut e) if e.rev == m.rev && e.continuation == continuation => {
                    for row in &mut e.rows {
                        row.msg_index = i;
                    }
                    e
                }
                _ => {
                    self.computed += 1;
                    CacheEntry {
                        key,
                        rev: m.rev,
                        continuation,
                        rows: layout_message(m, i, continuation, emotes, opts),
                    }
                }
            };
            self.entries.push(entry);
            prev = Some(m);
        }
        self.rows = self
            .entries
            .iter()
            .flat_map(|e| e.rows.iter().cloned())
            .collect();
        &self.rows
    }

    /// Czy zapamiętane wpisy odpowiadają osi czasu (te same wiadomości, wersje i znaczniki).
    fn is_current(&self, timeline: &Timeline) -> bool {
        if self.entries.len() != timeline.len() {
            return false;
        }
        let mut prev: Option<&Message> = None;
        for (m, e) in timeline.iter().zip(&self.entries) {
            if e.rev != m.rev || !e.key.matches(m) || e.continuation != continues(prev, m) {
                return false;
            }
            prev = Some(m);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::message::{Badges, MessageState, ReplyRef};
    use crate::model::test_support::history_item;
    use crate::poorchat::tags::{
        Attachment, AttachmentKind, Embed, EmoteDef, ImageRef, QuotedMessage,
    };
    use ratatui::style::{Color, Modifier};
    use unicode_width::UnicodeWidthStr;

    const T0: i64 = 1_700_000_000;

    fn emotes() -> EmoteSet {
        let mut e = EmoteSet::new();
        e.set_global(vec![EmoteDef {
            name: "Kappa".into(),
            file: "kappa.png".into(),
            subscribers_only: false,
        }]);
        e
    }

    fn opts(width: u16) -> LayoutOpts {
        LayoutOpts {
            width,
            font: (10, 20),
            images: true,
            emotes_as_images: true,
        }
    }

    fn msg_at(id: &str, secs: i64, nick: &str, text: &str) -> Message {
        let mut m = Message::from_history(&history_item(id, secs, nick, text));
        m.color = Some((200, 100, 50));
        m
    }

    fn msg(text: &str) -> Message {
        msg_at("m1", T0, "nick1", text)
    }

    fn hhmm(m: &Message) -> String {
        m.time
            .with_timezone(&chrono::Local)
            .format("%H:%M")
            .to_string()
    }

    fn image(w: u32, h: u32) -> ImageRef {
        ImageRef {
            url: "https://static.poorchat.net/a.png".into(),
            signed_url: Some("https://external-1.poorchat.net/a.png".into()),
            width: w,
            height: h,
        }
    }

    fn embed(image: Option<ImageRef>) -> Embed {
        Embed {
            kind: "link".into(),
            url: "https://www.youtube.com/watch?v=x".into(),
            title: Some("Tytuł filmu, który jest dość długi i zawija się".into()),
            description: Some("Opis filmu ".repeat(20)),
            provider: Some("YouTube".into()),
            color: None,
            image,
            player_url: None,
            video_url: None,
            quoted: None,
        }
    }

    fn attachment(
        kind: AttachmentKind,
        name: &str,
        size: u64,
        image: Option<ImageRef>,
    ) -> Attachment {
        Attachment {
            id: "a1".into(),
            kind,
            name: name.into(),
            size,
            url: "https://static.poorchat.net/f".into(),
            image,
        }
    }

    fn texts(row: &VisualRow) -> Vec<&str> {
        row.spans
            .iter()
            .filter_map(|s| match s {
                RowSpan::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Wiersz jako napis: tekst na swoich kolumnach, emotka `@@`, miniatura `#`.
    fn render(row: &VisualRow) -> String {
        let mut out = String::new();
        let mut col = 0u16;
        for s in &row.spans {
            let (x, piece) = match s {
                RowSpan::Text { x, text, .. } => (*x, text.clone()),
                RowSpan::Emote { x, .. } => (*x, "@@".to_string()),
                RowSpan::Block { x, cols, .. } => (*x, "#".repeat(*cols as usize)),
            };
            assert!(x >= col, "nachodzące fragmenty w {row:?}");
            out.push_str(&" ".repeat((x - col) as usize));
            col = x + piece.width() as u16;
            out.push_str(&piece);
        }
        out
    }

    fn all_text(rows: &[VisualRow]) -> String {
        rows.iter().map(render).collect::<Vec<_>>().join("\n")
    }

    fn span_end(s: &RowSpan) -> usize {
        match s {
            RowSpan::Text { x, text, .. } => *x as usize + text.width(),
            RowSpan::Emote { x, .. } => *x as usize + 2,
            RowSpan::Block { x, cols, .. } => *x as usize + *cols as usize,
        }
    }

    #[test]
    fn simple_message_row() {
        let m = msg("hej");
        let rows = layout_message(&m, 3, false, &emotes(), &opts(80));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].msg_id.as_deref(), Some("m1"));
        assert_eq!(rows[0].msg_index, 3);
        let time = hhmm(&m);
        assert_eq!(
            rows[0].spans,
            vec![
                RowSpan::Text {
                    x: 0,
                    text: format!("{time} "),
                    style: Style::default().fg(Color::DarkGray),
                },
                RowSpan::Text {
                    x: 6,
                    text: "nick1".into(),
                    style: Style::default()
                        .fg(Color::Rgb(200, 100, 50))
                        .add_modifier(Modifier::BOLD),
                },
                RowSpan::Text {
                    x: 11,
                    text: ": hej".into(),
                    style: Style::default(),
                },
            ]
        );
    }

    #[test]
    fn badges_before_nick_and_dark_color_lightened() {
        let mut m = msg("hej");
        m.badges = Badges {
            rank: Some('o'),
            sub_months: Some(30),
            ..Badges::default()
        };
        m.color = Some((0, 0, 40));
        let rows = layout_message(&m, 0, false, &emotes(), &opts(80));
        let line = render(&rows[0]);
        assert_eq!(&line[hhmm(&m).len()..], " †◆ nick1: hej");
        let nick_fg = rows[0].spans.iter().find_map(|s| match s {
            RowSpan::Text { text, style, .. } if text == "nick1" => style.fg,
            _ => None,
        });
        // granatowy nick rozjaśniony dla kontrastu z ciemnym tłem
        assert!(matches!(nick_fg, Some(Color::Rgb(r, g, b)) if (r, g, b) != (0, 0, 40)));
    }

    #[test]
    fn continuation_uses_marker() {
        let mut m = msg("dalej");
        m.badges.sub_months = Some(3);
        let rows = layout_message(&m, 0, true, &emotes(), &opts(80));
        assert_eq!(rows.len(), 1);
        assert_eq!(render(&rows[0]), format!("{} › dalej", hhmm(&m)));
        assert!(!texts(&rows[0]).iter().any(|t| t.contains("nick1")));
    }

    #[test]
    fn reply_quote_row_truncated() {
        let mut m = msg("odpowiedź");
        m.reply = Some(ReplyRef {
            id: "r1".into(),
            nick: Some("nick2".into()),
            text: "bardzo długi cytowany tekst, który nie zmieści się w jednym wierszu".into(),
            deleted: false,
        });
        let rows = layout_message(&m, 0, false, &emotes(), &opts(30));
        assert_eq!(rows.len(), 2);
        let quote = render(&rows[0]);
        assert!(quote.trim_start().starts_with("↩ nick2: bardzo"), "{quote}");
        assert!(quote.ends_with('…'), "{quote}");
        assert_eq!(quote.width(), 30);
        assert!(rows[0].spans.iter().all(|s| matches!(
            s,
            RowSpan::Text { style, .. } if style.fg == Some(Color::DarkGray)
        )));
        assert!(render(&rows[1]).contains("nick1: odpowiedź"));
        // usunięty oryginał
        m.reply.as_mut().unwrap().deleted = true;
        let rows = layout_message(&m, 0, false, &emotes(), &opts(30));
        assert!(render(&rows[0]).contains("↩ nick2: [usunięta]"));
        // cytat bez metadanych — bez paniki, bez nicka
        m.reply = Some(ReplyRef {
            id: "r2".into(),
            nick: None,
            text: String::new(),
            deleted: false,
        });
        let rows = layout_message(&m, 0, false, &emotes(), &opts(30));
        assert!(render(&rows[0]).trim_start().starts_with('↩'));
    }

    #[test]
    fn emote_is_two_columns() {
        let rows = layout_message(&msg("a Kappa b"), 0, false, &emotes(), &opts(80));
        assert_eq!(rows.len(), 1);
        let emote_x = rows[0]
            .spans
            .iter()
            .find_map(|s| match s {
                RowSpan::Emote { x, file, name } => {
                    assert_eq!(file, "kappa.png");
                    assert_eq!(name, "Kappa");
                    Some(*x)
                }
                _ => None,
            })
            .expect("brak emotki");
        // "HH:MM nick1: a " = 15 kolumn
        assert_eq!(emote_x, 15);
        let after = rows[0].spans.last().unwrap();
        assert_eq!(
            after,
            &RowSpan::Text {
                x: 17,
                text: " b".into(),
                style: Style::default()
            }
        );
        // fallback półblokami: nazwa tekstem
        let o = LayoutOpts {
            emotes_as_images: false,
            ..opts(80)
        };
        let rows = layout_message(&msg("a Kappa b"), 0, false, &emotes(), &o);
        assert!(
            !rows[0]
                .spans
                .iter()
                .any(|s| matches!(s, RowSpan::Emote { .. }))
        );
        assert!(render(&rows[0]).ends_with("nick1: a Kappa b"));
    }

    #[test]
    fn wraps_with_indent() {
        let m = msg("raz dwa trzy cztery pięć sześć siedem osiem dziewięć");
        let rows = layout_message(&m, 0, false, &emotes(), &opts(20));
        assert!(rows.len() >= 3, "{rows:?}");
        for row in &rows[1..] {
            let first_x = match &row.spans[0] {
                RowSpan::Text { x, .. } => *x,
                other => panic!("{other:?}"),
            };
            assert_eq!(first_x, 6);
            // słowa nie są łamane, wiersz nie zaczyna się od spacji
            assert!(!render(row).trim_start().starts_with(' '));
        }
        let words: Vec<String> = all_text(&rows)
            .split_whitespace()
            .map(str::to_string)
            .collect();
        assert!(words.contains(&"dziewięć".to_string()));
        assert!(words.contains(&"siedem".to_string()));
        // wymuszony podział wiersza (BATCH multiline)
        let rows = layout_message(&msg("a\nb"), 0, false, &emotes(), &opts(80));
        assert_eq!(rows.len(), 2);
        assert_eq!(render(&rows[1]), "      b");
    }

    #[test]
    fn layout_never_exceeds_width() {
        let emotes = emotes();
        let long_word = "x".repeat(300);
        let many_emotes = vec!["Kappa"; 100].join(" ");
        let mixed = "zażółć 😀😀 漢字漢字漢字 ⚔\u{FE0F} ♦\u{FE0F} 👍🏽 e\u{301} 🇵🇱 ".repeat(8);
        let mut samples = vec![
            msg(&long_word),
            msg(&many_emotes),
            msg(&mixed),
            msg(&format!("\x0314,14{mixed}\x0f {many_emotes}")),
        ];
        let mut rich = msg(&format!("{long_word} Kappa {mixed}"));
        rich.badges = Badges {
            rank: Some('q'),
            sub_months: Some(50),
            gifts: Some(3),
            top_gift: Some(1),
        };
        rich.nick = "bardzo_długi_nick_użytkownika_漢字".into();
        rich.reply = Some(ReplyRef {
            id: "r".into(),
            nick: Some("nick2".into()),
            text: mixed.clone(),
            deleted: false,
        });
        rich.attachments = vec![
            attachment(
                AttachmentKind::Image,
                "obraz.png",
                2_000_000,
                Some(image(4000, 100)),
            ),
            attachment(
                AttachmentKind::Image,
                "wysoki.png",
                10,
                Some(image(100, 4000)),
            ),
            attachment(AttachmentKind::File, &long_word, 1234, None),
        ];
        let mut quoted = embed(None);
        quoted.kind = "message".into();
        quoted.quoted = Some(QuotedMessage {
            user_name: None,
            text: String::new(),
        });
        rich.embeds = vec![embed(Some(image(0, 0))), embed(None), quoted];
        rich.state = MessageState::Failed;
        samples.push(rich);
        for width in (0..=12).chain([20, 37, 80]) {
            for images in [true, false] {
                for emotes_as_images in [true, false] {
                    let o = LayoutOpts {
                        width,
                        font: (10, 20),
                        images,
                        emotes_as_images,
                    };
                    for (i, m) in samples.iter().enumerate() {
                        for continuation in [false, true] {
                            let rows = layout_message(m, i, continuation, &emotes, &o);
                            assert!(!rows.is_empty());
                            for row in &rows {
                                for s in &row.spans {
                                    assert!(
                                        span_end(s) <= width as usize,
                                        "szerokość {width}, próbka {i}: {s:?}"
                                    );
                                    if let RowSpan::Text { text, .. } = s {
                                        assert!(!text.contains('\u{FE0F}'));
                                    }
                                }
                                if width > 0 {
                                    render(row);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn thumbnail_block_and_card() {
        let mut m = msg("patrzcie");
        m.embeds = vec![embed(Some(image(1280, 720)))];
        let rows = layout_message(&m, 0, false, &emotes(), &opts(80));
        let (cols, nrows) = crate::media::thumb_cells(1280, 720, (10, 20), 6, 32);
        assert_eq!(rows.len(), 1 + nrows as usize);
        for (r, row) in rows[1..].iter().enumerate() {
            assert_eq!(
                row.spans[0],
                RowSpan::Block {
                    x: 6,
                    key: "https://external-1.poorchat.net/a.png".into(),
                    url: "https://external-1.poorchat.net/a.png".into(),
                    cols,
                    rows: nrows,
                    row_in_block: r as u16,
                }
            );
        }
        let card_x = 6 + cols + 1;
        let card = |r: usize| match rows[1 + r].spans.get(1) {
            Some(RowSpan::Text { x, text, style }) => {
                assert_eq!(*x, card_x);
                (text.clone(), *style)
            }
            other => panic!("wiersz {r}: {other:?}"),
        };
        let (provider, style) = card(0);
        assert_eq!(provider, "YouTube");
        assert_eq!(style.fg, Some(Color::DarkGray));
        let (title, style) = card(1);
        assert!(title.starts_with("Tytuł filmu"));
        assert!(style.add_modifier.contains(Modifier::BOLD));
        // opis wypełnia resztę wysokości bloku i kończy się wielokropkiem
        let last = card(nrows as usize - 1).0;
        assert!(last.ends_with('…'), "{last}");
        // nieznane wymiary: domyślny rozmiar bloku, bez dzielenia przez zero
        m.embeds = vec![embed(Some(image(0, 0)))];
        let rows = layout_message(&m, 0, false, &emotes(), &opts(80));
        let block = rows.iter().find_map(|r| match &r.spans[0] {
            RowSpan::Block { cols, rows, .. } => Some((*cols, *rows)),
            _ => None,
        });
        assert!(matches!(block, Some((c, r)) if c > 1 && r > 1), "{block:?}");
        // bez obrazków: karta tekstem, bez bloku
        let o = LayoutOpts {
            images: false,
            ..opts(80)
        };
        let rows = layout_message(&m, 0, false, &emotes(), &o);
        assert!(
            rows.iter()
                .flat_map(|r| &r.spans)
                .all(|s| !matches!(s, RowSpan::Block { .. }))
        );
        assert!(all_text(&rows).contains("YouTube"));
    }

    #[test]
    fn file_attachment_line() {
        let mut m = msg("");
        m.attachments = vec![
            attachment(AttachmentKind::File, "dokument.pdf", 1234, None),
            attachment(AttachmentKind::File, "mały.txt", 512, None),
        ];
        let rows = layout_message(&m, 0, false, &emotes(), &opts(80));
        assert_eq!(rows.len(), 3);
        assert_eq!(render(&rows[1]), "      [plik] dokument.pdf (1,2 kB)");
        assert_eq!(render(&rows[2]), "      [plik] mały.txt (512 B)");
        // obrazek: blok i karta z nazwą
        m.attachments = vec![attachment(
            AttachmentKind::Image,
            "zdjęcie.jpg",
            2_500_000,
            Some(image(800, 600)),
        )];
        let rows = layout_message(&m, 0, false, &emotes(), &opts(80));
        assert!(matches!(rows[1].spans[0], RowSpan::Block { .. }));
        assert!(all_text(&rows).contains("zdjęcie.jpg"));
        assert!(all_text(&rows).contains("2,5 MB"));
    }

    #[test]
    fn pending_is_grey_failed_marked() {
        let mut m = msg("wysyłam Kappa");
        m.state = MessageState::Pending {
            sent: std::time::Instant::now(),
        };
        let rows = layout_message(&m, 0, false, &emotes(), &opts(80));
        for s in rows.iter().flat_map(|r| &r.spans) {
            if let RowSpan::Text { style, .. } = s {
                assert_eq!(style.fg, Some(Color::DarkGray), "{s:?}");
            }
        }
        m.state = MessageState::Failed;
        let rows = layout_message(&m, 0, false, &emotes(), &opts(80));
        let last = rows.last().unwrap().spans.last().unwrap();
        assert!(matches!(
            last,
            RowSpan::Text { text, style, .. }
                if text.contains("(nie wysłano)") && style.fg == Some(Color::Red)
        ));
    }

    #[test]
    fn spoiler_hidden() {
        let mut m = msg("jawne \x0314,14tajne Kappa https://example.com/x\x0f koniec");
        m.attachments = vec![attachment(
            AttachmentKind::Image,
            "spoiler.png",
            100,
            Some(image(800, 600)),
        )];
        m.embeds = vec![Embed {
            url: "https://example.com/x".into(),
            ..embed(Some(image(800, 600)))
        }];
        let rows = layout_message(&m, 0, false, &emotes(), &opts(80));
        let text = all_text(&rows);
        assert!(text.contains("jawne"));
        assert!(text.contains("koniec"));
        assert!(text.contains('█'));
        assert!(!text.contains("tajne"), "{text}");
        assert!(!text.contains("example"), "{text}");
        // osadzenie linku ze spoilera nie zdradza tytułu
        assert!(!text.contains("Tytuł"), "{text}");
        let spans: Vec<&RowSpan> = rows.iter().flat_map(|r| &r.spans).collect();
        assert!(!spans.iter().any(|s| matches!(s, RowSpan::Emote { .. })));
        assert!(!spans.iter().any(|s| matches!(s, RowSpan::Block { .. })));
        // zamiast miniatury opis tekstem
        assert!(text.contains("spoiler.png"));
    }

    #[test]
    fn cache_does_not_mix_up_messages_without_id() {
        // komunikaty serwera bez msgid i etykiety; usunięcie poprzedniej przesuwa indeksy
        let anon = |secs: i64, text: &str| {
            let mut m = msg_at("x", secs, "", text);
            m.id = None;
            m.is_notice = true;
            m
        };
        let emotes = emotes();
        let o = opts(80);
        let mut t = Timeline::new();
        t.push(msg_at("a", T0, "nick1", "pierwsza"));
        t.push(anon(T0 + 1, "komunikat jeden"));
        t.push(anon(T0 + 2, "komunikat dwa"));
        let mut cache = LayoutCache::new();
        cache.rows(&t, &emotes, &o);
        t.remove("a");
        let rows = cache.rows(&t, &emotes, &o).to_vec();
        assert_eq!(rows.len(), 2);
        assert!(render(&rows[0]).contains("komunikat jeden"));
        assert!(render(&rows[1]).contains("komunikat dwa"));
        assert_eq!(
            rows.iter().map(|r| r.msg_index).collect::<Vec<_>>(),
            vec![0, 1]
        );
    }

    #[test]
    fn cache_reuses_until_rev_changes() {
        let emotes = emotes();
        let mut t = Timeline::new();
        t.push(msg_at("a", T0, "nick1", "pierwsza"));
        t.push(msg_at("b", T0 + 60, "nick1", "druga"));
        t.push(msg_at("c", T0 + 60 + 301, "nick1", "trzecia"));
        let mut cache = LayoutCache::new();
        let o = opts(80);
        let rows = cache.rows(&t, &emotes, &o).to_vec();
        assert_eq!(rows.len(), 3);
        assert_eq!(cache.computed, 3);
        // druga w ciągu 5 min od pierwszej — znacznik; trzecia po przerwie — pełny nagłówek
        assert!(render(&rows[1]).contains('›'));
        assert!(render(&rows[2]).contains("nick1:"));
        assert_eq!(
            rows.iter().map(|r| r.msg_index).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        // bez zmian — nic nie jest liczone ponownie
        assert_eq!(cache.rows(&t, &emotes, &o), rows.as_slice());
        assert_eq!(cache.computed, 3);
        // zmiana treści bez podbicia rev — nadal stary układ
        t.get_mut("b").unwrap().text = "zmieniona".into();
        cache.rows(&t, &emotes, &o);
        assert_eq!(cache.computed, 3);
        // podbicie rev — tylko ta wiadomość
        t.get_mut("b").unwrap().touch();
        let rows = cache.rows(&t, &emotes, &o).to_vec();
        assert_eq!(cache.computed, 4);
        assert!(all_text(&rows).contains("zmieniona"));
        // nowa wiadomość — liczona tylko ona
        t.push(msg_at("d", T0 + 400, "nick2", "czwarta"));
        cache.rows(&t, &emotes, &o);
        assert_eq!(cache.computed, 5);
        // usunięcie pierwszej: druga traci znacznik kontynuacji, indeksy się przesuwają
        t.remove("a");
        let rows = cache.rows(&t, &emotes, &o).to_vec();
        assert_eq!(cache.computed, 6);
        assert!(render(&rows[0]).contains("nick1: zmieniona"));
        assert_eq!(
            rows.iter().map(|r| r.msg_index).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        // zmiana szerokości albo zestawu emotek — wszystko od nowa
        cache.rows(&t, &emotes, &opts(40));
        assert_eq!(cache.computed, 9);
        let mut emotes2 = emotes;
        emotes2.set_channel(Vec::new());
        cache.rows(&t, &emotes2, &opts(40));
        assert_eq!(cache.computed, 12);
    }
}
