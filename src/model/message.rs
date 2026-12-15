//! Pojedyncza wiadomość w stanie kanału.

use std::time::Instant;

use chrono::{DateTime, Utc};

use crate::{
    api::HistoryItem,
    poorchat::{
        decoder::ChatLine,
        tags::{Attachment, Embed, Gifter, Rgb, Subscription},
    },
};

#[derive(Clone, Debug, PartialEq)]
pub enum MessageState {
    Confirmed,
    Pending { sent: Instant },
    Failed,
}

/// Odznaki: ranga z prefiksu nicka (`~`, `@`, `%`), subskrypcja i prezenty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Badges {
    /// `q` (~ właściciel), `o` (@ operator), `h` (% pół-operator).
    pub rank: Option<char>,
    pub sub_months: Option<u32>,
    pub gifts: Option<u32>,
    pub top_gift: Option<u32>,
}

impl Badges {
    pub fn from_tags(sub: Option<&Subscription>, gifter: Option<&Gifter>) -> Self {
        Self {
            rank: None,
            sub_months: sub.map(|s| s.months),
            gifts: gifter.map(|g| g.months),
            top_gift: gifter.and_then(|g| g.week_position),
        }
    }
}

/// Ranga z prefiksu nicka w `NAMES` albo z trybu `MODE`.
pub fn rank_from_prefix(prefix: &str) -> Option<char> {
    if prefix.contains('~') {
        Some('q')
    } else if prefix.contains('@') {
        Some('o')
    } else if prefix.contains('%') {
        Some('h')
    } else {
        None
    }
}

/// Ranga z pola `user_status` w historii REST (np. `"h,v"`, `"o,v"`, `"q"`).
pub fn rank_from_status(status: &str) -> Option<char> {
    let mut best: Option<char> = None;
    for part in status.split(',').map(str::trim) {
        match part {
            "q" | "~" => return Some('q'),
            "o" | "@" => best = Some('o'),
            "h" | "%" if best.is_none() => best = Some('h'),
            _ => {}
        }
    }
    best
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReplyRef {
    pub id: String,
    pub nick: Option<String>,
    pub text: String,
    pub deleted: bool,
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
    pub spoiler_revealed: bool,
    /// Bilans głosów (ustawiany w widoku parzących wiadomości).
    pub score: Option<i32>,
    /// Podbijany przy każdej zmianie; unieważnia cache układu.
    pub rev: u64,
}

impl Message {
    pub fn from_chat_line(l: &ChatLine, now: DateTime<Utc>) -> Self {
        Self {
            id: l.msgid.clone(),
            label: l.label.clone(),
            time: now,
            nick: l.nick.clone(),
            color: l.color,
            badges: Badges::from_tags(l.subscription.as_ref(), l.gifter.as_ref()),
            text: l.text.clone(),
            reply: l.reply.as_ref().map(|r| ReplyRef {
                id: r.id.clone(),
                nick: r.user_name.clone(),
                text: r.text.clone(),
                deleted: false,
            }),
            attachments: l.attachments.clone(),
            embeds: Vec::new(),
            state: MessageState::Confirmed,
            is_notice: l.is_notice,
            spoiler_revealed: false,
            score: None,
            rev: 0,
        }
    }

    pub fn from_history(h: &HistoryItem) -> Self {
        let mut badges = Badges::from_tags(h.subscription.as_ref(), h.gifter.as_ref());
        badges.rank = rank_from_status(&h.user_status);
        Self {
            id: Some(h.id.clone()),
            label: None,
            time: h.created_at,
            nick: h.nick.clone().unwrap_or_else(|| String::from("(konto usunięte)")),
            color: h.color,
            badges,
            text: h.text.clone(),
            reply: h.reply.as_ref().map(|r| ReplyRef {
                id: r.id.clone(),
                nick: r.user_name.clone(),
                text: r.text.clone(),
                deleted: false,
            }),
            attachments: h.attachments.clone(),
            embeds: h.embeds.clone(),
            state: MessageState::Confirmed,
            is_notice: h.is_notice,
            spoiler_revealed: false,
            score: h.score,
            rev: 0,
        }
    }

    /// Oznacza zmianę (podbija `rev`).
    pub fn touch(&mut self) {
        self.rev = self.rev.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badges_from_tags_and_names() {
        assert_eq!(rank_from_prefix("~"), Some('q'));
        assert_eq!(rank_from_prefix("@+"), Some('o'));
        assert_eq!(rank_from_prefix("%"), Some('h'));
        assert_eq!(rank_from_prefix("+"), None);
        let sub = Subscription { months: 43, badge: Some(12) };
        let b = Badges::from_tags(Some(&sub), None);
        assert_eq!(b.sub_months, Some(43));
        assert_eq!(b.gifts, None);
        assert_eq!(rank_from_status("h,v"), Some('h'));
        assert_eq!(rank_from_status("v,o,h"), Some('o'));
        assert_eq!(rank_from_status("q"), Some('q'));
        assert_eq!(rank_from_status("v"), None);
    }
}
