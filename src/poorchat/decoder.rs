//! Dekoder: surowe linie IRC → zdarzenia Poorchata, z obsługą `BATCH multiline`.

use std::{collections::{HashMap, VecDeque}, time::{Duration, Instant}};

use chrono::{DateTime, TimeZone, Utc};
use serde_json::Value;

use super::tags::{
    Attachment, EmoteDef, Embed, Gifter, ReplyMeta, Rgb, Subscription, decode_reply_message,
    parse_attachment_value, parse_attachments, parse_color, parse_embed_value, parse_gifter,
    parse_subscription,
};
use crate::irc::proto::RawMessage;

/// Wiadomość czatu po złożeniu (także z wielowierszowego batcha).
#[derive(Clone, Debug, PartialEq)]
pub struct ChatLine {
    pub target: String,
    pub msgid: Option<String>,
    pub label: Option<String>,
    pub nick: String,
    pub user_id: Option<u64>,
    pub color: Option<Rgb>,
    pub subscription: Option<Subscription>,
    pub gifter: Option<Gifter>,
    pub reply_to: Option<String>,
    pub reply: Option<ReplyMeta>,
    pub attachments: Vec<Attachment>,
    pub text: String,
    pub is_notice: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ServerEvent {
    Welcome,
    LoginOk,
    NickChanged { old: String, new: String },
    Joined { channel: String, nick: String, channel_id: Option<u64> },
    Parted { channel: String, nick: String },
    Quit { nick: String },
    Names { channel: String, entries: Vec<(String, String)> },
    Mode { channel: String, change: String, nick: Option<String> },
    Message(ChatLine),
    Embed { channel: String, msgid: String, embed: Embed },
    Attachment { channel: String, msgid: String, attachment: Attachment },
    ClearMessage { channel: String, msgid: String },
    /// Ocena wiadomości (`VOTEMESSAGE`, znacznik `poorchat.net/vote`): `vote` to 1, 0 albo -1.
    Vote { channel: String, msgid: String, nick: String, vote: i32 },
    ClearUser { channel: String, nick: String },
    Emoticon { channel: String, action: String, emote: EmoteDef },
    Settings(Value),
    /// Pełna lista ignorowanych konta (`BLOCKS :<json>`), wysyłana po zalogowaniu.
    Blocks(Vec<BlockEntry>),
    /// Dodanie do ignorowanych (`BLOCK <nick> [wygaśnięcie]`).
    Block(BlockEntry),
    /// Usunięcie z ignorowanych (`UNBLOCK <nick>`).
    Unblock(String),
    Ping(String),
    Error(String),
    Other(RawMessage),
}

/// Pozycja listy ignorowanych: nick i chwila wygaśnięcia (`None` = na zawsze).
#[derive(Clone, Debug, PartialEq)]
pub struct BlockEntry {
    pub name: String,
    pub expires_at: Option<DateTime<Utc>>,
}

/// Sekundy uniksowe z liczby albo ciągu cyfr; `0`, `null` i błędne wartości = brak wygaśnięcia.
fn block_expiry(v: &Value) -> Option<DateTime<Utc>> {
    let secs = match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }?;
    (secs > 0).then(|| Utc.timestamp_opt(secs, 0).single()).flatten()
}

/// `BLOCKS :[{"name": "Nick", "expires_at": 1798111274}, …]` (research 16). Pozycje bez nicka są pomijane.
fn parse_blocks(raw: &str) -> Option<Vec<BlockEntry>> {
    let Value::Array(items) = serde_json::from_str::<Value>(raw).ok()? else {
        return None;
    };
    Some(
        items
            .iter()
            .filter_map(|item| {
                let name = item.get("name")?.as_str()?.trim();
                (!name.is_empty()).then(|| BlockEntry {
                    name: name.to_string(),
                    expires_at: item.get("expires_at").and_then(block_expiry),
                })
            })
            .collect(),
    )
}

/// Otwarty `BATCH +ref multiline`: linia otwierająca i dotychczasowy tekst.
struct OpenBatch {
    open: RawMessage,
    text: String,
    lines: usize,
    truncated: bool,
    /// Kolejność otwarcia (do wyrzucania najstarszego) i moment otwarcia (do TTL).
    seq: u64,
    opened: Instant,
}

const MAX_OPEN_BATCHES: usize = 64;
/// Niezamknięty batch starszy niż to jest wyrzucany (serwer mógł zerwać połączenie w trakcie).
const BATCH_TTL: Duration = Duration::from_secs(60);
const MAX_BATCH_BYTES: usize = 16 * 1024;
/// Ile identyfikatorów porzuconych batchy pamiętamy (spóźnione linie takiego batcha są odrzucane po cichu).
const MAX_ABANDONED_IDS: usize = 64;

#[derive(Default)]
pub struct Decoder {
    batches: HashMap<String, OpenBatch>,
    next_seq: u64,
    /// Id batchy porzuconych (TTL albo limit); najstarszy wypada pierwszy.
    abandoned_ids: VecDeque<String>,
}

impl Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Przetwarza jedną linię i zwraca zdarzenia gotowe do dalszej obsługi.
    pub fn feed(&mut self, msg: RawMessage) -> Vec<ServerEvent> {
        self.feed_at(msg, Instant::now())
    }

    /// Jak `feed`, ale z jawnym czasem (testy TTL batchy).
    pub fn feed_at(&mut self, msg: RawMessage, now: Instant) -> Vec<ServerEvent> {
        let mut events = self.expire(now);
        events.extend(self.dispatch(msg, now));
        events
    }

    /// Wołane z cichego tiku (bez nowych linii): wygasza batche po TTL, żeby zebrany tekst
    /// nie czekał na kolejną linię z serwera.
    pub fn tick(&mut self, now: Instant) -> Vec<ServerEvent> {
        self.expire(now)
    }

    fn remember_abandoned(&mut self, id: String) {
        self.abandoned_ids.retain(|known| *known != id);
        if self.abandoned_ids.len() >= MAX_ABANDONED_IDS {
            self.abandoned_ids.pop_front();
        }
        self.abandoned_ids.push_back(id);
    }

    /// Wyrzuca batche starsze niż `BATCH_TTL`; to, co zdążyły zebrać, wychodzi jako wiadomość z oznaczeniem obcięcia.
    fn expire(&mut self, now: Instant) -> Vec<ServerEvent> {
        let stale: Vec<String> = self
            .batches
            .iter()
            .filter(|(_, b)| now.saturating_duration_since(b.opened) >= BATCH_TTL)
            .map(|(id, _)| id.clone())
            .collect();
        let mut events = Vec::new();
        for id in stale {
            if let Some(batch) = self.batches.remove(&id) {
                events.extend(abandoned(batch));
                self.remember_abandoned(id);
            }
        }
        events
    }

    fn dispatch(&mut self, msg: RawMessage, now: Instant) -> Vec<ServerEvent> {
        match msg.command.as_str() {
            "BATCH" => self.batch(msg, now),
            "PRIVMSG" | "NOTICE" => self.chat(msg),
            "EMBED" => one(embed_event(&msg)),
            "ATTACHMENT" => one(attachment_event(&msg)),
            "VOTEMESSAGE" => one(vote_event(&msg)),
            "CLEARMESSAGE" => one(match (msg.params.first(), msg.params.get(1)) {
                (Some(ch), Some(id)) => ServerEvent::ClearMessage { channel: ch.clone(), msgid: id.clone() },
                _ => ServerEvent::Other(msg),
            }),
            "CLEAR" => one(match (msg.params.first(), msg.params.get(1)) {
                (Some(ch), Some(nick)) => ServerEvent::ClearUser { channel: ch.clone(), nick: nick.clone() },
                _ => ServerEvent::Other(msg),
            }),
            "EMOTICON" => one(emoticon_event(&msg)),
            "JOIN" => one(join_event(&msg)),
            "PART" => one(match msg.params.first() {
                Some(ch) => ServerEvent::Parted {
                    channel: ch.clone(),
                    nick: msg.nick().unwrap_or_default().to_string(),
                },
                None => ServerEvent::Other(msg),
            }),
            "QUIT" => one(match msg.nick() {
                Some(nick) if !nick.is_empty() => ServerEvent::Quit { nick: nick.to_string() },
                _ => ServerEvent::Other(msg),
            }),
            "NICK" => one(match (msg.nick(), msg.params.first()) {
                (Some(old), Some(new)) => ServerEvent::NickChanged { old: old.to_string(), new: new.clone() },
                _ => ServerEvent::Other(msg),
            }),
            "353" => one(names_event(&msg)),
            "MODE" => one(mode_event(&msg)),
            "SETTINGS" => one(match msg.params.last().and_then(|p| serde_json::from_str(p).ok()) {
                Some(v) => ServerEvent::Settings(v),
                None => ServerEvent::Other(msg),
            }),
            "BLOCKS" => one(match msg.params.last().and_then(|p| parse_blocks(p)) {
                Some(list) => ServerEvent::Blocks(list),
                None => ServerEvent::Other(msg),
            }),
            "BLOCK" => one(match msg.params.first().map(|n| n.trim()).filter(|n| !n.is_empty()) {
                Some(name) => ServerEvent::Block(BlockEntry {
                    name: name.to_string(),
                    expires_at: msg.params.get(1).and_then(|e| block_expiry(&Value::String(e.clone()))),
                }),
                None => ServerEvent::Other(msg),
            }),
            "UNBLOCK" => one(match msg.params.first().map(|n| n.trim()).filter(|n| !n.is_empty()) {
                Some(name) => ServerEvent::Unblock(name.to_string()),
                None => ServerEvent::Other(msg),
            }),
            "PING" => one(ServerEvent::Ping(msg.params.last().cloned().unwrap_or_default())),
            "001" => one(ServerEvent::Welcome),
            "ERROR" => one(ServerEvent::Error(msg.params.last().cloned().unwrap_or_default())),
            _ => one(ServerEvent::Other(msg)),
        }
    }

    fn batch(&mut self, msg: RawMessage, now: Instant) -> Vec<ServerEvent> {
        let Some(reference) = msg.params.first() else {
            return vec![ServerEvent::Other(msg)];
        };
        if let Some(id) = reference.strip_prefix('+') {
            let mut events = Vec::new();
            if msg.params.get(1).map(String::as_str) == Some("multiline") {
                // Limit: zamiast ignorować nowy batch, wyrzucamy najstarszy.
                if self.batches.len() >= MAX_OPEN_BATCHES
                    && !self.batches.contains_key(id)
                    && let Some(oldest) = self.batches.iter().min_by_key(|(_, b)| b.seq).map(|(k, _)| k.clone())
                    && let Some(batch) = self.batches.remove(&oldest)
                {
                    events.extend(abandoned(batch));
                    self.remember_abandoned(oldest);
                }
                // Ponowne użycie id: stare porzucenie przestaje obowiązywać.
                self.abandoned_ids.retain(|known| known != id);
                let seq = self.next_seq;
                self.next_seq += 1;
                self.batches.insert(
                    id.to_string(),
                    OpenBatch { open: msg, text: String::new(), lines: 0, truncated: false, seq, opened: now },
                );
            }
            return events;
        }
        if let Some(id) = reference.strip_prefix('-') {
            return match self.batches.remove(id) {
                Some(mut batch) => {
                    if batch.truncated {
                        batch.text.push_str(" … [obcięto]");
                    }
                    let target = batch.open.params.get(2).cloned().unwrap_or_default();
                    one(ServerEvent::Message(chat_line(&batch.open, target, batch.text, false)))
                }
                None => {
                    // Zamknięcie batcha porzuconego wcześniej: id można zapomnieć.
                    self.abandoned_ids.retain(|known| known != id);
                    Vec::new()
                }
            };
        }
        Vec::new()
    }

    fn chat(&mut self, msg: RawMessage) -> Vec<ServerEvent> {
        let is_notice = msg.command == "NOTICE";
        let text = msg.params.get(1).cloned().unwrap_or_default();
        // Nieznany `batch=` (otwarcie wyrzucone, zamknięte albo innego typu) nie gubi linii:
        // przechodzi niżej jako zwykła wiadomość.
        if let Some(batch_id) = msg.tag("batch")
            && let Some(batch) = self.batches.get_mut(batch_id)
        {
            if !batch.truncated && batch.text.len() + text.len() <= MAX_BATCH_BYTES {
                if msg.tag("multiline-concat").is_some() {
                    batch.text.push_str(&text);
                } else {
                    if batch.lines > 0 {
                        batch.text.push('\n');
                    }
                    batch.text.push_str(&text);
                }
                batch.lines += 1;
            } else {
                batch.truncated = true;
            }
            return Vec::new();
        }
        // Spóźniona linia batcha, który już wyemitowaliśmy jako obciętą wiadomość: odrzucamy po cichu
        // (inaczej wychodziłaby jako osobna, urwana wiadomość). Id nieznane decoderowi przechodzą dalej.
        if let Some(batch_id) = msg.tag("batch")
            && self.abandoned_ids.iter().any(|known| known == batch_id)
        {
            return Vec::new();
        }
        let target = msg.params.first().map(String::as_str).unwrap_or("");
        // `NOTICE <nick> LOGIN :…correctly…` — potwierdzenie logowania (research 09).
        let login_reply = is_notice && msg.params.iter().any(|p| p == "LOGIN");
        if login_reply {
            let answer = msg.params.last().map(String::as_str).unwrap_or("");
            return if answer.contains("correctly") {
                one(ServerEvent::LoginOk)
            } else {
                one(ServerEvent::Other(msg))
            };
        }
        if target.starts_with('#') {
            return one(ServerEvent::Message(chat_line(&msg, target.to_string(), text, is_notice)));
        }
        one(ServerEvent::Other(msg))
    }
}

/// Porzucony batch (TTL albo wyparty limitem): zebrany tekst wychodzi jako wiadomość z oznaczeniem.
fn abandoned(mut batch: OpenBatch) -> Option<ServerEvent> {
    if batch.lines == 0 {
        return None;
    }
    batch.text.push_str(" … [obcięto]");
    let target = batch.open.params.get(2).cloned().unwrap_or_default();
    Some(ServerEvent::Message(chat_line(&batch.open, target, batch.text, false)))
}

fn one(ev: ServerEvent) -> Vec<ServerEvent> {
    vec![ev]
}

fn chat_line(msg: &RawMessage, target: String, text: String, is_notice: bool) -> ChatLine {
    ChatLine {
        target,
        msgid: msg.tag("msgid").map(str::to_string),
        label: msg.tag("label").map(str::to_string),
        nick: msg.nick().unwrap_or_default().to_string(),
        user_id: msg.tag("poorchat.net/user-id").and_then(|v| v.parse().ok()),
        color: msg.tag("poorchat.net/color").and_then(parse_color),
        subscription: msg.tag("poorchat.net/subscription").and_then(parse_subscription),
        gifter: msg.tag("poorchat.net/subscriptiongifter").and_then(parse_gifter),
        reply_to: msg.tag("reply").map(str::to_string),
        reply: msg.tag("replymessage").and_then(decode_reply_message),
        attachments: msg.tag("poorchat.net/attachment").map(parse_attachments).unwrap_or_default(),
        text,
        is_notice,
    }
}

fn json_param(msg: &RawMessage, index: usize) -> Option<Value> {
    serde_json::from_str(msg.params.get(index)?).ok()
}

/// `VOTEMESSAGE #kanał <msgid>` ze znacznikiem `poorchat.net/vote={"user_name","vote"}`.
fn vote_event(msg: &RawMessage) -> ServerEvent {
    let channel = msg.params.first().cloned().unwrap_or_default();
    let msgid = msg.params.get(1).cloned();
    let body = msg.tag("poorchat.net/vote").and_then(|v| serde_json::from_str::<Value>(v).ok());
    let nick = body.as_ref().and_then(|b| b.get("user_name")).and_then(Value::as_str).map(str::to_string);
    let vote = body.as_ref().and_then(|b| b.get("vote")).and_then(Value::as_i64);
    match (msgid, nick, vote) {
        (Some(msgid), Some(nick), Some(vote)) if (-1..=1).contains(&vote) => {
            ServerEvent::Vote { channel, msgid, nick, vote: vote as i32 }
        }
        _ => ServerEvent::Other(msg.clone()),
    }
}

fn embed_event(msg: &RawMessage) -> ServerEvent {
    let channel = msg.params.first().cloned().unwrap_or_default();
    let embed = json_param(msg, 1).and_then(|v| parse_embed_value(&v));
    match (msg.tag("msgid"), embed) {
        (Some(id), Some(embed)) => ServerEvent::Embed { channel, msgid: id.to_string(), embed },
        _ => ServerEvent::Other(msg.clone()),
    }
}

fn attachment_event(msg: &RawMessage) -> ServerEvent {
    let channel = msg.params.first().cloned().unwrap_or_default();
    let attachment = json_param(msg, 1).and_then(|v| parse_attachment_value(&v));
    match (msg.tag("msgid"), attachment) {
        (Some(id), Some(attachment)) => ServerEvent::Attachment { channel, msgid: id.to_string(), attachment },
        _ => ServerEvent::Other(msg.clone()),
    }
}

fn emoticon_event(msg: &RawMessage) -> ServerEvent {
    let channel = msg.params.first().cloned();
    let action = msg.params.get(1).cloned();
    let emote = msg.params.get(2).and_then(|p| serde_json::from_str::<EmoteDef>(p).ok());
    match (channel, action, emote) {
        (Some(channel), Some(action), Some(emote)) => ServerEvent::Emoticon { channel, action, emote },
        _ => ServerEvent::Other(msg.clone()),
    }
}

fn join_event(msg: &RawMessage) -> ServerEvent {
    match msg.params.first() {
        Some(channel) => ServerEvent::Joined {
            channel: channel.clone(),
            nick: msg.nick().unwrap_or_default().to_string(),
            channel_id: msg.tag("poorchat.net/channel-id").and_then(|v| v.parse().ok()),
        },
        None => ServerEvent::Other(msg.clone()),
    }
}

/// `353 <ja> = #kanał :@nick1 +nick2` → `(nick, prefiksy)`.
fn names_event(msg: &RawMessage) -> ServerEvent {
    let channel = msg.params.get(2).cloned().unwrap_or_default();
    let entries = msg
        .params
        .last()
        .map(|list| {
            list.split_whitespace()
                .filter_map(|raw| {
                    let nick = raw.trim_start_matches(['~', '&', '@', '%', '+']);
                    if nick.is_empty() {
                        return None;
                    }
                    let prefix = &raw[..raw.len() - nick.len()];
                    Some((nick.to_string(), prefix.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    ServerEvent::Names { channel, entries }
}

fn mode_event(msg: &RawMessage) -> ServerEvent {
    match msg.params.first() {
        Some(channel) if msg.params.len() >= 2 => ServerEvent::Mode {
            channel: channel.clone(),
            change: msg.params[1].clone(),
            nick: msg.params.get(2).cloned(),
        },
        _ => ServerEvent::Other(msg.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::irc::proto::parse_line;

    fn feed_all(dec: &mut Decoder, lines: &[&str]) -> Vec<ServerEvent> {
        lines
            .iter()
            .filter_map(|l| parse_line(l))
            .flat_map(|m| dec.feed(m))
            .collect()
    }

    #[test]
    fn blocks_json_from_live_server() {
        // Ramka z podsłuchu 2026-12-21 (research 16).
        let mut dec = Decoder::new();
        let events = feed_all(&mut dec, &[
            r#":Wotan91!Wotan91@Wotan91.poorchat.net BLOCKS :[{"name": "BloodDeath", "expires_at": 1798111274}, {"name": "Spamer", "expires_at": null}]"#,
        ]);
        let ServerEvent::Blocks(list) = &events[0] else { panic!("{events:?}") };
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "BloodDeath");
        assert_eq!(list[0].expires_at.map(|t| t.timestamp()), Some(1_798_111_274));
        assert_eq!(list[1], BlockEntry { name: "Spamer".into(), expires_at: None });
    }

    #[test]
    fn blocks_empty_and_invalid() {
        let mut dec = Decoder::new();
        let events = feed_all(&mut dec, &[":me!u@h BLOCKS :[]", ":me!u@h BLOCKS :nie-json"]);
        assert_eq!(events[0], ServerEvent::Blocks(Vec::new()));
        assert!(matches!(events[1], ServerEvent::Other(_)), "{events:?}");
    }

    #[test]
    fn block_and_unblock_live() {
        let mut dec = Decoder::new();
        let events = feed_all(&mut dec, &[
            ":me!u@h BLOCK Natręt 1798111274",
            ":me!u@h BLOCK Natręt",
            ":me!u@h UNBLOCK Natręt",
            ":me!u@h BLOCK",
        ]);
        let ServerEvent::Block(b) = &events[0] else { panic!("{events:?}") };
        assert_eq!((b.name.as_str(), b.expires_at.map(|t| t.timestamp())), ("Natręt", Some(1_798_111_274)));
        assert_eq!(events[1], ServerEvent::Block(BlockEntry { name: "Natręt".into(), expires_at: None }));
        assert_eq!(events[2], ServerEvent::Unblock("Natręt".into()));
        assert!(matches!(events[3], ServerEvent::Other(_)));
    }

    #[test]
    fn multiline_batch_joins_lines() {
        let mut dec = Decoder::new();
        let events = feed_all(&mut dec, &[
            "@msgid=m1;poorchat.net/color=#ff0000 :nick1!u@h BATCH +x multiline #pancernik",
            "@batch=x :nick1!u@h PRIVMSG #pancernik :linia pierwsza",
            "@batch=x :nick1!u@h PRIVMSG #pancernik :linia druga,",
            "@batch=x;multiline-concat :nick1!u@h PRIVMSG #pancernik : a dalej sklejona",
            "BATCH -x",
        ]);
        assert_eq!(events.len(), 1);
        let ServerEvent::Message(line) = &events[0] else { panic!("{events:?}") };
        assert_eq!(line.target, "#pancernik");
        assert_eq!(line.text, "linia pierwsza\nlinia druga, a dalej sklejona");
        assert_eq!(line.msgid.as_deref(), Some("m1"));
        assert_eq!(line.color, Some((255, 0, 0)));
        assert_eq!(line.nick, "nick1");
    }

    #[test]
    fn server_split_long_line_is_one_message() {
        let mut dec = Decoder::new();
        let events = feed_all(&mut dec, &[":nick2!u@h PRIVMSG #pancernik :bardzo długa wiadomość"]);
        assert!(matches!(&events[0], ServerEvent::Message(l) if l.text == "bardzo długa wiadomość"));
    }

    #[test]
    fn votemessage_parses_nick_and_value() {
        let mut dec = Decoder::new();
        let events = feed_all(&mut dec, &[
            r#"@poorchat.net/vote={"user_id":\s81730,\s"user_name":\s"Wotan91",\s"vote":\s-1} :beagle.poorchat.net VOTEMESSAGE #pancernik3 34f40dd2-aaaa"#,
        ]);
        let ServerEvent::Vote { channel, msgid, nick, vote } = &events[0] else { panic!("{events:?}") };
        assert_eq!(channel, "#pancernik3");
        assert_eq!(msgid, "34f40dd2-aaaa");
        assert_eq!(nick, "Wotan91");
        assert_eq!(*vote, -1);
    }

    #[test]
    fn votemessage_rejects_out_of_range_value() {
        let mut dec = Decoder::new();
        let events = feed_all(&mut dec, &[
            r#"@poorchat.net/vote={"user_name": "x", "vote": 5} :s VOTEMESSAGE #k m1"#,
        ]);
        assert!(matches!(events[0], ServerEvent::Other(_)), "{events:?}");
    }

    #[test]
    fn embed_event_carries_msgid() {
        let mut dec = Decoder::new();
        let events = feed_all(&mut dec, &[
            r#"@msgid=ef22 :beagle.poorchat.net EMBED #pancernik :{"type": "link", "url": "https://youtu.be/x", "provider": "YouTube"}"#,
        ]);
        let ServerEvent::Embed { msgid, embed, .. } = &events[0] else { panic!("{events:?}") };
        assert_eq!(msgid, "ef22");
        assert_eq!(embed.provider.as_deref(), Some("YouTube"));
    }

    #[test]
    fn attachment_only_message_has_empty_text() {
        let mut dec = Decoder::new();
        let events = feed_all(&mut dec, &[
            r#"@msgid=a1;poorchat.net/attachment=[{"id":"x","type":"file","name":"m.mid","size":5,"url":"https://cdn.poorchat.net/m"}] :nick3!u@h PRIVMSG #pancernik :"#,
        ]);
        let ServerEvent::Message(line) = &events[0] else { panic!("{events:?}") };
        assert_eq!(line.text, "");
        assert_eq!(line.attachments.len(), 1);
    }

    #[test]
    fn login_notice_is_login_ok() {
        let mut dec = Decoder::new();
        let events = feed_all(&mut dec, &[
            ":Poorchat!s@h NOTICE Wotan91 LOGIN :You have been correctly logged in",
        ]);
        assert_eq!(events, vec![ServerEvent::LoginOk]);
    }

    #[test]
    fn unknown_command_is_other() {
        let mut dec = Decoder::new();
        let events = feed_all(&mut dec, &[":srv FOOBAR #k :x"]);
        assert!(matches!(&events[0], ServerEvent::Other(m) if m.command == "FOOBAR"));
    }

    #[test]
    fn unclosed_batch_does_not_leak() {
        let mut dec = Decoder::new();
        let events = feed_all(&mut dec, &[
            "BATCH +y multiline #k",
            "@batch=y :n!u@h PRIVMSG #k :zawieszona",
            ":n2!u@h PRIVMSG #k :zwykła wiadomość",
        ]);
        assert_eq!(events.len(), 1);
        assert!(matches!(&events[0], ServerEvent::Message(l) if l.text == "zwykła wiadomość"));
    }

    #[test]
    fn names_split_prefixes() {
        let mut dec = Decoder::new();
        let events = feed_all(&mut dec, &[":srv 353 me = #k :@nick1 +nick2 nick3"]);
        let ServerEvent::Names { entries, .. } = &events[0] else { panic!() };
        assert_eq!(entries[0], ("nick1".to_string(), "@".to_string()));
        assert_eq!(entries[1], ("nick2".to_string(), "+".to_string()));
        assert_eq!(entries[2], ("nick3".to_string(), String::new()));
    }

    #[test]
    fn oversized_batch_marks_truncation() {
        let mut dec = Decoder::new();
        let big = "a".repeat(10_000);
        let l1 = format!("@batch=b :n!u@h PRIVMSG #k :{big}");
        let l2 = format!("@batch=b :n!u@h PRIVMSG #k :{big}");
        let events = feed_all(&mut dec, &[":n!u@h BATCH +b multiline #k", &l1, &l2, "BATCH -b"]);
        assert_eq!(events.len(), 1);
        let ServerEvent::Message(line) = &events[0] else { panic!("{events:?}") };
        assert!(line.text.ends_with(" … [obcięto]"), "brak znacznika obcięcia");
    }

    fn parsed(line: &str) -> RawMessage {
        parse_line(line).unwrap()
    }

    #[test]
    fn unclosed_batch_expires_after_ttl_and_frees_slot() {
        let mut dec = Decoder::new();
        let t0 = Instant::now();
        dec.feed_at(parsed(":n!u@h BATCH +y multiline #k"), t0);
        dec.feed_at(parsed("@batch=y :n!u@h PRIVMSG #k :zawieszona"), t0);
        assert_eq!(dec.batches.len(), 1);
        // Przed TTL nic nie wychodzi.
        assert!(dec.feed_at(parsed(":n2!u@h PING x"), t0 + Duration::from_secs(59)).iter().all(|e| !matches!(e, ServerEvent::Message(_))));
        assert_eq!(dec.batches.len(), 1);
        // Po TTL batch znika, a zebrany tekst nie przepada po cichu.
        let events = dec.feed_at(parsed(":n2!u@h PRIVMSG #k :dalej"), t0 + Duration::from_secs(61));
        assert!(dec.batches.is_empty());
        assert!(matches!(&events[0], ServerEvent::Message(l) if l.text == "zawieszona … [obcięto]"), "{events:?}");
        assert!(matches!(&events[1], ServerEvent::Message(l) if l.text == "dalej"));
    }

    #[test]
    fn open_batch_limit_evicts_oldest_instead_of_ignoring_new() {
        let mut dec = Decoder::new();
        let t0 = Instant::now();
        for i in 0..MAX_OPEN_BATCHES {
            dec.feed_at(parsed(&format!(":n!u@h BATCH +b{i} multiline #k")), t0 + Duration::from_millis(i as u64));
        }
        assert_eq!(dec.batches.len(), MAX_OPEN_BATCHES);
        dec.feed_at(parsed(":n!u@h BATCH +nowy multiline #k"), t0 + Duration::from_secs(1));
        assert_eq!(dec.batches.len(), MAX_OPEN_BATCHES);
        assert!(dec.batches.contains_key("nowy"), "nowy batch nie może być ignorowany");
        assert!(!dec.batches.contains_key("b0"), "najstarszy powinien zostać wyrzucony");
        assert!(dec.batches.contains_key("b1"));
        // Nowy batch działa do końca.
        dec.feed_at(parsed("@batch=nowy :n!u@h PRIVMSG #k :tresc"), t0 + Duration::from_secs(1));
        let events = dec.feed_at(parsed("BATCH -nowy"), t0 + Duration::from_secs(1));
        assert!(matches!(&events[0], ServerEvent::Message(l) if l.text == "tresc"), "{events:?}");
    }

    #[test]
    fn line_with_unknown_batch_is_not_lost() {
        let mut dec = Decoder::new();
        let events = feed_all(&mut dec, &["@batch=nieznany :n!u@h PRIVMSG #k :widoczna"]);
        assert_eq!(events.len(), 1);
        assert!(matches!(&events[0], ServerEvent::Message(l) if l.text == "widoczna"), "{events:?}");
    }

    #[test]
    fn late_lines_of_expired_batch_are_dropped_silently() {
        let mut dec = Decoder::new();
        let t0 = Instant::now();
        dec.feed_at(parsed(":n!u@h BATCH +y multiline #k"), t0);
        dec.feed_at(parsed("@batch=y :n!u@h PRIVMSG #k :pierwsza"), t0);
        let expired = dec.tick(t0 + Duration::from_secs(61));
        assert!(matches!(&expired[0], ServerEvent::Message(l) if l.text == "pierwsza … [obcięto]"), "{expired:?}");
        // Spóźnione linie i zamknięcie nie tworzą osobnych wiadomości.
        let late = dec.feed_at(parsed("@batch=y :n!u@h PRIVMSG #k :druga"), t0 + Duration::from_secs(62));
        assert!(late.is_empty(), "{late:?}");
        assert!(dec.feed_at(parsed("BATCH -y"), t0 + Duration::from_secs(62)).is_empty());
        // Po zamknięciu id jest zapomniane: kolejna linia z tym id (inny typ batcha) przechodzi.
        let again = dec.feed_at(parsed("@batch=y :n!u@h PRIVMSG #k :obca"), t0 + Duration::from_secs(63));
        assert_eq!(again.len(), 1);
    }

    #[test]
    fn late_lines_of_evicted_batch_are_dropped_and_unknown_ids_pass() {
        let mut dec = Decoder::new();
        let t0 = Instant::now();
        for i in 0..=MAX_OPEN_BATCHES {
            dec.feed_at(parsed(&format!(":n!u@h BATCH +b{i} multiline #k")), t0 + Duration::from_millis(i as u64));
            if i == 0 {
                dec.feed_at(parsed("@batch=b0 :n!u@h PRIVMSG #k :zebrane"), t0);
            }
        }
        // b0 wyparty limitem: jego spóźniona linia znika, a linia z nieznanym id nadal wychodzi.
        assert!(dec.feed_at(parsed("@batch=b0 :n!u@h PRIVMSG #k :ogon"), t0).is_empty());
        let unknown = dec.feed_at(parsed("@batch=nigdy :n!u@h PRIVMSG #k :widoczna"), t0);
        assert!(matches!(&unknown[0], ServerEvent::Message(l) if l.text == "widoczna"), "{unknown:?}");
    }

    #[test]
    fn abandoned_ids_are_bounded() {
        let mut dec = Decoder::new();
        for i in 0..(MAX_ABANDONED_IDS + 10) {
            dec.remember_abandoned(format!("id{i}"));
        }
        assert_eq!(dec.abandoned_ids.len(), MAX_ABANDONED_IDS);
        assert!(!dec.abandoned_ids.iter().any(|k| k == "id0"));
    }
}
