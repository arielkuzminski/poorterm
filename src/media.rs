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

/// Maksymalna liczba klatek przeglądanych przy szukaniu widocznej klatki animacji.
const MAX_FRAMES: usize = 120;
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
fn check_dimensions(bytes: &[u8]) -> Result<ImageFormat, MediaError> {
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
    Ok(format)
}

/// Dekoduje obrazek. APNG/GIF/animowany WebP → pierwsza klatka z widoczną treścią; inne → zwykły obraz.
pub fn decode_representative(bytes: &[u8]) -> Result<RgbaImage, MediaError> {
    if bytes.is_empty() {
        return Err(MediaError::Empty);
    }
    let format = check_dimensions(bytes)?;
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
