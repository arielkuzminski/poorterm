//! Stan kanału: oś czasu, emotki, użytkownicy, kolejka wysyłki i bufor sierot.
//!
//! Zdarzenia serwera wchodzą przez `apply`, wiadomości własne przez `compose`,
//! a upływ czasu przez `tick`. Model nie robi I/O.

use std::{
    collections::{BTreeMap, HashSet},
    time::{Duration, Instant},
};

use chrono::Utc;

use super::{
    message::{Badges, Message, MessageState, ReplyRef, rank_from_prefix},
    outbox::{ECHO_TIMEOUT, Outbox},
    timeline::Timeline,
};
use crate::{
    emotes::EmoteSet,
    poorchat::{
        decoder::{ChatLine, ServerEvent},
        tags::{Attachment, Embed, msgid_time},
    },
};

/// Limit długości wysyłanej wiadomości w bajtach (research 01: `multiline` max 4096).
pub const MAX_SEND_BYTES: usize = 4096;
/// Bezpieczny limit pojedynczej linii `PRIVMSG` przed przejściem na `BATCH multiline`.
const SINGLE_LINE_MAX: usize = 400;
/// Jak długo czekamy na pozostałe dane (embed, załącznik) dla wiadomości, której jeszcze nie ma.
const ORPHAN_TTL: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default)]
pub struct UserInfo {
    /// Prefiksy rang (`@`, `%`, `+`, `~`).
    pub modes: String,
    pub last_active: Option<Instant>,
}

enum Orphan {
    Embed { msgid: String, embed: Embed },
    Attachment { msgid: String, attachment: Attachment },
}

pub struct Channel {
    pub name: String,
    pub id: Option<u64>,
    pub timeline: Timeline,
    pub emotes: EmoteSet,
    pub users: BTreeMap<String, UserInfo>,
    pub my_nick: String,
    pub outbox: Outbox,
    pub blocked: HashSet<String>,
    orphans: Vec<(Instant, Orphan)>,
}

impl Channel {
    pub fn new(name: String) -> Self {
        Self {
            name,
            id: None,
            timeline: Timeline::new(),
            emotes: EmoteSet::new(),
            users: BTreeMap::new(),
            my_nick: String::new(),
            outbox: Outbox::new(),
            blocked: HashSet::new(),
            orphans: Vec::new(),
        }
    }

    pub fn apply(&mut self, ev: &ServerEvent, now: Instant) {
        match ev {
            ServerEvent::Message(line) => self.on_message(line, now),
            ServerEvent::Embed { msgid, embed, .. } => {
                if let Some(m) = self.timeline.get_mut(msgid) {
                    m.embeds.push(embed.clone());
                    m.touch();
                } else {
                    self.orphans.push((now, Orphan::Embed { msgid: msgid.clone(), embed: embed.clone() }));
                }
            }
            ServerEvent::Attachment { msgid, attachment, .. } => {
                if let Some(m) = self.timeline.get_mut(msgid) {
                    m.attachments.push(attachment.clone());
                    m.touch();
                } else {
                    self.orphans.push((
                        now,
                        Orphan::Attachment { msgid: msgid.clone(), attachment: attachment.clone() },
                    ));
                }
            }
            ServerEvent::ClearMessage { msgid, .. } => self.clear_message(msgid),
            ServerEvent::ClearUser { nick, .. } => {
                self.timeline.remove_nick(nick);
            }
            ServerEvent::Emoticon { action, emote, .. } => self.emotes.apply(action, emote.clone()),
            ServerEvent::Names { entries, .. } => {
                for (nick, prefix) in entries {
                    let info = self.users.entry(nick.clone()).or_default();
                    info.modes = prefix.clone();
                }
            }
            ServerEvent::Mode { change, nick: Some(nick), .. } => self.on_mode(change, nick),
            ServerEvent::Joined { nick, channel_id, .. } => {
                if !nick.is_empty() {
                    self.users.entry(nick.clone()).or_default().last_active = Some(now);
                    if nick == &self.my_nick || self.my_nick.is_empty() {
                        self.my_nick = nick.clone();
                    }
                }
                if channel_id.is_some() && self.id.is_none() {
                    self.id = *channel_id;
                }
            }
            ServerEvent::Parted { nick, .. } | ServerEvent::Quit { nick } => {
                self.users.remove(nick);
            }
            ServerEvent::NickChanged { old, new } => {
                if let Some(info) = self.users.remove(old) {
                    self.users.insert(new.clone(), info);
                }
                if *old == self.my_nick {
                    self.my_nick = new.clone();
                }
            }
            ServerEvent::Blocks(list) => {
                self.blocked = list.iter().cloned().collect();
            }
            _ => {}
        }
    }

    fn on_message(&mut self, line: &ChatLine, now: Instant) {
        let msg_time = line.msgid.as_deref().and_then(msgid_time).unwrap_or_else(Utc::now);
        let rank = self.users.get(&line.nick).and_then(|u| rank_from_prefix(&u.modes));
        // Echo własnej wiadomości: zamienia oczekującą pozycję w potwierdzoną, zachowując metadane z serwera.
        if let Some(label) = &line.label {
            self.outbox.confirm(label);
            if let Some(m) = self.timeline.by_label_mut(label) {
                m.id = line.msgid.clone();
                m.state = MessageState::Confirmed;
                m.time = msg_time;
                m.nick = line.nick.clone();
                m.color = line.color;
                m.badges = Badges::from_tags(line.subscription.as_ref(), line.gifter.as_ref());
                m.badges.rank = rank;
                if !line.attachments.is_empty() {
                    m.attachments = line.attachments.clone();
                }
                m.text = line.text.clone();
                take_orphans(&mut self.orphans, m);
                m.touch();
                return;
            }
        }
        if self.blocked.contains(&line.nick) {
            return;
        }
        if let Some(id) = &line.msgid && self.timeline.get(id).is_some() {
            return;
        }
        let mut msg = Message::from_chat_line(line, msg_time);
        msg.badges.rank = rank;
        if let Some(info) = self.users.get_mut(&line.nick) {
            info.last_active = Some(now);
        }
        take_orphans(&mut self.orphans, &mut msg);
        self.timeline.push(msg);
    }

    fn clear_message(&mut self, msgid: &str) {
        self.timeline.remove(msgid);
        for m in self.timeline.iter_mut() {
            let mut changed = false;
            if let Some(reply) = m.reply.as_mut() && reply.id == msgid && !reply.deleted {
                reply.deleted = true;
                changed = true;
            }
            if changed {
                m.touch();
            }
        }
    }

    fn on_mode(&mut self, change: &str, nick: &str) {
        let adding = change.starts_with('+');
        let letters: Vec<char> = change.chars().skip(1).collect();
        for letter in letters {
            let prefix = match letter {
                'q' => '~',
                'o' => '@',
                'h' => '%',
                'v' => '+',
                _ => continue,
            };
            let info = self.users.entry(nick.to_string()).or_default();
            if adding {
                if !info.modes.contains(prefix) {
                    info.modes.push(prefix);
                }
            } else {
                info.modes.retain(|c| c != prefix);
            }
        }
    }

    /// Wysyła tekst przez kolejkę: dodaje pozycję `Pending` i zwraca linie IRC
    /// (jedna linia `PRIVMSG` dla krótkich, `BATCH multiline` dla dłuższych niż `SINGLE_LINE_MAX`).
    /// `None`, gdy nie wolno jeszcze wysłać (odstęp) albo tekst jest pusty.
    pub fn compose(&mut self, text: &str, reply_to: Option<&str>, now: Instant) -> Option<Vec<String>> {
        if !self.outbox.can_send(now) {
            return None;
        }
        let flat: String = text
            .split(['\r', '\n'])
            .map(|part| part.chars().filter(|c| !c.is_control()).collect::<String>())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if flat.is_empty() {
            return None;
        }
        let body = truncate_utf8(&flat, MAX_SEND_BYTES);
        let label = self.outbox.new_label();
        self.outbox.mark_sent(&label, now);

        let reply = reply_to.and_then(|id| self.timeline.get(id)).map(|m| ReplyRef {
            id: m.id.clone().unwrap_or_default(),
            nick: Some(m.nick.clone()),
            text: m.text.clone(),
            deleted: false,
        });
        let reply_tag = reply_to.map(|id| format!(";+reply={id}")).unwrap_or_default();
        let lines = if body.len() <= SINGLE_LINE_MAX {
            vec![format!("@label={label}{reply_tag} PRIVMSG {} :{body}", self.name)]
        } else {
            let mut batch = Vec::new();
            batch.push(format!("@label={label}{reply_tag} BATCH +{label} multiline {}", self.name));
            for (idx, part) in chunk_utf8(&body, SINGLE_LINE_MAX).into_iter().enumerate() {
                if idx == 0 {
                    batch.push(format!("@batch={label} PRIVMSG {} :{part}", self.name));
                } else {
                    batch.push(format!("@batch={label};multiline-concat PRIVMSG {} :{part}", self.name));
                }
            }
            batch.push(format!("BATCH -{label}"));
            batch
        };

        let mut msg = Message::from_chat_line(
            &ChatLine {
                target: self.name.clone(),
                msgid: None,
                label: Some(label.clone()),
                nick: self.my_nick.clone(),
                user_id: None,
                color: None,
                subscription: None,
                gifter: None,
                reply_to: reply_to.map(str::to_string),
                reply: None,
                attachments: Vec::new(),
                text: body,
                is_notice: false,
            },
            Utc::now(),
        );
        msg.reply = reply;
        msg.state = MessageState::Pending { sent: now };
        self.timeline.push(msg);
        Some(lines)
    }

    /// Upływ czasu: oczekujące bez echa → `Failed`, stare sieroty usuwane.
    pub fn tick(&mut self, now: Instant) {
        for m in self.timeline.iter_mut() {
            if let MessageState::Pending { sent } = m.state && now.duration_since(sent) >= ECHO_TIMEOUT {
                m.state = MessageState::Failed;
                m.touch();
            }
        }
        self.outbox.expired(now);
        self.orphans.retain(|(t, _)| now.duration_since(*t) < ORPHAN_TTL);
    }

    /// Nicki od najbardziej aktywnych (do dopełniania klawiszem Tab).
    pub fn nicks_by_activity(&self) -> Vec<&str> {
        let mut nicks: Vec<(&str, Option<Instant>)> =
            self.users.iter().map(|(n, i)| (n.as_str(), i.last_active)).collect();
        nicks.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        nicks.into_iter().map(|(n, _)| n).collect()
    }

    /// Liczba oczekujących sierot (do testów i statusu).
    pub fn orphan_count(&self) -> usize {
        self.orphans.len()
    }
}

fn take_orphans(orphans: &mut Vec<(Instant, Orphan)>, msg: &mut Message) {
    let Some(id) = msg.id.clone() else { return };
    let mut keep = Vec::with_capacity(orphans.len());
    for (t, o) in orphans.drain(..) {
        match o {
            Orphan::Embed { msgid, embed } if msgid == id => msg.embeds.push(embed),
            Orphan::Attachment { msgid, attachment } if msgid == id => msg.attachments.push(attachment),
            other => keep.push((t, other)),
        }
    }
    *orphans = keep;
    msg.touch();
}

/// Dzieli tekst UTF-8 na kawałki o długości ≤ `max` bajtów na granicy znaków.
fn chunk_utf8(s: &str, max: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = s;
    while !rest.is_empty() {
        if rest.len() <= max {
            out.push(rest);
            break;
        }
        let mut end = max;
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        out.push(&rest[..end]);
        rest = &rest[end..];
    }
    out
}

/// Przycina do `max` bajtów na granicy znaku.
fn truncate_utf8(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::poorchat::tags::{Attachment, AttachmentKind, Embed};

    fn line(msgid: &str, nick: &str, text: &str) -> ChatLine {
        ChatLine {
            target: "#pancernik".into(),
            msgid: Some(msgid.into()),
            label: None,
            nick: nick.into(),
            user_id: None,
            color: None,
            subscription: None,
            gifter: None,
            reply_to: None,
            reply: None,
            attachments: vec![],
            text: text.into(),
            is_notice: false,
        }
    }

    fn embed() -> Embed {
        Embed {
            kind: "link".into(),
            url: "https://youtu.be/x".into(),
            title: Some("Film".into()),
            description: None,
            provider: Some("YouTube".into()),
            color: None,
            image: None,
            player_url: None,
            video_url: None,
            audio_url: None,
            quoted: None,
        }
    }

    fn chan() -> Channel {
        let mut c = Channel::new("#pancernik".into());
        c.my_nick = "Wotan91".into();
        c
    }

    #[test]
    fn echo_with_label_confirms_pending_with_metadata_and_orphans() {
        let mut c = chan();
        let t0 = Instant::now();
        c.apply(&ServerEvent::Names { channel: "#pancernik".into(), entries: vec![("Wotan91".into(), "@".into())] }, t0);
        let out = c.compose("hej", None, t0).unwrap();
        assert_eq!(out.len(), 1);
        let label = out[0].split(' ').next().unwrap().trim_start_matches("@label=").to_string();
        assert_eq!(c.timeline.len(), 1);
        // Embed przyszedł przed echem.
        c.apply(&ServerEvent::Embed { channel: "#pancernik".into(), msgid: "9a3c1759-f0e6-11f1-8aa0-6df85ec12e95".into(), embed: embed() }, t0);
        let mut echo = line("9a3c1759-f0e6-11f1-8aa0-6df85ec12e95", "Wotan91", "hej");
        echo.label = Some(label);
        echo.color = Some((0xA8, 0x13, 0xFF));
        echo.subscription = Some(crate::poorchat::tags::Subscription { months: 12, badge: Some(3) });
        c.apply(&ServerEvent::Message(echo), t0);
        assert_eq!(c.timeline.len(), 1);
        let m = c.timeline.iter().next().unwrap();
        assert_eq!(m.state, MessageState::Confirmed);
        assert_eq!(m.color, Some((0xA8, 0x13, 0xFF)));
        assert_eq!(m.badges.rank, Some('o'));
        assert_eq!(m.badges.sub_months, Some(12));
        assert_eq!(m.embeds.len(), 1);
        assert_eq!(c.orphan_count(), 0);
        // Czas z UUIDv1 `msgid_time`, nie z lokalnego zegara.
        assert_eq!(m.time.format("%Y-%m-%d").to_string(), "2026-12-05");
    }

    #[test]
    fn pending_fails_after_10s() {
        let mut c = chan();
        let t0 = Instant::now();
        c.compose("hej", None, t0).unwrap();
        c.tick(t0 + Duration::from_secs(9));
        assert!(matches!(c.timeline.iter().next().unwrap().state, MessageState::Pending { .. }));
        c.tick(t0 + Duration::from_secs(10));
        assert_eq!(c.timeline.iter().next().unwrap().state, MessageState::Failed);
    }

    #[test]
    fn send_rate_limited_300ms() {
        let mut c = chan();
        let t0 = Instant::now();
        assert!(c.compose("a", None, t0).is_some());
        assert!(c.compose("b", None, t0 + Duration::from_millis(100)).is_none());
        assert!(c.compose("c", None, t0 + Duration::from_millis(300)).is_some());
    }

    #[test]
    fn embed_before_message_is_attached_later() {
        let mut c = chan();
        let t0 = Instant::now();
        c.apply(&ServerEvent::Embed { channel: "#pancernik".into(), msgid: "m1".into(), embed: embed() }, t0);
        assert_eq!(c.orphan_count(), 1);
        c.apply(&ServerEvent::Message(line("m1", "nick1", "https://youtu.be/x")), t0);
        let m = c.timeline.get("m1").unwrap();
        assert_eq!(m.embeds.len(), 1);
        assert_eq!(c.orphan_count(), 0);
    }

    #[test]
    fn embed_after_message_bumps_rev() {
        let mut c = chan();
        let t0 = Instant::now();
        c.apply(&ServerEvent::Message(line("m1", "nick1", "link")), t0);
        let rev = c.timeline.get("m1").unwrap().rev;
        c.apply(&ServerEvent::Embed { channel: "#pancernik".into(), msgid: "m1".into(), embed: embed() }, t0);
        assert!(c.timeline.get("m1").unwrap().rev > rev);
    }

    #[test]
    fn attachment_after_message_is_added() {
        let mut c = chan();
        let t0 = Instant::now();
        c.apply(&ServerEvent::Message(line("m1", "nick1", "")), t0);
        let att = Attachment {
            id: "a".into(),
            kind: AttachmentKind::File,
            name: "x.mid".into(),
            size: 1,
            url: "https://cdn.poorchat.net/x".into(),
            image: None,
        };
        c.apply(&ServerEvent::Attachment { channel: "#pancernik".into(), msgid: "m1".into(), attachment: att }, t0);
        assert_eq!(c.timeline.get("m1").unwrap().attachments.len(), 1);
    }

    #[test]
    fn clear_message_removes_and_marks_replies_deleted() {
        let mut c = chan();
        let t0 = Instant::now();
        c.apply(&ServerEvent::Message(line("m1", "nick1", "stara")), t0);
        let mut reply = line("m2", "nick2", "odp");
        reply.reply_to = Some("m1".into());
        reply.reply = Some(crate::poorchat::tags::ReplyMeta { id: "m1".into(), user_name: Some("nick1".into()), text: "stara".into() });
        c.apply(&ServerEvent::Message(reply), t0);
        c.apply(&ServerEvent::ClearMessage { channel: "#pancernik".into(), msgid: "m1".into() }, t0);
        assert!(c.timeline.get("m1").is_none());
        assert!(c.timeline.get("m2").unwrap().reply.as_ref().unwrap().deleted);
    }

    #[test]
    fn clear_user_removes_all() {
        let mut c = chan();
        let t0 = Instant::now();
        c.apply(&ServerEvent::Message(line("m1", "nick1", "a")), t0);
        c.apply(&ServerEvent::Message(line("m2", "nick2", "b")), t0);
        c.apply(&ServerEvent::Message(line("m3", "nick1", "c")), t0);
        c.apply(&ServerEvent::ClearUser { channel: "#pancernik".into(), nick: "nick1".into() }, t0);
        assert_eq!(c.timeline.len(), 1);
    }

    #[test]
    fn compose_escapes_nothing_and_uses_batch_for_long() {
        let mut c = chan();
        let t0 = Instant::now();
        let out = c.compose("pierwsza\nDruga", None, t0).unwrap();
        assert_eq!(out.len(), 1);
        assert!(out[0].ends_with(":pierwsza Druga"), "{out:?}");
        assert!(c.compose("   ", None, t0 + Duration::from_secs(1)).is_none());
        let long = "ż".repeat(5000);
        let out = c.compose(&long, None, t0 + Duration::from_secs(2)).unwrap();
        assert!(out.len() > 3, "długa wiadomość powinna iść jako BATCH multiline: {out:?}");
        assert!(out[0].contains("BATCH +") && out[0].contains("multiline #pancernik"));
        assert!(out.last().unwrap().starts_with("BATCH -"));
        assert!(out[1..out.len() - 1].iter().all(|l| l.len() <= 512));
    }

    #[test]
    fn compose_strips_control_chars_including_ctcp_and_nul() {
        let mut c = chan();
        let t0 = Instant::now();
        let out = c.compose("\x01ACTION\x01 hej\0\x1b[31m", None, t0).unwrap();
        assert_eq!(out.len(), 1);
        assert!(out[0].ends_with(":ACTION hej[31m"), "{out:?}");
        assert!(!out[0].contains(['\x01', '\0', '\x1b']));
        // Same znaki sterujące = pusta wiadomość (odrzucona przed wysłaniem).
        assert!(c.compose("\x00\x01\x07", None, t0 + Duration::from_secs(1)).is_none());
    }

    #[test]
    fn badges_from_names_apply_to_messages() {
        let mut c = chan();
        let t0 = Instant::now();
        c.apply(&ServerEvent::Names { channel: "#pancernik".into(), entries: vec![("nick1".into(), "~".into())] }, t0);
        c.apply(&ServerEvent::Message(line("m1", "nick1", "x")), t0);
        assert_eq!(c.timeline.get("m1").unwrap().badges.rank, Some('q'));
    }
}
