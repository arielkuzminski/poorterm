//! REST Poorchata: kanał, historia, listy emotek.
//!
//! Parsowanie jest odporne: rekord bez wymaganych pól jest pomijany, a śmieciowy JSON daje
//! `NetError::BadContent` — nigdy panikę. Token trafia wyłącznie do nagłówka `Authorization`
//! (bez `Bearer`) i nie jest nigdzie zapisywany ani wypisywany.
use crate::net::{DiskCache, Http, NetError, get_with_etag};
use crate::poorchat::tags::{
    Attachment, Embed, EmoteDef, Gifter, ReplyMeta, Rgb, Subscription, parse_attachment_value,
    parse_color, parse_embed_value, parse_gifter, parse_subscription,
};
use chrono::{DateTime, Utc};
use serde_json::Value;

const BASE: &str = "https://poorchat.net/api";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChannelInfo {
    pub id: u64,
    pub parent_id: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct HistoryItem {
    pub id: String,
    pub is_notice: bool,
    pub text: String,
    pub nick: Option<String>,
    pub user_id: Option<u64>,
    pub color: Option<Rgb>,
    pub user_status: String,
    pub created_at: DateTime<Utc>,
    pub reply_to: Option<String>,
    pub reply: Option<ReplyMeta>,
    pub subscription: Option<Subscription>,
    pub gifter: Option<Gifter>,
    pub attachments: Vec<Attachment>,
    pub embeds: Vec<Embed>,
}

/// Koduje procentowo wszystko poza znakami niezarezerwowanymi.
fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn parse_json(body: &[u8]) -> Result<Value, NetError> {
    serde_json::from_slice(body).map_err(|e| NetError::BadContent(format!("JSON: {e}")))
}

/// GET z kontrolą statusu; zwraca ciało jako JSON.
fn get_json(http: &dyn Http, url: &str, headers: &[(&str, &str)]) -> Result<Value, NetError> {
    let resp = http.get(url, headers)?;
    if !(200..300).contains(&resp.status) {
        return Err(NetError::Status(resp.status));
    }
    parse_json(&resp.body)
}

fn str_field(v: &Value, key: &str) -> Option<String> {
    v.get(key)?.as_str().map(str::to_string)
}

/// Pobiera dane kanału po nazwie (z `#` albo bez).
pub fn channel_info(http: &dyn Http, name: &str) -> Result<ChannelInfo, NetError> {
    let name = name.trim_start_matches('#');
    let url = format!("{BASE}/channels?name={}", percent_encode(name));
    let v = get_json(http, &url, &[])?;
    let items = v
        .as_array()
        .ok_or_else(|| NetError::BadContent("lista kanałów".into()))?;
    let with_id = |c: &&Value| c.get("id").and_then(Value::as_u64).is_some();
    let same_name = |c: &&Value| {
        c.get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
    };
    let chosen = items
        .iter()
        .filter(with_id)
        .find(same_name)
        .or_else(|| items.iter().find(with_id))
        .ok_or_else(|| NetError::BadContent("nie znaleziono kanału".into()))?;
    Ok(ChannelInfo {
        id: chosen.get("id").and_then(Value::as_u64).unwrap_or_default(),
        parent_id: chosen.get("parent_channel_id").and_then(Value::as_u64),
    })
}

/// 50 najnowszych wiadomości (bez logowania).
pub fn latest_messages(http: &dyn Http, channel_id: u64) -> Result<Vec<HistoryItem>, NetError> {
    let url = format!("{BASE}/channels/{channel_id}/messages");
    parse_history(&get_json(http, &url, &[])?)
}

/// Starsze wiadomości niż `before`; wymaga tokenu (nagłówek `Authorization: <token>`).
pub fn older_messages(
    http: &dyn Http,
    channel_id: u64,
    before: &str,
    token: &str,
) -> Result<Vec<HistoryItem>, NetError> {
    let url = format!(
        "{BASE}/channels/{channel_id}/messages?uuid={}&direction=up",
        percent_encode(before)
    );
    parse_history(&get_json(http, &url, &[("Authorization", token)])?)
}

fn parse_history(v: &Value) -> Result<Vec<HistoryItem>, NetError> {
    let items = v
        .as_array()
        .or_else(|| v.get("data").and_then(Value::as_array))
        .ok_or_else(|| NetError::BadContent("lista wiadomości".into()))?;
    Ok(items.iter().filter_map(parse_item).collect())
}

/// Rekord bez `id` albo poprawnej `created_at` jest pomijany (`None`).
fn parse_item(v: &Value) -> Option<HistoryItem> {
    let id = str_field(v, "id")?;
    let created_at = DateTime::parse_from_rfc3339(v.get("created_at")?.as_str()?)
        .ok()?
        .with_timezone(&Utc);
    let user = v.get("user").filter(|u| u.is_object());
    // wartości znaczników to napisy JSON; klucz z prefiksem `poorchat.net/` albo bez
    let tag = |key: &str| {
        let tags = v.get("tags")?;
        tags.get(format!("poorchat.net/{key}"))
            .or_else(|| tags.get(key))?
            .as_str()
    };
    let reply = v.get("parent").filter(|p| p.is_object()).and_then(|p| {
        Some(ReplyMeta {
            id: str_field(p, "id")?,
            user_name: p.get("user").and_then(|u| str_field(u, "name")),
            text: str_field(p, "message").unwrap_or_default(),
        })
    });
    // `reply` to obiekt `{id, user_id}` (albo `null`); napis przyjmujemy dla zgodności
    let reply_to = match v.get("reply") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(r) => str_field(r, "id"),
        None => None,
    }
    .or_else(|| reply.as_ref().map(|r| r.id.clone()));
    let list = |key: &str| v.get(key).and_then(Value::as_array).map_or(&[][..], |a| a);
    Some(HistoryItem {
        id,
        is_notice: v.get("type").and_then(Value::as_str) == Some("NOTICE"),
        text: str_field(v, "message").unwrap_or_default(),
        nick: user.and_then(|u| str_field(u, "name")),
        user_id: v
            .get("user_id")
            .and_then(Value::as_u64)
            .or_else(|| user.and_then(|u| u.get("id")?.as_u64())),
        color: v
            .get("user_color")
            .and_then(Value::as_str)
            .and_then(parse_color),
        user_status: str_field(v, "user_status").unwrap_or_default(),
        created_at,
        reply_to,
        reply,
        subscription: tag("subscription").and_then(parse_subscription),
        gifter: tag("subscriptiongifter").and_then(parse_gifter),
        attachments: list("attachments")
            .iter()
            .filter_map(parse_attachment_value)
            .collect(),
        embeds: list("embeds")
            .iter()
            .filter_map(parse_embed_value)
            .collect(),
    })
}

fn parse_emotes(body: &[u8]) -> Result<Vec<EmoteDef>, NetError> {
    let v = parse_json(body)?;
    let items = v
        .as_array()
        .ok_or_else(|| NetError::BadContent("lista emotek".into()))?;
    Ok(items
        .iter()
        .filter_map(|e| serde_json::from_value::<EmoteDef>(e.clone()).ok())
        .collect())
}

/// Emotki globalne (ETag + cache na dysku).
pub fn global_emotes(http: &dyn Http, cache: &DiskCache) -> Result<Vec<EmoteDef>, NetError> {
    parse_emotes(&get_with_etag(http, cache, &format!("{BASE}/emoticons"))?)
}

/// Emotki kanału (ETag + cache na dysku).
pub fn channel_emotes(
    http: &dyn Http,
    cache: &DiskCache,
    channel_id: u64,
) -> Result<Vec<EmoteDef>, NetError> {
    let url = format!("{BASE}/channels/{channel_id}/emoticons");
    parse_emotes(&get_with_etag(http, cache, &url)?)
}

/// Adres obrazka emotki w skali `1x` (28 px): wystarcza do pomniejszenia do 18 px.
pub fn emote_url(file: &str) -> String {
    format!(
        "https://static.poorchat.net/emoticons/{}/1x",
        percent_encode(file)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::HttpResponse;
    use std::sync::Mutex;

    type SeenRequest = (String, Vec<(String, String)>);

    /// Atrapa: zwraca jedną odpowiedź i zapamiętuje adres oraz nagłówki żądania.
    struct Fake {
        resp: HttpResponse,
        seen: Mutex<Vec<SeenRequest>>,
    }

    impl Fake {
        fn new(status: u16, body: &str) -> Self {
            Self {
                resp: HttpResponse {
                    status,
                    headers: vec![],
                    body: body.as_bytes().to_vec(),
                },
                seen: Mutex::new(vec![]),
            }
        }
    }

    impl Http for Fake {
        fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse, NetError> {
            let hdrs = headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            self.seen.lock().unwrap().push((url.to_string(), hdrs));
            Ok(self.resp.clone())
        }
        fn post_json(
            &self,
            _u: &str,
            _b: &serde_json::Value,
            _h: &[(&str, &str)],
        ) -> Result<HttpResponse, NetError> {
            unreachable!()
        }
    }

    const HISTORY: &str = include_str!("../tests/fixtures/history.json");
    const CHANNELS: &str = include_str!("../tests/fixtures/channels.json");
    const EMOTES: &str = include_str!("../tests/fixtures/emoticons.json");

    #[test]
    fn history_parses_fixture() {
        let http = Fake::new(200, HISTORY);
        let items = latest_messages(&http, 77).unwrap();
        assert_eq!(
            http.seen.lock().unwrap()[0].0,
            "https://poorchat.net/api/channels/77/messages"
        );
        // 4 poprawne rekordy; bez daty, bez id i liczba są pomijane
        assert_eq!(items.len(), 4);
        // `reply` ustawione przy `parent: null` — `reply_to` mimo braku `parent`
        let d = &items[3];
        assert_eq!(
            d.reply_to.as_deref(),
            Some("22222222-2222-2222-2222-222222222222")
        );
        assert!(d.reply.is_none());

        let a = &items[0];
        assert_eq!(a.nick.as_deref(), Some("nick_a"));
        assert_eq!(a.user_id, Some(1001));
        assert_eq!(a.color, Some((0x80, 0xFF, 0x00)));
        assert_eq!(a.user_status, "subscriber");
        assert!(!a.is_notice);
        assert_eq!(a.subscription.as_ref().map(|s| s.months), Some(12));
        assert_eq!(a.gifter.as_ref().and_then(|g| g.week_position), Some(2));
        assert!(a.reply.is_none() && a.reply_to.is_none());
        assert_eq!(a.created_at.to_rfc3339(), "2026-12-05T10:00:00+00:00");

        let b = &items[1];
        assert_eq!(
            b.reply_to.as_deref(),
            Some("11111111-1111-1111-1111-111111111111")
        );
        let r = b.reply.as_ref().unwrap();
        assert_eq!(r.user_name.as_deref(), Some("nick_a"));
        assert_eq!(r.text, "czesc wszystkim");
        assert_eq!(b.attachments.len(), 1);
        assert_eq!(b.embeds.len(), 1);
        assert_eq!(b.color, None);

        let c = &items[2];
        assert!(c.is_notice);
        assert_eq!(c.nick, None);
        assert_eq!(c.user_id, None);
        assert!(
            c.subscription.is_none(),
            "śmieciowy tag nie może wywrócić rekordu"
        );
    }

    #[test]
    fn history_garbage_is_error_not_panic() {
        for body in ["", "nie json", "{}", "null", "\"x\""] {
            let r = latest_messages(&Fake::new(200, body), 1);
            assert!(matches!(r, Err(NetError::BadContent(_))), "{body}: {r:?}");
        }
        assert_eq!(latest_messages(&Fake::new(200, "[]"), 1).unwrap().len(), 0);
        assert!(matches!(
            latest_messages(&Fake::new(500, "[]"), 1),
            Err(NetError::Status(500))
        ));
    }

    #[test]
    fn channel_info_reads_parent() {
        let http = Fake::new(200, CHANNELS);
        let info = channel_info(&http, "#testkanal").unwrap();
        assert_eq!(
            info,
            ChannelInfo {
                id: 77,
                parent_id: Some(70)
            }
        );
        assert_eq!(
            http.seen.lock().unwrap()[0].0,
            "https://poorchat.net/api/channels?name=testkanal"
        );
        let other = channel_info(&Fake::new(200, CHANNELS), "testkanal2").unwrap();
        assert_eq!(other.id, 78);
        assert_eq!(other.parent_id, None);
        assert!(channel_info(&Fake::new(200, "[]"), "x").is_err());
        assert!(channel_info(&Fake::new(200, "smiec"), "x").is_err());
    }

    #[test]
    fn older_requires_token_header() {
        let http = Fake::new(200, HISTORY);
        older_messages(&http, 77, "abc-123", "sekret-token").unwrap();
        let seen = http.seen.lock().unwrap();
        assert_eq!(
            seen[0].0,
            "https://poorchat.net/api/channels/77/messages?uuid=abc-123&direction=up"
        );
        // dokładnie nagłówek `Authorization: <token>`, bez „Bearer”
        assert_eq!(
            seen[0].1,
            vec![("Authorization".to_string(), "sekret-token".to_string())]
        );
        drop(seen);
        let denied = older_messages(&Fake::new(401, ""), 77, "x", "zly-token");
        match denied {
            Err(e) => assert!(!format!("{e:?} {e}").contains("zly-token")),
            Ok(_) => panic!("401 musi być błędem"),
        }
    }

    #[test]
    fn emotes_parse() {
        let dir = tempfile::tempdir().unwrap();
        let cache = DiskCache::new(dir.path().to_path_buf());
        let http = Fake::new(200, EMOTES);
        let list = global_emotes(&http, &cache).unwrap();
        assert_eq!(
            http.seen.lock().unwrap()[0].0,
            "https://poorchat.net/api/emoticons"
        );
        let names: Vec<_> = list.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["KekW", "SubOnly", "BezSubFlagi"]);
        assert!(list[1].subscribers_only && !list[2].subscribers_only);

        let http = Fake::new(200, EMOTES);
        let list = channel_emotes(&http, &cache, 77).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(
            http.seen.lock().unwrap()[0].0,
            "https://poorchat.net/api/channels/77/emoticons"
        );
        assert!(global_emotes(&Fake::new(200, "{}"), &cache).is_err());
    }

    #[test]
    fn emote_url_uses_1x() {
        assert_eq!(
            emote_url("a1b2c3d4"),
            "https://static.poorchat.net/emoticons/a1b2c3d4/1x"
        );
        assert!(crate::net::host_allowed(&emote_url("x")));
    }
}
