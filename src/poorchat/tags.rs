//! Dekodery znaczników i JSON rozszerzeń poorchat.net/*.
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::Value;

pub type Rgb = (u8, u8, u8);

/// Kolor `#rrggbb` lub `#rgb`.
pub fn parse_color(v: &str) -> Option<Rgb> {
    let h = v.trim().strip_prefix('#')?;
    if !h.is_ascii() {
        return None;
    }
    let p = |s: &str| u8::from_str_radix(s, 16).ok();
    match h.len() {
        6 => Some((p(&h[0..2])?, p(&h[2..4])?, p(&h[4..6])?)),
        3 => Some((p(&h[0..1])? * 17, p(&h[1..2])? * 17, p(&h[2..3])? * 17)),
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

#[derive(Clone, Debug, PartialEq)]
pub struct ReplyMeta {
    pub id: String,
    pub user_name: Option<String>,
    pub text: String,
}

/// `replymessage`: JSON, pole `message` jest base64 (UTF-8).
pub fn decode_reply_message(v: &str) -> Option<ReplyMeta> {
    let json: Value = serde_json::from_str(v).ok()?;
    let id = str_field(&json, "id")?;
    let raw = STANDARD.decode(json.get("message")?.as_str()?).ok()?;
    let text = String::from_utf8(raw).ok()?;
    Some(ReplyMeta {
        id,
        user_name: str_field(&json, "user_name"),
        text,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageRef {
    pub url: String,
    pub signed_url: Option<String>,
    pub width: u32,
    pub height: u32,
}

impl ImageRef {
    /// `signed_url` (gotowy podgląd), inaczej `url`.
    pub fn best_url(&self) -> &str {
        self.signed_url.as_deref().unwrap_or(&self.url)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum AttachmentKind {
    Image,
    Video,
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

fn str_field(v: &Value, key: &str) -> Option<String> {
    v.get(key)?.as_str().map(str::to_string)
}

fn first_image(v: &Value) -> Option<ImageRef> {
    let img = v.get("image")?.as_array()?.first()?;
    let dim = |k: &str| {
        img.get(k)
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0)
    };
    Some(ImageRef {
        url: str_field(img, "url")?,
        signed_url: str_field(img, "signed_url"),
        width: dim("width"),
        height: dim("height"),
    })
}

fn first_url(v: &Value, key: &str) -> Option<String> {
    str_field(v.get(key)?.as_array()?.first()?, "url")
}

pub fn parse_attachment_value(v: &Value) -> Option<Attachment> {
    let url = str_field(v, "url")?;
    let kind = match v.get("type").and_then(Value::as_str) {
        Some("image") => AttachmentKind::Image,
        Some("video") => AttachmentKind::Video,
        _ => AttachmentKind::File,
    };
    Some(Attachment {
        id: str_field(v, "id").unwrap_or_default(),
        kind,
        name: str_field(v, "name").unwrap_or_default(),
        size: v.get("size").and_then(Value::as_u64).unwrap_or(0),
        url,
        image: first_image(v),
    })
}

/// Znacznik `poorchat.net/attachment`: tablica JSON. Śmieci dają pusty wektor.
pub fn parse_attachments(v: &str) -> Vec<Attachment> {
    match serde_json::from_str::<Value>(v) {
        Ok(Value::Array(items)) => items.iter().filter_map(parse_attachment_value).collect(),
        _ => Vec::new(),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuotedMessage {
    pub user_name: Option<String>,
    pub text: String,
}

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
    pub quoted: Option<QuotedMessage>,
}

/// Brak `url` daje `None`. Nieznany `type` zostaje w `kind`.
pub fn parse_embed_value(v: &Value) -> Option<Embed> {
    let url = str_field(v, "url")?;
    let kind = str_field(v, "type").unwrap_or_default();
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
        color: v.get("color").and_then(Value::as_str).and_then(parse_color),
        image: first_image(v),
        player_url: first_url(v, "player"),
        video_url: first_url(v, "video"),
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

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use serde_json::{Value, json};

    #[test]
    fn parse_color_variants() {
        assert_eq!(parse_color("#FFFF00"), Some((255, 255, 0)));
        assert_eq!(parse_color("#fa0"), Some((255, 170, 0)));
        assert_eq!(parse_color("zly"), None);
        assert_eq!(parse_color("#12345"), None);
        assert_eq!(parse_color("#żżż"), None);
    }

    #[test]
    fn decode_reply_message_base64() {
        let b64 = STANDARD.encode("zażółć 😀");
        let j = json!({"id": "abc", "user_name": "nick1", "message": b64}).to_string();
        let r = decode_reply_message(&j).unwrap();
        assert_eq!(r.id, "abc");
        assert_eq!(r.user_name.as_deref(), Some("nick1"));
        assert_eq!(r.text, "zażółć 😀");
        assert_eq!(
            decode_reply_message("{\"id\":\"a\",\"message\":\"!!\"}"),
            None
        );
    }

    #[test]
    fn subscription_and_gifter() {
        assert_eq!(
            parse_subscription(r#"{"months": 62, "badge": null}"#),
            Some(Subscription {
                months: 62,
                badge: None
            })
        );
        assert_eq!(
            parse_gifter(r#"{"months": 3, "badge": 1, "week_position": 2}"#),
            Some(Gifter {
                months: 3,
                badge: Some(1),
                week_position: Some(2)
            })
        );
        assert_eq!(parse_subscription("x"), None);
    }

    #[test]
    fn attachment_image_uses_signed_url() {
        let j = json!([{
            "id": "a1", "type": "image", "name": "cyceron.png", "size": 850000,
            "url": "https://cdn.poorchat.net/attachments/36/a1.png",
            "image": [{"url": "https://cdn.poorchat.net/attachments/36/a1.png",
                "signed_url": "https://attachments.poorchat.net/s/a1.png",
                "width": 704, "height": 332, "type": "image/png"}]
        }])
        .to_string();
        let a = parse_attachments(&j);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].kind, AttachmentKind::Image);
        let img = a[0].image.as_ref().unwrap();
        assert_eq!((img.width, img.height), (704, 332));
        assert_eq!(img.best_url(), "https://attachments.poorchat.net/s/a1.png");
    }

    #[test]
    fn attachment_file_without_image() {
        let j = json!([{"id": "m1", "type": "file", "name": "song.mid", "size": 1234,
            "url": "https://cdn.poorchat.net/attachments/36/m1.mid"}])
        .to_string();
        let a = parse_attachments(&j);
        assert_eq!(a[0].kind, AttachmentKind::File);
        assert_eq!(a[0].image, None);
        assert_eq!(a[0].size, 1234);
    }

    #[test]
    fn embed_youtube_link_with_player() {
        let v = json!({"type": "link", "url": "https://www.youtube.com/watch?v=x",
            "provider": "YouTube", "title": "T", "description": "D", "color": "#ff0000",
            "image": [{"url": "https://i.ytimg.com/a.jpg",
                "signed_url": "https://external-1.poorchat.net/a.jpg", "width": 704, "height": 396}],
            "player": [{"url": "https://www.youtube.com/embed/x"}]});
        let e = parse_embed_value(&v).unwrap();
        assert_eq!(e.kind, "link");
        assert_eq!(e.provider.as_deref(), Some("YouTube"));
        assert_eq!(
            e.player_url.as_deref(),
            Some("https://www.youtube.com/embed/x")
        );
        assert_eq!(e.color, Some((255, 0, 0)));
        assert_eq!(
            e.image.unwrap().best_url(),
            "https://external-1.poorchat.net/a.jpg"
        );
    }

    #[test]
    fn embed_video_mp4() {
        let v = json!({"type": "video", "url": "https://example.com/v",
            "video": [{"url": "https://example.com/v.mp4", "type": "video/mp4"}]});
        let e = parse_embed_value(&v).unwrap();
        assert_eq!(e.video_url.as_deref(), Some("https://example.com/v.mp4"));
        assert_eq!(e.player_url, None);
    }

    #[test]
    fn embed_message_quote() {
        let v = json!({"type": "message", "url": "https://poorchat.net/channels/k/id",
            "message_id": "id", "message": {"message": "treść", "user": {"id": 1, "name": "nick1"}}});
        let e = parse_embed_value(&v).unwrap();
        assert_eq!(
            e.quoted,
            Some(QuotedMessage {
                user_name: Some("nick1".into()),
                text: "treść".into()
            })
        );
    }

    #[test]
    fn emote_def_defaults() {
        let e: EmoteDef = serde_json::from_str(r#"{"name":"a","file":"a.webp"}"#).unwrap();
        assert!(!e.subscribers_only);
    }

    #[test]
    fn tags_tolerate_garbage() {
        for raw in ["{}", "[]", "null", "\"x\"", "{\"url\":5}"] {
            let v: Value = serde_json::from_str(raw).unwrap();
            assert_eq!(parse_embed_value(&v), None, "{raw}");
            assert_eq!(parse_attachment_value(&v), None, "{raw}");
            assert!(parse_attachments(raw).is_empty());
            assert_eq!(parse_subscription(raw), None);
            assert_eq!(parse_gifter(raw), None);
            assert_eq!(decode_reply_message(raw), None);
        }
        let v = json!({"type": "nowy", "url": "https://a"});
        assert_eq!(parse_embed_value(&v).unwrap().kind, "nowy");
        assert!(parse_attachments("śmieci").is_empty());
    }
}
