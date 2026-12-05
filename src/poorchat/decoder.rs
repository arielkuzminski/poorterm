//! Zamiana linii IRC na zdarzenia serwera, składanie `BATCH multiline`.
use serde_json::Value;

use crate::irc::proto::RawMessage;
use crate::poorchat::tags::{
    Attachment, Embed, EmoteDef, Gifter, ReplyMeta, Rgb, Subscription, parse_attachment_value,
    parse_attachments, parse_color, parse_embed_value, parse_gifter, parse_subscription,
};

/// Maksymalna liczba jednocześnie otwartych batchy (ochrona pamięci przed niezamkniętymi).
const MAX_OPEN_BATCHES: usize = 16;
/// Maksymalny rozmiar tekstu składanej wiadomości wielowierszowej.
const MAX_BATCH_TEXT: usize = 64 * 1024;

/// Jedna wiadomość czatu (zwykła, wielowierszowa albo powiadomienie).
/// Tekst wiadomości wielowierszowej: linie złączone `\n`, linie z `multiline-concat`
/// doklejone bez `\n`.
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
    NickChanged {
        old: String,
        new: String,
    },
    Joined {
        channel: String,
        nick: String,
        channel_id: Option<u64>,
    },
    Parted {
        channel: String,
        nick: String,
    },
    /// Wpisy `(nick, prefiksy rang np. "@+")`.
    Names {
        channel: String,
        entries: Vec<(String, String)>,
    },
    Mode {
        channel: String,
        change: String,
        nick: Option<String>,
    },
    Message(ChatLine),
    Embed {
        channel: String,
        msgid: String,
        embed: Embed,
    },
    Attachment {
        channel: String,
        msgid: String,
        attachment: Attachment,
    },
    ClearMessage {
        channel: String,
        msgid: String,
    },
    ClearUser {
        channel: String,
        nick: String,
    },
    Emoticon {
        channel: String,
        action: String,
        emote: EmoteDef,
    },
    Settings(Value),
    Blocks(Vec<String>),
    Ping(String),
    Error(String),
    Other(RawMessage),
}

/// Otwarty `BATCH multiline`: nagłówek z linii otwierającej i dotychczasowy tekst.
struct OpenBatch {
    reference: String,
    line: ChatLine,
    has_lines: bool,
}

/// Stan dekodera: otwarte batche.
#[derive(Default)]
pub struct Decoder {
    batches: Vec<OpenBatch>,
}

impl Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Przetwarza jedną linię; wynik to zero lub więcej zdarzeń.
    pub fn feed(&mut self, msg: RawMessage) -> Vec<ServerEvent> {
        match msg.command.as_str() {
            "BATCH" => self.on_batch(msg),
            "PRIVMSG" => self.on_privmsg(msg),
            "NOTICE" => on_notice(msg),
            _ => vec![decode_simple(msg)],
        }
    }

    fn on_batch(&mut self, msg: RawMessage) -> Vec<ServerEvent> {
        let Some(first) = msg.params.first() else {
            return vec![ServerEvent::Other(msg)];
        };
        if let Some(reference) = first.strip_prefix('+') {
            // batche innego typu niż multiline nic nie zmieniają
            // batch do celu niebędącego kanałem (echo LOGIN) nie jest składany
            let target = msg.params.get(2).cloned().unwrap_or_default();
            if msg.params.get(1).map(String::as_str) == Some("multiline") && is_channel(&target) {
                let line = build_line(&msg, target, String::new(), false);
                self.batches.retain(|b| b.reference != reference);
                if self.batches.len() >= MAX_OPEN_BATCHES {
                    self.batches.remove(0);
                }
                self.batches.push(OpenBatch {
                    reference: reference.to_string(),
                    line,
                    has_lines: false,
                });
            }
            return Vec::new();
        }
        if let Some(reference) = first.strip_prefix('-')
            && let Some(pos) = self.batches.iter().position(|b| b.reference == reference)
        {
            let batch = self.batches.remove(pos);
            return vec![ServerEvent::Message(batch.line)];
        }
        Vec::new()
    }

    fn on_privmsg(&mut self, msg: RawMessage) -> Vec<ServerEvent> {
        let target = msg.params.first().cloned().unwrap_or_default();
        let text = redact_secret(msg.params.get(1).cloned().unwrap_or_default());
        if !is_channel(&target) {
            // echo własnego `LOGIN`/`AUTHORIZATION` i rozmowy prywatne: bez hasła w zdarzeniu
            let mut safe = msg;
            if safe.params.len() > 1 {
                safe.params[1] = text;
            }
            return vec![ServerEvent::Other(safe)];
        }
        if let Some(reference) = msg.tag("batch")
            && let Some(batch) = self.batches.iter_mut().find(|b| b.reference == reference)
        {
            let concat = msg.tags.contains_key("multiline-concat");
            if batch.has_lines && !concat {
                batch.line.text.push('\n');
            }
            if batch.line.text.len() + text.len() <= MAX_BATCH_TEXT {
                batch.line.text.push_str(&text);
            }
            batch.has_lines = true;
            return Vec::new();
        }
        vec![ServerEvent::Message(build_line(&msg, target, text, false))]
    }
}

/// Buduje `ChatLine` ze znaczników nadawcy; błędne znaczniki są pomijane.
fn build_line(msg: &RawMessage, target: String, text: String, is_notice: bool) -> ChatLine {
    let reply = msg
        .tag("replymessage")
        .and_then(crate::poorchat::tags::decode_reply_message);
    ChatLine {
        target,
        msgid: non_empty(msg.tag("msgid")),
        label: non_empty(msg.tag("label")),
        nick: msg.nick().unwrap_or_default().to_string(),
        user_id: msg
            .tag("poorchat.net/user-id")
            .and_then(|v| v.parse::<u64>().ok()),
        color: msg.tag("poorchat.net/color").and_then(parse_color),
        subscription: msg
            .tag("poorchat.net/subscription")
            .and_then(parse_subscription),
        gifter: msg
            .tag("poorchat.net/subscriptiongifter")
            .and_then(parse_gifter),
        reply_to: non_empty(msg.tag("reply")),
        reply,
        attachments: msg
            .tag("poorchat.net/attachment")
            .map(parse_attachments)
            .unwrap_or_default(),
        text,
        is_notice,
    }
}

fn non_empty(v: Option<&str>) -> Option<String> {
    v.filter(|s| !s.is_empty()).map(str::to_string)
}

fn on_notice(msg: RawMessage) -> Vec<ServerEvent> {
    let last = msg.params.last().cloned().unwrap_or_default();
    if msg.params.get(1).map(String::as_str) == Some("LOGIN") && last.contains("correctly") {
        return vec![ServerEvent::LoginOk];
    }
    let target = msg.params.first().cloned().unwrap_or_default();
    let text = match msg.tag("poorchat.net/i18n") {
        Some(raw) => i18n_text(raw).unwrap_or(last),
        None => last,
    };
    vec![ServerEvent::Message(build_line(&msg, target, text, true))]
}

/// Tekst powiadomienia i18n: nazwa komunikatu i wartości `klucz=wartość` (alfabetycznie).
fn i18n_text(raw: &str) -> Option<String> {
    let json: Value = serde_json::from_str(raw).ok()?;
    let mut out = json.get("name")?.as_str()?.to_string();
    if let Some(values) = json.get("values").and_then(Value::as_object) {
        for (key, value) in values {
            let shown = match value {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            out.push_str(&format!(" {key}={shown}"));
        }
    }
    Some(out)
}

/// Tekst zaczynający się od `LOGIN ` lub `AUTHORIZATION ` nigdy nie wychodzi w jawnej postaci.
fn redact_secret(text: String) -> String {
    for keyword in ["LOGIN", "AUTHORIZATION"] {
        let starts = text.len() > keyword.len()
            && text.as_bytes()[..keyword.len()].eq_ignore_ascii_case(keyword.as_bytes())
            && text.as_bytes()[keyword.len()] == b' ';
        if starts {
            return format!("{keyword} ***");
        }
    }
    text
}

fn is_channel(name: &str) -> bool {
    name.starts_with(['#', '&'])
}

/// Komendy bez stanu. Wszystko, czego nie da się zdekodować, wraca jako `Other`.
fn decode_simple(msg: RawMessage) -> ServerEvent {
    decode_known(&msg).unwrap_or(ServerEvent::Other(msg))
}

fn decode_known(msg: &RawMessage) -> Option<ServerEvent> {
    let p = &msg.params;
    let param = |i: usize| p.get(i).cloned();
    match msg.command.as_str() {
        "001" => Some(ServerEvent::Welcome),
        "NICK" => Some(ServerEvent::NickChanged {
            old: msg.nick()?.to_string(),
            new: param(0)?,
        }),
        "JOIN" => Some(ServerEvent::Joined {
            channel: param(0)?,
            nick: msg.nick()?.to_string(),
            channel_id: msg
                .tag("poorchat.net/channel-id")
                .and_then(|v| v.parse().ok()),
        }),
        "PART" => Some(ServerEvent::Parted {
            channel: param(0)?,
            nick: msg.nick()?.to_string(),
        }),
        "353" => {
            let channel = param(2)?;
            let entries = p
                .get(3)?
                .split_whitespace()
                .map(|entry| {
                    let nick = entry.trim_start_matches(['~', '@', '%', '+']);
                    let prefixes = &entry[..entry.len() - nick.len()];
                    (nick.to_string(), prefixes.to_string())
                })
                .filter(|(nick, _)| !nick.is_empty())
                .collect();
            Some(ServerEvent::Names { channel, entries })
        }
        "MODE" => {
            let channel = param(0).filter(|c| is_channel(c))?;
            Some(ServerEvent::Mode {
                channel,
                change: param(1)?,
                nick: param(2),
            })
        }
        "EMBED" => {
            let embed = parse_embed_value(&serde_json::from_str(p.get(1)?).ok()?)?;
            Some(ServerEvent::Embed {
                channel: param(0)?,
                msgid: non_empty(msg.tag("msgid"))?,
                embed,
            })
        }
        "ATTACHMENT" => {
            let attachment = parse_attachment_value(&serde_json::from_str(p.get(1)?).ok()?)?;
            Some(ServerEvent::Attachment {
                channel: param(0)?,
                msgid: non_empty(msg.tag("msgid"))?,
                attachment,
            })
        }
        "CLEARMESSAGE" => Some(ServerEvent::ClearMessage {
            channel: param(0)?,
            msgid: param(1)?,
        }),
        "CLEAR" => Some(ServerEvent::ClearUser {
            channel: param(0)?,
            nick: param(1)?,
        }),
        "EMOTICON" => Some(ServerEvent::Emoticon {
            channel: param(0)?,
            action: param(1)?,
            emote: serde_json::from_str(p.get(2)?).ok()?,
        }),
        "SETTINGS" => Some(ServerEvent::Settings(serde_json::from_str(p.last()?).ok()?)),
        "BLOCKS" => {
            let json: Value = serde_json::from_str(p.last()?).ok()?;
            let names = json
                .as_array()?
                .iter()
                .filter_map(|item| item.get("name")?.as_str().map(str::to_string))
                .collect();
            Some(ServerEvent::Blocks(names))
        }
        "PING" => Some(ServerEvent::Ping(p.last().cloned().unwrap_or_default())),
        "ERROR" => Some(ServerEvent::Error(p.last().cloned().unwrap_or_default())),
        _ => None,
    }
}
