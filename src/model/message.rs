//! Wiadomość i jej stan.
use std::time::Instant;

use chrono::{DateTime, Utc};

use crate::api::HistoryItem;
use crate::poorchat::decoder::ChatLine;
use crate::poorchat::msgid::msgid_time;
use crate::poorchat::tags::{Attachment, Embed, Gifter, ReplyMeta, Rgb, Subscription};

#[derive(Clone, Debug, PartialEq)]
pub enum MessageState {
    Confirmed,
    Pending { sent: Instant },
    Failed,
}

/// Odznaki przy nicku. `rank`: pierwsza z `'q'`, `'o'`, `'h'` obecna w trybach nadawcy.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Badges {
    pub rank: Option<char>,
    /// Wartość odznaki subskrypcji: wybrana `badge` (gdy > 0), inaczej `months`.
    pub sub_months: Option<u32>,
    /// Liczba podarowanych subskrypcji.
    pub gifts: Option<u32>,
    /// Miejsce 1–3 w tygodniowym rankingu darczyńców (dalsze miejsca nie dają odznaki).
    pub top_gift: Option<u32>,
}

impl Badges {
    /// Odznaki subskrypcji i darczyńcy ze znaczników (bez rangi).
    pub fn from_tags(sub: Option<&Subscription>, gifter: Option<&Gifter>) -> Self {
        Self {
            rank: None,
            // klient WWW: `badge || months` — `badge` to niższa odznaka wybrana przez użytkownika
            sub_months: sub.map(|s| s.badge.filter(|b| *b > 0).unwrap_or(s.months)),
            gifts: gifter.map(|g| g.months),
            top_gift: gifter
                .and_then(|g| g.week_position)
                .filter(|p| (1..=3).contains(p)),
        }
    }

    /// Ranga z liter trybów (`"ov"`, `"h,v"`) albo prefiksów NAMES (`"@+"`).
    pub fn rank_from_modes(modes: &str) -> Option<char> {
        let modes = prefixes_to_modes(modes);
        ['q', 'o', 'h'].into_iter().find(|r| modes.contains(*r))
    }
}

/// Zamienia prefiksy NAMES (`~@%+`) na litery trybów; litery przepisuje bez zmian.
pub fn prefixes_to_modes(prefixes: &str) -> String {
    prefixes
        .chars()
        .filter_map(|c| match c {
            '~' => Some('q'),
            '@' => Some('o'),
            '%' => Some('h'),
            '+' => Some('v'),
            c if c.is_ascii_alphabetic() => Some(c),
            _ => None,
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReplyRef {
    pub id: String,
    pub nick: Option<String>,
    pub text: String,
    pub deleted: bool,
}

impl From<&ReplyMeta> for ReplyRef {
    fn from(r: &ReplyMeta) -> Self {
        Self {
            id: r.id.clone(),
            nick: r.user_name.clone(),
            text: r.text.clone(),
            deleted: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Message {
    pub id: Option<String>,
    pub label: Option<String>,
    pub time: DateTime<Utc>,
    pub nick: String,
    pub color: Option<Rgb>,
    pub badges: Badges,
    pub text: String,
    pub reply: Option<ReplyRef>,
    pub attachments: Vec<Attachment>,
    pub embeds: Vec<Embed>,
    pub state: MessageState,
    pub is_notice: bool,
    /// Numer wersji; rośnie przy każdej zmianie (unieważnia zapamiętany układ).
    pub rev: u64,
}

impl Message {
    /// Czas z msgid (zegar serwera); bez poprawnego msgid — `now`.
    pub fn from_chat_line(l: &ChatLine, now: DateTime<Utc>) -> Self {
        let time = l.msgid.as_deref().and_then(msgid_time).unwrap_or(now);
        Self {
            id: l.msgid.clone(),
            label: l.label.clone(),
            time,
            nick: l.nick.clone(),
            color: l.color,
            badges: Badges::from_tags(l.subscription.as_ref(), l.gifter.as_ref()),
            text: l.text.clone(),
            reply: reply_ref(l.reply_to.as_deref(), l.reply.as_ref()),
            attachments: l.attachments.clone(),
            embeds: Vec::new(),
            state: MessageState::Confirmed,
            is_notice: l.is_notice,
            rev: 0,
        }
    }

    pub fn from_history(h: &HistoryItem) -> Self {
        let mut badges = Badges::from_tags(h.subscription.as_ref(), h.gifter.as_ref());
        badges.rank = Badges::rank_from_modes(&h.user_status);
        Self {
            id: Some(h.id.clone()),
            label: None,
            time: h.created_at,
            nick: h.nick.clone().unwrap_or_default(),
            color: h.color,
            badges,
            text: h.text.clone(),
            reply: reply_ref(h.reply_to.as_deref(), h.reply.as_ref()),
            attachments: h.attachments.clone(),
            embeds: h.embeds.clone(),
            state: MessageState::Confirmed,
            is_notice: h.is_notice,
            rev: 0,
        }
    }

    /// Podbija wersję po zmianie treści, stanu albo dodatków.
    pub fn touch(&mut self) {
        self.rev = self.rev.wrapping_add(1);
    }
}

/// Cytat z metadanych; bez nich (np. serwer ich nie dokleił) — samo id z pustym tekstem.
fn reply_ref(reply_to: Option<&str>, meta: Option<&ReplyMeta>) -> Option<ReplyRef> {
    match (meta, reply_to) {
        (Some(meta), _) => Some(ReplyRef::from(meta)),
        (None, Some(id)) if !id.is_empty() => Some(ReplyRef {
            id: id.to_string(),
            nick: None,
            text: String::new(),
            deleted: false,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::test_support::{at, chat_line, history_item, uuid_v1};
    use crate::poorchat::tags::{Gifter, ReplyMeta, Subscription};

    #[test]
    fn from_chat_line_uses_msgid_time() {
        let id = uuid_v1(1_700_000_000, 1);
        let mut l = chat_line("nick1", Some(&id), "hej");
        l.label = Some("abcd1234".into());
        l.color = Some((1, 2, 3));
        l.reply_to = Some("r1".into());
        l.reply = Some(ReplyMeta {
            id: "r1".into(),
            user_name: Some("nick2".into()),
            text: "cytat".into(),
        });
        let m = Message::from_chat_line(&l, at(5));
        assert_eq!(m.time, at(1_700_000_000));
        assert_eq!(m.id.as_deref(), Some(id.as_str()));
        assert_eq!(m.label.as_deref(), Some("abcd1234"));
        assert_eq!(m.nick, "nick1");
        assert_eq!(m.color, Some((1, 2, 3)));
        assert_eq!(m.state, MessageState::Confirmed);
        assert_eq!(
            m.reply,
            Some(ReplyRef {
                id: "r1".into(),
                nick: Some("nick2".into()),
                text: "cytat".into(),
                deleted: false
            })
        );
    }

    #[test]
    fn from_chat_line_without_msgid_uses_now() {
        let m = Message::from_chat_line(&chat_line("nick1", None, "x"), at(42));
        assert_eq!(m.time, at(42));
        let m = Message::from_chat_line(&chat_line("nick1", Some("śmieci"), "x"), at(43));
        assert_eq!(m.time, at(43));
    }

    #[test]
    fn reply_without_meta_keeps_id() {
        let mut l = chat_line("nick1", None, "x");
        l.reply_to = Some("r9".into());
        let r = Message::from_chat_line(&l, at(0)).reply.unwrap();
        assert_eq!(r.id, "r9");
        assert_eq!(r.nick, None);
        assert!(!r.deleted);
    }

    #[test]
    fn from_history_maps_fields() {
        let mut h = history_item("h1", 100, "nick1", "tekst");
        h.user_status = "h,v".into();
        h.subscription = Some(Subscription {
            months: 30,
            badge: None,
        });
        let m = Message::from_history(&h);
        assert_eq!(m.id.as_deref(), Some("h1"));
        assert_eq!(m.time, at(100));
        assert_eq!(m.nick, "nick1");
        assert_eq!(m.text, "tekst");
        assert_eq!(m.badges.rank, Some('h'));
        assert_eq!(m.badges.sub_months, Some(30));
        assert_eq!(m.state, MessageState::Confirmed);
        let mut anon = history_item("h2", 100, "x", "powiadomienie");
        anon.nick = None;
        anon.is_notice = true;
        let m = Message::from_history(&anon);
        assert_eq!(m.nick, "");
        assert!(m.is_notice);
    }

    #[test]
    fn badges_rules() {
        assert_eq!(Badges::rank_from_modes("vho"), Some('o'));
        assert_eq!(Badges::rank_from_modes("~@"), Some('q'));
        assert_eq!(Badges::rank_from_modes("%"), Some('h'));
        assert_eq!(Badges::rank_from_modes("v"), None);
        assert_eq!(Badges::rank_from_modes(""), None);
        assert_eq!(prefixes_to_modes("~@%+"), "qohv");
        let sub = Subscription {
            months: 43,
            badge: Some(12),
        };
        let gifter = Gifter {
            months: 62,
            badge: None,
            week_position: Some(4),
        };
        let b = Badges::from_tags(Some(&sub), Some(&gifter));
        assert_eq!(b.sub_months, Some(12));
        assert_eq!(b.gifts, Some(62));
        assert_eq!(b.top_gift, None);
        let zero_badge = Subscription {
            months: 5,
            badge: Some(0),
        };
        assert_eq!(
            Badges::from_tags(Some(&zero_badge), None).sub_months,
            Some(5)
        );
        assert_eq!(Badges::from_tags(None, None), Badges::default());
    }
}
