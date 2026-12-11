//! Dekodery znaczników i JSON rozszerzeń Poorchata (research 01, 02, 04, 05, 06).
//!
//! Kształty bywają różne, więc tam, gdzie to możliwe, pola czytamy ręcznie z `serde_json::Value`.
//! Każdy dekoder zwraca `None` (albo wartość domyślną) zamiast paniki.

use base64::Engine as _;
use serde::Deserialize;
use serde_json::Value;

pub type Rgb = (u8, u8, u8);

/// Kolor `#rrggbb` albo `#rgb`.
pub fn parse_color(v: &str) -> Option<Rgb> {
    let hex = v.strip_prefix('#')?;
    let digits: Vec<u8> = hex.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
    match digits.as_slice() {
        [r, g, b] => Some((r * 17, g * 17, b * 17)),
        [r1, r2, g1, g2, b1, b2] => Some((r1 * 16 + r2, g1 * 16 + g2, b1 * 16 + b2)),
        _ => None,
    }
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Subscription {
    pub months: u32,
    pub badge: Option<u32>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Gifter {
    pub months: u32,
    pub badge: Option<u32>,
    pub week_position: Option<u32>,
}

pub fn parse_subscription(v: &str) -> Option<Subscription> {
    serde_json::from_str(v).ok()
}

pub fn parse_gifter(v: &str) -> Option<Gifter> {
    serde_json::from_str(v).ok()
}

/// Cytowana wiadomość z `replymessage` (treść przychodzi w base64).
#[derive(Clone, Debug, PartialEq)]
pub struct ReplyMeta {
    pub id: String,
    pub user_name: Option<String>,
    pub text: String,
}

pub fn decode_reply_message(v: &str) -> Option<ReplyMeta> {
    let data: Value = serde_json::from_str(v).ok()?;
    let id = str_field(&data, "id")?;
    let user_name = str_field(&data, "user_name");
    let raw = str_field(&data, "message").unwrap_or_default();
    let text = base64::engine::general_purpose::STANDARD
        .decode(raw.as_bytes())
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or(raw);
    Some(ReplyMeta { id, user_name, text })
}

/// Obrazek z załącznika albo osadzenia. `url` to oryginał, `signed_url` to gotowa miniatura.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageRef {
    pub url: String,
    pub signed_url: Option<String>,
    pub width: u32,
    pub height: u32,
}

impl ImageRef {
    /// Adres do pobrania: `signed_url` (miniatura), a gdy go brak — `url`.
    pub fn best_url(&self) -> &str {
        self.signed_url.as_deref().unwrap_or(&self.url)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum AttachmentKind {
    Image,
    Video,
    Audio,
    File,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    pub id: String,
    pub kind: AttachmentKind,
    pub name: String,
    pub size: u64,
    pub url: String,
    pub image: Option<ImageRef>,
}

/// Znacznik `poorchat.net/attachment`: tablica obiektów. Błędne elementy są pomijane.
pub fn parse_attachments(v: &str) -> Vec<Attachment> {
    match serde_json::from_str::<Value>(v) {
        Ok(Value::Array(items)) => items.iter().filter_map(parse_attachment_value).collect(),
        Ok(obj @ Value::Object(_)) => parse_attachment_value(&obj).into_iter().collect(),
        _ => Vec::new(),
    }
}

fn is_audio_name(name: &str) -> bool {
    let Some(ext) = name.rsplit('.').next() else {
        return false;
    };
    name.contains('.')
        && matches!(
            ext.to_ascii_lowercase().as_str(),
            "mid" | "midi" | "mp3" | "ogg" | "opus" | "flac" | "wav" | "m4a" | "aac"
        )
}

pub fn parse_attachment_value(v: &Value) -> Option<Attachment> {
    let url = str_field(v, "url")?;
    let id = id_field(v).unwrap_or_default();
    let name = str_field(v, "name").unwrap_or_default();
    let kind = match str_field(v, "type").as_deref() {
        Some("image") => AttachmentKind::Image,
        Some("video") => AttachmentKind::Video,
        Some("audio") => AttachmentKind::Audio,
        _ if is_audio_name(&name) => AttachmentKind::Audio,
        _ => AttachmentKind::File,
    };
    Some(Attachment {
        id,
        kind,
        name,
        size: v.get("size").and_then(Value::as_u64).unwrap_or(0),
        url,
        image: first_image(v),
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuotedMessage {
    pub user_name: Option<String>,
    pub text: String,
}

/// Osadzenie `EMBED` (podgląd linku generowany przez serwer).
#[derive(Clone, Debug, PartialEq)]
pub struct Embed {
    pub kind: String,
    pub url: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub provider: Option<String>,
    pub color: Option<Rgb>,
    pub image: Option<ImageRef>,
    pub player_url: Option<String>,
    pub video_url: Option<String>,
    pub audio_url: Option<String>,
    pub quoted: Option<QuotedMessage>,
}

pub fn parse_embed_value(v: &Value) -> Option<Embed> {
    let url = str_field(v, "url")?;
    let kind = str_field(v, "type").unwrap_or_else(|| String::from("link"));
    let quoted = if kind == "message" {
        v.get("message").map(|m| QuotedMessage {
            user_name: m.get("user").and_then(|u| str_field(u, "name")),
            text: str_field(m, "message").unwrap_or_default(),
        })
    } else {
        None
    };
    Some(Embed {
        kind,
        url,
        title: str_field(v, "title"),
        description: str_field(v, "description"),
        provider: str_field(v, "provider"),
        color: str_field(v, "color").and_then(|c| parse_color(&c)),
        image: first_image(v),
        player_url: first_url(v, "player"),
        video_url: first_url(v, "video"),
        audio_url: first_url(v, "audio"),
        quoted,
    })
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct EmoteDef {
    pub name: String,
    pub file: String,
    #[serde(default)]
    pub subscribers_only: bool,
}

/// `msgid` (UUIDv1) → czas serwera. Inne wersje UUID dają `None`.
pub fn msgid_time(id: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    let parts: Vec<&str> = id.split('-').collect();
    if parts.len() != 5 || [8, 4, 4, 4, 12].iter().zip(&parts).any(|(n, p)| p.len() != *n) {
        return None;
    }
    if !parts[2].starts_with('1') {
        return None;
    }
    let time_low = u64::from_str_radix(parts[0], 16).ok()?;
    let time_mid = u64::from_str_radix(parts[1], 16).ok()?;
    let time_hi = u64::from_str_radix(parts[2], 16).ok()? & 0x0fff;
    let ticks = (time_hi << 48) | (time_mid << 32) | time_low; // 100 ns od 1582-10-15
    const UNIX_OFFSET: u64 = 0x01B2_1DD2_1381_4000;
    let since_unix = ticks.checked_sub(UNIX_OFFSET)?;
    let secs = i64::try_from(since_unix / 10_000_000).ok()?;
    let nanos = u32::try_from((since_unix % 10_000_000) * 100).ok()?;
    chrono::TimeZone::timestamp_opt(&chrono::Utc, secs, nanos).single()
}

// --- pomocnicze -----------------------------------------------------------

fn str_field(v: &Value, key: &str) -> Option<String> {
    v.get(key)?.as_str().map(str::to_string)
}

fn id_field(v: &Value) -> Option<String> {
    match v.get("id")? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn first_url(v: &Value, key: &str) -> Option<String> {
    v.get(key)?.as_array()?.first()?.get("url")?.as_str().map(str::to_string)
}

fn first_image(v: &Value) -> Option<ImageRef> {
    let first = v.get("image")?.as_array()?.first()?;
    let url = str_field(first, "url")?;
    let dim = |k: &str| first.get(k).and_then(Value::as_u64).unwrap_or(0) as u32;
    Some(ImageRef {
        url,
        signed_url: str_field(first, "signed_url"),
        width: dim("width"),
        height: dim("height"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn msgid_time_matches_server_clock() {
        let t = msgid_time("9a3c1759-f0e6-11f1-8aa0-6df85ec12e95").unwrap();
        let expected = chrono::DateTime::parse_from_rfc3339("2026-12-05T20:01:04.596Z").unwrap();
        let diff = (t - expected.with_timezone(&chrono::Utc)).num_milliseconds().abs();
        assert!(diff <= 1, "różnica {diff} ms, czas {t}");
    }

    #[test]
    fn msgid_time_rejects_non_v1() {
        assert!(msgid_time("9a3c1759-f0e6-4af1-8aa0-6df85ec12e95").is_none());
        assert!(msgid_time("nie-uuid").is_none());
    }

    #[test]
    fn parse_color_variants() {
        assert_eq!(parse_color("#FFFF00"), Some((255, 255, 0)));
        assert_eq!(parse_color("#fa0"), Some((255, 170, 0)));
        assert_eq!(parse_color("zly"), None);
        assert_eq!(parse_color("#12345"), None);
    }

    #[test]
    fn decode_reply_message_base64() {
        let msg = base64::engine::general_purpose::STANDARD.encode("zażółć 😀");
        let raw = json!({"id": "f0e7", "user_name": "nick1", "message": msg}).to_string();
        let r = decode_reply_message(&raw).unwrap();
        assert_eq!(r.id, "f0e7");
        assert_eq!(r.user_name.as_deref(), Some("nick1"));
        assert_eq!(r.text, "zażółć 😀");
    }

    #[test]
    fn subscription_and_gifter() {
        assert_eq!(
            parse_subscription(r#"{"months": 43, "badge": 12}"#),
            Some(Subscription { months: 43, badge: Some(12) })
        );
        assert_eq!(
            parse_gifter(r#"{"months": 62, "badge": null, "week_position": null}"#),
            Some(Gifter { months: 62, badge: None, week_position: None })
        );
        assert!(parse_subscription("nie json").is_none());
    }

    #[test]
    fn attachment_image_uses_signed_url() {
        let raw = json!([{
            "id": "a1", "type": "image", "name": "cyceron.png", "size": 486000,
            "url": "https://cdn.poorchat.net/x.png",
            "image": [{"url": "https://cdn.poorchat.net/x.png",
                       "signed_url": "https://attachments.poorchat.net/y.png",
                       "width": 704, "height": 332}]
        }])
        .to_string();
        let list = parse_attachments(&raw);
        assert_eq!(list.len(), 1);
        let img = list[0].image.as_ref().unwrap();
        assert_eq!((img.width, img.height), (704, 332));
        assert_eq!(img.best_url(), "https://attachments.poorchat.net/y.png");
        assert_eq!(list[0].kind, AttachmentKind::Image);
    }

    #[test]
    fn attachment_audio_and_file_without_image() {
        let raw = json!([
            {"id": "m1", "type": "file", "name": "plik.mid", "size": 1234, "url": "https://cdn.poorchat.net/m.mid"},
            {"id": "f1", "type": "file", "name": "archiwum.zip", "size": 999, "url": "https://cdn.poorchat.net/a.zip"}
        ])
        .to_string();
        let list = parse_attachments(&raw);
        assert_eq!(list[0].kind, AttachmentKind::Audio);
        assert!(list[0].image.is_none());
        assert_eq!(list[0].name, "plik.mid");
        assert_eq!(list[1].kind, AttachmentKind::File);
    }

    #[test]
    fn embed_youtube_link_with_player() {
        let v = json!({"type": "link", "url": "https://youtu.be/abc", "provider": "YouTube",
                       "title": "Film", "color": "#ff0000",
                       "player": [{"url": "https://www.youtube.com/embed/abc"}],
                       "image": [{"url": "https://i.ytimg.com/vi/abc/max.jpg"}]});
        let e = parse_embed_value(&v).unwrap();
        assert_eq!(e.kind, "link");
        assert_eq!(e.provider.as_deref(), Some("YouTube"));
        assert_eq!(e.player_url.as_deref(), Some("https://www.youtube.com/embed/abc"));
        assert_eq!(e.color, Some((255, 0, 0)));
    }

    #[test]
    fn embed_video_mp4() {
        let v = json!({"type": "video", "url": "https://x/y.mp4", "video": [{"url": "https://x/y.mp4"}]});
        let e = parse_embed_value(&v).unwrap();
        assert_eq!(e.kind, "video");
        assert_eq!(e.video_url.as_deref(), Some("https://x/y.mp4"));
    }

    #[test]
    fn embed_message_quote() {
        let v = json!({"type": "message", "url": "https://poorchat.net/m/1",
                       "message": {"message": "stara treść", "user": {"name": "nick9"}}});
        let e = parse_embed_value(&v).unwrap();
        let q = e.quoted.unwrap();
        assert_eq!(q.user_name.as_deref(), Some("nick9"));
        assert_eq!(q.text, "stara treść");
    }

    #[test]
    fn tags_tolerate_garbage() {
        for raw in ["{}", "[]", "null", "\"x\"", r#"{"url":5}"#] {
            let v: Value = serde_json::from_str(raw).unwrap();
            assert!(parse_embed_value(&v).is_none(), "{raw}");
            assert!(parse_attachment_value(&v).is_none(), "{raw}");
        }
        assert!(parse_attachments("zupełnie nie json").is_empty());
        let v = json!({"type": "nowy", "url": "https://a"});
        assert_eq!(parse_embed_value(&v).unwrap().kind, "nowy");
        assert!(parse_gifter("null").is_none());
    }
}
