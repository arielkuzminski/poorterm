//! REST Poorchata: id kanału, historia wiadomości i listy emotek (research 03, 09).

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::{
    auth::API,
    net::{Http, NetError, cache::DiskCache, get_following, get_with_etag},
    poorchat::tags::{
        Attachment, EmoteDef, Embed, Gifter, ReplyMeta, Rgb, Subscription, parse_attachment_value,
        parse_color, parse_embed_value, parse_gifter, parse_subscription,
    },
};

#[derive(Debug)]
pub struct ChannelInfo {
    pub id: u64,
    pub parent_id: Option<u64>,
}

/// Pozycja z historii REST (`GET /api/channels/<id>/messages`).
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
    /// Bilans głosów (np. `+22` w parzących wiadomościach); `None` w zwykłej historii.
    pub score: Option<i32>,
    /// Głosy `(nick, wartość)` z pola `votes` historii REST.
    pub votes: Vec<(String, i32)>,
}

/// Strona parzących wiadomości (`GET /api/channels/<id>/messages/hot?range=24&page=<n>`).
#[derive(Clone, Debug)]
pub struct HotPage {
    pub page: u32,
    pub last_page: u32,
    pub total: u32,
    pub items: Vec<HistoryItem>,
}

/// Nazwa kanału do zapytania: bez `#`, tylko bezpieczne znaki (bez kodowania w adresie).
fn channel_query_name(name: &str) -> Result<&str, NetError> {
    let bare = name.trim_start_matches('#');
    if !bare.is_empty() && bare.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        Ok(bare)
    } else {
        Err(NetError::BadContent(format!("nazwa kanału: {name}")))
    }
}

fn parse_json(body: &[u8]) -> Result<Value, NetError> {
    serde_json::from_slice(body).map_err(|e| NetError::BadContent(e.to_string()))
}

fn get_json(http: &dyn Http, url: &str, token: Option<&str>) -> Result<Value, NetError> {
    let mut headers: Vec<(&str, &str)> = Vec::new();
    if let Some(t) = token {
        headers.push(("Authorization", t));
    }
    // Bez tokenu podążamy za redirectami (np. dodany końcowy `/`); z tokenem `get_following` ich nie podąża.
    let resp = get_following(http, url, &headers)?;
    if !(200..=299).contains(&resp.status) {
        return Err(NetError::Status(resp.status));
    }
    parse_json(&resp.body)
}

/// `GET /api/channels?name=<bez #>` → id kanału i id kanału nadrzędnego.
pub fn channel_info(http: &dyn Http, name: &str) -> Result<ChannelInfo, NetError> {
    let bare = channel_query_name(name)?;
    let data = get_json(http, &format!("{API}/channels?name={bare}"), None)?;
    let item = match &data {
        Value::Array(items) => items.first(),
        Value::Object(_) => Some(&data),
        _ => None,
    }
    .ok_or_else(|| NetError::BadContent(String::from("brak kanału")))?;
    let id = item
        .get("id")
        .and_then(Value::as_u64)
        .ok_or_else(|| NetError::BadContent(String::from("brak id kanału")))?;
    let parent_id = item.get("parent_channel_id").and_then(Value::as_u64);
    Ok(ChannelInfo { id, parent_id })
}

/// Wpisy historii; wpis z błędną strukturą jest pomijany, nie przerywa całej listy.
fn parse_history(data: &Value) -> Vec<HistoryItem> {
    data.as_array()
        .map(|items| items.iter().filter_map(|v| parse_history_item(v, false)).collect())
        .unwrap_or_default()
}

/// Lista głosów z `votes[]`: nick z `user.name`, wartość z `vote`. Błędne wpisy są pomijane.
fn parse_votes_list(v: &Value) -> Vec<(String, i32)> {
    let Some(arr) = v.get("votes").and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|x| {
            let nick = x.get("user").and_then(|u| u.get("name")).and_then(Value::as_str)?;
            let vote = x.get("vote").and_then(Value::as_i64)?;
            ((-1..=1).contains(&vote)).then(|| (nick.to_string(), vote as i32))
        })
        .collect()
}

fn parse_votes_score(v: &Value) -> Option<i32> {
    let arr = v.get("votes")?.as_array()?;
    let sum: i64 = arr.iter().filter_map(|x| x.get("vote").and_then(Value::as_i64)).sum();
    Some(sum.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
}

fn parse_history_item(v: &Value, with_score: bool) -> Option<HistoryItem> {
    let id = v.get("id")?.as_str()?.to_string();
    let created_at = v
        .get("created_at")?
        .as_str()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())?
        .with_timezone(&Utc);
    let tags = v.get("tags").and_then(Value::as_object);
    let tag_str = |key: &str| tags.and_then(|t| t.get(key)).and_then(Value::as_str);
    let reply = v.get("parent").filter(|p| p.is_object()).map(|p| ReplyMeta {
        id: p.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
        user_name: p.get("user").and_then(|u| u.get("name")).and_then(Value::as_str).map(str::to_string),
        text: p.get("message").and_then(Value::as_str).unwrap_or_default().to_string(),
    });
    Some(HistoryItem {
        is_notice: v.get("type").and_then(Value::as_str) == Some("NOTICE"),
        text: v.get("message").and_then(Value::as_str).unwrap_or_default().to_string(),
        nick: v.get("user").and_then(|u| u.get("name")).and_then(Value::as_str).map(str::to_string),
        user_id: v.get("user_id").and_then(Value::as_u64),
        color: v.get("user_color").and_then(Value::as_str).and_then(parse_color),
        user_status: v.get("user_status").and_then(Value::as_str).unwrap_or_default().to_string(),
        created_at,
        reply_to: reply.as_ref().map(|r| r.id.clone()).filter(|id| !id.is_empty()),
        reply,
        subscription: tag_str("poorchat.net/subscription").and_then(parse_subscription),
        gifter: tag_str("poorchat.net/subscriptiongifter").and_then(parse_gifter),
        attachments: v
            .get("attachments")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(parse_attachment_value).collect())
            .unwrap_or_default(),
        embeds: v
            .get("embeds")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(parse_embed_value).collect())
            .unwrap_or_default(),
        score: if with_score { parse_votes_score(v).or(Some(0)) } else { None },
        votes: parse_votes_list(v),
        id,
    })
}

/// Parzące wiadomości z ostatnich `range_hours` godzin (`GET /api/channels/<id>/messages/hot`).
pub fn hot_messages(
    http: &dyn Http,
    channel_id: u64,
    range_hours: u32,
    page: u32,
    token: Option<&str>,
) -> Result<HotPage, NetError> {
    let page = page.max(1);
    let url = format!("{API}/channels/{channel_id}/messages/hot?range={range_hours}&page={page}");
    let body = get_json(http, &url, token)?;
    parse_hot_page(&body, page)
}

fn parse_hot_page(body: &Value, fallback_page: u32) -> Result<HotPage, NetError> {
    let items: Vec<HistoryItem> = body
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| NetError::BadContent(String::from("brak listy data w odpowiedzi parzących")))?
        .iter()
        .filter_map(|v| parse_history_item(v, true))
        .collect();
    let page = body
        .get("current_page")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n >= 1)
        .unwrap_or(fallback_page);
    let last_page = body
        .get("last_page")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n >= 1)
        .unwrap_or(page);
    let total = body
        .get("total")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(items.len() as u32);
    Ok(HotPage { page, last_page, total, items })
}

/// Ostatnie 50 wiadomości kanału (bez logowania).
pub fn latest_messages(http: &dyn Http, channel_id: u64) -> Result<Vec<HistoryItem>, NetError> {
    let data = get_json(http, &format!("{API}/channels/{channel_id}/messages"), None)?;
    Ok(parse_history(&data))
}

/// Strona starszych wiadomości (`?uuid=<before>&direction=up`). Wymaga tokenu (bez niego 401).
pub fn older_messages(
    http: &dyn Http,
    channel_id: u64,
    before: &str,
    token: &str,
) -> Result<Vec<HistoryItem>, NetError> {
    if before.is_empty() || before.len() > 36 || !before.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return Err(NetError::BadContent(String::from("niepoprawny identyfikator wiadomości")));
    }
    let url = format!("{API}/channels/{channel_id}/messages?uuid={before}&direction=up");
    let data = get_json(http, &url, Some(token))?;
    Ok(parse_history(&data))
}

fn parse_emotes(data: &Value) -> Vec<EmoteDef> {
    data.as_array()
        .map(|items| items.iter().filter_map(|v| serde_json::from_value(v.clone()).ok()).collect())
        .unwrap_or_default()
}

/// Lista globalnych emotek (z ETag i cache na dysku).
pub fn global_emotes(http: &dyn Http, cache: &DiskCache) -> Result<Vec<EmoteDef>, NetError> {
    let body = get_with_etag(http, cache, &format!("{API}/emoticons"))?;
    Ok(parse_emotes(&parse_json(&body)?))
}

/// Lista emotek kanału.
pub fn channel_emotes(http: &dyn Http, cache: &DiskCache, channel_id: u64) -> Result<Vec<EmoteDef>, NetError> {
    let body = get_with_etag(http, cache, &format!("{API}/channels/{channel_id}/emoticons"))?;
    Ok(parse_emotes(&parse_json(&body)?))
}

/// Adres obrazka emotki: `/2x` (56 px) dla ekranów Retina/HiDPI (`cell_height > 28`), inaczej `/1x`.
pub fn emote_url_for_height(file: &str, cell_height: u16) -> String {
    let scale = if cell_height > 28 { "2x" } else { "1x" };
    format!("https://static.poorchat.net/emoticons/{file}/{scale}")
}

/// Adres obrazka emotki w domyślnej skali 1x.
pub fn emote_url(file: &str) -> String {
    emote_url_for_height(file, 20)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::test_support::FakeHttp;
    use std::sync::Mutex;

    /// Atrapa z kolejką odpowiedzi; zapamiętuje odwiedzone adresy.
    struct SeqHttp {
        responses: Mutex<Vec<crate::net::HttpResponse>>,
        urls: Mutex<Vec<String>>,
    }
    impl Http for SeqHttp {
        fn get(&self, url: &str, _: &[(&str, &str)]) -> Result<crate::net::HttpResponse, NetError> {
            self.urls.lock().unwrap().push(url.to_string());
            let mut q = self.responses.lock().unwrap();
            if q.is_empty() { Err(NetError::Transport("kolejka pusta".into())) } else { Ok(q.remove(0)) }
        }
        fn post_json(
            &self,
            _: &str,
            _: &Value,
            _: &[(&str, &str)],
        ) -> Result<crate::net::HttpResponse, NetError> {
            unreachable!()
        }
    }
    fn seq(responses: Vec<crate::net::HttpResponse>) -> SeqHttp {
        SeqHttp { responses: Mutex::new(responses), urls: Mutex::new(Vec::new()) }
    }
    fn redirect_to(location: &str) -> crate::net::HttpResponse {
        crate::net::HttpResponse { status: 301, headers: vec![("Location".into(), location.into())], body: vec![] }
    }
    fn json_ok(body: &str) -> crate::net::HttpResponse {
        crate::net::HttpResponse { status: 200, headers: vec![], body: body.as_bytes().to_vec() }
    }

    #[test]
    fn get_json_without_token_follows_redirect_to_allowed_host_only() {
        let http = seq(vec![redirect_to("/api/channels/?name=x"), json_ok(r#"[{"id":7}]"#)]);
        assert_eq!(channel_info(&http, "#x").unwrap().id, 7);
        assert_eq!(http.urls.lock().unwrap()[1], "https://poorchat.net/api/channels/?name=x");
        let evil = seq(vec![redirect_to("https://evil.com/x"), json_ok("[]")]);
        assert!(matches!(channel_info(&evil, "#x"), Err(NetError::NotAllowed)));
        assert_eq!(evil.urls.lock().unwrap().len(), 1, "zły cel nie może zostać odpytany");
    }

    #[test]
    fn get_json_with_token_never_follows_redirects() {
        let http = seq(vec![redirect_to("https://poorchat.net/api/inny"), json_ok("[]")]);
        let r = get_json(&http, "https://poorchat.net/api/x", Some("tok"));
        assert!(matches!(r, Err(NetError::Status(301))), "{r:?}");
        assert_eq!(http.urls.lock().unwrap().len(), 1);
    }

    const HISTORY: &str = r##"[
      {"id":"m1","type":"PRIVMSG","message":"hej","user":{"id":5,"name":"nick1"},"user_id":5,
       "user_color":"#A813FF","user_status":"h,v","created_at":"2026-12-05T20:01:04.596Z",
       "tags":{"poorchat.net/subscription":"{\"months\": 12, \"badge\": 3}"},
       "reply":null,"parent":null,"attachments":[],"embeds":[]},
      {"id":"m2","type":"PRIVMSG","message":"tak","user":null,"user_id":null,"user_color":null,
       "user_status":"","created_at":"2026-12-05T20:02:00.000Z","tags":{},
       "parent":{"id":"m1","user":{"name":"nick1"},"message":"hej"},
       "attachments":[],"embeds":[{"type":"link","url":"https://youtu.be/x"}]},
      {"id":"bad","type":"PRIVMSG"}
    ]"##;

    #[test]
    fn history_parses_fixture() {
        let items = parse_history(&serde_json::from_str(HISTORY).unwrap());
        assert_eq!(items.len(), 2, "wpis bez created_at jest pomijany");
        assert_eq!(items[0].nick.as_deref(), Some("nick1"));
        assert_eq!(items[0].color, Some((0xA8, 0x13, 0xFF)));
        assert_eq!(items[0].subscription.as_ref().map(|s| s.months), Some(12));
        assert_eq!(items[1].nick, None);
        assert_eq!(items[1].reply_to.as_deref(), Some("m1"));
        assert_eq!(items[1].reply.as_ref().unwrap().text, "hej");
        assert_eq!(items[1].embeds.len(), 1);
    }

    #[test]
    fn channel_info_reads_parent() {
        let http = FakeHttp::new(200, "application/json", br#"[{"id":36,"parent_channel_id":24}]"#);
        let info = channel_info(&http, "#pancernik3").unwrap();
        assert_eq!(info.id, 36);
        assert_eq!(info.parent_id, Some(24));
    }

    #[test]
    fn older_requires_token_header() {
        struct Spy(Mutex<Vec<(String, String)>>);
        impl Http for Spy {
            fn get(&self, _u: &str, h: &[(&str, &str)]) -> Result<crate::net::HttpResponse, NetError> {
                self.0.lock().unwrap().extend(h.iter().map(|(k, v)| (k.to_string(), v.to_string())));
                Ok(crate::net::HttpResponse { status: 200, headers: vec![], body: b"[]".to_vec() })
            }
            fn post_json(&self, _: &str, _: &Value, _: &[(&str, &str)]) -> Result<crate::net::HttpResponse, NetError> {
                unreachable!()
            }
        }
        let spy = Spy(Mutex::new(Vec::new()));
        older_messages(&spy, 24, "0a1b2c3d-1", "tok").unwrap();
        let seen = spy.0.lock().unwrap();
        assert!(seen.iter().any(|(k, v)| k == "Authorization" && v == "tok"));
    }

    #[test]
    fn older_rejects_bad_before_without_request() {
        struct NoCall;
        impl Http for NoCall {
            fn get(&self, _: &str, _: &[(&str, &str)]) -> Result<crate::net::HttpResponse, NetError> {
                panic!("nie powinno być zapytania");
            }
            fn post_json(&self, _: &str, _: &Value, _: &[(&str, &str)]) -> Result<crate::net::HttpResponse, NetError> {
                unreachable!()
            }
        }
        let too_long = "a".repeat(37);
        for bad in ["", "x&y=1", "a b", "../x", "a#b", too_long.as_str()] {
            let r = older_messages(&NoCall, 24, bad, "tok");
            assert!(matches!(r, Err(NetError::BadContent(_))), "{bad:?}: {r:?}");
        }
    }

    #[test]
    fn channel_query_name_ascii_only() {
        assert_eq!(channel_query_name("#Kanal_1-a").unwrap(), "Kanal_1-a");
        assert!(channel_query_name("#kanał").is_err());
        assert!(channel_query_name("#a/b").is_err());
        assert!(channel_query_name("#").is_err());
    }

    #[test]
    fn emotes_parse_and_url() {
        let data: Value = serde_json::from_str(
            r#"[{"channel_id":24,"name":"Kappa","file":"Kappa.png","subscribers_only":false,"created_at":"x"},
                {"name":"Bez pliku"}]"#,
        )
        .unwrap();
        let list = parse_emotes(&data);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Kappa");
        assert_eq!(emote_url("Kappa.png"), "https://static.poorchat.net/emoticons/Kappa.png/1x");
        assert_eq!(emote_url_for_height("Kappa.png", 40), "https://static.poorchat.net/emoticons/Kappa.png/2x");
    }

    const HOT_PAGE: &str = r##"{
      "current_page": 1,
      "last_page": 12,
      "per_page": 25,
      "total": 290,
      "data": [
        {
          "id": "h1",
          "type": "PRIVMSG",
          "message": "gorąca wiadomość",
          "user": {"id": 10, "name": "nick1"},
          "user_color": "#0080FF",
          "user_status": "h,v",
          "created_at": "2026-12-15T21:25:29.000000Z",
          "tags": {"poorchat.net/subscription": "{\"months\": 12, \"badge\": null}"},
          "parent": {"id": "p1", "user": {"name": "nick2"}, "message": "pytanie"},
          "attachments": [],
          "embeds": [],
          "votes": [
            {"user_id": 1, "vote": 1},
            {"user_id": 2, "vote": 1},
            {"user_id": 3, "vote": -1}
          ]
        },
        {
          "id": "h2",
          "type": "PRIVMSG",
          "message": "bez tagów obiektowych",
          "user": {"id": 11, "name": "nick2"},
          "user_color": "#00FFFF",
          "user_status": "",
          "created_at": "2026-12-15T20:00:00.000000Z",
          "tags": [],
          "parent": null,
          "attachments": [],
          "embeds": [],
          "votes": []
        }
      ]
    }"##;

    #[test]
    fn hot_messages_parses_page_and_net_votes() {
        struct Spy {
            seen_url: Mutex<String>,
            seen_headers: Mutex<Vec<(String, String)>>,
        }
        impl Http for Spy {
            fn get(&self, u: &str, h: &[(&str, &str)]) -> Result<crate::net::HttpResponse, NetError> {
                *self.seen_url.lock().unwrap() = u.to_string();
                self.seen_headers
                    .lock()
                    .unwrap()
                    .extend(h.iter().map(|(k, v)| (k.to_string(), v.to_string())));
                Ok(crate::net::HttpResponse { status: 200, headers: vec![], body: HOT_PAGE.as_bytes().to_vec() })
            }
            fn post_json(&self, _: &str, _: &Value, _: &[(&str, &str)]) -> Result<crate::net::HttpResponse, NetError> {
                unreachable!()
            }
        }
        let spy = Spy { seen_url: Mutex::new(String::new()), seen_headers: Mutex::new(Vec::new()) };
        let page = hot_messages(&spy, 24, 24, 0, Some("tok")).unwrap();
        assert_eq!(
            spy.seen_url.lock().unwrap().as_str(),
            "https://poorchat.net/api/channels/24/messages/hot?range=24&page=1"
        );
        assert!(spy.seen_headers.lock().unwrap().iter().any(|(k, v)| k == "Authorization" && v == "tok"));
        assert_eq!(page.page, 1);
        assert_eq!(page.last_page, 12);
        assert_eq!(page.total, 290);
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].score, Some(1), "+1 +1 -1 = +1");
        assert_eq!(page.items[0].reply.as_ref().map(|r| r.text.as_str()), Some("pytanie"));
        assert_eq!(page.items[1].score, Some(0));
        assert_eq!(page.items[1].nick.as_deref(), Some("nick2"));
    }

    #[test]
    fn regular_history_has_no_vote_score() {
        let items = parse_history(&serde_json::from_str(HISTORY).unwrap());
        assert!(items.iter().all(|i| i.score.is_none()));
    }

    #[test]
    fn hot_messages_preserves_real_last_page_when_out_of_range() {
        let body: Value = serde_json::from_str(
            r#"{"current_page":999,"last_page":32,"per_page":25,"total":783,"data":[]}"#,
        )
        .unwrap();
        let page = parse_hot_page(&body, 999).unwrap();
        assert_eq!(page.page, 999);
        assert_eq!(page.last_page, 32);
        assert_eq!(page.total, 783);
        assert!(page.items.is_empty());
    }
}
