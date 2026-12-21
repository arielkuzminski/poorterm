//! Obrazki: dekodowanie z limitami, klatka reprezentatywna (APNG), skalowanie do komórek,
//! kodowanie do protokołu terminala i pamięć podręczna LRU po bajtach.

use std::{
    cell::Cell,
    collections::HashMap,
    fmt::Write as _,
    io::Cursor,
    time::{Duration, Instant},
};

use base64::Engine as _;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, Rgba, RgbaImage, imageops::FilterType};
use ratatui::layout::Size;
use ratatui_image::{
    Resize,
    picker::{Picker, ProtocolType},
    protocol::{Protocol, iterm2::Iterm2},
};

/// Rozmiar komórki terminala w pikselach `(szerokość, wysokość)`.
pub type FontSize = (u16, u16);

/// Maksymalna liczba klatek przeglądanych przy szukaniu widocznej klatki statycznej.
const MAX_FRAMES: usize = 120;
/// Maksymalna liczba zakodowanych klatek w jednej animacji (limit RAM).
const MAX_ANIM_FRAMES: usize = 48;
/// Minimalny odstęp między przerysowaniami animacji (50 ms = maks. 20 FPS, chroni pasmo terminala).
/// Klatki nie są pomijane przy kodowaniu (zachowują własne czasy); limit stosuje `next_change_in`.
const MIN_FRAME_MS: u64 = 50;
/// Domyślny czas klatki, gdy GIF/APNG/WebP podaje <= 10 ms (tak jak przeglądarki).
const DEFAULT_FRAME_MS: u64 = 100;
/// Próg opóźnienia (ms), poniżej którego przeglądarki podstawiają `DEFAULT_FRAME_MS`.
const BROWSER_MIN_DELAY_MS: u64 = 10;
/// Budżet kosztu animacji: szerokość × wysokość × liczba klatek (64 Mpx).
const MAX_ANIM_COST_PX: u64 = 64 * 1024 * 1024;
/// Górny limit opóźnienia pojedynczej klatki.
const MAX_FRAME_MS: u64 = 10_000;
/// Limit szacowanego rozmiaru jednej animowanej miniatury/podglądu (4 MiB).
const MAX_THUMB_ANIM_BYTES: usize = 4 * 1024 * 1024;
/// Limit szacowanego rozmiaru jednej animowanej emotki (512 KiB).
const MAX_EMOTE_ANIM_BYTES: usize = 512 * 1024;
/// Maksymalny bok obrazka wejściowego (px).
const MAX_DIM: u32 = 4096;
/// Maksymalna liczba pikseli obrazka wejściowego (4096 × 4096); RGBA to wtedy 64 MiB.
const MAX_PIXELS: u64 = 4096 * 4096;
/// Limit alokacji dekodera: 2× największy bufor RGBA (`MAX_PIXELS * 4`). Dekoder trzyma jednocześnie
/// płótno i bufor bieżącej klatki (GIF) albo bufor źródłowy i konwersję do RGBA, więc limit równy
/// jednemu buforowi dawałby fałszywe `TooLarge` dla poprawnych dużych obrazów.
const MAX_ALLOC: u64 = MAX_PIXELS * 4 * 2;

#[derive(Debug)]
pub enum MediaError {
    Decode(String),
    TooLarge,
    Empty,
}

impl std::fmt::Display for MediaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MediaError::Decode(e) => write!(f, "nie da się odczytać obrazka: {e}"),
            MediaError::TooLarge => write!(f, "obrazek za duży"),
            MediaError::Empty => write!(f, "pusty obrazek"),
        }
    }
}

fn limits() -> Limits {
    let mut l = Limits::default();
    l.max_image_width = Some(MAX_DIM);
    l.max_image_height = Some(MAX_DIM);
    l.max_alloc = Some(MAX_ALLOC);
    l
}

fn map_err(e: image::ImageError) -> MediaError {
    match e {
        image::ImageError::Limits(_) => MediaError::TooLarge,
        other => MediaError::Decode(other.to_string()),
    }
}

/// Wstępna weryfikacja wymiarów z nagłówka przed dekodowaniem (chroni też ścieżki animacji).
fn check_dimensions(bytes: &[u8]) -> Result<(ImageFormat, u32, u32), MediaError> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| MediaError::Decode(e.to_string()))?;
    let format = reader
        .format()
        .ok_or_else(|| MediaError::Decode(String::from("nieznany format obrazka")))?;
    reader.limits(limits());
    let (w, h) = reader.into_dimensions().map_err(map_err)?;
    if w == 0 || h == 0 {
        return Err(MediaError::Empty);
    }
    if w > MAX_DIM || h > MAX_DIM || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(MediaError::TooLarge);
    }
    Ok((format, w, h))
}

/// Dekoduje obrazek. APNG/GIF/animowany WebP → pierwsza klatka z widoczną treścią; inne → zwykły obraz.
pub fn decode_representative(bytes: &[u8]) -> Result<RgbaImage, MediaError> {
    if bytes.is_empty() {
        return Err(MediaError::Empty);
    }
    let (format, _, _) = check_dimensions(bytes)?;
    match format {
        ImageFormat::Png => {
            if let Ok(Some(img)) = decode_apng_frame(bytes) {
                return Ok(img);
            }
        }
        ImageFormat::Gif => match decode_gif_frame(bytes) {
            Ok(Some(img)) => return Ok(img),
            // Przekroczenie limitów nie może przejść do drugiej ścieżki dekodowania.
            Err(MediaError::TooLarge) => return Err(MediaError::TooLarge),
            _ => {}
        },
        ImageFormat::WebP => match decode_webp_frame(bytes) {
            Ok(Some(img)) => return Ok(img),
            Err(MediaError::TooLarge) => return Err(MediaError::TooLarge),
            _ => {}
        },
        _ => {}
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| MediaError::Decode(e.to_string()))?;
    reader.limits(limits());
    let img = reader.decode().map_err(map_err)?;
    Ok(img.into_rgba8())
}

/// Wybiera pierwszą klatkę z ≥ 5% nieprzezroczystych pikseli strumieniowo (bez trzymania wszystkich w RAM).
fn pick_frame_stream(
    frames: impl IntoIterator<Item = Result<image::Frame, image::ImageError>>,
) -> Result<Option<RgbaImage>, MediaError> {
    let mut best: Option<(usize, RgbaImage)> = None;
    for frame in frames.into_iter().take(MAX_FRAMES) {
        let img = frame.map_err(map_err)?.into_buffer();
        let (count, percent) = visible_stats(&img);
        if percent >= 5 {
            return Ok(Some(img));
        }
        if best.as_ref().is_none_or(|(c, _)| count > *c) {
            best = Some((count, img));
        }
    }
    Ok(best.map(|(_, img)| img))
}

/// Klatki APNG (lub jedna klatka zwykłego PNG) z limitami i wyborem strumieniowym.
fn decode_apng_frame(bytes: &[u8]) -> Result<Option<RgbaImage>, MediaError> {
    use image::{AnimationDecoder, codecs::png::PngDecoder};
    let decoder = PngDecoder::with_limits(Cursor::new(bytes), limits()).map_err(map_err)?;
    let apng = decoder.apng().map_err(map_err)?;
    pick_frame_stream(apng.into_frames())
}

/// Dekoder GIF z włączonymi limitami. `GifDecoder::new` ustawia `Limits::no_limits()`, a bufor
/// ramki jest alokowany wg wymiarów deskryptora ramki (nie ekranu logicznego), więc bez
/// `set_limits` mały plik może zażądać alokacji rzędu gigabajtów. Limity obejmują `reserve_buffer`
/// ramki i płótna w iteratorze klatek (`GifFrameIterator`).
fn gif_decoder(bytes: &[u8]) -> Result<image::codecs::gif::GifDecoder<Cursor<&[u8]>>, image::ImageError> {
    let mut decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes))?;
    decoder.set_limits(limits())?;
    Ok(decoder)
}

/// Dekoder animowanego WebP z włączonymi limitami (profilaktycznie, jak w `gif_decoder`).
fn webp_decoder(bytes: &[u8]) -> Result<image::codecs::webp::WebPDecoder<Cursor<&[u8]>>, image::ImageError> {
    let mut decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))?;
    decoder.set_limits(limits())?;
    Ok(decoder)
}

/// Klatki GIF z wyborem pierwszej widocznej klatki strumieniowo.
fn decode_gif_frame(bytes: &[u8]) -> Result<Option<RgbaImage>, MediaError> {
    use image::AnimationDecoder;
    let decoder = gif_decoder(bytes).map_err(map_err)?;
    pick_frame_stream(decoder.into_frames())
}

/// Klatki animowanego WebP z wyborem pierwszej widocznej klatki strumieniowo.
fn decode_webp_frame(bytes: &[u8]) -> Result<Option<RgbaImage>, MediaError> {
    use image::AnimationDecoder;
    let decoder = webp_decoder(bytes).map_err(map_err)?;
    if !decoder.has_animation() {
        return Ok(None);
    }
    pick_frame_stream(decoder.into_frames())
}

fn visible_stats(img: &RgbaImage) -> (usize, usize) {
    let total = img.pixels().len().max(1);
    let count = img.pixels().filter(|p| p[3] > 0).count();
    (count, count * 100 / total)
}

/// Pierwsza klatka z ≥ 5% nieprzezroczystych pikseli; inaczej klatka z ich największą liczbą.
pub fn pick_frame(frames: Vec<RgbaImage>) -> Option<RgbaImage> {
    let mut best: Option<(usize, RgbaImage)> = None;
    for img in frames {
        let (count, percent) = visible_stats(&img);
        if percent >= 5 {
            return Some(img);
        }
        if best.as_ref().is_none_or(|(c, _)| count > *c) {
            best = Some((count, img));
        }
    }
    best.map(|(_, img)| img)
}

/// Płótno emotki: `2·font.0` × `(font.1 - 2)` px (skaluje się poprawnie na Retina/HiDPI),
/// obrazek wyśrodkowany, tło przezroczyste.
pub fn emote_canvas(img: &RgbaImage, font: FontSize) -> RgbaImage {
    let canvas_w = u32::from(font.0.max(1)) * 2;
    let canvas_h = u32::from(font.1.saturating_sub(2)).max(1);
    let scale = (f64::from(canvas_h) / f64::from(img.height().max(1)))
        .min(f64::from(canvas_w) / f64::from(img.width().max(1)));
    let w = ((f64::from(img.width()) * scale).round() as u32).clamp(1, canvas_w);
    let h = ((f64::from(img.height()) * scale).round() as u32).clamp(1, canvas_h);
    let scaled = image::imageops::resize(img, w, h, FilterType::Lanczos3);
    let mut canvas = RgbaImage::from_pixel(canvas_w, canvas_h, Rgba([0, 0, 0, 0]));
    let off_x = (canvas_w - w) / 2;
    let off_y = (canvas_h - h) / 2;
    image::imageops::overlay(&mut canvas, &scaled, i64::from(off_x), i64::from(off_y));
    canvas
}

/// Rozmiar miniatury w komórkach: zachowuje proporcje, mieści się w `max_rows × max_cols`.
pub fn thumb_cells(w: u32, h: u32, font: FontSize, max_rows: u16, max_cols: u16) -> (u16, u16) {
    let (fw, fh) = (u32::from(font.0.max(1)), u32::from(font.1.max(1)));
    let max_w_px = u32::from(max_cols.max(1)) * fw;
    let max_h_px = u32::from(max_rows.max(1)) * fh;
    let scale = (f64::from(max_w_px) / f64::from(w.max(1))).min(f64::from(max_h_px) / f64::from(h.max(1)));
    let w_px = (f64::from(w) * scale).max(1.0);
    let h_px = (f64::from(h) * scale).max(1.0);
    let cols = ((w_px / f64::from(fw)).ceil() as u32).clamp(1, u32::from(max_cols.max(1)));
    let rows = ((h_px / f64::from(fh)).ceil() as u32).clamp(1, u32::from(max_rows.max(1)));
    (cols as u16, rows as u16)
}

/// Koduje obrazek do protokołu terminala (Kitty/iTerm2/Sixel/półbloki) o rozmiarze w komórkach.
pub fn encode(picker: &Picker, img: RgbaImage, cols: u16, rows: u16) -> Result<Protocol, String> {
    picker
        .new_protocol(DynamicImage::ImageRgba8(img), Size::new(cols, rows), Resize::Fit(None))
        .map_err(|e| e.to_string())
}

/// Cel kodowania obrazka lub animacji.
#[derive(Clone, Copy, Debug)]
pub enum EncodeTarget {
    Emote { font: FontSize },
    /// `density`: ile pikseli bitmapy przypada na piksel obrazka w naturalnym rozmiarze (1; w Orce 2,
    /// bo komórka jest tam nadpróbkowana, ADR-0018). Pozwala powiększyć mały obrazek tak, żeby
    /// zajął tyle samo miejsca co bez nadpróbkowania.
    Thumb { font: FontSize, max_rows: u16, max_cols: u16, density: u16 },
    Full { font: FontSize, max_rows: u16, max_cols: u16, density: u16 },
}

/// Zakodowany obrazek statyczny (1 klatka) lub animacja (klatki z czasami trwania).
pub struct AnimatedProtocol {
    frames: Vec<(Protocol, Duration)>,
    total: Duration,
    /// Szacowany rozmiar w RAM (bajty); używany przez budżet emotek w `ImageStore`.
    bytes: usize,
}

impl AnimatedProtocol {
    pub fn static_one(protocol: Protocol) -> Self {
        Self { frames: vec![(protocol, Duration::ZERO)], total: Duration::ZERO, bytes: 0 }
    }

    pub fn from_frames(frames: Vec<(Protocol, Duration)>) -> Self {
        debug_assert!(!frames.is_empty());
        let total = if frames.len() > 1 {
            frames.iter().map(|(_, d)| *d).sum()
        } else {
            Duration::ZERO
        };
        Self { frames, total, bytes: 0 }
    }

    /// Ustawia szacowany rozmiar w RAM (bajty).
    pub fn with_bytes(mut self, bytes: usize) -> Self {
        self.bytes = bytes;
        self
    }

    /// Szacowany rozmiar w RAM (0, gdy nieznany).
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1 && !self.total.is_zero()
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// Zwraca klatkę odpowiadającą czasowi `elapsed` od startu zegara animacji.
    pub fn frame_at(&self, elapsed: Duration) -> &Protocol {
        if !self.is_animated() {
            return &self.frames[0].0;
        }
        let total_ms = self.total.as_millis().max(1);
        let mut pos = elapsed.as_millis() % total_ms;
        for (proto, dur) in &self.frames {
            let d = dur.as_millis();
            if pos < d {
                return proto;
            }
            pos -= d;
        }
        &self.frames[0].0
    }

    /// Ile czasu zostało do zmiany klatki (`None` dla obrazka statycznego).
    pub fn next_change_in(&self, elapsed: Duration) -> Option<Duration> {
        if !self.is_animated() {
            return None;
        }
        let total_ms = self.total.as_millis().max(1);
        let mut pos = elapsed.as_millis() % total_ms;
        for (_, dur) in &self.frames {
            let d = dur.as_millis();
            if pos < d {
                // Nie przerysowujemy częściej niż co `MIN_FRAME_MS` (pasmo terminala); klatki są wybierane
                // wg czasu (`frame_at`), więc szybkie klatki są co najwyżej przerzedzane przy wyświetlaniu.
                let rem = (d - pos).clamp(u128::from(MIN_FRAME_MS), u128::from(u64::MAX)) as u64;
                return Some(Duration::from_millis(rem));
            }
            pos -= d;
        }
        Some(Duration::from_millis(MIN_FRAME_MS))
    }
}

fn frame_delay(delay: image::Delay) -> Duration {
    let (num, den) = delay.numer_denom_ms();
    let ms = if den == 0 { 0 } else { u64::from(num) / u64::from(den) };
    // Jak przeglądarki: 0 i <= 10 ms to „brak informacji", więc używamy czasu domyślnego.
    let ms = if ms <= BROWSER_MIN_DELAY_MS { DEFAULT_FRAME_MS } else { ms.min(MAX_FRAME_MS) };
    Duration::from_millis(ms)
}

/// Rozmiar zakodowanego protokołu w bajtach (RAM). Sixel i iTerm2 przechowują gotowy ciąg, więc
/// mierzymy go wprost; Kitty trzyma RGBA w base64 (≈ `px * 4 * 4/3`); półbloki to ok. 32 B na komórkę.
fn protocol_bytes(proto: &Protocol, px: usize, cols: u16, rows: u16) -> usize {
    let bytes = match proto {
        Protocol::Sixel(s) => s.data.len(),
        Protocol::ITerm2(i) => i.data.len(),
        Protocol::Kitty(_) => px.saturating_mul(16) / 3,
        Protocol::Halfblocks(_) => usize::from(cols).saturating_mul(usize::from(rows)).saturating_mul(32),
    };
    bytes.max(1024)
}

fn encode_one_frame(picker: &Picker, img: RgbaImage, target: EncodeTarget) -> Result<(Protocol, usize), String> {
    match target {
        EncodeTarget::Emote { font } => {
            let canvas = emote_canvas(&img, font);
            let px = canvas.width() as usize * canvas.height() as usize;
            let proto = encode(picker, canvas, 2, 1)?;
            let budget = protocol_bytes(&proto, px, 2, 1);
            Ok((proto, budget))
        }
        EncodeTarget::Thumb { density, .. } | EncodeTarget::Full { density, .. } => {
            let (cols, rows, w, h) = target_geometry(img.width(), img.height(), target);
            // Zmniejszamy PRZED kodowaniem, żeby nie trzymać i nie kodować pełnej klatki. Powiększamy
            // najwyżej `density` razy: przy nadpróbkowanej komórce tyle wynosi naturalny rozmiar.
            let (w, h) = bitmap_size((img.width(), img.height()), (w, h), density);
            let img = if (w, h) != (img.width(), img.height()) {
                image::imageops::resize(&img, w, h, FilterType::Triangle)
            } else {
                img
            };
            let px = img.width() as usize * img.height() as usize;
            let proto = encode(picker, img, cols, rows)?;
            let budget = protocol_bytes(&proto, px, cols, rows);
            Ok((proto, budget))
        }
    }
}

/// Rozmiar bitmapy do zakodowania: docelowy `(w, h)` z `target_geometry`, ale powiększenie najwyżej
/// `density` razy względem oryginału (zmniejszanie bez ograniczeń).
fn bitmap_size(orig: (u32, u32), target: (u32, u32), density: u16) -> (u32, u32) {
    let d = u32::from(density.max(1));
    (target.0.min(orig.0.saturating_mul(d)).max(1), target.1.min(orig.1.saturating_mul(d)).max(1))
}

/// Maks. liczba klatek animacji przy budżecie kosztu `szerokość × wysokość × klatki` ≤ 64 Mpx
/// (duże kadry dostają mniej klatek, min. 2, żeby animacja miała sens).
fn max_frames_for(orig_w: u32, orig_h: u32) -> usize {
    let cost = u64::from(orig_w.max(1)) * u64::from(orig_h.max(1));
    ((MAX_ANIM_COST_PX / cost) as usize).clamp(2, MAX_ANIM_FRAMES)
}

fn max_anim_bytes(target: EncodeTarget) -> usize {
    match target {
        EncodeTarget::Emote { .. } => MAX_EMOTE_ANIM_BYTES,
        EncodeTarget::Thumb { density, .. } | EncodeTarget::Full { density, .. } => {
            let d = usize::from(density.max(1));
            MAX_THUMB_ANIM_BYTES * d * d
        }
    }
}

/// Zbiera klatki ze strumienia: żadna klatka z treścią nie jest pomijana ani łączona (zachowują własne
/// czasy trwania). Zbieranie kończy się dopiero po przekroczeniu limitu liczby klatek lub budżetu
/// bajtów (`max_bytes`); pierwsza klatka zawsze się mieści. Przerzedzanie przy zbyt szybkich klatkach
/// robi wyświetlanie (`next_change_in`), a nie kodowanie. Zwraca klatki i sumę bajtów.
fn collect_frames<T>(
    frames: impl IntoIterator<Item = Result<image::Frame, image::ImageError>>,
    orig_w: u32,
    orig_h: u32,
    max_bytes: usize,
    mut prepare: impl FnMut(RgbaImage) -> Result<(T, usize), String>,
) -> Result<(Vec<(T, Duration)>, usize), String> {
    let limit = max_frames_for(orig_w, orig_h);
    let mut out: Vec<(T, Duration)> = Vec::new();
    let mut total: usize = 0;
    let mut iter = frames.into_iter();
    while out.len() < limit {
        let Some(frame) = iter.next() else { break };
        let frame = frame.map_err(|e| map_err(e).to_string())?;
        let delay = frame_delay(frame.delay());
        let (item, bytes) = prepare(frame.into_buffer())?;
        if !out.is_empty() && total.saturating_add(bytes) > max_bytes {
            break;
        }
        total = total.saturating_add(bytes);
        out.push((item, delay));
    }
    Ok((out, total))
}

fn encode_frame_stream(
    picker: &Picker,
    target: EncodeTarget,
    orig_w: u32,
    orig_h: u32,
    frames: impl IntoIterator<Item = Result<image::Frame, image::ImageError>>,
) -> Result<(AnimatedProtocol, usize), String> {
    let (out, total_bytes) =
        collect_frames(frames, orig_w, orig_h, max_anim_bytes(target), |img| encode_one_frame(picker, img, target))?;
    if out.is_empty() {
        return Err(MediaError::Empty.to_string());
    }
    Ok((AnimatedProtocol::from_frames(out), total_bytes))
}

/// Oblicza rozmiar w komórkach i rozmiar docelowy w pikselach z zachowaniem proporcji.
/// Dla emotek rozmiar pikselowy to całe płótno emotki (`emote_canvas`), żeby natywny GIF i
/// konwersja klatek używały tego samego płótna (obrazek jest w nim centrowany).
fn target_geometry(orig_w: u32, orig_h: u32, target: EncodeTarget) -> (u16, u16, u32, u32) {
    match target {
        EncodeTarget::Emote { font } => {
            let max_w = u32::from(font.0.max(1)) * 2;
            let max_h = u32::from(font.1.saturating_sub(2)).max(1);
            (2, 1, max_w, max_h)
        }
        EncodeTarget::Thumb { font, max_rows, max_cols, .. } | EncodeTarget::Full { font, max_rows, max_cols, .. } => {
            let (cols, rows) = thumb_cells(orig_w, orig_h, font, max_rows, max_cols);
            let max_w = u32::from(cols) * u32::from(font.0.max(1));
            let max_h = u32::from(rows) * u32::from(font.1.max(1));
            let scale = (f64::from(max_w) / f64::from(orig_w.max(1)))
                .min(f64::from(max_h) / f64::from(orig_h.max(1)));
            let w = ((f64::from(orig_w) * scale).round() as u32).clamp(1, max_w);
            let h = ((f64::from(orig_h) * scale).round() as u32).clamp(1, max_h);
            (cols, rows, w, h)
        }
    }
}

/// Limit rozmiaru surowego GIF-a wysyłanego bez rekompresji do iTerm2.
const MAX_ITERM2_RAW_EMOTE_GIF: usize = 256 * 1024;
const MAX_ITERM2_RAW_THUMB_GIF: usize = 2 * 1024 * 1024;

/// Buduje pojedynczą sekwencję `OSC 1337` z natywnym animowanym GIF-em (iTerm2 odtwarza go sam,
/// bez migotania białym kwadratem między klatkami i bez przerysowań ze strony poorterm).
/// Zwraca protokół i jego rzeczywisty rozmiar w RAM (długość zakodowanego łańcucha).
fn iterm2_native_gif(
    gif_bytes: &[u8],
    disp_w: u32,
    disp_h: u32,
    cols: u16,
    rows: u16,
    is_tmux: bool,
) -> (Protocol, usize) {
    let (start, escape, end) = if is_tmux { ("\x1bPtmux;", "\x1b\x1b", "\x1b\\") } else { ("", "\x1b", "") };
    let mut seq = String::with_capacity(gif_bytes.len() * 4 / 3 + 128);
    seq.push_str(start);
    if rows == 1 {
        let _ = write!(seq, "{escape}[{cols}X");
    } else {
        for _ in 0..rows {
            let _ = write!(seq, "{escape}[{cols}X{escape}[1B");
        }
        let _ = write!(seq, "{escape}[{rows}A");
    }
    let _ = write!(
        seq,
        "{escape}]1337;File=inline=1;size={};width={}px;height={}px;preserveAspectRatio=1;doNotMoveCursor=1:",
        gif_bytes.len(),
        disp_w,
        disp_h,
    );
    base64::engine::general_purpose::STANDARD.encode_string(gif_bytes, &mut seq);
    let _ = write!(seq, "\x07{end}");
    let budget = seq.len().max(1024);
    (Protocol::ITerm2(Iterm2 { data: seq, size: Size::new(cols, rows), is_tmux }), budget)
}

/// Spłaszcza przezroczystość na czarne tło, żeby klatki GIF (bez `DisposalMethod::Background`)
/// nie zostawiały smug po poprzednich klatkach.
///
/// OGRANICZENIE: `image::codecs::gif::GifEncoder` nie pozwala ustawić metody usuwania klatki,
/// więc przezroczyste piksele późniejszych klatek odsłaniałyby poprzednią klatkę. Dlatego animacje
/// konwertowane do GIF-a dla iTerm2 (APNG, WebP, duży GIF) mają czarne tło zamiast przezroczystości.
/// Małe GIF-y wysyłane natywnie (bez konwersji) i obrazki statyczne zachowują przezroczystość.
fn flatten_on_black(img: &RgbaImage) -> RgbaImage {
    let mut out = RgbaImage::from_pixel(img.width(), img.height(), Rgba([0, 0, 0, 255]));
    image::imageops::overlay(&mut out, img, 0, 0);
    out
}

/// Konwertuje strumień klatek (APNG/WebP lub duży GIF) do pojedynczego zapętlonego GIF-a dla `Iterm2`.
fn encode_iterm2_animated_gif(
    picker: &Picker,
    target: EncodeTarget,
    orig_w: u32,
    orig_h: u32,
    frames: impl IntoIterator<Item = Result<image::Frame, image::ImageError>>,
) -> Result<(AnimatedProtocol, usize), String> {
    use image::{
        Delay, Frame,
        codecs::gif::{GifEncoder, Repeat},
    };
    let (cols, rows, disp_w, disp_h) = target_geometry(orig_w, orig_h, target);
    // Klatki zmniejszamy od razu do rozmiaru docelowego (płótno emotki lub miniatura), a budżet
    // liczymy w bajtach RGBA (`px * 4`), nie w pikselach.
    let (mut prepared, _) = collect_frames(frames, orig_w, orig_h, max_anim_bytes(target), |buf| {
        let resized = match target {
            EncodeTarget::Emote { font } => emote_canvas(&buf, font),
            EncodeTarget::Thumb { .. } | EncodeTarget::Full { .. } => {
                image::imageops::resize(&buf, disp_w, disp_h, FilterType::Triangle)
            }
        };
        let bytes = resized.width() as usize * resized.height() as usize * 4;
        Ok((resized, bytes))
    })?;
    if prepared.is_empty() {
        return Err(MediaError::Empty.to_string());
    }
    if prepared.len() == 1 {
        let (img, _) = prepared.pop().unwrap();
        let px = img.width() as usize * img.height() as usize;
        let proto = encode(picker, img, cols, rows)?;
        let budget = protocol_bytes(&proto, px, cols, rows);
        return Ok((AnimatedProtocol::static_one(proto), budget));
    }
    let mut gif_bytes = Vec::new();
    {
        let mut enc = GifEncoder::new_with_speed(&mut gif_bytes, 10);
        enc.set_repeat(Repeat::Infinite).map_err(|e| e.to_string())?;
        for (img, dur) in prepared {
            // GIF liczy czas w setnych sekundy, a wartości <= 10 ms przeglądarki i iTerm2 traktują
            // jak „domyślne" (100 ms), więc dolny limit to 20 ms.
            let ms = dur.as_millis().clamp(20, u128::from(u32::MAX)) as u32;
            let frame = Frame::from_parts(flatten_on_black(&img), 0, 0, Delay::from_numer_denom_ms(ms, 1));
            enc.encode_frame(frame).map_err(|e| e.to_string())?;
        }
    }
    let (proto, budget) = iterm2_native_gif(&gif_bytes, disp_w, disp_h, cols, rows, picker.tmux_detected());
    Ok((AnimatedProtocol::static_one(proto), budget))
}

/// Dekoduje i koduje obrazek lub animację (GIF, APNG, animowany WebP) strumieniowo klatka po klatce.
/// Dla `ProtocolType::Iterm2` wysyła pojedynczy natywny animowany GIF (płynne odtwarzanie bez migotania).
pub fn encode_animated(
    picker: &Picker,
    bytes: &[u8],
    target: EncodeTarget,
) -> Result<(AnimatedProtocol, usize), String> {
    let (anim, budget) = encode_animated_inner(picker, bytes, target)?;
    Ok((anim.with_bytes(budget), budget))
}

fn encode_animated_inner(
    picker: &Picker,
    bytes: &[u8],
    target: EncodeTarget,
) -> Result<(AnimatedProtocol, usize), String> {
    if bytes.is_empty() {
        return Err(MediaError::Empty.to_string());
    }
    let (format, orig_w, orig_h) = check_dimensions(bytes).map_err(|e| e.to_string())?;
    let is_iterm2 = picker.protocol_type() == ProtocolType::Iterm2;
    match format {
        ImageFormat::Gif => {
            use image::AnimationDecoder;
            let decoder = gif_decoder(bytes).map_err(|e| map_err(e).to_string())?;
            if is_iterm2 {
                let max_raw = match target {
                    EncodeTarget::Emote { .. } => MAX_ITERM2_RAW_EMOTE_GIF,
                    EncodeTarget::Thumb { .. } | EncodeTarget::Full { .. } => MAX_ITERM2_RAW_THUMB_GIF,
                };
                if bytes.len() <= max_raw {
                    // Weryfikujemy, że przynajmniej pierwsza klatka GIF-a dekoduje się poprawnie.
                    let mut frames = decoder.into_frames();
                    let first = frames.next().ok_or_else(|| MediaError::Empty.to_string())?;
                    let _ = first.map_err(|e| map_err(e).to_string())?;
                    let (cols, rows, disp_w, disp_h) = target_geometry(orig_w, orig_h, target);
                    let (proto, budget) =
                        iterm2_native_gif(bytes, disp_w, disp_h, cols, rows, picker.tmux_detected());
                    return Ok((AnimatedProtocol::static_one(proto), budget));
                }
                return encode_iterm2_animated_gif(picker, target, orig_w, orig_h, decoder.into_frames());
            }
            return encode_frame_stream(picker, target, orig_w, orig_h, decoder.into_frames());
        }
        ImageFormat::Png => {
            use image::{AnimationDecoder, codecs::png::PngDecoder};
            let decoder = PngDecoder::with_limits(Cursor::new(bytes), limits())
                .map_err(|e| map_err(e).to_string())?;
            if decoder.is_apng().unwrap_or(false) {
                let apng = decoder.apng().map_err(|e| map_err(e).to_string())?;
                if is_iterm2 {
                    return encode_iterm2_animated_gif(picker, target, orig_w, orig_h, apng.into_frames());
                }
                return encode_frame_stream(picker, target, orig_w, orig_h, apng.into_frames());
            }
        }
        ImageFormat::WebP => {
            use image::AnimationDecoder;
            let decoder = webp_decoder(bytes).map_err(|e| map_err(e).to_string())?;
            if decoder.has_animation() {
                if is_iterm2 {
                    return encode_iterm2_animated_gif(picker, target, orig_w, orig_h, decoder.into_frames());
                }
                return encode_frame_stream(picker, target, orig_w, orig_h, decoder.into_frames());
            }
        }
        _ => {}
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| MediaError::Decode(e.to_string()).to_string())?;
    reader.limits(limits());
    let img = reader.decode().map_err(|e| map_err(e).to_string())?.into_rgba8();
    let (proto, budget) = encode_one_frame(picker, img, target)?;
    Ok((AnimatedProtocol::static_one(proto), budget))
}

/// Domyślny budżet pamięci na emotki (bajty). Jest ich kilkaset i są małe, ale limit chroni RAM.
const DEFAULT_EMOTE_BUDGET: usize = 32 * 1024 * 1024;
/// Backoff kolejnych tymczasowych błędów: po 1. błędzie 30 s, po 2. 2 min.
const TRANSIENT_BACKOFF: [Duration; 2] = [Duration::from_secs(30), Duration::from_secs(120)];
/// Po tylu tymczasowych błędach z rzędu wpis staje się trwały.
const MAX_TRANSIENT_FAILURES: u32 = 3;

enum Failure {
    Permanent,
    /// `notified`: czy wygaśnięcie backoffu zostało już zgłoszone pętli UI (`take_expired_failures`).
    Transient { attempts: u32, until: Instant, notified: bool },
}

/// Pamięć obrazków: emotki i miniatury z LRU po bajtach (stempel ostatniego użycia, eksmisja
/// najstarszego stempla), plus rejestr błędów (trwałych i tymczasowych z backoffem).
pub struct ImageStore {
    /// Emotka, jej stempel użycia. `Cell`, bo `emote()` działa na `&self` (render).
    emotes: HashMap<String, (AnimatedProtocol, Cell<u64>)>,
    emote_bytes: usize,
    emote_budget: usize,
    thumbs: HashMap<String, (AnimatedProtocol, usize, u64)>,
    clock: Cell<u64>,
    bytes: usize,
    budget: usize,
    failed: HashMap<String, Failure>,
}

impl ImageStore {
    pub fn new(thumb_budget_bytes: usize) -> Self {
        Self {
            emotes: HashMap::new(),
            emote_bytes: 0,
            emote_budget: DEFAULT_EMOTE_BUDGET,
            thumbs: HashMap::new(),
            clock: Cell::new(0),
            bytes: 0,
            budget: thumb_budget_bytes,
            failed: HashMap::new(),
        }
    }

    /// Ustawia budżet pamięci emotek (bajty).
    pub fn with_emote_budget(mut self, bytes: usize) -> Self {
        self.emote_budget = bytes;
        self
    }

    fn tick(&self) -> u64 {
        let t = self.clock.get() + 1;
        self.clock.set(t);
        t
    }

    pub fn put_emote(&mut self, file: &str, p: AnimatedProtocol) {
        self.failed.remove(&format!("emote:{file}"));
        let size = p.bytes().max(1024);
        if let Some((old, _)) = self.emotes.remove(file) {
            self.emote_bytes -= old.bytes().max(1024);
        }
        let stamp = self.tick();
        self.emotes.insert(file.to_string(), (p, Cell::new(stamp)));
        self.emote_bytes += size;
        while self.emote_bytes > self.emote_budget && self.emotes.len() > 1 {
            let Some(oldest) = self.emotes.iter().min_by_key(|(_, (_, s))| s.get()).map(|(k, _)| k.clone()) else {
                break;
            };
            if let Some((old, _)) = self.emotes.remove(&oldest) {
                self.emote_bytes -= old.bytes().max(1024);
            }
        }
    }

    /// Dostęp do emotki; oznacza ją jako ostatnio używaną.
    pub fn emote(&self, file: &str) -> Option<&AnimatedProtocol> {
        let (p, stamp) = self.emotes.get(file)?;
        stamp.set(self.tick());
        Some(p)
    }

    pub fn has_emote(&self, file: &str) -> bool {
        self.emotes.contains_key(file)
    }

    /// Dodaje miniaturę; najdawniej używane wpisy są usuwane, gdy przekroczono budżet.
    pub fn put_thumb(&mut self, key: &str, p: AnimatedProtocol, bytes: usize) {
        self.failed.remove(key);
        if let Some((_, old, _)) = self.thumbs.remove(key) {
            self.bytes -= old;
        }
        let stamp = self.tick();
        self.thumbs.insert(key.to_string(), (p, bytes, stamp));
        self.bytes += bytes;
        while self.bytes > self.budget && self.thumbs.len() > 1 {
            // Eksmisja po minimalnym stemplu (O(n) tylko przy eksmisji, nie przy każdym rysowaniu).
            let Some(oldest) = self.thumbs.iter().min_by_key(|(_, (_, _, s))| *s).map(|(k, _)| k.clone()) else {
                break;
            };
            if let Some((_, size, _)) = self.thumbs.remove(&oldest) {
                self.bytes -= size;
            }
        }
    }

    /// Dostęp do miniatury; oznacza ją jako ostatnio używaną (O(1)).
    pub fn thumb(&mut self, key: &str) -> Option<&AnimatedProtocol> {
        let stamp = self.tick();
        let entry = self.thumbs.get_mut(key)?;
        entry.2 = stamp;
        Some(&entry.0)
    }

    /// Podgląd miniatury bez ruszania kolejności LRU (do liczenia opóźnień animacji).
    pub fn peek_thumb(&self, key: &str) -> Option<&AnimatedProtocol> {
        self.thumbs.get(key).map(|(p, _, _)| p)
    }

    pub fn has_thumb(&self, key: &str) -> bool {
        self.thumbs.contains_key(key)
    }

    /// Trwałe oznaczenie błędu (np. uszkodzony lub zbyt duży obrazek).
    pub fn failed(&mut self, key: &str) {
        self.failed.insert(key.to_string(), Failure::Permanent);
    }

    /// Tymczasowy błąd (np. sieć): ponowna próba po 30 s, potem po 2 min; po
    /// `MAX_TRANSIENT_FAILURES` błędach z rzędu wpis staje się trwały.
    pub fn failed_transient(&mut self, key: &str) {
        self.failed_transient_at(key, Instant::now());
    }

    fn failed_transient_at(&mut self, key: &str, now: Instant) {
        let attempts = match self.failed.get(key) {
            Some(Failure::Permanent) => return,
            // Równoległe błędy tego samego klucza w trakcie backoffu nie przyspieszają eskalacji:
            // liczy się tylko błąd z próby podjętej po wygaśnięciu poprzedniego okna.
            Some(Failure::Transient { until, .. }) if now < *until => return,
            Some(Failure::Transient { attempts, .. }) => attempts + 1,
            None => 1,
        };
        let failure = match TRANSIENT_BACKOFF.get(attempts as usize - 1) {
            Some(delay) if attempts < MAX_TRANSIENT_FAILURES => {
                Failure::Transient { attempts, until: now + *delay, notified: false }
            }
            _ => Failure::Permanent,
        };
        self.failed.insert(key.to_string(), failure);
    }

    /// Czy klucz jest oznaczony jako błędny (tymczasowy błąd wygasa po backoffie).
    pub fn is_failed(&self, key: &str) -> bool {
        self.is_failed_at(key, Instant::now())
    }

    fn is_failed_at(&self, key: &str, now: Instant) -> bool {
        match self.failed.get(key) {
            None => false,
            Some(Failure::Permanent) => true,
            Some(Failure::Transient { until, .. }) => now < *until,
        }
    }

    /// Czy od ostatniego wywołania wygasł jakiś backoff tymczasowego błędu (każde wygaśnięcie jest
    /// zgłaszane raz). Pętla UI woła po tym `request_visible_images`, bo na bezczynnym ekranie
    /// nic innego nie ponowiłoby obrazka.
    pub fn take_expired_failures(&mut self, now: Instant) -> bool {
        let mut any = false;
        for failure in self.failed.values_mut() {
            if let Failure::Transient { until, notified, .. } = failure
                && !*notified
                && now >= *until
            {
                *notified = true;
                any = true;
            }
        }
        any
    }

    /// Zapomina wszystkie błędy (trwałe i tymczasowe), np. przy ręcznym odświeżeniu.
    pub fn clear_failed(&mut self) {
        self.failed.clear();
    }

    pub fn thumb_bytes(&self) -> usize {
        self.bytes
    }

    pub fn emote_bytes(&self) -> usize {
        self.emote_bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, a: u8) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba([200, 30, 30, a]))
    }

    #[test]
    fn plain_png_decodes() {
        let mut buf = Vec::new();
        DynamicImage::ImageRgba8(solid(4, 3, 255))
            .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
            .unwrap();
        let img = decode_representative(&buf).unwrap();
        assert_eq!((img.width(), img.height()), (4, 3));
    }

    #[test]
    fn apng_with_empty_first_frame_picks_visible() {
        let frames = vec![solid(4, 4, 0), solid(4, 4, 255)];
        let picked = pick_frame(frames).unwrap();
        assert!(picked.pixels().any(|p| p[3] > 0));
        // Gdy nic nie jest widoczne, bierzemy klatkę z największą liczbą pikseli.
        let mut half = solid(4, 4, 0);
        half.put_pixel(0, 0, Rgba([1, 1, 1, 255]));
        let picked = pick_frame(vec![solid(4, 4, 0), half]).unwrap();
        assert_eq!(picked.get_pixel(0, 0)[3], 255);
    }

    #[test]
    fn corrupt_image_is_error() {
        assert!(decode_representative(b"to nie jest obrazek").is_err());
        assert!(decode_representative(&[]).is_err());
    }

    #[test]
    fn huge_dimensions_rejected() {
        // Nagłówek PNG z szerokością i wysokością 20000 px (bez danych pikseli).
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&20000u32.to_be_bytes());
        png.extend_from_slice(&20000u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        png.extend_from_slice(&[0, 0, 0, 0]); // CRC (niepoprawny, dekoder i tak odrzuci wymiary)
        assert!(decode_representative(&png).is_err());
    }

    #[test]
    fn thumb_cells_keeps_ratio() {
        let (cols, rows) = thumb_cells(704, 332, (10, 20), 6, 40);
        assert_eq!(rows, 6);
        assert!((25..=27).contains(&cols), "cols={cols}");
    }

    #[test]
    fn emote_canvas_size() {
        let canvas = emote_canvas(&solid(56, 56, 255), (10, 20));
        assert_eq!((canvas.width(), canvas.height()), (20, 18));
        // Retina / HiDPI: nie przycina wysokości do 18 px.
        let hidpi = emote_canvas(&solid(56, 56, 255), (20, 40));
        assert_eq!((hidpi.width(), hidpi.height()), (40, 38));
    }

    #[test]
    fn valid_oversized_png_is_rejected_by_limits() {
        // Prawdziwy, poprawny PNG 4200×2 (przekracza MAX_DIM = 4096) — wcześniej omijał limity w APNG.
        let mut buf = Vec::new();
        DynamicImage::ImageRgba8(solid(4200, 2, 255))
            .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
            .unwrap();
        assert!(matches!(decode_representative(&buf), Err(MediaError::TooLarge)));
    }

    #[test]
    fn animated_gif_with_empty_first_frame_picks_visible() {
        use image::{Frame, codecs::gif::GifEncoder};
        let mut buf = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut buf);
            enc.encode_frame(Frame::new(solid(4, 4, 0))).unwrap();
            enc.encode_frame(Frame::new(solid(4, 4, 255))).unwrap();
        }
        let img = decode_representative(&buf).unwrap();
        assert!(img.pixels().any(|p| p[3] > 0));
    }

    /// Minimalny GIF: ekran logiczny 1×1 (przechodzi `check_dimensions`), ale ramka deklaruje `w`×`h`.
    fn gif_with_huge_frame(w: u16, h: u16) -> Vec<u8> {
        let mut g = b"GIF89a".to_vec();
        g.extend_from_slice(&[1, 0, 1, 0, 0x80, 0, 0]);
        g.extend_from_slice(&[0, 0, 0, 255, 255, 255]);
        g.push(0x2c);
        g.extend_from_slice(&[0, 0, 0, 0]);
        g.extend_from_slice(&w.to_le_bytes());
        g.extend_from_slice(&h.to_le_bytes());
        g.extend_from_slice(&[0, 2, 2, 0x4c, 0x01, 0, 0x3b]);
        g
    }

    #[test]
    fn gif_frame_larger_than_limits_is_rejected_without_allocation() {
        let gif = gif_with_huge_frame(20000, 20000);
        assert!(matches!(decode_gif_frame(&gif), Err(MediaError::TooLarge)));
        assert!(matches!(decode_representative(&gif), Err(MediaError::TooLarge)));
    }

    #[test]
    fn encode_animated_rejects_gif_with_huge_frame() {
        let gif = gif_with_huge_frame(20000, 20000);
        let target = EncodeTarget::Thumb { font: (10, 20), max_rows: 4, max_cols: 10, density: 1 };
        let err = encode_animated(&Picker::halfblocks(), &gif, target).err().unwrap();
        assert_eq!(err, MediaError::TooLarge.to_string());
        // Ścieżka iTerm2 (natywny mały GIF i weryfikacja pierwszej klatki) też jest chroniona.
        let mut picker = Picker::halfblocks();
        picker.set_protocol_type(ProtocolType::Iterm2);
        let err = encode_animated(&picker, &gif, target).err().unwrap();
        assert_eq!(err, MediaError::TooLarge.to_string());
    }

    #[test]
    fn bmp_ico_tiff_decode() {
        for fmt in [ImageFormat::Bmp, ImageFormat::Ico, ImageFormat::Tiff] {
            let mut buf = Vec::new();
            DynamicImage::ImageRgba8(solid(4, 4, 255))
                .write_to(&mut Cursor::new(&mut buf), fmt)
                .unwrap();
            let img = decode_representative(&buf).unwrap();
            assert_eq!((img.width(), img.height()), (4, 4), "{fmt:?}");
        }
    }

    #[test]
    fn lru_evicts_oldest_over_budget() {
        let picker = Picker::halfblocks();
        let proto = || AnimatedProtocol::static_one(encode(&picker, solid(8, 8, 255), 2, 1).unwrap());
        let mut store = ImageStore::new(100);
        store.put_thumb("a", proto(), 40);
        store.put_thumb("b", proto(), 40);
        // Dotknięcie "a" czyni ją najnowszą, więc przy przekroczeniu budżetu znika "b".
        assert!(store.thumb("a").is_some());
        store.put_thumb("c", proto(), 40);
        assert!(store.has_thumb("a"));
        assert!(!store.has_thumb("b"));
        assert!(store.has_thumb("c"));
        assert!(store.thumb_bytes() <= 100);
    }

    #[test]
    fn animated_gif_encodes_multiple_frames_and_cycles() {
        use image::{Delay, Frame, codecs::gif::GifEncoder};
        let mut buf = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut buf);
            let f1 = Frame::from_parts(solid(8, 8, 255), 0, 0, Delay::from_numer_denom_ms(100, 1));
            let f2 = Frame::from_parts(
                RgbaImage::from_pixel(8, 8, Rgba([10, 200, 10, 255])),
                0,
                0,
                Delay::from_numer_denom_ms(200, 1),
            );
            enc.encode_frame(f1).unwrap();
            enc.encode_frame(f2).unwrap();
        }
        let picker = Picker::halfblocks();
        let (anim, budget) = encode_animated(
            &picker,
            &buf,
            EncodeTarget::Thumb { font: (10, 20), max_rows: 4, max_cols: 10, density: 1 },
        )
        .unwrap();
        assert!(anim.is_animated());
        assert_eq!(anim.frame_count(), 2);
        assert!(budget > 0);
        // W 50 ms zostało 50 ms do zmiany z 1. na 2. klatkę; w 150 ms zostało 150 ms do pętli.
        assert_eq!(anim.next_change_in(Duration::from_millis(50)), Some(Duration::from_millis(50)));
        assert_eq!(anim.next_change_in(Duration::from_millis(150)), Some(Duration::from_millis(150)));
        assert_eq!(anim.next_change_in(Duration::from_millis(350)), Some(Duration::from_millis(50)));
    }

    #[test]
    fn static_png_stays_single_frame() {
        let mut buf = Vec::new();
        DynamicImage::ImageRgba8(solid(8, 8, 255))
            .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
            .unwrap();
        let picker = Picker::halfblocks();
        let (anim, _) = encode_animated(&picker, &buf, EncodeTarget::Emote { font: (10, 20) }).unwrap();
        assert!(!anim.is_animated());
        assert_eq!(anim.frame_count(), 1);
        assert_eq!(anim.next_change_in(Duration::from_millis(10)), None);
    }

    #[test]
    fn iterm2_sends_animated_gif_natively_as_single_protocol() {
        use image::{Delay, Frame, codecs::gif::GifEncoder};
        let mut buf = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut buf);
            enc.encode_frame(Frame::from_parts(solid(16, 16, 255), 0, 0, Delay::from_numer_denom_ms(80, 1)))
                .unwrap();
            enc.encode_frame(Frame::from_parts(
                RgbaImage::from_pixel(16, 16, Rgba([0, 255, 0, 255])),
                0,
                0,
                Delay::from_numer_denom_ms(80, 1),
            ))
            .unwrap();
        }
        let mut picker = Picker::halfblocks();
        picker.set_protocol_type(ProtocolType::Iterm2);
        let (anim, _) = encode_animated(&picker, &buf, EncodeTarget::Emote { font: (16, 32) }).unwrap();
        // iTerm2 dostaje pojedynczy natywny animowany GIF (bez timera przerysowań w poorterm).
        assert!(!anim.is_animated());
        assert!(matches!(anim.frame_at(Duration::ZERO), Protocol::ITerm2(it) if it.data.contains("inline=1")));
    }

    #[test]
    fn iterm2_rejects_corrupt_gif_with_valid_header() {
        // Poprawny nagłówek GIF89a 4×4 + global color table, ale bez żadnej klatki / urwane dane.
        let mut corrupt = b"GIF89a\x04\x00\x04\x00\x00\x00\x00".to_vec();
        corrupt.extend_from_slice(b"\x2c\x00\x00\x00\x00\x04\x00\x04\x00\x00\x02\x05\xff");
        let mut picker = Picker::halfblocks();
        picker.set_protocol_type(ProtocolType::Iterm2);
        assert!(encode_animated(&picker, &corrupt, EncodeTarget::Emote { font: (16, 32) }).is_err());
    }

    #[test]
    fn iterm2_converts_multiframe_stream_to_single_gif() {
        use image::{Delay, Frame};
        let mut picker = Picker::halfblocks();
        picker.set_protocol_type(ProtocolType::Iterm2);
        let frames = vec![
            Ok(Frame::from_parts(solid(12, 12, 255), 0, 0, Delay::from_numer_denom_ms(100, 1))),
            Ok(Frame::from_parts(
                RgbaImage::from_pixel(12, 12, Rgba([0, 200, 50, 255])),
                0,
                0,
                Delay::from_numer_denom_ms(100, 1),
            )),
        ];
        let (anim, budget) =
            encode_iterm2_animated_gif(&picker, EncodeTarget::Emote { font: (16, 32) }, 12, 12, frames).unwrap();
        assert!(!anim.is_animated());
        let Protocol::ITerm2(it) = anim.frame_at(Duration::ZERO) else {
            panic!("oczekiwano Protocol::ITerm2");
        };
        assert!(budget >= it.data.len());
        // Zakodowany ładunek zaczyna się od base64 nagłówka GIF89a ("R0lGOD").
        assert!(it.data.contains(":R0lGOD"));
    }

    fn frames_with_delays(delays: &[u32]) -> Vec<Result<image::Frame, image::ImageError>> {
        delays
            .iter()
            .enumerate()
            .map(|(i, ms)| {
                let img = RgbaImage::from_pixel(4, 4, Rgba([i as u8, 0, 0, 255]));
                Ok(image::Frame::from_parts(img, 0, 0, image::Delay::from_numer_denom_ms(*ms, 1)))
            })
            .collect()
    }

    #[test]
    fn frame_delay_uses_browser_default_for_tiny_values() {
        let d = |ms| frame_delay(image::Delay::from_numer_denom_ms(ms, 1)).as_millis();
        assert_eq!((d(0), d(10), d(11), d(20), d(50)), (100, 100, 11, 20, 50));
        assert_eq!(d(60_000), u128::from(MAX_FRAME_MS));
    }

    #[test]
    fn fast_frames_are_not_dropped_or_merged() {
        // Wcześniej klatki < 50 ms były łączone z poprzednią (gubiona treść i zmiana tempa).
        let (out, _) =
            collect_frames(frames_with_delays(&[20, 20, 20, 0]), 4, 4, usize::MAX, |img| Ok((img, 64))).unwrap();
        let delays: Vec<u128> = out.iter().map(|(_, d)| d.as_millis()).collect();
        assert_eq!(delays, vec![20, 20, 20, 100]);
        let reds: Vec<u8> = out.iter().map(|(img, _)| img.get_pixel(0, 0)[0]).collect();
        assert_eq!(reds, vec![0, 1, 2, 3]);
    }

    #[test]
    fn collect_frames_respects_byte_budget_but_keeps_first() {
        let (out, total) =
            collect_frames(frames_with_delays(&[100; 10]), 4, 4, 250, |img| Ok((img, 100))).unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(total, 200);
        let (out, _) = collect_frames(frames_with_delays(&[100; 3]), 4, 4, 1, |img| Ok((img, 100))).unwrap();
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn animation_cost_budget_limits_frames_for_large_canvas() {
        assert_eq!(max_frames_for(64, 64), MAX_ANIM_FRAMES);
        assert_eq!(max_frames_for(4096, 4096), 4);
        assert_eq!(max_frames_for(2048, 2048), 16);
        let (out, _) =
            collect_frames(frames_with_delays(&[100; 10]), 4096, 4096, usize::MAX, |img| Ok((img, 1))).unwrap();
        assert_eq!(out.len(), 4);
    }

    #[test]
    fn next_change_in_never_asks_for_redraw_faster_than_min_frame() {
        let picker = Picker::halfblocks();
        let p = || encode(&picker, solid(8, 8, 255), 2, 1).unwrap();
        let anim = AnimatedProtocol::from_frames(vec![
            (p(), Duration::from_millis(20)),
            (p(), Duration::from_millis(20)),
        ]);
        assert_eq!(anim.next_change_in(Duration::ZERO), Some(Duration::from_millis(MIN_FRAME_MS)));
    }

    #[test]
    fn encoded_fast_gif_keeps_every_frame() {
        use image::{Delay, Frame, codecs::gif::GifEncoder};
        let mut buf = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut buf);
            for i in 0..3u8 {
                let img = RgbaImage::from_pixel(8, 8, Rgba([i * 80, 10, 10, 255]));
                enc.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(20, 1))).unwrap();
            }
        }
        let target = EncodeTarget::Thumb { font: (10, 20), max_rows: 4, max_cols: 10, density: 1 };
        let (anim, _) = encode_animated(&Picker::halfblocks(), &buf, target).unwrap();
        assert_eq!(anim.frame_count(), 3);
    }

    #[test]
    fn oversampled_thumb_fills_reserved_cells() {
        // Orca: komórka 14×32 (nadpróbkowana 7×16), obrazek 150×150 → tyle komórek, co bez
        // nadpróbkowania; bitmapa powiększona do bloku, ale najwyżej 2×.
        let target = EncodeTarget::Thumb { font: (14, 32), max_rows: 6, max_cols: 53, density: 2 };
        let (_, rows, w, h) = target_geometry(150, 150, target);
        assert_eq!(rows, 6);
        assert_eq!(bitmap_size((150, 150), (w, h), 2), (w, h), "wypełnia {w}x{h}");
        assert_eq!(bitmap_size((40, 40), (192, 192), 2), (80, 80), "najwyżej 2×");
        assert_eq!(bitmap_size((150, 150), (100, 100), 1), (100, 100));
        assert_eq!(bitmap_size((40, 40), (192, 192), 1), (40, 40), "bez nadpróbkowania bez powiększania");
    }

    #[test]
    fn thumb_is_downscaled_before_encoding_and_budget_counts_bytes() {
        let picker = Picker::halfblocks();
        let target = EncodeTarget::Thumb { font: (10, 20), max_rows: 2, max_cols: 4, density: 1 };
        let (cols, rows, w, h) = target_geometry(400, 400, target);
        assert!(w <= 40 && h <= 40, "{w}x{h}");
        let (_, budget) = encode_one_frame(&picker, solid(400, 400, 255), target).unwrap();
        assert!(budget < 400 * 400, "budget={budget}, cells={cols}x{rows}");
    }

    #[test]
    fn emote_geometry_is_canvas_for_native_gif_and_conversion() {
        let target = EncodeTarget::Emote { font: (10, 20) };
        assert_eq!(target_geometry(56, 28, target), (2, 1, 20, 18));
        assert_eq!(target_geometry(10, 10, target), (2, 1, 20, 18));
    }

    #[test]
    fn iterm2_conversion_uses_canvas_size_and_min_gif_delay() {
        use image::{Delay, Frame};
        let mut picker = Picker::halfblocks();
        picker.set_protocol_type(ProtocolType::Iterm2);
        let frames = vec![
            Ok(Frame::from_parts(solid(12, 12, 255), 0, 0, Delay::from_numer_denom_ms(30, 1))),
            Ok(Frame::from_parts(solid(12, 12, 255), 0, 0, Delay::from_numer_denom_ms(30, 1))),
        ];
        let (anim, _) =
            encode_iterm2_animated_gif(&picker, EncodeTarget::Emote { font: (16, 32) }, 12, 12, frames).unwrap();
        let Protocol::ITerm2(it) = anim.frame_at(Duration::ZERO) else { panic!("oczekiwano iTerm2") };
        assert!(it.data.contains("width=32px;height=30px"), "{}", &it.data[..120.min(it.data.len())]);
    }

    #[test]
    fn emote_store_evicts_least_recently_used_over_budget() {
        let picker = Picker::halfblocks();
        let p = || AnimatedProtocol::static_one(encode(&picker, solid(8, 8, 255), 2, 1).unwrap()).with_bytes(1024);
        let mut store = ImageStore::new(1024).with_emote_budget(2048);
        store.put_emote("a", p());
        store.put_emote("b", p());
        assert!(store.emote("a").is_some()); // "a" jest teraz nowsza niż "b"
        store.put_emote("c", p());
        assert!(store.has_emote("a") && store.has_emote("c") && !store.has_emote("b"));
        assert!(store.emote_bytes() <= 2048);
    }

    #[test]
    fn thumb_lru_uses_stamps_and_peek_does_not_touch() {
        let picker = Picker::halfblocks();
        let proto = || AnimatedProtocol::static_one(encode(&picker, solid(8, 8, 255), 2, 1).unwrap());
        let mut store = ImageStore::new(100);
        store.put_thumb("a", proto(), 40);
        store.put_thumb("b", proto(), 40);
        assert!(store.peek_thumb("a").is_some()); // peek nie odświeża, więc "a" nadal jest najstarsza
        store.put_thumb("c", proto(), 40);
        assert!(!store.has_thumb("a") && store.has_thumb("b") && store.has_thumb("c"));
    }

    #[test]
    fn transient_failure_backs_off_then_becomes_permanent() {
        let mut store = ImageStore::new(1024);
        let t0 = Instant::now();
        assert!(!store.is_failed_at("k", t0));
        store.failed_transient_at("k", t0);
        assert!(store.is_failed_at("k", t0 + Duration::from_secs(29)));
        assert!(!store.is_failed_at("k", t0 + Duration::from_secs(31)));
        let t1 = t0 + Duration::from_secs(40);
        store.failed_transient_at("k", t1);
        assert!(store.is_failed_at("k", t1 + Duration::from_secs(119)));
        assert!(!store.is_failed_at("k", t1 + Duration::from_secs(121)));
        let t2 = t1 + Duration::from_secs(200);
        store.failed_transient_at("k", t2);
        assert!(store.is_failed_at("k", t2 + Duration::from_secs(86_400)));
        // `failed_transient` nie osłabia trwałego błędu.
        store.failed("p");
        store.failed_transient_at("p", t0);
        assert!(store.is_failed_at("p", t0 + Duration::from_secs(86_400)));
    }

    #[test]
    fn parallel_transient_failures_do_not_escalate_during_backoff() {
        let mut store = ImageStore::new(1024);
        let t0 = Instant::now();
        // Trzy równoległe błędy tego samego klucza w jednym oknie liczą się jako jeden.
        for dt in [0, 1, 2, 3] {
            store.failed_transient_at("k", t0 + Duration::from_secs(dt));
        }
        assert!(store.is_failed_at("k", t0 + Duration::from_secs(29)));
        assert!(!store.is_failed_at("k", t0 + Duration::from_secs(31)), "nie jest trwały");
        // Błąd po wygaśnięciu okna to dopiero drugi: backoff 2 min, jeszcze nie trwały.
        let t1 = t0 + Duration::from_secs(40);
        store.failed_transient_at("k", t1);
        assert!(store.is_failed_at("k", t1 + Duration::from_secs(119)));
        assert!(!store.is_failed_at("k", t1 + Duration::from_secs(121)));
    }

    #[test]
    fn expired_backoff_is_reported_once() {
        let mut store = ImageStore::new(1024);
        let t0 = Instant::now();
        assert!(!store.take_expired_failures(t0));
        store.failed_transient_at("k", t0);
        assert!(!store.take_expired_failures(t0 + Duration::from_secs(29)));
        assert!(store.take_expired_failures(t0 + Duration::from_secs(31)));
        assert!(!store.take_expired_failures(t0 + Duration::from_secs(32)), "zgłaszane raz");
        store.failed_transient_at("k", t0 + Duration::from_secs(40));
        assert!(store.take_expired_failures(t0 + Duration::from_secs(40 + 121)));
        // Trwały błąd nigdy nie wygasa.
        store.failed("p");
        assert!(!store.take_expired_failures(t0 + Duration::from_secs(86_400)));
    }

    #[test]
    fn permanent_failure_and_clear_failed() {
        let mut store = ImageStore::new(1024);
        store.failed("a");
        store.failed_transient("b");
        assert!(store.is_failed("a") && store.is_failed("b"));
        store.clear_failed();
        assert!(!store.is_failed("a") && !store.is_failed("b"));
    }

    #[test]
    fn successful_put_clears_failure() {
        let picker = Picker::halfblocks();
        let mut store = ImageStore::new(1024);
        store.failed("emote:a.png");
        store.put_emote("a.png", AnimatedProtocol::static_one(encode(&picker, solid(8, 8, 255), 2, 1).unwrap()));
        assert!(!store.is_failed("emote:a.png"));
    }

    #[test]
    fn large_valid_image_is_not_falsely_too_large() {
        // 4000×4000 mieści się w limitach (wcześniej MAX_ALLOC = 1 bufor RGBA odrzucałby bliskie maksimum).
        let img = RgbaImage::from_pixel(3000, 3000, Rgba([1, 2, 3, 255]));
        let mut buf = Vec::new();
        DynamicImage::ImageRgba8(img).write_to(&mut Cursor::new(&mut buf), ImageFormat::Png).unwrap();
        assert!(decode_representative(&buf).is_ok());
    }
}
