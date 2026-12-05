//! Model stanu kanału.
pub mod channel;
pub mod message;
pub mod outbox;
pub mod timeline;

/// Wspólne pomocniki testów modelu.
#[cfg(test)]
pub(crate) mod test_support {
    use crate::api::HistoryItem;
    use crate::poorchat::decoder::ChatLine;
    use chrono::{DateTime, Utc};

    /// Przesunięcie epoki UUID względem uniksowej, w setkach ns (jak w `msgid`).
    const UUID_EPOCH_OFFSET: u64 = 0x01B2_1DD2_1381_4000;

    /// Syntetyczny UUIDv1 z czasem `secs` (sekundy uniksowe) i numerem `n` w części węzła.
    pub fn uuid_v1(secs: u64, n: u64) -> String {
        let ticks = secs * 10_000_000 + UUID_EPOCH_OFFSET;
        let low = ticks & 0xffff_ffff;
        let mid = (ticks >> 32) & 0xffff;
        let hi = ((ticks >> 48) & 0x0fff) | 0x1000;
        format!("{low:08x}-{mid:04x}-{hi:04x}-8aa0-{n:012x}")
    }

    pub fn at(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(secs, 0).unwrap()
    }

    /// Zwykła wiadomość na `#k` od `nick` z podanym msgid.
    pub fn chat_line(nick: &str, msgid: Option<&str>, text: &str) -> ChatLine {
        ChatLine {
            target: "#k".into(),
            msgid: msgid.map(str::to_string),
            label: None,
            nick: nick.into(),
            user_id: None,
            color: None,
            subscription: None,
            gifter: None,
            reply_to: None,
            reply: None,
            attachments: Vec::new(),
            text: text.into(),
            is_notice: false,
        }
    }

    pub fn history_item(id: &str, secs: i64, nick: &str, text: &str) -> HistoryItem {
        HistoryItem {
            id: id.into(),
            is_notice: false,
            text: text.into(),
            nick: Some(nick.into()),
            user_id: None,
            color: None,
            user_status: String::new(),
            created_at: at(secs),
            reply_to: None,
            reply: None,
            subscription: None,
            gifter: None,
            attachments: Vec::new(),
            embeds: Vec::new(),
        }
    }
}
