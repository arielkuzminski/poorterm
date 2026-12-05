//! Prototyp do researchu 08: przewijana lista wiadomości czatu z emotkami Sixel
//! w linii tekstu (ratatui + ratatui-image). Tryb automatyczny: program sam przewija
//! listę, kończy pracę po zadanym czasie i dopisuje pomiary do pliku.
//!
//! Przykład:
//!   sixel-scroll --scroll-steps 20 --step-ms 120 --exit-after-ms 9000 --label c

use std::{
    cell::Cell,
    fs,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use image::{DynamicImage, ImageBuffer, Rgba, imageops::FilterType};
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    buffer::Buffer,
    crossterm::{
        cursor::{Hide, Show},
        event::{self, Event, KeyCode},
        execute,
        terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
    },
    layout::{Rect, Size},
    style::{Color, Modifier, Style},
    widgets::Widget,
};
use ratatui_image::{
    FontSize, Image, Resize,
    picker::{Picker, ProtocolType},
    protocol::Protocol,
};

/// Szerokość emotki w kolumnach (komórka 10×20 px → emotka 20 px szerokości).
const EMOTE_COLS: u16 = 2;

// ---------------------------------------------------------------------------
// Argumenty
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
enum ProtocolChoice {
    /// Zapytanie terminala (`Picker::from_query_stdio`).
    Auto,
    /// Sixel i rozmiar komórki ustawione ręcznie, bez zapytania.
    Sixel,
    Halfblocks,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum RepaintMode {
    /// Zwykły diff ratatui (tylko zmienione komórki).
    Diff,
    /// `terminal.clear()` przed każdą klatką przewijania (pełne przerysowanie).
    Full,
}

#[derive(Debug, Clone)]
struct Args {
    scroll_steps: u32,
    step_ms: u64,
    step_rows: usize,
    exit_after_ms: u64,
    no_return: bool,
    emote_count: usize,
    message_count: usize,
    emote_px: u32,
    protocol: ProtocolChoice,
    font: (u16, u16),
    repaint: RepaintMode,
    assets: PathBuf,
    metrics_file: PathBuf,
    label: String,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            scroll_steps: 20,
            step_ms: 120,
            step_rows: 1,
            exit_after_ms: 10_000,
            no_return: false,
            emote_count: 50,
            message_count: 100,
            emote_px: 18,
            protocol: ProtocolChoice::Auto,
            font: (10, 20),
            repaint: RepaintMode::Diff,
            assets: PathBuf::from("assets/emotes"),
            metrics_file: PathBuf::from("cache/proto-metrics.txt"),
            label: String::from("run"),
        }
    }
}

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
            "--emotes" => args.emote_count = num(&value()?)?,
            "--messages" => args.message_count = num(&value()?)?,
            "--emote-px" => args.emote_px = num(&value()?)?,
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
            "--repaint" => {
                args.repaint = match value()?.as_str() {
                    "diff" => RepaintMode::Diff,
                    "full" => RepaintMode::Full,
                    other => return Err(format!("nieznany tryb: {other}")),
                }
            }
            "--assets" => args.assets = PathBuf::from(value()?),
            "--metrics-file" => args.metrics_file = PathBuf::from(value()?),
            "--label" => args.label = value()?,
            "-h" | "--help" => {
                return Err(String::from(
                    "sixel-scroll [--scroll-steps N] [--step-ms M] [--step-rows K] \
                     [--exit-after-ms T] [--no-return] [--emotes N] [--messages N] \
                     [--emote-px P] [--protocol auto|sixel|halfblocks] [--font WxH] \
                     [--repaint diff|full] [--assets DIR] [--metrics-file PATH] [--label S]",
                ));
            }
            other => return Err(format!("nieznany argument: {other}")),
        }
    }
    Ok(args)
}

fn num<T: std::str::FromStr>(s: &str) -> Result<T, String> {
    s.parse().map_err(|_| format!("niepoprawna liczba: {s}"))
}

// ---------------------------------------------------------------------------
// Emotki: ładowanie, skalowanie i pamięć podręczna zakodowanych obrazków
// ---------------------------------------------------------------------------

struct EmoteCache {
    /// Zakodowany obrazek (np. gotowy ciąg Sixel) — skalowany i kodowany tylko raz.
    protocols: Vec<Protocol>,
    encoded_bytes: usize,
}

fn load_emotes(dir: &Path, count: usize, picker: &Picker, emote_px: u32) -> io::Result<EmoteCache> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|ext| ext == "png"))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(io::Error::other(format!("brak plików PNG w {}", dir.display())));
    }
    let count = count.min(files.len());
    let font = picker.font_size();
    let cell_w = u32::from(font.width) * u32::from(EMOTE_COLS);
    let cell_h = u32::from(font.height);
    let px = emote_px.min(cell_w).min(cell_h);

    let mut protocols = Vec::with_capacity(count);
    let mut encoded_bytes = 0;
    for i in 0..count {
        // Równomierny wybór z posortowanej listy, żeby trafić też w animowane (APNG).
        let path = &files[i * files.len() / count];
        // Dla APNG dekoder zwraca obraz domyślny (pierwszą klatkę) — w prototypie wystarczy.
        let img = image::open(path).map_err(io::Error::other)?;
        let scaled = img.resize(px, px, FilterType::Lanczos3).to_rgba8();
        // Płótno: pełna szerokość 2 kolumn, wysokość `px` (np. 18 px = dokładnie 3 pasy Sixel),
        // obrazek wyśrodkowany w poziomie. Przezroczyste tło.
        let mut canvas: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_pixel(cell_w, px, Rgba([0, 0, 0, 0]));
        let off_x = (cell_w - scaled.width()) / 2;
        image::imageops::overlay(&mut canvas, &scaled, i64::from(off_x), 0);
        let protocol = picker
            .new_protocol(DynamicImage::ImageRgba8(canvas), Size::new(EMOTE_COLS, 1), Resize::Fit(None))
            .map_err(|e| io::Error::other(format!("{}: {e}", path.display())))?;
        if let Protocol::Sixel(s) = &protocol {
            encoded_bytes += s.data.len();
        }
        protocols.push(protocol);
    }
    Ok(EmoteCache { protocols, encoded_bytes })
}

// ---------------------------------------------------------------------------
// Syntetyczne wiadomości i układ (zawijanie z emotkami w linii)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum Token {
    Word(String),
    Emote(usize),
}

struct Message {
    nick: String,
    color: Color,
    tokens: Vec<Token>,
}

/// Prosty deterministyczny generator (xorshift64) — bez zależności od `rand`.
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

fn make_messages(count: usize, emote_count: usize) -> Vec<Message> {
    const NICKS: [&str; 10] = [
        "Kasztan", "zbyszek_92", "Mamut", "ladybug", "Gruby", "kotek", "Wojtas", "MarianPL",
        "rycerz", "zielony",
    ];
    const COLORS: [Color; 8] = [
        Color::LightRed, Color::LightGreen, Color::LightYellow, Color::LightBlue,
        Color::LightMagenta, Color::LightCyan, Color::Rgb(255, 160, 60), Color::Rgb(180, 140, 255),
    ];
    const WORDS: [&str; 24] = [
        "no", "i", "co", "teraz", "dawaj", "ale", "akcja", "serio", "chyba", "żart", "gramy",
        "dalej", "stream", "dzisiaj", "jutro", "wszyscy", "patrzcie", "szybko", "który", "łoś",
        "zaraz", "będzie", "pięknie", "ćwiczenia",
    ];
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut next_emote = 0usize;
    (0..count)
        .map(|i| {
            let n = rng.below(NICKS.len());
            let word_count = 3 + rng.below(if i % 7 == 0 { 30 } else { 12 });
            let mut tokens: Vec<Token> = (0..word_count)
                .map(|_| Token::Word(WORDS[rng.below(WORDS.len())].to_string()))
                .collect();
            // ~70% wiadomości ma 1–3 emotki; kolejne emotki krążą po całej puli,
            // żeby wszystkie `emote_count` trafiły na listę.
            if emote_count > 0 && rng.below(10) < 7 {
                for _ in 0..1 + rng.below(3) {
                    let pos = rng.below(tokens.len() + 1);
                    tokens.insert(pos, Token::Emote(next_emote % emote_count));
                    next_emote += 1;
                }
            }
            Message {
                nick: NICKS[n].to_string(),
                color: COLORS[n % COLORS.len()],
                tokens,
            }
        })
        .collect()
}

#[derive(Debug, Clone)]
enum Span {
    Text { x: u16, text: String, style: Style },
    Emote { x: u16, index: usize },
}

/// Jeden wiersz ekranu po zawinięciu wiadomości.
type VisualRow = Vec<Span>;

fn text_width(s: &str) -> u16 {
    // Wiadomości syntetyczne mają tylko znaki o szerokości 1.
    s.chars().count() as u16
}

/// Zawija wiadomości do szerokości `width`. Emotka to niepodzielny token o szerokości 2 kolumn.
fn layout(messages: &[Message], width: u16) -> Vec<VisualRow> {
    const INDENT: u16 = 2;
    let mut rows = Vec::new();
    for msg in messages {
        let mut row: VisualRow = Vec::new();
        let nick = format!("{}:", msg.nick);
        let mut x = text_width(&nick);
        row.push(Span::Text {
            x: 0,
            text: nick,
            style: Style::default().fg(msg.color).add_modifier(Modifier::BOLD),
        });
        for token in &msg.tokens {
            let w = match token {
                Token::Word(s) => text_width(s),
                Token::Emote(_) => EMOTE_COLS,
            };
            if x + 1 + w > width {
                rows.push(std::mem::take(&mut row));
                x = INDENT;
            } else {
                x += 1;
            }
            row.push(match token {
                Token::Word(s) => Span::Text { x, text: s.clone(), style: Style::default() },
                Token::Emote(i) => Span::Emote { x, index: *i },
            });
            x += w;
        }
        rows.push(row);
    }
    rows
}

// ---------------------------------------------------------------------------
// Widget listy wiadomości
// ---------------------------------------------------------------------------

struct ChatView<'a> {
    rows: &'a [VisualRow],
    /// Liczba wierszy przewiniętych w górę od dołu listy (0 = najnowsze na dole).
    scroll_from_bottom: usize,
    emotes: &'a EmoteCache,
}

impl Widget for ChatView<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let height = area.height as usize;
        let end = self.rows.len().saturating_sub(self.scroll_from_bottom);
        let start = end.saturating_sub(height);
        for (dy, row) in self.rows[start..end].iter().enumerate() {
            let y = area.y + dy as u16;
            for span in row {
                match span {
                    Span::Text { x, text, style } => {
                        buf.set_stringn(area.x + x, y, text, (area.width - x) as usize, *style);
                    }
                    Span::Emote { x, index } => {
                        if x + EMOTE_COLS > area.width {
                            continue;
                        }
                        // Komórki emotki zostają zarezerwowane: pierwsza niesie ciąg Sixel,
                        // druga ma `CellDiffOption::Skip` (ustawia to ratatui-image).
                        let rect = Rect::new(area.x + x, y, EMOTE_COLS, 1);
                        Image::new(&self.emotes.protocols[*index]).render(rect, buf);
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Licznik bajtów wysłanych do terminala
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

// ---------------------------------------------------------------------------
// Pomiary
// ---------------------------------------------------------------------------

fn proc_status_kb(field: &str) -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find(|l| l.starts_with(field))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

#[derive(Default)]
struct FrameStats {
    times: Vec<Duration>,
    bytes: Vec<u64>,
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
        format!(
            "scroll_frames={} frame_avg_ms={avg_ms:.2} frame_max_ms={max_ms:.2} \
             frame_avg_bytes={avg_b:.0} frame_max_bytes={max_b}",
            self.times.len()
        )
    }
}

// ---------------------------------------------------------------------------
// Program
// ---------------------------------------------------------------------------

fn build_picker(args: &Args) -> (Picker, String) {
    match args.protocol {
        ProtocolChoice::Auto => {
            let t = Instant::now();
            match Picker::from_query_stdio() {
                Ok(p) => {
                    let info = format!(
                        "picker=query query_ms={} detected_protocol={:?} detected_font={}x{} caps={:?}",
                        t.elapsed().as_millis(),
                        p.protocol_type(),
                        p.font_size().width,
                        p.font_size().height,
                        p.capabilities()
                    );
                    (p, info)
                }
                Err(e) => {
                    let p = manual_picker(args.font, ProtocolType::Sixel);
                    (p, format!("picker=query_failed({e}) fallback=sixel_manual"))
                }
            }
        }
        ProtocolChoice::Sixel => (
            manual_picker(args.font, ProtocolType::Sixel),
            String::from("picker=manual"),
        ),
        ProtocolChoice::Halfblocks => (
            manual_picker(args.font, ProtocolType::Halfblocks),
            String::from("picker=manual"),
        ),
    }
}

/// Ręczne ustawienie protokołu i rozmiaru komórki (gdy zapytanie terminala zawiedzie).
fn manual_picker(font: (u16, u16), protocol: ProtocolType) -> Picker {
    #[allow(deprecated)]
    let mut picker = Picker::from_fontsize(FontSize::new(font.0, font.1));
    picker.set_protocol_type(protocol);
    picker
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    if let Err(e) = run(&args) {
        let _ = restore_terminal();
        eprintln!("błąd: {e}");
        std::process::exit(1);
    }
}

fn restore_terminal() -> io::Result<()> {
    disable_raw_mode()?;
    execute!(io::stdout(), LeaveAlternateScreen, Show)
}

fn run(args: &Args) -> io::Result<()> {
    let started = Instant::now();
    let rss_start = proc_status_kb("VmRSS:").unwrap_or(0);

    // Zapytanie terminala musi być przed trybem surowym i przed czytaniem zdarzeń.
    let (picker, picker_info) = build_picker(args);

    let t_load = Instant::now();
    let emotes = load_emotes(&args.assets, args.emote_count, &picker, args.emote_px)?;
    let load_ms = t_load.elapsed().as_millis();

    let messages = make_messages(args.message_count, emotes.protocols.len());

    let bytes = Rc::new(Cell::new(0u64));
    let writer = CountingWriter {
        inner: BufWriter::with_capacity(256 * 1024, io::stdout()),
        bytes: Rc::clone(&bytes),
    };

    enable_raw_mode()?;
    execute!(io::stdout(), EnterAlternateScreen, Hide)?;
    // Bez `terminal.clear()` na starcie: ekran alternatywny jest pusty, a `clear()` pyta
    // terminal o pozycję kursora (DSR), co w pty bez odpowiedzi kończy się błędem.
    let mut terminal = Terminal::new(CrosstermBackend::new(writer))?;

    let size = terminal.size()?;
    let chat_height = size.height.saturating_sub(1);
    let rows = layout(&messages, size.width);
    let max_scroll = rows.len().saturating_sub(chat_height as usize);

    // Plan przewijania: N kroków w górę, potem (opcjonalnie) N kroków w dół.
    let mut plan: Vec<isize> = vec![args.step_rows as isize; args.scroll_steps as usize];
    if !args.no_return {
        plan.extend(std::iter::repeat_n(-(args.step_rows as isize), args.scroll_steps as usize));
    }

    let mut scroll = 0usize;
    let mut stats = FrameStats::default();
    let mut quit = false;

    let draw = |terminal: &mut Terminal<_>, scroll: usize, step: usize| -> io::Result<(Duration, u64)> {
        let before = bytes.get();
        let t = Instant::now();
        terminal.draw(|f| {
            let area = f.area();
            let chat = Rect::new(0, 0, area.width, chat_height);
            f.render_widget(ChatView { rows: &rows, scroll_from_bottom: scroll, emotes: &emotes }, chat);
            let status = format!(
                " sixel-scroll | {:?} {}x{} | krok {step}/{} | przewinięcie {scroll}/{max_scroll} | {} ",
                picker.protocol_type(),
                picker.font_size().width,
                picker.font_size().height,
                plan.len(),
                args.label,
            );
            f.buffer_mut().set_stringn(
                0,
                chat_height,
                format!("{status:<width$}", width = area.width as usize),
                area.width as usize,
                Style::default().fg(Color::Black).bg(Color::Gray),
            );
        })?;
        Ok((t.elapsed(), bytes.get() - before))
    };

    let (first_frame, first_frame_bytes) = draw(&mut terminal, scroll, 0)?;
    let first_frame_ms = first_frame.as_secs_f64() * 1000.0;

    let deadline = started + Duration::from_millis(args.exit_after_ms);
    for (i, delta) in plan.iter().enumerate() {
        if wait_or_quit(Instant::now() + Duration::from_millis(args.step_ms))? {
            quit = true;
            break;
        }
        scroll = (scroll as isize + delta).clamp(0, max_scroll as isize) as usize;
        if args.repaint == RepaintMode::Full {
            terminal.clear()?;
        }
        let (d, b) = draw(&mut terminal, scroll, i + 1)?;
        stats.times.push(d);
        stats.bytes.push(b);
    }
    let scroll_done_ms = started.elapsed().as_millis();
    if !quit {
        wait_or_quit(deadline)?;
    }

    drop(terminal);
    restore_terminal()?;

    let report = format!(
        "[{label}] {picker_info} protocol={proto:?} font={fw}x{fh} term={tw}x{th} repaint={rep:?} \
         emotes={ne} emote_px={epx} encoded_bytes={eb} load_ms={load_ms} messages={nm} rows={nr} \
         steps={ns} step_rows={sr} step_ms={sm} first_frame_ms={first_frame_ms:.2} \
         first_frame_bytes={first_frame_bytes} {stats} scroll_done_ms={scroll_done_ms} \
         rss_start_kb={rss_start} VmRSS_kb={rss} VmHWM_kb={hwm} quit_by_key={quit}\n",
        label = args.label,
        proto = picker.protocol_type(),
        fw = picker.font_size().width,
        fh = picker.font_size().height,
        tw = size.width,
        th = size.height,
        rep = args.repaint,
        ne = emotes.protocols.len(),
        epx = args.emote_px,
        eb = emotes.encoded_bytes,
        nm = messages.len(),
        nr = rows.len(),
        ns = plan.len(),
        sr = args.step_rows,
        sm = args.step_ms,
        stats = stats.summary(),
        rss = proc_status_kb("VmRSS:").unwrap_or(0),
        hwm = proc_status_kb("VmHWM:").unwrap_or(0),
    );
    eprint!("{report}");
    if let Some(parent) = args.metrics_file.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&args.metrics_file)?
        .write_all(report.as_bytes())?;
    Ok(())
}

/// Czeka do `until`, reagując na `q`/Esc. Zwraca `true`, gdy użytkownik przerwał.
fn wait_or_quit(until: Instant) -> io::Result<bool> {
    loop {
        let now = Instant::now();
        if now >= until {
            return Ok(false);
        }
        if event::poll(until - now)?
            && let Event::Key(k) = event::read()?
            && matches!(k.code, KeyCode::Char('q') | KeyCode::Esc)
        {
            return Ok(true);
        }
    }
}
