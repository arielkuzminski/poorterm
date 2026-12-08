//! Obrazki: dekodowanie z limitami, klatka reprezentatywna (APNG), skalowanie do komórek,
//! kodowanie do protokołu terminala i pamięć podręczna LRU po bajtach.

use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
};

use image::{DynamicImage, ImageFormat, ImageReader, Limits, Rgba, RgbaImage, imageops::FilterType};
use ratatui::layout::Size;
use ratatui_image::{Resize, picker::Picker, protocol::Protocol};

/// Rozmiar komórki terminala w pikselach `(szerokość, wysokość)`.
pub type FontSize = (u16, u16);

/// Maksymalna liczba klatek przeglądanych przy szukaniu widocznej klatki APNG.
const MAX_FRAMES: usize = 120;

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
    l.max_image_width = Some(4096);
    l.max_image_height = Some(4096);
    l.max_alloc = Some(64 * 1024 * 1024);
    l
}

fn map_err(e: image::ImageError) -> MediaError {
    match e {
        image::ImageError::Limits(_) => MediaError::TooLarge,
        other => MediaError::Decode(other.to_string()),
    }
}

/// Dekoduje obrazek. APNG → klatka z widoczną treścią, GIF/WebP/JPEG → pierwsza klatka.
pub fn decode_representative(bytes: &[u8]) -> Result<RgbaImage, MediaError> {
    if bytes.is_empty() {
        return Err(MediaError::Empty);
    }
    let format = image::guess_format(bytes).map_err(map_err)?;
    if format == ImageFormat::Png {
        // Zwykły PNG też przechodzi przez dekoder APNG; gdy ten odmówi, idziemy zwykłą ścieżką.
        if let Ok(Some(img)) = decode_apng_frame(bytes) {
            return Ok(img);
        }
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| MediaError::Decode(e.to_string()))?;
    reader.limits(limits());
    let img = reader.decode().map_err(map_err)?;
    Ok(img.to_rgba8())
}

/// Klatki APNG (lub jedna klatka zwykłego PNG); wybór przez `pick_frame`.
fn decode_apng_frame(bytes: &[u8]) -> Result<Option<RgbaImage>, MediaError> {
    use image::{AnimationDecoder, codecs::png::PngDecoder};
    let decoder = PngDecoder::new(Cursor::new(bytes)).map_err(map_err)?;
    let apng = decoder.apng().map_err(map_err)?;
    let mut frames = Vec::new();
    for frame in apng.into_frames().take(MAX_FRAMES) {
        let frame = frame.map_err(map_err)?;
        frames.push(frame.into_buffer());
    }
    Ok(pick_frame(frames))
}

/// Pierwsza klatka z ≥ 5% nieprzezroczystych pikseli; inaczej klatka z ich największą liczbą.
pub fn pick_frame(frames: Vec<RgbaImage>) -> Option<RgbaImage> {
    let visible = |img: &RgbaImage| {
        let total = img.pixels().len().max(1);
        let count = img.pixels().filter(|p| p[3] > 0).count();
        (count, count * 100 / total)
    };
    let mut best: Option<(usize, RgbaImage)> = None;
    for img in frames {
        let (count, percent) = visible(&img);
        if percent >= 5 {
            return Some(img);
        }
        if best.as_ref().is_none_or(|(c, _)| count > *c) {
            best = Some((count, img));
        }
    }
    best.map(|(_, img)| img)
}

/// Płótno emotki: `2·font.0` × `min(18, font.1-2)` px, obrazek wyśrodkowany, tło przezroczyste.
pub fn emote_canvas(img: &RgbaImage, font: FontSize) -> RgbaImage {
    let canvas_w = u32::from(font.0) * 2;
    let canvas_h = u32::from(font.1.saturating_sub(2)).clamp(1, 18);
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

/// Koduje obrazek do protokołu terminala (Sixel albo półbloki) o rozmiarze w komórkach.
pub fn encode(picker: &Picker, img: RgbaImage, cols: u16, rows: u16) -> Result<Protocol, String> {
    picker
        .new_protocol(DynamicImage::ImageRgba8(img), Size::new(cols, rows), Resize::Fit(None))
        .map_err(|e| e.to_string())
}

/// Pamięć obrazków: emotki bez limitu (jest ich kilkaset), miniatury LRU po bajtach.
pub struct ImageStore {
    emotes: HashMap<String, Protocol>,
    thumbs: HashMap<String, (Protocol, usize)>,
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

    pub fn put_emote(&mut self, file: &str, p: Protocol) {
        self.emotes.insert(file.to_string(), p);
    }

    pub fn emote(&self, file: &str) -> Option<&Protocol> {
        self.emotes.get(file)
    }

    pub fn has_emote(&self, file: &str) -> bool {
        self.emotes.contains_key(file)
    }

    /// Dodaje miniaturę; najstarsze wpisy są usuwane, gdy przekroczono budżet.
    pub fn put_thumb(&mut self, key: &str, p: Protocol, bytes: usize) {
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
    pub fn thumb(&mut self, key: &str) -> Option<&Protocol> {
        if !self.thumbs.contains_key(key) {
            return None;
        }
        self.order.retain(|k| k != key);
        self.order.push(key.to_string());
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
    }

    #[test]
    fn lru_evicts_oldest_over_budget() {
        let picker = Picker::halfblocks();
        let proto = || encode(&picker, solid(8, 8, 255), 2, 1).unwrap();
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
}
