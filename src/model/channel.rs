//! Stan kanału i stosowanie zdarzeń serwera.
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use chrono::Utc;

use crate::emotes::EmoteSet;
use crate::irc::proto::escape_tag_value;
use crate::model::message::{Badges, Message, MessageState, ReplyRef, prefixes_to_modes};
use crate::model::outbox::Outbox;
use crate::model::timeline::Timeline;
use crate::poorchat::decoder::{ChatLine, ServerEvent};
use crate::poorchat::tags::{Attachment, Embed};

/// Jak długo czeka EMBED/ATTACHMENT, które przyszło przed swoją wiadomością.
pub const ORPHAN_TTL: Duration = Duration::from_secs(10);
/// Najwięcej oczekujących sierot; nadmiar najstarszych jest wyrzucany.
pub const ORPHAN_CAP: usize = 64;
/// Najdłuższy tekst wysyłanej wiadomości (limit `multiline max-bytes`).
pub const MAX_SEND_BYTES: usize = 4096;
/// Litery trybów rang użytkownika (`PREFIX=(qohv)~@%+`).
const RANK_MODES: &str = "qohv";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserInfo {
    /// Litery trybów, np. `"ov"`.
    pub modes: String,
    pub last_active: Option<Instant>,
}

/// Dodatek do wiadomości, która jeszcze nie dotarła.
#[derive(Debug)]
enum OrphanPayload {
    Embed(Embed),
    Attachment(Attachment),
}

#[derive(Debug)]
struct Orphan {
    msgid: String,
    payload: OrphanPayload,
    at: Instant,
}

#[derive(Debug)]
pub struct Channel {
    pub name: String,
    pub id: Option<u64>,
    pub timeline: Timeline,
    pub emotes: EmoteSet,
    pub users: BTreeMap<String, UserInfo>,
    pub my_nick: String,
    outbox: Outbox,
    orphans: Vec<Orphan>,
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
            orphans: Vec::new(),
        }
    }

    pub fn apply(&mut self, ev: &ServerEvent, now: Instant) {
        match ev {
            ServerEvent::Message(l) => self.on_message(l, now),
            ServerEvent::Embed {
                channel,
                msgid,
                embed,
            } if self.is_this(channel) => {
                self.attach(msgid, OrphanPayload::Embed(embed.clone()), now);
            }
            ServerEvent::Attachment {
                channel,
                msgid,
                attachment,
            } if self.is_this(channel) => {
                self.attach(msgid, OrphanPayload::Attachment(attachment.clone()), now);
            }
            ServerEvent::ClearMessage { channel, msgid } if self.is_this(channel) => {
                // nieznane msgid też: cytujące mogą wskazywać na wiadomość spoza bufora
                self.timeline.remove(msgid);
                self.orphans.retain(|o| o.msgid != *msgid);
                self.mark_replies_deleted(std::slice::from_ref(msgid));
            }
            ServerEvent::ClearUser { channel, nick } if self.is_this(channel) => {
                let removed = self.timeline.remove_nick(nick);
                self.mark_replies_deleted(&removed);
            }
            ServerEvent::Emoticon {
                channel,
                action,
                emote,
            } if self.is_this(channel) => self.emotes.apply(action, emote.clone()),
            ServerEvent::Names { channel, entries } if self.is_this(channel) => {
                for (nick, prefixes) in entries {
                    self.user_entry(nick).modes = prefixes_to_modes(prefixes);
                }
            }
            ServerEvent::Mode {
                channel,
                change,
                nick: Some(nick),
            } if self.is_this(channel) => {
                // dekoder zawsze wstawia parametr jako nick — przy trybach kanału (`+s 30`)
                // to nie nick, więc wpis użytkownika powstaje tylko dla zmian rang
                if change.chars().any(|c| RANK_MODES.contains(c)) {
                    apply_mode(&mut self.user_entry(nick).modes, change);
                }
            }
            ServerEvent::Joined {
                channel,
                nick,
                channel_id,
            } if self.is_this(channel) => {
                self.user_entry(nick);
                if same_nick(nick, &self.my_nick)
                    && let Some(id) = channel_id
                {
                    self.id = Some(*id);
                }
            }
            ServerEvent::Parted { channel, nick } if self.is_this(channel) => {
                if let Some(key) = self.user_key(nick) {
                    self.users.remove(&key);
                }
            }
            ServerEvent::NickChanged { old, new } => {
                if let Some(key) = self.user_key(old)
                    && let Some(info) = self.users.remove(&key)
                {
                    self.users.insert(new.clone(), info);
                }
                if same_nick(old, &self.my_nick) {
                    self.my_nick = new.clone();
                }
            }
            ServerEvent::Blocks(nicks) => self.timeline.set_blocked(nicks),
            _ => {}
        }
    }

    /// Dodaje wiadomość `Pending` i zwraca linię do wysłania; `None`, gdy za szybko albo pusto.
    /// Tekst nie jest escapowany (formatowanie IRC przechodzi); nowe linie → spacja, NUL wycięty,
    /// długość przycięta do `MAX_SEND_BYTES` na granicy znaku.
    pub fn compose(&mut self, text: &str, reply_to: Option<&str>, now: Instant) -> Option<String> {
        if !self.outbox.can_send(now) {
            return None;
        }
        let text = sanitize_outgoing(text);
        if text.trim().is_empty() {
            return None;
        }
        let reply_to = reply_to.filter(|id| !id.is_empty());
        let label = self.outbox.new_label();
        let mut line = format!("@label={label}");
        if let Some(id) = reply_to {
            line.push_str(";+reply=");
            line.push_str(&escape_tag_value(id));
        }
        line.push_str(&format!(" PRIVMSG {} :{text}", self.name));

        let message = Message {
            id: None,
            label: Some(label.clone()),
            time: Utc::now(),
            nick: self.my_nick.clone(),
            color: None,
            badges: Badges {
                rank: self.rank_of(&self.my_nick),
                ..Badges::default()
            },
            text,
            reply: reply_to.map(|id| self.quote(id)),
            attachments: Vec::new(),
            embeds: Vec::new(),
            state: MessageState::Pending { sent: now },
            is_notice: false,
            rev: 0,
        };
        self.timeline.push(message);
        self.outbox.mark_sent(&label, now);
        Some(line)
    }

    /// `Pending` bez echa po `ECHO_TIMEOUT` → `Failed`; przeterminowane sieroty wyrzucone.
    pub fn tick(&mut self, now: Instant) {
        for label in self.outbox.expired(now) {
            if let Some(m) = self.timeline.by_label_mut(&label)
                && matches!(m.state, MessageState::Pending { .. })
            {
                m.state = MessageState::Failed;
                m.touch();
            }
        }
        self.orphans
            .retain(|o| now.saturating_duration_since(o.at) < ORPHAN_TTL);
    }

    /// Wszystkie `Pending` → `Failed` (zerwane połączenie).
    pub fn fail_pending(&mut self) {
        self.outbox.drain();
        for m in self.timeline.iter_mut() {
            if matches!(m.state, MessageState::Pending { .. }) {
                m.state = MessageState::Failed;
                m.touch();
            }
        }
    }

    /// Nicki od ostatnio aktywnego; nieaktywni na końcu, alfabetycznie.
    pub fn nicks_by_activity(&self) -> Vec<&str> {
        let mut users: Vec<(&String, &UserInfo)> = self.users.iter().collect();
        users.sort_by(|a, b| {
            b.1.last_active
                .cmp(&a.1.last_active)
                .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
        });
        users.into_iter().map(|(nick, _)| nick.as_str()).collect()
    }

    fn on_message(&mut self, l: &ChatLine, now: Instant) {
        let accepted = if l.is_notice {
            // powiadomienia serwera do mnie (albo do `*`) też pokazujemy na kanale
            self.is_this(&l.target) || same_nick(&l.target, &self.my_nick) || l.target == "*"
        } else {
            self.is_this(&l.target)
        };
        if !accepted || self.timeline.is_blocked(&l.nick) {
            return;
        }
        if !l.is_notice && !l.nick.is_empty() {
            self.user_entry(&l.nick).last_active = Some(now);
        }
        if let Some(label) = l.label.as_deref() {
            self.outbox.confirm(label);
            if self.confirm_echo(label, l) {
                if let Some(id) = l.msgid.as_deref() {
                    self.adopt_orphans(id);
                }
                return;
            }
        }
        let mut m = Message::from_chat_line(l, Utc::now());
        m.badges.rank = self.rank_of(&l.nick);
        if let Some(r) = m.reply.as_mut()
            && r.nick.is_none()
            && r.text.is_empty()
            && let Some(orig) = self.timeline.get(&r.id)
        {
            r.nick = Some(orig.nick.clone());
            r.text = orig.text.clone();
        }
        self.timeline.push(m);
        if let Some(id) = l.msgid.as_deref() {
            self.adopt_orphans(id);
        }
    }

    /// Echo własnej wiadomości: `Pending`/`Failed` o tej etykiecie → `Confirmed` z danymi serwera.
    /// `false`, gdy nie znamy etykiety (np. linia wysłana spoza `compose`).
    fn confirm_echo(&mut self, label: &str, l: &ChatLine) -> bool {
        if let Some(id) = l.msgid.as_deref()
            && self.timeline.get(id).is_some()
        {
            // ta wiadomość już jest (np. z historii REST) — wystarczy usunąć kopię roboczą
            return self.timeline.remove_label(label);
        }
        let rank = self.rank_of(&l.nick);
        let Some(m) = self.timeline.by_label_mut(label) else {
            return false;
        };
        let fresh = Message::from_chat_line(l, m.time);
        m.id = fresh.id;
        m.time = fresh.time;
        m.nick = fresh.nick;
        m.color = fresh.color;
        m.badges = Badges {
            rank,
            ..fresh.badges
        };
        m.text = fresh.text;
        if l.reply.is_some() {
            m.reply = fresh.reply;
        }
        if !fresh.attachments.is_empty() {
            m.attachments = fresh.attachments;
        }
        m.state = MessageState::Confirmed;
        m.touch();
        true
    }

    /// Dopina dodatek do wiadomości albo odkłada go jako sierotę.
    fn attach(&mut self, msgid: &str, payload: OrphanPayload, now: Instant) {
        if let Some(m) = self.timeline.get_mut(msgid) {
            if add_payload(m, payload) {
                m.touch();
            }
            return;
        }
        if self.orphans.len() >= ORPHAN_CAP {
            self.orphans.remove(0);
        }
        self.orphans.push(Orphan {
            msgid: msgid.to_string(),
            payload,
            at: now,
        });
    }

    /// Przenosi sieroty czekające na `id` do wiadomości.
    fn adopt_orphans(&mut self, id: &str) {
        if !self.orphans.iter().any(|o| o.msgid == id) {
            return;
        }
        let Some(m) = self.timeline.get_mut(id) else {
            return;
        };
        let (mine, rest): (Vec<Orphan>, Vec<Orphan>) = std::mem::take(&mut self.orphans)
            .into_iter()
            .partition(|o| o.msgid == id);
        self.orphans = rest;
        let mut changed = false;
        for o in mine {
            changed |= add_payload(m, o.payload);
        }
        if changed {
            m.touch();
        }
    }

    fn mark_replies_deleted(&mut self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        for m in self.timeline.iter_mut() {
            let hit = m.reply.as_mut().is_some_and(|r| {
                let hit = !r.deleted && ids.contains(&r.id);
                if hit {
                    r.deleted = true;
                }
                hit
            });
            if hit {
                m.touch();
            }
        }
    }

    /// Cytat do odpowiedzi: z osi czasu, a gdy wiadomości nie ma — samo id.
    fn quote(&self, id: &str) -> ReplyRef {
        let orig = self.timeline.get(id);
        ReplyRef {
            id: id.to_string(),
            nick: orig.map(|m| m.nick.clone()),
            text: orig.map(|m| m.text.clone()).unwrap_or_default(),
            deleted: false,
        }
    }

    fn is_this(&self, channel: &str) -> bool {
        same_nick(channel, &self.name)
    }

    /// Klucz w `users` dla nicka: dokładny, a gdy go nie ma — bez względu na wielkość liter.
    fn user_key(&self, nick: &str) -> Option<String> {
        if self.users.contains_key(nick) {
            return Some(nick.to_string());
        }
        self.users.keys().find(|k| same_nick(k, nick)).cloned()
    }

    fn user_entry(&mut self, nick: &str) -> &mut UserInfo {
        let key = self.user_key(nick).unwrap_or_else(|| nick.to_string());
        self.users.entry(key).or_default()
    }

    fn rank_of(&self, nick: &str) -> Option<char> {
        let key = self.user_key(nick)?;
        Badges::rank_from_modes(&self.users.get(&key)?.modes)
    }
}

/// Nicki i nazwy kanałów porównujemy bez względu na wielkość liter.
fn same_nick(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// `+o`, `-o`, `+ov-h` — litery dodane albo zdjęte z trybów jednego nicka.
/// Litery spoza rang (`PREFIX=(qohv)`) są pomijane — to tryby kanału.
fn apply_mode(modes: &mut String, change: &str) {
    let mut adding = true;
    for c in change.chars() {
        match c {
            '+' => adding = true,
            '-' => adding = false,
            c if !RANK_MODES.contains(c) => {}
            c if adding => {
                if !modes.contains(c) {
                    modes.push(c);
                }
            }
            c => modes.retain(|m| m != c),
        }
    }
}

/// Dokłada dodatek; `true`, gdy wiadomość się zmieniła. Ten sam adres osadzenia
/// albo id załącznika podmienia poprzednią wersję zamiast dublować.
fn add_payload(m: &mut Message, payload: OrphanPayload) -> bool {
    match payload {
        OrphanPayload::Embed(e) => match m.embeds.iter_mut().find(|x| x.url == e.url) {
            Some(existing) if *existing == e => false,
            Some(existing) => {
                *existing = e;
                true
            }
            None => {
                m.embeds.push(e);
                true
            }
        },
        OrphanPayload::Attachment(a) => {
            let same = |x: &&mut Attachment| {
                if a.id.is_empty() {
                    x.url == a.url
                } else {
                    x.id == a.id
                }
            };
            match m.attachments.iter_mut().find(same) {
                Some(existing) if *existing == a => false,
                Some(existing) => {
                    *existing = a;
                    true
                }
                None => {
                    m.attachments.push(a);
                    true
                }
            }
        }
    }
}

/// Linie złączone spacją, bez NUL, najwyżej `MAX_SEND_BYTES` bajtów (na granicy znaku).
fn sanitize_outgoing(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(MAX_SEND_BYTES + 4));
    for part in text.split(['\r', '\n']).filter(|p| !p.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(part.chars().filter(|c| *c != '\0'));
        if out.len() >= MAX_SEND_BYTES {
            break;
        }
    }
    if out.len() > MAX_SEND_BYTES {
        let mut cut = MAX_SEND_BYTES;
        while !out.is_char_boundary(cut) {
            cut -= 1;
        }
        out.truncate(cut);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::outbox::{ECHO_TIMEOUT, MIN_SEND_INTERVAL};
    use crate::model::test_support::{chat_line, history_item, uuid_v1};
    use crate::poorchat::tags::{AttachmentKind, EmoteDef, Gifter, ReplyMeta, Subscription};

    fn channel() -> Channel {
        let mut ch = Channel::new("#k".into());
        ch.my_nick = "me".into();
        ch
    }

    fn ev(l: ChatLine) -> ServerEvent {
        ServerEvent::Message(l)
    }

    fn embed(url: &str) -> Embed {
        Embed {
            kind: "link".into(),
            url: url.into(),
            title: Some("T".into()),
            description: None,
            provider: None,
            color: None,
            image: None,
            player_url: None,
            video_url: None,
            quoted: None,
        }
    }

    fn attachment(id: &str) -> Attachment {
        Attachment {
            id: id.into(),
            kind: AttachmentKind::File,
            name: "a.txt".into(),
            size: 1,
            url: "https://cdn.poorchat.net/a.txt".into(),
            image: None,
        }
    }

    fn label_of(line: &str) -> String {
        line.strip_prefix("@label=").unwrap()[..8].to_string()
    }

    fn only(ch: &Channel) -> &Message {
        assert_eq!(ch.timeline.len(), 1);
        ch.timeline.iter().next().unwrap()
    }

    #[test]
    fn echo_with_label_confirms_pending() {
        let mut ch = channel();
        let t0 = Instant::now();
        let line = ch.compose("hej", None, t0).unwrap();
        let label = label_of(&line);
        let m = only(&ch);
        assert_eq!(m.state, MessageState::Pending { sent: t0 });
        assert_eq!(m.label.as_deref(), Some(label.as_str()));
        assert_eq!(m.nick, "me");
        assert_eq!(m.id, None);
        let rev = m.rev;

        let id = uuid_v1(1_700_000_000, 7);
        let mut echo = chat_line("me", Some(&id), "hej");
        echo.label = Some(label);
        ch.apply(&ev(echo), t0 + Duration::from_millis(50));
        let m = only(&ch);
        assert_eq!(m.state, MessageState::Confirmed);
        assert_eq!(m.id.as_deref(), Some(id.as_str()));
        assert!(m.rev > rev);
        // potwierdzona nie zmienia się w Failed
        ch.tick(t0 + ECHO_TIMEOUT * 2);
        assert_eq!(only(&ch).state, MessageState::Confirmed);
    }

    #[test]
    fn pending_fails_after_10s() {
        let mut ch = channel();
        let t0 = Instant::now();
        let label = label_of(&ch.compose("hej", None, t0).unwrap());
        ch.tick(t0 + ECHO_TIMEOUT - Duration::from_millis(1));
        assert!(matches!(only(&ch).state, MessageState::Pending { .. }));
        let rev = only(&ch).rev;
        ch.tick(t0 + ECHO_TIMEOUT + Duration::from_millis(1));
        assert_eq!(only(&ch).state, MessageState::Failed);
        assert!(only(&ch).rev > rev);
        // spóźnione echo jednak potwierdza wiadomość
        let mut echo = chat_line("me", Some(&uuid_v1(1_700_000_000, 1)), "hej");
        echo.label = Some(label);
        ch.apply(&ev(echo), t0 + Duration::from_secs(12));
        assert_eq!(only(&ch).state, MessageState::Confirmed);
    }

    #[test]
    fn fail_pending_marks_all() {
        let mut ch = channel();
        let t0 = Instant::now();
        ch.compose("a", None, t0).unwrap();
        ch.compose("b", None, t0 + MIN_SEND_INTERVAL).unwrap();
        ch.fail_pending();
        assert!(ch.timeline.iter().all(|m| m.state == MessageState::Failed));
    }

    #[test]
    fn send_rate_limited_300ms() {
        let mut ch = channel();
        let t0 = Instant::now();
        assert!(ch.compose("a", None, t0).is_some());
        assert!(
            ch.compose("b", None, t0 + Duration::from_millis(299))
                .is_none()
        );
        assert_eq!(ch.timeline.len(), 1);
        assert!(ch.compose("c", None, t0 + MIN_SEND_INTERVAL).is_some());
        assert_eq!(ch.timeline.len(), 2);
    }

    #[test]
    fn compose_escapes_nothing_and_rejects_newlines() {
        let mut ch = channel();
        let mut t = Instant::now();
        let mut next = || {
            t += MIN_SEND_INTERVAL;
            t
        };
        let line = ch.compose("a\nb\r\nc\r", None, next()).unwrap();
        assert!(line.ends_with(" PRIVMSG #k :a b c"), "{line}");
        assert!(!line.contains(['\r', '\n', '\0']));
        // formatowanie IRC, średnik, dwukropek i ukośnik idą bez zmian
        let raw = "\x02gruby\x02 ;x\\y :) \x0304kolor";
        let line = ch.compose(raw, None, next()).unwrap();
        assert!(line.ends_with(&format!(" PRIVMSG #k :{raw}")), "{line}");
        // NUL jest wycinany
        let line = ch.compose("a\0b", None, next()).unwrap();
        assert!(line.ends_with(":ab"), "{line}");
        // limit 4096 bajtów na granicy znaku
        let long = "ż".repeat(3000);
        let line = ch.compose(&long, None, next()).unwrap();
        let text = line.split_once(" PRIVMSG #k :").unwrap().1;
        assert!(text.len() <= MAX_SEND_BYTES);
        assert!(text.len() > MAX_SEND_BYTES - 4);
        assert!(text.chars().all(|c| c == 'ż'));
        // puste i same nowe linie
        assert!(ch.compose("", None, next()).is_none());
        assert!(ch.compose("\n\r\n", None, next()).is_none());
        assert!(ch.compose("   ", None, next()).is_none());
        // odpowiedź: znacznik klienta +reply (wartość escapowana)
        let line = ch.compose("ok", Some("abc-1"), next()).unwrap();
        let label = label_of(&line);
        assert_eq!(line, format!("@label={label};+reply=abc-1 PRIVMSG #k :ok"));
        let line = ch.compose("ok", Some("a b;c"), next()).unwrap();
        assert!(line.contains(";+reply=a\\sb\\:c PRIVMSG"), "{line}");
        // tekst w osi czasu jest taki, jak wysłany
        let last = ch.timeline.iter().last().unwrap();
        assert_eq!(last.text, "ok");
        assert_eq!(last.reply.as_ref().unwrap().id, "a b;c");
    }

    #[test]
    fn compose_reply_takes_quote_from_timeline() {
        let mut ch = channel();
        let id = uuid_v1(1_700_000_000, 1);
        ch.apply(
            &ev(chat_line("nick1", Some(&id), "oryginał")),
            Instant::now(),
        );
        ch.compose("odp", Some(&id), Instant::now()).unwrap();
        let r = ch.timeline.iter().last().unwrap().reply.clone().unwrap();
        assert_eq!(r.nick.as_deref(), Some("nick1"));
        assert_eq!(r.text, "oryginał");
    }

    #[test]
    fn embed_before_message_is_attached_later() {
        let mut ch = channel();
        let t0 = Instant::now();
        let id = uuid_v1(1_700_000_000, 1);
        let e = ServerEvent::Embed {
            channel: "#k".into(),
            msgid: id.clone(),
            embed: embed("https://example.com/a"),
        };
        ch.apply(&e, t0);
        ch.apply(
            &ServerEvent::Attachment {
                channel: "#k".into(),
                msgid: id.clone(),
                attachment: attachment("f1"),
            },
            t0,
        );
        assert!(ch.timeline.is_empty());
        ch.apply(
            &ev(chat_line("nick1", Some(&id), "zobacz")),
            t0 + Duration::from_secs(1),
        );
        let m = only(&ch);
        assert_eq!(m.embeds.len(), 1);
        assert_eq!(m.attachments.len(), 1);
        // sierota przypięta raz — druga wiadomość o innym id nic nie dostaje
        let id2 = uuid_v1(1_700_000_001, 2);
        ch.apply(
            &ev(chat_line("nick1", Some(&id2), "x")),
            t0 + Duration::from_secs(2),
        );
        assert!(ch.timeline.get(&id2).unwrap().embeds.is_empty());
    }

    #[test]
    fn orphan_expires_after_10s_and_is_bounded() {
        let mut ch = channel();
        let t0 = Instant::now();
        let id = uuid_v1(1_700_000_000, 1);
        ch.apply(
            &ServerEvent::Embed {
                channel: "#k".into(),
                msgid: id.clone(),
                embed: embed("https://example.com/a"),
            },
            t0,
        );
        ch.tick(t0 + ORPHAN_TTL + Duration::from_millis(1));
        ch.apply(
            &ev(chat_line("nick1", Some(&id), "x")),
            t0 + Duration::from_secs(11),
        );
        assert!(only(&ch).embeds.is_empty());
        // zalew sierot nie rośnie ponad limit
        for i in 0..ORPHAN_CAP * 3 {
            ch.apply(
                &ServerEvent::Embed {
                    channel: "#k".into(),
                    msgid: format!("nieznane-{i}"),
                    embed: embed("https://example.com/b"),
                },
                t0,
            );
        }
        assert!(ch.orphans.len() <= ORPHAN_CAP);
    }

    #[test]
    fn embed_after_message_bumps_rev() {
        let mut ch = channel();
        let t0 = Instant::now();
        let id = uuid_v1(1_700_000_000, 1);
        ch.apply(&ev(chat_line("nick1", Some(&id), "zobacz")), t0);
        let rev = only(&ch).rev;
        let e = ServerEvent::Embed {
            channel: "#k".into(),
            msgid: id.clone(),
            embed: embed("https://example.com/a"),
        };
        ch.apply(&e, t0);
        assert_eq!(only(&ch).embeds.len(), 1);
        let rev2 = only(&ch).rev;
        assert!(rev2 > rev);
        // ten sam embed drugi raz nie dubluje i nie zmienia wersji
        ch.apply(&e, t0);
        assert_eq!(only(&ch).embeds.len(), 1);
        assert_eq!(only(&ch).rev, rev2);
        let a = ServerEvent::Attachment {
            channel: "#k".into(),
            msgid: id.clone(),
            attachment: attachment("f1"),
        };
        ch.apply(&a, t0);
        ch.apply(&a, t0);
        assert_eq!(only(&ch).attachments.len(), 1);
        assert!(only(&ch).rev > rev2);
        // embed dla innego kanału jest ignorowany
        ch.apply(
            &ServerEvent::Embed {
                channel: "#inny".into(),
                msgid: id,
                embed: embed("https://example.com/c"),
            },
            t0,
        );
        assert_eq!(only(&ch).embeds.len(), 1);
    }

    #[test]
    fn clear_message_removes_and_marks_replies_deleted() {
        let mut ch = channel();
        let t0 = Instant::now();
        let a = uuid_v1(1_700_000_000, 1);
        let b = uuid_v1(1_700_000_001, 2);
        ch.apply(&ev(chat_line("nick1", Some(&a), "pierwsza")), t0);
        let mut reply = chat_line("nick2", Some(&b), "odpowiedź");
        reply.reply_to = Some(a.clone());
        reply.reply = Some(ReplyMeta {
            id: a.clone(),
            user_name: Some("nick1".into()),
            text: "pierwsza".into(),
        });
        ch.apply(&ev(reply), t0);
        let rev = ch.timeline.get(&b).unwrap().rev;
        ch.apply(
            &ServerEvent::ClearMessage {
                channel: "#k".into(),
                msgid: a.clone(),
            },
            t0,
        );
        let m = only(&ch);
        assert_eq!(m.id.as_deref(), Some(b.as_str()));
        assert!(m.reply.as_ref().unwrap().deleted);
        assert!(m.rev > rev);
        // usunięcie nieznanej wiadomości nic nie psuje
        ch.apply(
            &ServerEvent::ClearMessage {
                channel: "#k".into(),
                msgid: "nieznana".into(),
            },
            t0,
        );
        assert_eq!(ch.timeline.len(), 1);
    }

    #[test]
    fn clear_user_removes_all() {
        let mut ch = channel();
        let t0 = Instant::now();
        for i in 0..3 {
            let id = uuid_v1(1_700_000_000 + i, i);
            ch.apply(&ev(chat_line("nick1", Some(&id), "x")), t0);
        }
        let keep = uuid_v1(1_700_000_010, 10);
        let mut reply = chat_line("nick2", Some(&keep), "y");
        reply.reply_to = Some(uuid_v1(1_700_000_000, 0));
        ch.apply(&ev(reply), t0);
        ch.apply(
            &ServerEvent::ClearUser {
                channel: "#k".into(),
                nick: "NICK1".into(),
            },
            t0,
        );
        let m = only(&ch);
        assert_eq!(m.nick, "nick2");
        assert!(m.reply.as_ref().unwrap().deleted);
        ch.apply(
            &ServerEvent::ClearUser {
                channel: "#k".into(),
                nick: "nieznany".into(),
            },
            t0,
        );
        assert_eq!(ch.timeline.len(), 1);
    }

    #[test]
    fn badges_from_tags_and_names() {
        let mut ch = channel();
        let t0 = Instant::now();
        ch.apply(
            &ServerEvent::Names {
                channel: "#k".into(),
                entries: vec![
                    ("nick1".into(), "@".into()),
                    ("nick2".into(), "%".into()),
                    ("nick3".into(), "~".into()),
                    ("nick4".into(), "+".into()),
                    ("nick5".into(), "%@+".into()),
                ],
            },
            t0,
        );
        let rank = |ch: &mut Channel, nick: &str, n: u64| {
            let id = uuid_v1(1_700_000_000 + n, n);
            ch.apply(&ev(chat_line(nick, Some(&id), "x")), t0);
            ch.timeline.get(&id).unwrap().badges.rank
        };
        assert_eq!(rank(&mut ch, "nick1", 1), Some('o'));
        assert_eq!(rank(&mut ch, "nick2", 2), Some('h'));
        assert_eq!(rank(&mut ch, "nick3", 3), Some('q'));
        assert_eq!(rank(&mut ch, "nick4", 4), None);
        assert_eq!(rank(&mut ch, "nick5", 5), Some('o'));
        assert_eq!(rank(&mut ch, "obcy", 6), None);
        // MODE zmienia rangę
        ch.apply(
            &ServerEvent::Mode {
                channel: "#k".into(),
                change: "+o".into(),
                nick: Some("nick4".into()),
            },
            t0,
        );
        assert_eq!(rank(&mut ch, "nick4", 7), Some('o'));
        ch.apply(
            &ServerEvent::Mode {
                channel: "#k".into(),
                change: "-o".into(),
                nick: Some("nick1".into()),
            },
            t0,
        );
        assert_eq!(rank(&mut ch, "nick1", 8), None);
        // subskrypcja i darczyńca ze znaczników
        let id = uuid_v1(1_700_000_100, 100);
        let mut l = chat_line("nick3", Some(&id), "x");
        l.subscription = Some(Subscription {
            months: 43,
            badge: Some(12),
        });
        l.gifter = Some(Gifter {
            months: 62,
            badge: None,
            week_position: Some(2),
        });
        ch.apply(&ev(l), t0);
        let b = &ch.timeline.get(&id).unwrap().badges;
        assert_eq!(b.rank, Some('q'));
        assert_eq!(b.sub_months, Some(12));
        assert_eq!(b.gifts, Some(62));
        assert_eq!(b.top_gift, Some(2));
        // historia: ranga z user_status
        let mut h = history_item("h1", 10, "nick9", "x");
        h.user_status = "o,v".into();
        ch.timeline.merge_history(vec![Message::from_history(&h)]);
        assert_eq!(ch.timeline.get("h1").unwrap().badges.rank, Some('o'));
    }

    #[test]
    fn users_join_part_nick_and_activity() {
        let mut ch = channel();
        let t0 = Instant::now();
        ch.apply(
            &ServerEvent::Names {
                channel: "#k".into(),
                entries: vec![("bob".into(), "".into()), ("Ala".into(), "@".into())],
            },
            t0,
        );
        ch.apply(
            &ServerEvent::Joined {
                channel: "#k".into(),
                nick: "me".into(),
                channel_id: Some(36),
            },
            t0,
        );
        assert_eq!(ch.id, Some(36));
        ch.apply(
            &ServerEvent::Joined {
                channel: "#k".into(),
                nick: "cyryl".into(),
                channel_id: None,
            },
            t0,
        );
        assert_eq!(ch.nicks_by_activity(), vec!["Ala", "bob", "cyryl", "me"]);
        ch.apply(
            &ev(chat_line("bob", Some("1"), "a")),
            t0 + Duration::from_secs(1),
        );
        ch.apply(
            &ev(chat_line("cyryl", Some("2"), "b")),
            t0 + Duration::from_secs(2),
        );
        assert_eq!(ch.nicks_by_activity(), vec!["cyryl", "bob", "Ala", "me"]);
        ch.apply(
            &ServerEvent::NickChanged {
                old: "cyryl".into(),
                new: "cyprian".into(),
            },
            t0,
        );
        assert_eq!(ch.nicks_by_activity()[0], "cyprian");
        ch.apply(
            &ServerEvent::Parted {
                channel: "#k".into(),
                nick: "bob".into(),
            },
            t0,
        );
        assert!(!ch.users.contains_key("bob"));
        ch.apply(
            &ServerEvent::NickChanged {
                old: "me".into(),
                new: "ja".into(),
            },
            t0,
        );
        assert_eq!(ch.my_nick, "ja");
        // zdarzenia innego kanału nic nie zmieniają
        ch.apply(
            &ServerEvent::Joined {
                channel: "#inny".into(),
                nick: "obcy".into(),
                channel_id: Some(1),
            },
            t0,
        );
        assert!(!ch.users.contains_key("obcy"));
        assert_eq!(ch.id, Some(36));
    }

    #[test]
    fn messages_for_other_targets_and_blocked_are_skipped() {
        let mut ch = channel();
        let t0 = Instant::now();
        let mut other = chat_line("nick1", Some("1"), "x");
        other.target = "#inny".into();
        ch.apply(&ev(other), t0);
        assert!(ch.timeline.is_empty());
        // powiadomienie do mnie trafia na kanał
        let mut notice = chat_line("serwer", None, "komunikat");
        notice.target = "ME".into();
        notice.is_notice = true;
        ch.apply(&ev(notice), t0);
        assert_eq!(ch.timeline.len(), 1);
        ch.apply(&ServerEvent::Blocks(vec!["troll".into()]), t0);
        ch.apply(&ev(chat_line("Troll", Some("2"), "spam")), t0);
        assert_eq!(ch.timeline.len(), 1);
        // wielkość liter w nazwie kanału bez znaczenia
        let mut upper = chat_line("nick1", Some("3"), "x");
        upper.target = "#K".into();
        ch.apply(&ev(upper), t0);
        assert_eq!(ch.timeline.len(), 2);
    }

    #[test]
    fn channel_mode_with_param_creates_no_user() {
        let mut ch = channel();
        let t0 = Instant::now();
        let mode = |change: &str, nick: &str| ServerEvent::Mode {
            channel: "#k".into(),
            change: change.into(),
            nick: Some(nick.into()),
        };
        // tryby kanału z parametrem (CHANMODES=,,slKP): parametr to nie nick
        ch.apply(&mode("+s", "30"), t0);
        ch.apply(&mode("+l", "5"), t0);
        ch.apply(&mode("-K", "x"), t0);
        assert!(!ch.users.contains_key("30"));
        assert!(!ch.users.contains_key("5"));
        assert!(!ch.users.contains_key("x"));
        assert!(ch.nicks_by_activity().is_empty());
        // mieszana zmiana: liczą się tylko litery rang
        ch.apply(&mode("+so", "nick1"), t0);
        assert_eq!(ch.users["nick1"].modes, "o");
    }

    #[test]
    fn echo_for_msgid_already_in_history_leaves_one_confirmed() {
        let mut ch = channel();
        let t0 = Instant::now();
        let label = label_of(&ch.compose("hej", None, t0).unwrap());
        let id = uuid_v1(1_700_000_000, 7);
        // historia z REST przyszła przed echem i zawiera już tę wiadomość
        let h = history_item(&id, 1_700_000_000, "me", "hej");
        ch.timeline.merge_history(vec![Message::from_history(&h)]);
        assert_eq!(ch.timeline.len(), 2);
        let mut echo = chat_line("me", Some(&id), "hej");
        echo.label = Some(label);
        ch.apply(&ev(echo), t0 + Duration::from_millis(50));
        let m = only(&ch);
        assert_eq!(m.id.as_deref(), Some(id.as_str()));
        assert_eq!(m.state, MessageState::Confirmed);
        // oczekująca etykieta zdjęta z kolejki: tick nie zmienia niczego w Failed
        ch.tick(t0 + ECHO_TIMEOUT * 2);
        assert_eq!(only(&ch).state, MessageState::Confirmed);
    }

    #[test]
    fn emoticon_event_updates_set() {
        let mut ch = channel();
        let def = EmoteDef {
            name: "Kappa".into(),
            file: "k.webp".into(),
            subscribers_only: false,
        };
        let g = ch.emotes.generation();
        ch.apply(
            &ServerEvent::Emoticon {
                channel: "#k".into(),
                action: "add".into(),
                emote: def.clone(),
            },
            Instant::now(),
        );
        assert_eq!(ch.emotes.lookup("Kappa").unwrap().file, "k.webp");
        assert!(ch.emotes.generation() > g);
        ch.apply(
            &ServerEvent::Emoticon {
                channel: "#k".into(),
                action: "remove".into(),
                emote: def,
            },
            Instant::now(),
        );
        assert!(ch.emotes.lookup("Kappa").is_none());
    }

    #[test]
    fn reply_without_meta_is_filled_from_timeline() {
        let mut ch = channel();
        let t0 = Instant::now();
        let a = uuid_v1(1_700_000_000, 1);
        ch.apply(&ev(chat_line("nick1", Some(&a), "oryginał")), t0);
        let mut l = chat_line("nick2", Some("2"), "odp");
        l.reply_to = Some(a);
        ch.apply(&ev(l), t0);
        let r = ch.timeline.get("2").unwrap().reply.clone().unwrap();
        assert_eq!(r.nick.as_deref(), Some("nick1"));
        assert_eq!(r.text, "oryginał");
    }
}
