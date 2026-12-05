//! Spike v1 (do wyrzucenia, zadanie 2): miniatury Sixel 6×26 komórek w przewijanej liście czatu.
//! Sprawdza: (a) przycinanie miniatury z góry/dołu przez `ratatui_image::sliced`,
//! (b) `Send` dla `Picker`/`SlicedProtocol` (kodowanie w wątku roboczym), (c) ścieżkę `Resize`,
//! (d) pełnoekranowy podgląd i powrót, (e) szerokość znaków odznak w WT i bajty na klatkę.
//!
//! Program sam się kończy (`--exit-after-ms`) i nie czeka na klawisz — do zrzutów `wt_snapshot.sh`.
//!
//! Przykłady:
//!   thumb-spike --assets DIR --clip-top 3
//!   thumb-spike --assets DIR --scroll-steps 20 --thumb-every 1
//!   thumb-spike --assets DIR --shrink-after-ms 1500
//!   thumb-spike --assets DIR --preview-at-ms 1500 --preview-close-ms 2500
//!   thumb-spike --badges

use std::{
    cell::Cell,
    collections::HashMap,
    fs,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use image::{DynamicImage, ImageBuffer, Rgba, RgbaImage, imageops::FilterType};
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    buffer::Buffer,
    crossterm::{
        cursor::{Hide, MoveTo, Show},
        event::{self, Event, KeyCode},
        execute, queue,
        style::Print,
        terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
    },
    layout::{Rect, Size},
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, Borders, Widget},
};
use ratatui_image::{
    FontSize, Image, Resize,
    picker::{Picker, ProtocolType},
    protocol::Protocol,
    sliced::{SignedPosition, SlicedImage, SlicedProtocol},
};

/// Miniatura: 26 kolumn × 6 wierszy (przy komórce 10×20 px = 260×120 px).
const THUMB_COLS: u16 = 26;
const THUMB_ROWS: u16 = 6;
/// Wcięcie miniatury pod nickiem.
const THUMB_INDENT: u16 = 2;
/// Kolory pasków po lewej stronie miniatury — jeden na każdy wiersz komórek (20 px).
/// Te same kolory mają etykiety obok, więc przesunięcie obrazka względem wierszy tekstu widać od razu.
const ROW_COLORS: [[u8; 3]; 6] = [
    [230, 60, 60],
    [60, 200, 60],
    [70, 110, 255],
    [230, 220, 50],
    [220, 70, 220],
    [60, 220, 220],
];

// ---------------------------------------------------------------------------
// (b) Kontrola w czasie kompilacji: czy typy da się przekazać do wątku roboczego
// ---------------------------------------------------------------------------

#[allow(dead_code)]
fn assert_send<T: Send>() {}
#[allow(dead_code)]
fn assert_sync<T: Sync>() {}
#[allow(dead_code)]
fn static_send_checks() {
    assert_send::<Picker>();
    assert_sync::<Picker>();
    assert_send::<SlicedProtocol>();
    assert_send::<Protocol>();
    assert_sync::<Protocol>();
}

// ---------------------------------------------------------------------------
// Argumenty
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
enum ProtocolChoice {
    Auto,
    Sixel,
    Halfblocks,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum ClipMode {
    /// `SlicedImage` z `ratatui_image::sliced` (wycinanie pasów Sixel w czasie rysowania).
    Sliced,
    /// Własne przycięcie obrazka do widocznych wierszy i osobne kodowanie (pamięć podręczna).
    Crop,
}

#[derive(Debug, Clone)]
struct Args {
    scroll_steps: u32,
    step_ms: u64,
    step_rows: usize,
    exit_after_ms: u64,
    no_return: bool,
    clip_top: Option<u16>,
    clip_bottom: Option<u16>,
    message_count: usize,
    thumb_every: usize,
    clip_mode: ClipMode,
    shrink_after_ms: Option<u64>,
    resize_clear: bool,
    preview_at_ms: Option<u64>,
    preview_close_ms: Option<u64>,
    badges: bool,
    protocol: ProtocolChoice,
    font: (u16, u16),
    assets: PathBuf,
    metrics_file: PathBuf,
    label: String,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            scroll_steps: 0,
            step_ms: 120,
            step_rows: 1,
            exit_after_ms: 8_000,
            no_return: false,
            clip_top: None,
            clip_bottom: None,
            message_count: 60,
            thumb_every: 5,
            clip_mode: ClipMode::Sliced,
            shrink_after_ms: None,
            resize_clear: true,
            preview_at_ms: None,
            preview_close_ms: None,
            badges: false,
            protocol: ProtocolChoice::Auto,
            font: (10, 20),
            assets: PathBuf::from("assets/emotes/pancernik"),
            metrics_file: PathBuf::from("cache/thumb-spike-metrics.txt"),
            label: String::from("run"),
        }
    }
}

const USAGE: &str = "thumb-spike [--scroll-steps N] [--step-ms M] [--step-rows K] [--exit-after-ms T] \
[--no-return] [--clip-top K] [--clip-bottom K] [--messages N] [--thumb-every N] \
[--clip-mode sliced|crop] [--shrink-after-ms T] [--resize-clear yes|no] [--preview-at-ms T] \
[--preview-close-ms T] [--badges] [--protocol auto|sixel|halfblocks] [--font WxH] [--assets DIR] \
[--metrics-file PATH] [--label S]";

fn parse_args() -> Result<Args, String> {
    let mut args = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = || it.next().ok_or_else(|| format!("brak wartości dla {flag}"));
        match flag.as_str() {
            "--scroll-steps" => args.scroll_steps = num(&value()?)?,
            "--step-ms" => args.step_ms = num(&value()?)?,
            "--step-rows" => args.step_rows = num(&value()?)?,
            "--exit-after-ms" => args.exit_after_ms = num(&value()?)?,
            "--no-return" => args.no_return = true,
            "--clip-top" => args.clip_top = Some(num(&value()?)?),
            "--clip-bottom" => args.clip_bottom = Some(num(&value()?)?),
            "--messages" => args.message_count = num(&value()?)?,
            "--thumb-every" => args.thumb_every = num::<usize>(&value()?)?.max(1),
            "--clip-mode" => {
                args.clip_mode = match value()?.as_str() {
                    "sliced" => ClipMode::Sliced,
                    "crop" => ClipMode::Crop,
                    other => return Err(format!("nieznany tryb przycinania: {other}")),
                }
            }
            "--shrink-after-ms" => args.shrink_after_ms = Some(num(&value()?)?),
            "--resize-clear" => args.resize_clear = value()? == "yes",
            "--preview-at-ms" => args.preview_at_ms = Some(num(&value()?)?),
            "--preview-close-ms" => args.preview_close_ms = Some(num(&value()?)?),
            "--badges" => args.badges = true,
            "--protocol" => {
                args.protocol = match value()?.as_str() {
                    "auto" => ProtocolChoice::Auto,
                    "sixel" => ProtocolChoice::Sixel,
                    "halfblocks" => ProtocolChoice::Halfblocks,
                    other => return Err(format!("nieznany protokół: {other}")),
                }
            }
            "--font" => {
                let v = value()?;
                let (w, h) = v.split_once('x').ok_or("--font WxH")?;
                args.font = (num(w)?, num(h)?);
            }
            "--assets" => args.assets = PathBuf::from(value()?),
            "--metrics-file" => args.metrics_file = PathBuf::from(value()?),
            "--label" => args.label = value()?,
            "-h" | "--help" => return Err(String::from(USAGE)),
            other => return Err(format!("nieznany argument: {other}\n{USAGE}")),
        }
    }
    Ok(args)
}

fn num<T: std::str::FromStr>(s: &str) -> Result<T, String> {
    s.parse().map_err(|_| format!("niepoprawna liczba: {s}"))
}

// ---------------------------------------------------------------------------
// Obrazki testowe: emotki złożone w kartę 260×120 px (lub jej wielokrotność do podglądu)
// ---------------------------------------------------------------------------

fn list_pngs(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|ext| ext == "png"))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(io::Error::other(format!("brak plików PNG w {}", dir.display())));
    }
    Ok(files)
}

/// Składa kartę (260·scale)×(120·scale) px: ciemne tło, kolorowy pasek po lewej (kolor = wiersz
/// komórek), białe linie na górnej i dolnej krawędzi, dwie emotki 100·scale px.
fn compose_card(emotes: &[DynamicImage], scale: u32) -> RgbaImage {
    let (w, h) = (260 * scale, 120 * scale);
    let mut card: RgbaImage = ImageBuffer::from_pixel(w, h, Rgba([40, 40, 52, 255]));
    let row_h = 20 * scale;
    for y in 0..h {
        let [r, g, b] = ROW_COLORS[((y / row_h) as usize).min(5)];
        for x in 0..6 * scale {
            card.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
    }
    for x in 0..w {
        for t in 0..scale {
            card.put_pixel(x, t, Rgba([255, 255, 255, 255]));
            card.put_pixel(x, h - 1 - t, Rgba([255, 255, 255, 255]));
        }
    }
    for (i, emote) in emotes.iter().take(2).enumerate() {
        let side = 100 * scale;
        let scaled = emote.resize(side, side, FilterType::Lanczos3).to_rgba8();
        let x = 30 * scale + i as u32 * 120 * scale + (side - scaled.width()) / 2;
        let y = 10 * scale + (side - scaled.height()) / 2;
        image::imageops::overlay(&mut card, &scaled, i64::from(x), i64::from(y));
    }
    card
}

struct Thumbs {
    /// Obrazki źródłowe 260×120 (do trybu `Crop`).
    images: Vec<DynamicImage>,
    sliced: Vec<SlicedProtocol>,
    encoded_bytes: Vec<usize>,
    /// Karta podglądu w 4× rozdzielczości.
    preview_source: DynamicImage,
    encode_ms: u128,
    worker_thread: String,
}

/// (b) Kodowanie w wątku roboczym: `Picker` (klon) idzie do wątku, `SlicedProtocol` wraca kanałem.
fn encode_thumbs_in_worker(picker: &Picker, assets: &Path, count: usize) -> io::Result<Thumbs> {
    let files = list_pngs(assets)?;
    let picker = picker.clone();
    let (tx, rx) = mpsc::channel::<io::Result<Thumbs>>();
    let handle = thread::Builder::new()
        .name(String::from("encoder"))
        .spawn(move || {
            let result = (|| -> io::Result<Thumbs> {
                let t = Instant::now();
                let mut images = Vec::new();
                let mut sliced = Vec::new();
                let mut encoded_bytes = Vec::new();
                let mut preview_source = None;
                for i in 0..count {
                    let pick = |k: usize| -> io::Result<DynamicImage> {
                        let path = &files[(i * 2 + k) * 7 % files.len()];
                        image::open(path).map_err(io::Error::other)
                    };
                    let emotes = [pick(0)?, pick(1)?];
                    let card = DynamicImage::ImageRgba8(compose_card(&emotes, 1));
                    if preview_source.is_none() {
                        preview_source = Some(DynamicImage::ImageRgba8(compose_card(&emotes, 4)));
                    }
                    let proto = SlicedProtocol::new(
                        &picker,
                        card.clone(),
                        Some(Size::new(THUMB_COLS, THUMB_ROWS)),
                    )
                    .map_err(|e| io::Error::other(e.to_string()))?;
                    encoded_bytes.push(match &proto {
                        SlicedProtocol::Sixel(s) => s.borrow_owner().data.len(),
                        _ => 0,
                    });
                    images.push(card);
                    sliced.push(proto);
                }
                Ok(Thumbs {
                    images,
                    sliced,
                    encoded_bytes,
                    preview_source: preview_source.expect("count > 0"),
                    encode_ms: t.elapsed().as_millis(),
                    worker_thread: thread::current().name().unwrap_or("?").to_string(),
                })
            })();
            let _ = tx.send(result);
        })?;
    let result = rx.recv().map_err(io::Error::other)?;
    handle.join().map_err(|_| io::Error::other("wątek kodujący spanikował"))?;
    result
}

// ---------------------------------------------------------------------------
// Wiadomości i układ
// ---------------------------------------------------------------------------

struct Message {
    nick: String,
    color: Color,
    text: Vec<String>,
    thumb: Option<usize>,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn make_messages(count: usize, thumb_every: usize, thumb_count: usize) -> Vec<Message> {
    const NICKS: [&str; 8] = ["Kasztan", "zbyszek_92", "Mamut", "ladybug", "Gruby", "kotek", "Wojtas", "rycerz"];
    const COLORS: [Color; 6] = [
        Color::LightRed, Color::LightGreen, Color::LightYellow, Color::LightBlue,
        Color::LightMagenta, Color::LightCyan,
    ];
    const WORDS: [&str; 16] = [
        "no", "i", "co", "teraz", "dawaj", "ale", "akcja", "serio", "chyba", "żart", "gramy", "dalej",
        "stream", "patrzcie", "zaraz", "pięknie",
    ];
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut next_thumb = 0;
    (0..count)
        .map(|i| {
            let n = rng.below(NICKS.len());
            let words = 3 + rng.below(if i % 4 == 0 { 40 } else { 10 });
            let thumb = (i % thumb_every == thumb_every - 1).then(|| {
                next_thumb += 1;
                (next_thumb - 1) % thumb_count
            });
            Message {
                nick: NICKS[n].to_string(),
                color: COLORS[n % COLORS.len()],
                text: (0..words).map(|_| WORDS[rng.below(WORDS.len())].to_string()).collect(),
                thumb,
            }
        })
        .collect()
}

#[derive(Debug, Clone)]
enum VisualRow {
    Text(Vec<(u16, String, Style)>),
    /// Wiersz `row` (0..6) miniatury `thumb`.
    Thumb { thumb: usize, row: u16 },
}

fn layout(messages: &[Message], width: u16) -> Vec<VisualRow> {
    let mut rows = Vec::new();
    for msg in messages {
        let nick = format!("{}:", msg.nick);
        let mut x = nick.chars().count() as u16;
        let mut row = vec![(0, nick, Style::default().fg(msg.color).add_modifier(Modifier::BOLD))];
        for word in &msg.text {
            let w = word.chars().count() as u16;
            if x + 1 + w > width {
                rows.push(VisualRow::Text(std::mem::take(&mut row)));
                x = 2;
            } else {
                x += 1;
            }
            row.push((x, word.clone(), Style::default()));
            x += w;
        }
        rows.push(VisualRow::Text(row));
        if let Some(thumb) = msg.thumb {
            rows.extend((0..THUMB_ROWS).map(|row| VisualRow::Thumb { thumb, row }));
        }
    }
    rows
}

/// Położenie miniatury względem obszaru czatu: y (może być ujemne) i liczba wierszy ukrytych
/// u góry (`skip`) i u dołu (`drop`).
#[derive(Debug, Clone, Copy)]
struct ThumbPlacement {
    thumb: usize,
    y: i16,
    skip: u16,
    drop: u16,
}

fn visible_thumbs(rows: &[VisualRow], start: usize, end: usize, height: u16) -> Vec<ThumbPlacement> {
    let mut out: Vec<ThumbPlacement> = Vec::new();
    for (i, row) in rows[start..end].iter().enumerate() {
        if let VisualRow::Thumb { thumb, row } = row {
            let top = (start + i) as i32 - i32::from(*row);
            let y = (top - start as i32) as i16;
            if out.last().is_some_and(|p| p.y == y && p.thumb == *thumb) {
                continue;
            }
            let skip = (-y).max(0) as u16;
            let drop = (i32::from(y) + i32::from(THUMB_ROWS) - i32::from(height)).max(0) as u16;
            out.push(ThumbPlacement { thumb: *thumb, y, skip, drop });
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Widget listy wiadomości
// ---------------------------------------------------------------------------

struct ChatView<'a> {
    rows: &'a [VisualRow],
    scroll_from_bottom: usize,
    thumbs: &'a Thumbs,
    clip_mode: ClipMode,
    crop_cache: &'a HashMap<(usize, u16, u16), Protocol>,
}

impl ChatView<'_> {
    fn window(&self, height: u16) -> (usize, usize) {
        let end = self.rows.len().saturating_sub(self.scroll_from_bottom);
        (end.saturating_sub(height as usize), end)
    }
}

impl Widget for ChatView<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let (start, end) = self.window(area.height);
        for (dy, row) in self.rows[start..end].iter().enumerate() {
            let y = area.y + dy as u16;
            match row {
                VisualRow::Text(spans) => {
                    for (x, text, style) in spans {
                        buf.set_stringn(area.x + x, y, text, (area.width - x) as usize, *style);
                    }
                }
                VisualRow::Thumb { thumb, row } => {
                    // Etykieta wiersza w kolorze paska obrazka: przesunięcie widać jako niezgodność kolorów.
                    let [r, g, b] = ROW_COLORS[*row as usize];
                    let x = THUMB_INDENT + THUMB_COLS + 1;
                    if x < area.width {
                        buf.set_stringn(
                            area.x + x,
                            y,
                            format!("◀ wiersz {}/6 miniatury #{thumb}", row + 1),
                            (area.width - x) as usize,
                            Style::default().fg(Color::Rgb(r, g, b)),
                        );
                    }
                }
            }
        }
        for p in visible_thumbs(self.rows, start, end, area.height) {
            match self.clip_mode {
                ClipMode::Sliced => {
                    SlicedImage::new(&self.thumbs.sliced[p.thumb], SignedPosition::from((THUMB_INDENT as i16, p.y)))
                        .render(area, buf);
                }
                ClipMode::Crop => {
                    let Some(proto) = self.crop_cache.get(&(p.thumb, p.skip, p.drop)) else { continue };
                    let rect = Rect::new(
                        area.x + THUMB_INDENT,
                        area.y + p.y.max(0) as u16,
                        THUMB_COLS,
                        THUMB_ROWS - p.skip - p.drop,
                    );
                    Image::new(proto).render(rect, buf);
                }
            }
        }
    }
}

/// Tryb `Crop`: przycina obrazek do widocznych wierszy i koduje go raz na (miniatura, skip, drop).
fn ensure_crops(
    cache: &mut HashMap<(usize, u16, u16), Protocol>,
    picker: &Picker,
    thumbs: &Thumbs,
    placements: &[ThumbPlacement],
) -> io::Result<Duration> {
    let t = Instant::now();
    let row_px = u32::from(picker.font_size().height);
    for p in placements {
        let key = (p.thumb, p.skip, p.drop);
        if cache.contains_key(&key) {
            continue;
        }
        let visible = THUMB_ROWS - p.skip - p.drop;
        let img = thumbs.images[p.thumb].crop_imm(0, u32::from(p.skip) * row_px, 260, u32::from(visible) * row_px);
        let proto = picker
            .new_protocol(img, Size::new(THUMB_COLS, visible), Resize::Fit(None))
            .map_err(|e| io::Error::other(e.to_string()))?;
        cache.insert(key, proto);
    }
    Ok(t.elapsed())
}

// ---------------------------------------------------------------------------
// Licznik bajtów
// ---------------------------------------------------------------------------

struct CountingWriter<W: Write> {
    inner: W,
    bytes: Rc<Cell<u64>>,
}

impl<W: Write> Write for CountingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.bytes.set(self.bytes.get() + n as u64);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn proc_status_kb(field: &str) -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    status.lines().find(|l| l.starts_with(field))?.split_whitespace().nth(1)?.parse().ok()
}

// ---------------------------------------------------------------------------
// Picker
// ---------------------------------------------------------------------------

fn build_picker(args: &Args) -> (Picker, String) {
    match args.protocol {
        ProtocolChoice::Auto => match Picker::from_query_stdio() {
            Ok(p) => {
                let info = format!("picker=query proto={:?}", p.protocol_type());
                (p, info)
            }
            Err(e) => (manual_picker(args.font, ProtocolType::Sixel), format!("picker=query_failed({e})")),
        },
        ProtocolChoice::Sixel => (manual_picker(args.font, ProtocolType::Sixel), String::from("picker=manual")),
        ProtocolChoice::Halfblocks => {
            (manual_picker(args.font, ProtocolType::Halfblocks), String::from("picker=manual"))
        }
    }
}

fn manual_picker(font: (u16, u16), protocol: ProtocolType) -> Picker {
    #[allow(deprecated)]
    let mut picker = Picker::from_fontsize(FontSize::new(font.0, font.1));
    picker.set_protocol_type(protocol);
    picker
}

// ---------------------------------------------------------------------------
// Program
// ---------------------------------------------------------------------------

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let result = if args.badges { run_badges(&args) } else { run(&args) };
    if let Err(e) = result {
        let _ = restore_terminal();
        eprintln!("błąd: {e}");
        std::process::exit(1);
    }
}

fn restore_terminal() -> io::Result<()> {
    disable_raw_mode()?;
    execute!(io::stdout(), LeaveAlternateScreen, Show)
}

type Term = Terminal<CrosstermBackend<CountingWriter<BufWriter<io::Stdout>>>>;

fn new_terminal(bytes: &Rc<Cell<u64>>) -> io::Result<Term> {
    let writer = CountingWriter {
        inner: BufWriter::with_capacity(512 * 1024, io::stdout()),
        bytes: Rc::clone(bytes),
    };
    enable_raw_mode()?;
    execute!(io::stdout(), EnterAlternateScreen, Hide)?;
    Terminal::new(CrosstermBackend::new(writer))
}

/// Stan widoku zależny od rozmiaru — przeliczany przy (symulowanym lub prawdziwym) `Resize`.
struct ViewState {
    view: Rect,
    rows: Vec<VisualRow>,
    max_scroll: usize,
}

impl ViewState {
    fn new(messages: &[Message], view: Rect) -> Self {
        let rows = layout(messages, view.width);
        let max_scroll = rows.len().saturating_sub(view.height.saturating_sub(1) as usize);
        Self { view, rows, max_scroll }
    }
    fn chat_area(&self) -> Rect {
        Rect::new(self.view.x, self.view.y, self.view.width, self.view.height.saturating_sub(1))
    }
}

/// Wspólna ścieżka obsługi `Resize` (prawdziwego i symulowanego `--shrink-after-ms`):
/// opcjonalne `terminal.clear()` (to samo robi `autoresize` ratatui) + nowy układ + korekta przewinięcia.
fn on_resize(
    terminal: &mut Term,
    state: &mut ViewState,
    messages: &[Message],
    scroll: &mut usize,
    view: Rect,
    clear: bool,
) -> io::Result<()> {
    if clear {
        terminal.clear()?;
    }
    *state = ViewState::new(messages, view);
    *scroll = (*scroll).min(state.max_scroll);
    Ok(())
}

#[derive(Default)]
struct FrameStats {
    times: Vec<Duration>,
    bytes: Vec<u64>,
    thumbs: Vec<usize>,
}

impl FrameStats {
    fn summary(&self) -> String {
        if self.times.is_empty() {
            return String::from("scroll_frames=0");
        }
        let n = self.times.len() as f64;
        let avg_ms = self.times.iter().map(|d| d.as_secs_f64() * 1000.0).sum::<f64>() / n;
        let max_ms = self.times.iter().map(|d| d.as_secs_f64() * 1000.0).fold(0.0, f64::max);
        let avg_b = self.bytes.iter().sum::<u64>() as f64 / n;
        let max_b = self.bytes.iter().copied().max().unwrap_or(0);
        let avg_t = self.thumbs.iter().sum::<usize>() as f64 / n;
        let max_t = self.thumbs.iter().copied().max().unwrap_or(0);
        // Bajty na klatkę z dokładnie 6 widocznymi miniaturami (jeśli takie były).
        let six: Vec<u64> = self.thumbs.iter().zip(&self.bytes).filter(|(t, _)| **t == 6).map(|(_, b)| *b).collect();
        let six_avg = if six.is_empty() { 0 } else { six.iter().sum::<u64>() / six.len() as u64 };
        format!(
            "scroll_frames={} frame_avg_ms={avg_ms:.2} frame_max_ms={max_ms:.2} frame_avg_bytes={avg_b:.0} \
             frame_max_bytes={max_b} visible_thumbs_avg={avg_t:.2} visible_thumbs_max={max_t} \
             frames_with_6_thumbs={} bytes_avg_with_6_thumbs={six_avg}",
            self.times.len(),
            six.len()
        )
    }
}

/// Docelowe przewinięcie dla `--clip-top K` / `--clip-bottom K` — pierwsze (najbliższe dołu),
/// przy którym jakaś miniatura jest przycięta dokładnie o K wierszy, ale co najmniej 3 kroki od dołu.
fn target_scroll(state: &ViewState, clip_top: Option<u16>, clip_bottom: Option<u16>) -> Option<usize> {
    let height = state.chat_area().height as usize;
    (3..=state.max_scroll).find(|&s| {
        let end = state.rows.len() - s;
        let start = end.saturating_sub(height);
        visible_thumbs(&state.rows, start, end, height as u16).iter().any(|p| {
            clip_top.is_some_and(|k| p.skip == k && p.drop == 0) || clip_bottom.is_some_and(|k| p.drop == k && p.skip == 0)
        })
    })
}

enum Phase {
    Chat,
    Preview(Protocol),
}

fn run(args: &Args) -> io::Result<()> {
    let started = Instant::now();
    let (picker, picker_info) = build_picker(args);
    let thumbs = encode_thumbs_in_worker(&picker, &args.assets, 12)?;
    let messages = make_messages(args.message_count, args.thumb_every, thumbs.sliced.len());

    let bytes = Rc::new(Cell::new(0u64));
    let mut terminal = new_terminal(&bytes)?;
    let full = Rect::from((ratatui::layout::Position::ORIGIN, terminal.size()?));
    let mut state = ViewState::new(&messages, full);
    let mut crop_cache: HashMap<(usize, u16, u16), Protocol> = HashMap::new();
    let mut crop_time = Duration::ZERO;
    let mut scroll = 0usize;
    let mut phase = Phase::Chat;
    let mut events: Vec<String> = Vec::new();

    // Plan przewijania.
    let plan: Vec<isize> = if args.clip_top.is_some() || args.clip_bottom.is_some() {
        let target = target_scroll(&state, args.clip_top, args.clip_bottom)
            .ok_or_else(|| io::Error::other("brak położenia z żądanym przycięciem"))?;
        vec![1; target]
    } else {
        let mut p = vec![args.step_rows as isize; args.scroll_steps as usize];
        if !args.no_return {
            p.extend(std::iter::repeat_n(-(args.step_rows as isize), args.scroll_steps as usize));
        }
        p
    };

    let mut draw = |terminal: &mut Term,
                    state: &ViewState,
                    scroll: usize,
                    phase: &Phase,
                    note: &str,
                    crop_cache: &mut HashMap<(usize, u16, u16), Protocol>|
     -> io::Result<(Duration, u64, usize, String)> {
        let chat = state.chat_area();
        let (start, end) = {
            let end = state.rows.len().saturating_sub(scroll);
            (end.saturating_sub(chat.height as usize), end)
        };
        let placements = visible_thumbs(&state.rows, start, end, chat.height);
        if args.clip_mode == ClipMode::Crop {
            crop_time += ensure_crops(crop_cache, &picker, &thumbs, &placements)?;
        }
        let clips: String = placements
            .iter()
            .map(|p| format!("#{}:{}/{}", p.thumb, p.skip, p.drop))
            .collect::<Vec<_>>()
            .join(" ");
        let before = bytes.get();
        let t = Instant::now();
        terminal.draw(|f| {
            match phase {
                Phase::Chat => {
                    f.render_widget(
                        ChatView {
                            rows: &state.rows,
                            scroll_from_bottom: scroll,
                            thumbs: &thumbs,
                            clip_mode: args.clip_mode,
                            crop_cache,
                        },
                        chat,
                    );
                    let status = format!(
                        " thumb-spike {} | {:?} | przewinięcie {scroll}/{} | miniatury skip/drop: {clips} | {note} ",
                        args.label, args.clip_mode, state.max_scroll
                    );
                    f.buffer_mut().set_stringn(
                        state.view.x,
                        state.view.bottom() - 1,
                        format!("{status:<width$}", width = state.view.width as usize),
                        state.view.width as usize,
                        Style::default().fg(Color::Black).bg(Color::Gray),
                    );
                }
                Phase::Preview(proto) => {
                    let block = Block::default()
                        .borders(Borders::ALL)
                        .title(" Podgląd miniatury #0 (pełny ekran) — Esc zamyka ")
                        .style(Style::default().bg(Color::Black));
                    let inner = block.inner(state.view);
                    f.render_widget(block, state.view);
                    let size = proto.size();
                    let rect = Rect::new(
                        inner.x + inner.width.saturating_sub(size.width) / 2,
                        inner.y + inner.height.saturating_sub(size.height) / 2,
                        size.width.min(inner.width),
                        size.height.min(inner.height),
                    );
                    f.render_widget(Image::new(proto), rect);
                }
            }
        })?;
        Ok((t.elapsed(), bytes.get() - before, placements.len(), clips))
    };

    let (first_ms, first_bytes, first_thumbs, _) = draw(&mut terminal, &state, scroll, &phase, "start", &mut crop_cache)?;
    let mut stats = FrameStats::default();
    let mut quit = false;
    let mut last_clips = String::new();

    for (i, delta) in plan.iter().enumerate() {
        match wait_events(Instant::now() + Duration::from_millis(args.step_ms))? {
            Wait::Quit => {
                quit = true;
                break;
            }
            Wait::Resize(w, h) => {
                on_resize(&mut terminal, &mut state, &messages, &mut scroll, Rect::new(0, 0, w, h), true)?;
                events.push(format!("real_resize={w}x{h}"));
            }
            Wait::Timeout => {}
        }
        scroll = (scroll as isize + delta).clamp(0, state.max_scroll as isize) as usize;
        let note = format!("krok {}/{}", i + 1, plan.len());
        let (d, b, n, clips) = draw(&mut terminal, &state, scroll, &phase, &note, &mut crop_cache)?;
        stats.times.push(d);
        stats.bytes.push(b);
        stats.thumbs.push(n);
        last_clips = clips;
    }

    // Kolejne zdarzenia na osi czasu (od startu programu).
    let mut timeline: Vec<(u64, &str)> = Vec::new();
    if let Some(t) = args.shrink_after_ms {
        timeline.push((t, "shrink"));
    }
    if let Some(t) = args.preview_at_ms {
        timeline.push((t, "preview_open"));
    }
    if let Some(t) = args.preview_close_ms {
        timeline.push((t, "preview_close"));
    }
    timeline.sort_by_key(|(t, _)| *t);
    timeline.push((args.exit_after_ms, "exit"));

    for (at, what) in timeline {
        if quit {
            break;
        }
        let until = started + Duration::from_millis(at);
        loop {
            match wait_events(until)? {
                Wait::Quit => {
                    quit = true;
                    break;
                }
                Wait::Resize(w, h) => {
                    on_resize(&mut terminal, &mut state, &messages, &mut scroll, Rect::new(0, 0, w, h), true)?;
                    let (_, b, _, _) = draw(&mut terminal, &state, scroll, &phase, "resize", &mut crop_cache)?;
                    events.push(format!("real_resize={w}x{h} bytes={b}"));
                }
                Wait::Timeout => break,
            }
        }
        if quit {
            break;
        }
        let (d, b, _, _) = match what {
            "shrink" => {
                let view = Rect::new(0, 0, full.width / 2, full.height / 2);
                on_resize(&mut terminal, &mut state, &messages, &mut scroll, view, args.resize_clear)?;
                draw(&mut terminal, &state, scroll, &phase, "po shrink", &mut crop_cache)?
            }
            "preview_open" => {
                let inner = Block::default().borders(Borders::ALL).inner(state.view);
                let t = Instant::now();
                let proto = picker
                    .new_protocol(thumbs.preview_source.clone(), inner.as_size(), Resize::Fit(None))
                    .map_err(|e| io::Error::other(e.to_string()))?;
                events.push(format!("preview_encode_ms={}", t.elapsed().as_millis()));
                phase = Phase::Preview(proto);
                draw(&mut terminal, &state, scroll, &phase, "podgląd", &mut crop_cache)?
            }
            "preview_close" => {
                phase = Phase::Chat;
                draw(&mut terminal, &state, scroll, &phase, "po podglądzie", &mut crop_cache)?
            }
            _ => break,
        };
        events.push(format!("{what}_frame_ms={:.2} {what}_bytes={b}", d.as_secs_f64() * 1000.0));
    }

    drop(terminal);
    restore_terminal()?;

    let report = format!(
        "[{label}] {picker_info} font={fw}x{fh} term={tw}x{th} clip_mode={cm:?} encoder_thread={wt} \
         thumbs={nt} thumb_encoded_bytes={eb:?} encode_ms={em} crop_cache={cc} crop_encode_ms={ct} \
         messages={nm} rows={nr} plan={np} first_frame_ms={ff:.2} first_frame_bytes={first_bytes} \
         first_frame_thumbs={first_thumbs} {stats} last_clips=[{last_clips}] events=[{ev}] \
         VmHWM_kb={hwm} quit_by_key={quit}\n",
        label = args.label,
        fw = picker.font_size().width,
        fh = picker.font_size().height,
        tw = full.width,
        th = full.height,
        cm = args.clip_mode,
        wt = thumbs.worker_thread,
        nt = thumbs.sliced.len(),
        eb = thumbs.encoded_bytes,
        em = thumbs.encode_ms,
        cc = crop_cache.len(),
        ct = crop_time.as_millis(),
        nm = messages.len(),
        nr = state.rows.len(),
        np = plan.len(),
        ff = first_ms.as_secs_f64() * 1000.0,
        stats = stats.summary(),
        ev = events.join(" "),
        hwm = proc_status_kb("VmHWM:").unwrap_or(0),
    );
    write_metrics(args, &report)
}

fn write_metrics(args: &Args, report: &str) -> io::Result<()> {
    eprint!("{report}");
    if let Some(parent) = args.metrics_file.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&args.metrics_file)?
        .write_all(report.as_bytes())
}

// ---------------------------------------------------------------------------
// (e) Znaki odznak
// ---------------------------------------------------------------------------

/// Kandydaci z briefu (bez i z VS16) oraz kilka zapasowych.
const BADGE_CANDIDATES: [&str; 22] = [
    "⚔", "⚔\u{FE0F}", "◆", "◆\u{FE0F}", "★", "★\u{FE0F}", "✚", "✚\u{FE0F}", "♦", "♦\u{FE0F}", "●",
    "●\u{FE0F}", "✦", "■", "▲", "♠", "♣", "♥", "☆", "✓", "§", "†",
];

fn run_badges(args: &Args) -> io::Result<()> {
    let bytes = Rc::new(Cell::new(0u64));
    let mut terminal = new_terminal(&bytes)?;
    // Kolumny: ratatui (szerokość wg unicode-width) od 14, surowy zapis (sam terminal decyduje) od 50.
    const RATATUI_X: u16 = 14;
    const RAW_X: u16 = 50;
    let ruler: String = (0..90).map(|i| char::from(b'0' + (i % 10) as u8)).collect();
    let tens: String = (0..90).map(|i| if i % 10 == 0 { char::from(b'0' + (i / 10) as u8) } else { ' ' }).collect();
    terminal.draw(|f| {
        let buf = f.buffer_mut();
        let dim = Style::default().fg(Color::DarkGray);
        buf.set_string(0, 0, "odznaki: kolumna 14 = ratatui, kolumna 50 = surowy Print; '|' powinna być w kol. 18 / 54", Style::default());
        buf.set_string(0, 1, &tens, dim);
        buf.set_string(0, 2, &ruler, dim);
        buf.set_string(0, 3, "ASCII", Style::default());
        buf.set_string(RATATUI_X, 3, "Xabc|tekst", Style::default());
        for (i, c) in BADGE_CANDIDATES.iter().enumerate() {
            let y = 4 + i as u16;
            let cps: Vec<String> = c.chars().map(|ch| format!("{:X}", ch as u32)).collect();
            let uw = Line::from(*c).width();
            buf.set_string(0, y, format!("{} uw={uw}", cps.join("+")), dim);
            buf.set_string(RATATUI_X, y, format!("{c}abc|tekst"), Style::default().fg(Color::LightYellow));
        }
    })?;
    // Surowy zapis po klatce ratatui: kursor ustawiony raz na początek, dalej terminal sam przesuwa.
    {
        let w = terminal.backend_mut();
        queue!(w, MoveTo(RAW_X, 3), Print("Xabc|tekst"))?;
        for (i, c) in BADGE_CANDIDATES.iter().enumerate() {
            queue!(w, MoveTo(RAW_X, 4 + i as u16), Print(format!("{c}abc|tekst")))?;
        }
        w.flush()?;
    }
    let _ = wait_events(Instant::now() + Duration::from_millis(args.exit_after_ms))?;
    drop(terminal);
    restore_terminal()?;
    let widths: Vec<String> =
        BADGE_CANDIDATES.iter().map(|c| format!("{}={}", c.escape_unicode(), Line::from(*c).width())).collect();
    write_metrics(args, &format!("[{}] badges unicode_width: {}\n", args.label, widths.join(" ")))
}

// ---------------------------------------------------------------------------
// Zdarzenia
// ---------------------------------------------------------------------------

enum Wait {
    Timeout,
    Quit,
    Resize(u16, u16),
}

/// Czeka do `until`; przerywa na `q`/Esc albo prawdziwe zdarzenie `Resize`.
fn wait_events(until: Instant) -> io::Result<Wait> {
    loop {
        let now = Instant::now();
        if now >= until {
            return Ok(Wait::Timeout);
        }
        if event::poll(until - now)? {
            match event::read()? {
                Event::Key(k) if matches!(k.code, KeyCode::Char('q') | KeyCode::Esc) => return Ok(Wait::Quit),
                Event::Resize(w, h) => return Ok(Wait::Resize(w, h)),
                _ => {}
            }
        }
    }
}
