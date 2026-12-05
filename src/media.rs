//! Obrazki: dekodowanie, klatka reprezentatywna, pamięć zakodowanych obrazków.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Cursor;

use image::{
    AnimationDecoder, DynamicImage, ImageError, Limits, RgbaImage, codecs::png::PngDecoder,
    imageops::FilterType,
};
use ratatui_image::{protocol::Protocol, sliced::SlicedProtocol};

/// Błędy dekodowania obrazka.
#[derive(Debug)]
pub enum MediaError {
    Decode(String),
    TooLarge,
    Empty,
}

/// Rozmiar komórki terminala w pikselach (szerokość, wysokość).
pub type FontSize = (u16, u16);

const MAX_DIMENSION: u32 = 4096;
const MAX_ALLOC: u64 = 64 * 1024 * 1024;
/// Minimalny udział nieprzezroczystych pikseli, by klatka APNG uchodziła za widoczną.
const VISIBLE_RATIO: f64 = 0.05;

fn limits() -> Limits {
    let mut l = Limits::default();
    l.max_image_width = Some(MAX_DIMENSION);
    l.max_image_height = Some(MAX_DIMENSION);
    l.max_alloc = Some(MAX_ALLOC);
    l
}

fn map_err(e: ImageError) -> MediaError {
    match e {
        ImageError::Limits(_) => MediaError::TooLarge,
        other => MediaError::Decode(other.to_string()),
    }
}

fn opaque_pixels(img: &RgbaImage) -> usize {
    img.pixels().filter(|p| p.0[3] > 0).count()
}

/// Dekoduje obrazek do jednej klatki RGBA. Dla APNG wybiera pierwszą klatkę z co najmniej
/// 5% nieprzezroczystych pikseli (inaczej klatkę z ich największą liczbą); dla GIF/WebP
/// i zwykłych obrazków — pierwszą klatkę. Wymiary i pamięć są ograniczone (`image::Limits`).
pub fn decode_representative(bytes: &[u8]) -> Result<RgbaImage, MediaError> {
    if bytes.is_empty() {
        return Err(MediaError::Empty);
    }
    // Wykrycie PNG po sygnaturze, żeby móc sprawdzić APNG.
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let decoder = PngDecoder::with_limits(Cursor::new(bytes), limits()).map_err(map_err)?;
        if decoder.is_apng().map_err(map_err)? {
            return representative_apng(decoder);
        }
        return DynamicImage::from_decoder(decoder)
            .map(|d| d.to_rgba8())
            .map_err(map_err);
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| MediaError::Decode(e.to_string()))?;
    reader.limits(limits());
    reader.decode().map(|d| d.to_rgba8()).map_err(map_err)
}

fn representative_apng(decoder: PngDecoder<Cursor<&[u8]>>) -> Result<RgbaImage, MediaError> {
    let apng = decoder.apng().map_err(map_err)?;
    let mut best: Option<(usize, RgbaImage)> = None;
    for frame in apng.into_frames() {
        let img = frame.map_err(map_err)?.into_buffer();
        let total = (img.width() as usize) * (img.height() as usize);
        let opaque = opaque_pixels(&img);
        if total > 0 && opaque as f64 >= VISIBLE_RATIO * total as f64 {
            return Ok(img);
        }
        if best.as_ref().is_none_or(|(n, _)| opaque > *n) {
            best = Some((opaque, img));
        }
    }
    best.map(|(_, img)| img).ok_or(MediaError::Empty)
}

/// Płótno emotki: 2·szerokość komórki × min(18, wysokość komórki − 2) px, obrazek
/// przeskalowany z zachowaniem proporcji, wyśrodkowany, tło przezroczyste.
pub fn emote_canvas(img: &RgbaImage, font: FontSize) -> RgbaImage {
    let cell_w = u32::from(font.0) * 2;
    let px = 18u32.min(u32::from(font.1).saturating_sub(2)).max(1);
    let mut canvas = RgbaImage::from_pixel(cell_w, px, image::Rgba([0, 0, 0, 0]));
    if img.width() == 0 || img.height() == 0 {
        return canvas;
    }
    let side = px.min(cell_w);
    let scaled = DynamicImage::ImageRgba8(img.clone())
        .resize(side, side, FilterType::Lanczos3)
        .to_rgba8();
    let off_x = (cell_w - scaled.width()) / 2;
    let off_y = (px - scaled.height()) / 2;
    image::imageops::overlay(&mut canvas, &scaled, i64::from(off_x), i64::from(off_y));
    canvas
}

/// Rozmiar miniatury w komórkach: zachowuje proporcje, mieści się w `max_cols`×`max_rows`,
/// co najmniej 1×1.
pub fn thumb_cells(w: u32, h: u32, font: FontSize, max_rows: u16, max_cols: u16) -> (u16, u16) {
    if w == 0 || h == 0 || font.0 == 0 || font.1 == 0 {
        return (1, 1);
    }
    let (fw, fh) = (f64::from(font.0), f64::from(font.1));
    let (w, h) = (f64::from(w), f64::from(h));
    let max_cols = f64::from(max_cols.max(1));
    let max_rows = f64::from(max_rows.max(1));
    // Skala (komórki na piksel obrazka) ograniczona z obu stron, bez powiększania.
    let scale = (max_cols * fw / w).min(max_rows * fh / h).min(1.0);
    let cols = (w * scale / fw).round().clamp(1.0, max_cols);
    let rows = (h * scale / fh).round().clamp(1.0, max_rows);
    (cols as u16, rows as u16)
}

/// Pamięć zakodowanych obrazków: emotki (bez limitu) i miniatury (LRU po bajtach).
pub struct ImageStore {
    emotes: HashMap<String, Protocol>,
    thumbs: HashMap<String, (SlicedProtocol, usize)>,
    /// Kolejność użycia: front = najstarszy.
    order: VecDeque<String>,
    used: usize,
    budget: usize,
    failed: HashSet<String>,
}

impl ImageStore {
    pub fn new(thumb_budget_bytes: usize) -> Self {
        Self {
            emotes: HashMap::new(),
            thumbs: HashMap::new(),
            order: VecDeque::new(),
            used: 0,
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

    fn touch(&mut self, key: &str) {
        if let Some(pos) = self.order.iter().position(|k| k == key)
            && let Some(k) = self.order.remove(pos)
        {
            self.order.push_back(k);
        }
    }

    /// Dodaje miniaturę; po przekroczeniu budżetu usuwa najdawniej używane
    /// (nowo dodana zostaje zawsze).
    pub fn put_thumb(&mut self, key: &str, p: SlicedProtocol, bytes: usize) {
        if let Some((_, old)) = self.thumbs.remove(key) {
            self.used -= old;
            self.order.retain(|k| k != key);
        }
        self.thumbs.insert(key.to_string(), (p, bytes));
        self.order.push_back(key.to_string());
        self.used += bytes;
        while self.used > self.budget && self.order.len() > 1 {
            if let Some(oldest) = self.order.pop_front()
                && let Some((_, b)) = self.thumbs.remove(&oldest)
            {
                self.used -= b;
            }
        }
    }

    /// Zwraca miniaturę i odświeża jej pozycję w LRU.
    pub fn thumb(&mut self, key: &str) -> Option<&SlicedProtocol> {
        if !self.thumbs.contains_key(key) {
            return None;
        }
        self.touch(key);
        self.thumbs.get(key).map(|(p, _)| p)
    }

    /// Zapamiętuje, że obrazek o tym kluczu się nie udał (bez ponawiania).
    pub fn failed(&mut self, key: &str) {
        self.failed.insert(key.to_string());
    }

    pub fn is_failed(&self, key: &str) -> bool {
        self.failed.contains(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, Rgba, RgbaImage};
    use ratatui::layout::Size;
    use ratatui_image::{Resize, picker::Picker};

    fn png_bytes(w: u32, h: u32, px: [u8; 4]) -> Vec<u8> {
        let img = RgbaImage::from_pixel(w, h, Rgba(px));
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    /// Syntetyczny APNG: każda klatka to jednolity kolor RGBA.
    fn apng_bytes(w: u32, h: u32, frames: &[[u8; 4]]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_animated(frames.len() as u32, 0).unwrap();
            enc.set_frame_delay(1, 10).unwrap();
            let mut writer = enc.write_header().unwrap();
            for px in frames {
                let data: Vec<u8> = (0..w * h).flat_map(|_| *px).collect();
                writer.write_image_data(&data).unwrap();
            }
            writer.finish().unwrap();
        }
        out
    }

    #[test]
    fn apng_with_empty_first_frame_picks_visible() {
        let bytes = apng_bytes(8, 8, &[[0, 0, 0, 0], [200, 10, 10, 255]]);
        let img = decode_representative(&bytes).unwrap();
        assert_eq!(img.get_pixel(0, 0).0, [200, 10, 10, 255]);
    }

    #[test]
    fn apng_first_visible_frame_wins() {
        let bytes = apng_bytes(8, 8, &[[1, 2, 3, 255], [200, 10, 10, 255]]);
        let img = decode_representative(&bytes).unwrap();
        assert_eq!(img.get_pixel(0, 0).0, [1, 2, 3, 255]);
    }

    #[test]
    fn plain_png_decodes() {
        let img = decode_representative(&png_bytes(5, 3, [9, 8, 7, 255])).unwrap();
        assert_eq!((img.width(), img.height()), (5, 3));
        assert_eq!(img.get_pixel(1, 1).0, [9, 8, 7, 255]);
    }

    #[test]
    fn corrupt_image_is_error() {
        assert!(matches!(
            decode_representative(b"to na pewno nie jest obrazek"),
            Err(MediaError::Decode(_))
        ));
        let mut png = png_bytes(16, 16, [1, 2, 3, 255]);
        png.truncate(png.len() / 2);
        assert!(decode_representative(&png).is_err());
        assert!(matches!(decode_representative(&[]), Err(MediaError::Empty)));
    }

    #[test]
    fn huge_dimensions_rejected() {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, 20000, 20000);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let _ = enc.write_header().unwrap();
        }
        assert!(matches!(
            decode_representative(&out),
            Err(MediaError::TooLarge)
        ));
    }

    #[test]
    fn thumb_cells_keeps_ratio() {
        let (cols, rows) = thumb_cells(704, 332, (10, 20), 6, 40);
        assert!(rows <= 6 && cols <= 40);
        assert!((i32::from(cols) - 26).abs() <= 1, "cols = {cols}");
        assert!((i32::from(rows) - 6).abs() <= 1, "rows = {rows}");
        assert_eq!(thumb_cells(1, 1000, (10, 20), 6, 40).0, 1);
        assert_eq!(thumb_cells(0, 0, (10, 20), 6, 40), (1, 1));
    }

    #[test]
    fn emote_canvas_size() {
        let img = RgbaImage::from_pixel(112, 112, Rgba([255, 0, 0, 255]));
        let c = emote_canvas(&img, (10, 20));
        assert_eq!((c.width(), c.height()), (20, 18));
        // Środek wypełniony, lewy górny róg (poza wyśrodkowanym obrazkiem) przezroczysty.
        assert_eq!(c.get_pixel(10, 9).0[3], 255);
        assert_eq!(c.get_pixel(0, 0).0[3], 0);
        let c2 = emote_canvas(&img, (8, 14));
        assert_eq!((c2.width(), c2.height()), (16, 12));
    }

    fn dummy_thumb(picker: &Picker) -> SlicedProtocol {
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(20, 20, Rgba([1, 2, 3, 255])));
        SlicedProtocol::new(picker, img, Some(Size::new(2, 1))).unwrap()
    }

    #[test]
    fn lru_evicts_oldest_over_budget() {
        let picker = Picker::halfblocks();
        let mut store = ImageStore::new(100);
        store.put_thumb("a", dummy_thumb(&picker), 40);
        store.put_thumb("b", dummy_thumb(&picker), 40);
        // Odczyt "a" odświeża jego pozycję — najstarszy staje się "b".
        assert!(store.thumb("a").is_some());
        store.put_thumb("c", dummy_thumb(&picker), 40);
        assert!(store.thumb("b").is_none());
        assert!(store.thumb("a").is_some());
        assert!(store.thumb("c").is_some());
    }

    #[test]
    fn emotes_and_failed_are_remembered() {
        let picker = Picker::halfblocks();
        let mut store = ImageStore::new(100);
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(20, 18, Rgba([1, 2, 3, 255])));
        let p = picker
            .new_protocol(img, Size::new(2, 1), Resize::Fit(None))
            .unwrap();
        store.put_emote("x.png", p);
        assert!(store.emote("x.png").is_some());
        assert!(store.emote("y.png").is_none());
        assert!(!store.is_failed("k"));
        store.failed("k");
        assert!(store.is_failed("k"));
    }
}
