//! Obrazki: dekodowanie z limitami, klatka reprezentatywna (APNG), skalowanie do komórek,
//! kodowanie do protokołu terminala i pamięć podręczna LRU po bajtach.

use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
    io::Cursor,
    time::Duration,
};

use base64::Engine as _;
use image::{DynamicImage, ImageFormat, ImageReader, Limits, Rgba, RgbaImage, imageops::FilterType};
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
/// Maksymalna liczba surowych klatek czytanych ze strumienia animacji (po koalescencji ≤ `MAX_ANIM_FRAMES`).
const MAX_RAW_ANIM_FRAMES: usize = 240;
/// Maksymalna liczba zakodowanych klatek w jednej animacji (limit RAM).
const MAX_ANIM_FRAMES: usize = 48;
/// Minimalny czas wyświetlania klatki (50 ms = maks. 20 FPS, chroni pasmo terminala).
const MIN_FRAME_MS: u64 = 50;
/// Domyślny czas klatki, gdy GIF/APNG podaje 0 ms.
const DEFAULT_FRAME_MS: u64 = 100;
/// Górny limit opóźnienia pojedynczej klatki.
const MAX_FRAME_MS: u64 = 10_000;
/// Limit szacowanego rozmiaru jednej animowanej miniatury/podglądu (4 MiB).
const MAX_THUMB_ANIM_BYTES: usize = 4 * 1024 * 1024;
/// Limit szacowanego rozmiaru jednej animowanej emotki (512 KiB).
const MAX_EMOTE_ANIM_BYTES: usize = 512 * 1024;
const MAX_DIM: u32 = 4096;
const MAX_ALLOC: u64 = 64 * 1024 * 1024;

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
    if w > MAX_DIM || h > MAX_DIM || u64::from(w) * u64::from(h) * 4 > MAX_ALLOC {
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
        ImageFormat::Gif => {
            if let Ok(Some(img)) = decode_gif_frame(bytes) {
                return Ok(img);
            }
        }
        ImageFormat::WebP => {
            if let Ok(Some(img)) = decode_webp_frame(bytes) {
                return Ok(img);
            }
        }
        _ => {}
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| MediaError::Decode(e.to_string()))?;
    reader.limits(limits());
    let img = reader.decode().map_err(map_err)?;
    Ok(img.to_rgba8())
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

/// Klatki GIF z wyborem pierwszej widocznej klatki strumieniowo.
fn decode_gif_frame(bytes: &[u8]) -> Result<Option<RgbaImage>, MediaError> {
    use image::{AnimationDecoder, codecs::gif::GifDecoder};
    let decoder = GifDecoder::new(Cursor::new(bytes)).map_err(map_err)?;
    pick_frame_stream(decoder.into_frames())
}

/// Klatki animowanego WebP z wyborem pierwszej widocznej klatki strumieniowo.
fn decode_webp_frame(bytes: &[u8]) -> Result<Option<RgbaImage>, MediaError> {
    use image::{AnimationDecoder, codecs::webp::WebPDecoder};
    let decoder = WebPDecoder::new(Cursor::new(bytes)).map_err(map_err)?;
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
    Thumb { font: FontSize, max_rows: u16, max_cols: u16 },
    Full { font: FontSize, max_rows: u16, max_cols: u16 },
}

/// Zakodowany obrazek statyczny (1 klatka) lub animacja (klatki z czasami trwania).
pub struct AnimatedProtocol {
    frames: Vec<(Protocol, Duration)>,
    total: Duration,
}

impl AnimatedProtocol {
    pub fn static_one(protocol: Protocol) -> Self {
        Self { frames: vec![(protocol, Duration::ZERO)], total: Duration::ZERO }
    }

    pub fn from_frames(frames: Vec<(Protocol, Duration)>) -> Self {
        debug_assert!(!frames.is_empty());
        let total = if frames.len() > 1 {
            frames.iter().map(|(_, d)| *d).sum()
        } else {
            Duration::ZERO
        };
        Self { frames, total }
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
                let rem = (d - pos).clamp(1, u128::from(u64::MAX)) as u64;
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
    let ms = if ms == 0 { DEFAULT_FRAME_MS } else { ms.min(MAX_FRAME_MS) };
    Duration::from_millis(ms)
}

fn encode_one_frame(picker: &Picker, img: RgbaImage, target: EncodeTarget) -> Result<(Protocol, usize), String> {
    match target {
        EncodeTarget::Emote { font } => {
            let canvas = emote_canvas(&img, font);
            let budget = (canvas.width() as usize * canvas.height() as usize).max(1024);
            let proto = encode(picker, canvas, 2, 1)?;
            Ok((proto, budget))
        }
        EncodeTarget::Thumb { font, max_rows, max_cols } | EncodeTarget::Full { font, max_rows, max_cols } => {
            let (cols, rows) = thumb_cells(img.width(), img.height(), font, max_rows, max_cols);
            let est_px = usize::from(cols) * usize::from(font.0.max(1)) * usize::from(rows) * usize::from(font.1.max(1));
            let budget = est_px.max(1024);
            let proto = encode(picker, img, cols, rows)?;
            Ok((proto, budget))
        }
    }
}

fn encode_frame_stream(
    picker: &Picker,
    target: EncodeTarget,
    frames: impl IntoIterator<Item = Result<image::Frame, image::ImageError>>,
) -> Result<(AnimatedProtocol, usize), String> {
    let max_bytes = match target {
        EncodeTarget::Emote { .. } => MAX_EMOTE_ANIM_BYTES,
        EncodeTarget::Thumb { .. } | EncodeTarget::Full { .. } => MAX_THUMB_ANIM_BYTES,
    };
    let min_dur = Duration::from_millis(MIN_FRAME_MS);
    let mut out: Vec<(Protocol, Duration)> = Vec::new();
    let mut total_bytes: usize = 0;

    for frame in frames.into_iter().take(MAX_RAW_ANIM_FRAMES) {
        let frame = frame.map_err(|e| map_err(e).to_string())?;
        let delay = frame_delay(frame.delay());
        // Zbyt szybkie klatki (< 50 ms) łączymy z poprzednią, zachowując realny czas trwania.
        if let Some((_, last_delay)) = out.last_mut()
            && *last_delay < min_dur
        {
            *last_delay += delay;
            continue;
        }
        if !out.is_empty() && (out.len() >= MAX_ANIM_FRAMES || total_bytes >= max_bytes) {
            break;
        }
        let (proto, budget) = encode_one_frame(picker, frame.into_buffer(), target)?;
        total_bytes = total_bytes.saturating_add(budget);
        out.push((proto, delay));
    }
    if out.is_empty() {
        return Err(MediaError::Empty.to_string());
    }
    Ok((AnimatedProtocol::from_frames(out), total_bytes))
}

/// Oblicza rozmiar w komórkach i rozmiar docelowy w pikselach z zachowaniem proporcji.
fn target_geometry(orig_w: u32, orig_h: u32, target: EncodeTarget) -> (u16, u16, u32, u32) {
    match target {
        EncodeTarget::Emote { font } => {
            let max_w = u32::from(font.0.max(1)) * 2;
            let max_h = u32::from(font.1.saturating_sub(2)).max(1);
            let scale = (f64::from(max_w) / f64::from(orig_w.max(1)))
                .min(f64::from(max_h) / f64::from(orig_h.max(1)));
            let w = ((f64::from(orig_w) * scale).round() as u32).clamp(1, max_w);
            let h = ((f64::from(orig_h) * scale).round() as u32).clamp(1, max_h);
            (2, 1, w, h)
        }
        EncodeTarget::Thumb { font, max_rows, max_cols } | EncodeTarget::Full { font, max_rows, max_cols } => {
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
    let min_dur = Duration::from_millis(MIN_FRAME_MS);
    let mut prepared: Vec<(RgbaImage, Duration)> = Vec::new();
    let max_bytes = match target {
        EncodeTarget::Emote { .. } => MAX_EMOTE_ANIM_BYTES,
        EncodeTarget::Thumb { .. } | EncodeTarget::Full { .. } => MAX_THUMB_ANIM_BYTES,
    };
    let mut raw_est: usize = 0;

    for frame in frames.into_iter().take(MAX_RAW_ANIM_FRAMES) {
        let frame = frame.map_err(|e| map_err(e).to_string())?;
        let delay = frame_delay(frame.delay());
        if let Some((_, last_delay)) = prepared.last_mut()
            && *last_delay < min_dur
        {
            *last_delay += delay;
            continue;
        }
        if !prepared.is_empty() && (prepared.len() >= MAX_ANIM_FRAMES || raw_est >= max_bytes) {
            break;
        }
        let buf = frame.into_buffer();
        let resized = match target {
            EncodeTarget::Emote { font } => emote_canvas(&buf, font),
            EncodeTarget::Thumb { .. } | EncodeTarget::Full { .. } => {
                image::imageops::resize(&buf, disp_w, disp_h, FilterType::Triangle)
            }
        };
        raw_est = raw_est.saturating_add(resized.width() as usize * resized.height() as usize);
        prepared.push((resized, delay));
    }
    if prepared.is_empty() {
        return Err(MediaError::Empty.to_string());
    }
    if prepared.len() == 1 {
        let (img, _) = prepared.pop().unwrap();
        let budget = (img.width() as usize * img.height() as usize).max(1024);
        let proto = encode(picker, img, cols, rows)?;
        return Ok((AnimatedProtocol::static_one(proto), budget));
    }
    let mut gif_bytes = Vec::new();
    {
        let mut enc = GifEncoder::new_with_speed(&mut gif_bytes, 10);
        enc.set_repeat(Repeat::Infinite).map_err(|e| e.to_string())?;
        for (img, dur) in prepared {
            let ms = dur.as_millis().clamp(10, u128::from(u32::MAX)) as u32;
            let frame = Frame::from_parts(flatten_on_black(&img), 0, 0, Delay::from_numer_denom_ms(ms, 1));
            enc.encode_frame(frame).map_err(|e| e.to_string())?;
        }
    }
    let (w_out, h_out) = match target {
        EncodeTarget::Emote { font } => (u32::from(font.0.max(1)) * 2, u32::from(font.1.saturating_sub(2)).max(1)),
        EncodeTarget::Thumb { .. } | EncodeTarget::Full { .. } => (disp_w, disp_h),
    };
    let (proto, budget) = iterm2_native_gif(&gif_bytes, w_out, h_out, cols, rows, picker.tmux_detected());
    Ok((AnimatedProtocol::static_one(proto), budget))
}

/// Dekoduje i koduje obrazek lub animację (GIF, APNG, animowany WebP) strumieniowo klatka po klatce.
/// Dla `ProtocolType::Iterm2` wysyła pojedynczy natywny animowany GIF (płynne odtwarzanie bez migotania).
pub fn encode_animated(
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
            use image::{AnimationDecoder, codecs::gif::GifDecoder};
            let decoder = GifDecoder::new(Cursor::new(bytes)).map_err(|e| map_err(e).to_string())?;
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
            return encode_frame_stream(picker, target, decoder.into_frames());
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
                return encode_frame_stream(picker, target, apng.into_frames());
            }
        }
        ImageFormat::WebP => {
            use image::{AnimationDecoder, codecs::webp::WebPDecoder};
            let decoder = WebPDecoder::new(Cursor::new(bytes)).map_err(|e| map_err(e).to_string())?;
            if decoder.has_animation() {
                if is_iterm2 {
                    return encode_iterm2_animated_gif(picker, target, orig_w, orig_h, decoder.into_frames());
                }
                return encode_frame_stream(picker, target, decoder.into_frames());
            }
        }
        _ => {}
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| MediaError::Decode(e.to_string()).to_string())?;
    reader.limits(limits());
    let img = reader.decode().map_err(|e| map_err(e).to_string())?.to_rgba8();
    let (proto, budget) = encode_one_frame(picker, img, target)?;
    Ok((AnimatedProtocol::static_one(proto), budget))
}

/// Pamięć obrazków: emotki bez limitu (jest ich kilkaset), miniatury LRU po bajtach.
pub struct ImageStore {
    emotes: HashMap<String, AnimatedProtocol>,
    thumbs: HashMap<String, (AnimatedProtocol, usize)>,
    order: Vec<String>,
    bytes: usize,
    budget: usize,
    failed: HashSet<String>,
}

impl ImageStore {
    pub fn new(thumb_budget_bytes: usize) -> Self {
        Self {
            emotes: HashMap::new(),
            thumbs: HashMap::new(),
            order: Vec::new(),
            bytes: 0,
            budget: thumb_budget_bytes,
            failed: HashSet::new(),
        }
    }

    pub fn put_emote(&mut self, file: &str, p: AnimatedProtocol) {
        self.emotes.insert(file.to_string(), p);
    }

    pub fn emote(&self, file: &str) -> Option<&AnimatedProtocol> {
        self.emotes.get(file)
    }

    pub fn has_emote(&self, file: &str) -> bool {
        self.emotes.contains_key(file)
    }

    /// Dodaje miniaturę; najstarsze wpisy są usuwane, gdy przekroczono budżet.
    pub fn put_thumb(&mut self, key: &str, p: AnimatedProtocol, bytes: usize) {
        if let Some((_, old)) = self.thumbs.remove(key) {
            self.bytes -= old;
            self.order.retain(|k| k != key);
        }
        self.thumbs.insert(key.to_string(), (p, bytes));
        self.order.push(key.to_string());
        self.bytes += bytes;
        while self.bytes > self.budget && self.order.len() > 1 {
            let oldest = self.order.remove(0);
            if let Some((_, size)) = self.thumbs.remove(&oldest) {
                self.bytes -= size;
            }
        }
    }

    /// Dostęp do miniatury; oznacza ją jako ostatnio używaną.
    pub fn thumb(&mut self, key: &str) -> Option<&AnimatedProtocol> {
        if !self.thumbs.contains_key(key) {
            return None;
        }
        self.order.retain(|k| k != key);
        self.order.push(key.to_string());
        self.thumbs.get(key).map(|(p, _)| p)
    }

    /// Podgląd miniatury bez ruszania kolejności LRU (do liczenia opóźnień animacji).
    pub fn peek_thumb(&self, key: &str) -> Option<&AnimatedProtocol> {
        self.thumbs.get(key).map(|(p, _)| p)
    }

    pub fn has_thumb(&self, key: &str) -> bool {
        self.thumbs.contains_key(key)
    }

    pub fn failed(&mut self, key: &str) {
        self.failed.insert(key.to_string());
    }

    pub fn is_failed(&self, key: &str) -> bool {
        self.failed.contains(key)
    }

    pub fn thumb_bytes(&self) -> usize {
        self.bytes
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
            EncodeTarget::Thumb { font: (10, 20), max_rows: 4, max_cols: 10 },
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
}
