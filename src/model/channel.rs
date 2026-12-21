//! Stan kanału: oś czasu, emotki, użytkownicy, kolejka wysyłki i bufor sierot.
//!
//! Zdarzenia serwera wchodzą przez `apply`, wiadomości własne przez `compose`,
//! a upływ czasu przez `tick`. Model nie robi I/O.

use std::{
    collections::{BTreeMap, HashMap},
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};

use super::{
    blocks::BlockList,
    message::{Badges, Message, MessageState, ReplyRef, rank_from_prefix},
    outbox::{ECHO_TIMEOUT, Outbox},
    timeline::Timeline,
};
use crate::{
    api::HistoryItem,
    emotes::EmoteSet,
    irc::session::{Caps, MultilineLimits},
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
/// O ile czas z `msgid` może wyprzedzać lokalny zegar (zegar serwera, fałszywe `msgid`).
const MAX_CLOCK_SKEW: chrono::Duration = chrono::Duration::minutes(5);
/// Najdłuższy dozwolony identyfikator odpowiedzi w tagu `+reply`.
const MAX_REPLY_ID_LEN: usize = 64;

/// Wynik `compose_ex`: linie do wysłania i informacja o obcięciu tekstu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Composed {
    pub lines: Vec<String>,
    /// `true`, gdy tekst był dłuższy niż dozwolony (limit 4096 B, limity `multiline` albo brak `multiline`)
    /// i poszedł obcięty; UI powinno to pokazać użytkownikowi.
    pub truncated: bool,
}

#[derive(Clone, Debug, Default)]
pub struct UserInfo {
    /// Nick w oryginalnej wielkości liter (klucz mapy `users` jest zapisany małymi literami).
    pub nick: String,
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
    /// Klucz: `to_lowercase()` nicka; wyświetlany nick w `UserInfo::nick`.
    pub users: BTreeMap<String, UserInfo>,
    pub my_nick: String,
    pub outbox: Outbox,
    /// Ignorowani (lista konta z serwera, ADR-0017); porównanie nie zależy od wielkości liter.
    pub blocked: BlockList,
    orphans: Vec<(Instant, Orphan)>,
    /// Limity `multiline` z negocjacji CAP; `None` = serwer nie potwierdził (wtedy bez `BATCH`).
    multiline: Option<MultilineLimits>,
    /// Głosy per wiadomość: `msgid` → (nick w `user_key`, wartość 1 lub -1). Zero nie jest przechowywane.
    votes: HashMap<String, BTreeMap<String, i32>>,
    /// Własne oceny wysłane, bez echa serwera (cofane po `ECHO_TIMEOUT`).
    pending_votes: HashMap<String, PendingVote>,
    /// Najstarsza wiadomość historii REST przed filtrem ignorowanych (czas, id): kursor starszej
    /// historii, gdy cała strona pochodziła od ignorowanych i nic nie trafiło do bufora.
    history_floor: Option<(DateTime<Utc>, String)>,
    /// Najbliższe wygaśnięcie blokady; po nim bilans głosów jest przeliczany (`tick`).
    next_block_expiry: Option<DateTime<Utc>>,
}

/// Własna ocena wysłana do serwera: wartość sprzed wysłania i chwila wysłania.
#[derive(Clone, Copy, Debug)]
struct PendingVote {
    prev: i32,
    sent: Instant,
}

/// Klucz użytkownika w `Channel::users`.
fn user_key(nick: &str) -> String {
    nick.to_lowercase()
}

/// Id odpowiedzi trafia do tagu IRC, więc przepuszczamy tylko `[0-9A-Za-z_-]{1,64}`.
fn valid_reply_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_REPLY_ID_LEN
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Czas z `msgid` albo lokalny zegar; nie dalej niż `MAX_CLOCK_SKEW` w przyszłość.
fn message_time(msgid: Option<&str>) -> DateTime<Utc> {
    let now = Utc::now();
    msgid.and_then(msgid_time).map_or(now, |t| t.min(now + MAX_CLOCK_SKEW))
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
            blocked: BlockList::default(),
            orphans: Vec::new(),
            multiline: None,
            votes: HashMap::new(),
            pending_votes: HashMap::new(),
            history_floor: None,
            next_block_expiry: None,
        }
    }

    /// Przyjmuje wynik negocjacji CAP (przy każdym (re)połączeniu; `Caps::default()` przy rozłączeniu).
    pub fn set_caps(&mut self, caps: &Caps) {
        self.multiline = caps.multiline;
    }

    /// Przenosi stan połączenia z poprzedniego kanału (nick, zablokowani, limity `multiline`) do nowego bufora.
    pub fn carry_over(&mut self, from: &Channel) {
        self.my_nick = from.my_nick.clone();
        self.blocked = from.blocked.clone();
        self.multiline = from.multiline;
        // Odłożony bufor mógł zebrać wiadomości osoby zignorowanej w międzyczasie.
        self.on_blocks_changed();
    }

    /// Czy wiadomości `nick` mają być teraz ukryte (lista ignorowanych, z wygaśnięciem).
    pub fn is_blocked(&self, nick: &str) -> bool {
        self.blocked.is_blocked(nick, Utc::now())
    }

    /// Odfiltrowuje z historii REST (i widoku parzących) wiadomości ignorowanych i ich cytaty.
    pub fn without_blocked(&self, messages: Vec<Message>) -> Vec<Message> {
        let now = Utc::now();
        messages.into_iter().filter_map(|mut m| (!hide_blocked(&self.blocked, &mut m, now)).then_some(m)).collect()
    }

    /// Po zmianie listy ignorowanych: usuwa ich wiadomości i cytaty z bufora, przelicza bilans głosów.
    /// Jedno przejście po buforze; rewizja układu rośnie tylko przy faktycznej zmianie.
    fn on_blocks_changed(&mut self) {
        let now = Utc::now();
        let blocked = &self.blocked;
        let votes = &self.votes;
        let mut hidden: Vec<String> = Vec::new();
        for m in self.timeline.iter_mut() {
            if hide_blocked(blocked, m, now) {
                hidden.push(m.nick.to_lowercase());
                continue;
            }
            if let Some(id) = m.id.as_deref() {
                let score = score_of(votes, blocked, id, now);
                if m.score != score {
                    m.score = score;
                    m.touch();
                }
            }
        }
        hidden.sort();
        hidden.dedup();
        for nick in hidden {
            self.timeline.remove_nick(&nick);
        }
        self.next_block_expiry = self.blocked.next_expiry(now);
    }

    /// Zapamiętuje najstarszą pozycję strony historii REST (przed filtrem ignorowanych).
    pub fn note_history(&mut self, items: &[HistoryItem]) {
        for item in items {
            if self.history_floor.as_ref().is_none_or(|(t, _)| item.created_at < *t) {
                self.history_floor = Some((item.created_at, item.id.clone()));
            }
        }
    }

    /// Kursor starszej historii: najstarsza wiadomość bufora albo starsza od niej pozycja historii
    /// odfiltrowana jako ignorowana (inaczej doczytywanie utknęłoby na takiej stronie).
    pub fn older_cursor(&self) -> Option<String> {
        let oldest = self.timeline.iter().find_map(|m| m.id.as_ref().map(|id| (m.time, id)));
        match (oldest, &self.history_floor) {
            (Some((t, id)), Some((floor_t, floor_id))) => Some(if floor_t < &t { floor_id } else { id }.clone()),
            (Some((_, id)), None) => Some(id.clone()),
            (None, Some((_, floor_id))) => Some(floor_id.clone()),
            (None, None) => None,
        }
    }

    /// Kanał, którego dotyczy zdarzenie (`None` = zdarzenie ogólne, np. `QUIT`, `NICK`).
    fn event_channel(ev: &ServerEvent) -> Option<&str> {
        match ev {
            ServerEvent::Message(line) => Some(&line.target),
            ServerEvent::Embed { channel, .. }
            | ServerEvent::Attachment { channel, .. }
            | ServerEvent::ClearMessage { channel, .. }
            | ServerEvent::Vote { channel, .. }
            | ServerEvent::ClearUser { channel, .. }
            | ServerEvent::Names { channel, .. }
            | ServerEvent::Mode { channel, .. }
            | ServerEvent::Joined { channel, .. }
            | ServerEvent::Parted { channel, .. } => Some(channel),
            // `Emoticon` świadomie bez filtra: lista emotek dotyczy jedynego kanału klienta.
            _ => None,
        }
    }

    pub fn apply(&mut self, ev: &ServerEvent, now: Instant) {
        if let Some(target) = Self::event_channel(ev)
            && target.to_lowercase() != self.name.to_lowercase()
        {
            return;
        }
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
            ServerEvent::Vote { msgid, nick, vote, .. } => self.on_vote(msgid, nick, *vote),
            ServerEvent::ClearUser { nick, .. } => {
                self.timeline.remove_nick(nick);
            }
            ServerEvent::Emoticon { action, emote, .. } => self.emotes.apply(action, emote.clone()),
            ServerEvent::Names { entries, .. } => {
                for (nick, prefix) in entries {
                    let info = self.users.entry(user_key(nick)).or_default();
                    info.nick = nick.clone();
                    info.modes = prefix.clone();
                }
            }
            ServerEvent::Mode { change, nick: Some(nick), .. } => self.on_mode(change, nick),
            ServerEvent::Joined { nick, channel_id, .. } => {
                if !nick.is_empty() {
                    let info = self.users.entry(user_key(nick)).or_default();
                    info.nick = nick.clone();
                    info.last_active = Some(now);
                    // `my_nick` ustawia `Ready`; tu tylko normalizujemy wielkość liter własnego nicka.
                    if nick.eq_ignore_ascii_case(&self.my_nick) {
                        self.my_nick = nick.clone();
                    }
                }
                if channel_id.is_some() && self.id.is_none() {
                    self.id = *channel_id;
                }
            }
            ServerEvent::Parted { nick, .. } | ServerEvent::Quit { nick } => {
                self.users.remove(&user_key(nick));
            }
            ServerEvent::NickChanged { old, new } => {
                if let Some(mut info) = self.users.remove(&user_key(old)) {
                    info.nick = new.clone();
                    self.users.insert(user_key(new), info);
                }
                if old.eq_ignore_ascii_case(&self.my_nick) {
                    self.my_nick = new.clone();
                }
            }
            ServerEvent::Blocks(list) => {
                self.blocked.replace(list);
                self.on_blocks_changed();
            }
            ServerEvent::Block(entry) => {
                self.blocked.add(entry.clone());
                self.on_blocks_changed();
            }
            ServerEvent::Unblock(nick) => {
                self.blocked.remove(nick);
                self.on_blocks_changed();
            }
            _ => {}
        }
    }

    fn on_message(&mut self, line: &ChatLine, now: Instant) {
        let msg_time = message_time(line.msgid.as_deref());
        let rank = self.users.get(&user_key(&line.nick)).and_then(|u| rank_from_prefix(&u.modes));
        // Echo własnej wiadomości: zamienia oczekującą pozycję w potwierdzoną, zachowując metadane z serwera.
        if let Some(label) = &line.label {
            self.outbox.confirm(label);
            // Echo, którego `msgid` już mamy (np. z historii REST): oczekującą pozycję usuwamy,
            // zamiast nadawać jej zduplikowane id.
            if let Some(id) = &line.msgid
                && self.timeline.get(id).is_some()
                && let Some(pending) = self.timeline.by_label_mut(label)
            {
                let tmp = format!("pending-dup:{label}");
                pending.id = Some(tmp.clone());
                self.timeline.remove(&tmp);
                return;
            }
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
        if let Some(id) = &line.msgid && self.timeline.get(id).is_some() {
            return;
        }
        let mut msg = Message::from_chat_line(line, msg_time);
        if hide_blocked(&self.blocked, &mut msg, Utc::now()) {
            return;
        }
        msg.badges.rank = rank;
        if let Some(info) = self.users.get_mut(&user_key(&line.nick)) {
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
            let info = self.users.entry(user_key(nick)).or_default();
            if info.nick.is_empty() {
                info.nick = nick.to_string();
            }
            if adding {
                if !info.modes.contains(prefix) {
                    info.modes.push(prefix);
                }
            } else {
                info.modes.retain(|c| c != prefix);
            }
        }
    }

    /// Wysyła tekst przez kolejkę: dodaje pozycję `Pending` i zwraca linie IRC.
    /// Wrapper na `compose_ex` bez informacji o obcięciu.
    /// `None`, gdy nie wolno jeszcze wysłać (odstęp) albo tekst jest pusty.
    pub fn compose(&mut self, text: &str, reply_to: Option<&str>, now: Instant) -> Option<Vec<String>> {
        self.compose_ex(text, reply_to, now).map(|c| c.lines)
    }

    /// Jak `compose`, ale zwraca też `truncated`. `BATCH multiline` tylko, gdy serwer go potwierdził
    /// (`set_caps`) i tekst mieści się w jego limitach; inaczej tekst jest obcinany (do jednej linii
    /// ≤ `SINGLE_LINE_MAX`, gdy brak `multiline`). Nieprawidłowe `reply_to` pomija tag `+reply`.
    pub fn compose_ex(&mut self, text: &str, reply_to: Option<&str>, now: Instant) -> Option<Composed> {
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
        let mut limit = MAX_SEND_BYTES;
        let multiline = self.multiline.filter(|l| l.max_bytes > 0 && l.max_lines > 0);
        match multiline {
            Some(l) => limit = limit.min(l.max_bytes).min(l.max_lines.saturating_mul(SINGLE_LINE_MAX)),
            None => limit = SINGLE_LINE_MAX,
        }
        let mut body = truncate_utf8(&flat, limit);
        let mut truncated = body.len() < flat.len();
        // Kawałki na granicach znaków mogą być krótsze niż 400 B, więc liczbę linii sprawdzamy po podziale.
        let mut chunks: Vec<String> = chunk_utf8(&body, SINGLE_LINE_MAX).into_iter().map(str::to_string).collect();
        if let Some(l) = multiline
            && chunks.len() > l.max_lines
        {
            chunks.truncate(l.max_lines);
            body = chunks.concat();
            truncated = true;
        }
        let label = self.outbox.new_label();
        self.outbox.mark_sent(&label, now);

        // Id odpowiedzi pochodzi z danych serwera (historia REST), więc trafia do tagu tylko po walidacji.
        let reply_to = reply_to.filter(|id| valid_reply_id(id));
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
            for (idx, part) in chunks.iter().enumerate() {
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
        Some(Composed { lines, truncated })
    }

    /// Upływ czasu: oczekujące bez echa → `Failed`, stare sieroty usuwane.
    /// Zwraca liczbę własnych ocen cofniętych, bo serwer ich nie potwierdził.
    pub fn tick(&mut self, now: Instant) -> usize {
        for m in self.timeline.iter_mut() {
            if let MessageState::Pending { sent } = m.state && now.duration_since(sent) >= ECHO_TIMEOUT {
                m.state = MessageState::Failed;
                m.touch();
            }
        }
        self.outbox.expired(now);
        if self.next_block_expiry.is_some_and(|t| Utc::now() >= t) {
            self.on_blocks_changed();
        }
        self.orphans.retain(|(t, _)| now.duration_since(*t) < ORPHAN_TTL);
        let expired: Vec<String> = self
            .pending_votes
            .iter()
            .filter(|(_, p)| now.duration_since(p.sent) >= ECHO_TIMEOUT)
            .map(|(msgid, _)| msgid.clone())
            .collect();
        let me = self.my_nick.clone();
        for msgid in &expired {
            if let Some(p) = self.pending_votes.remove(msgid) {
                self.on_vote(msgid, &me, p.prev);
            }
        }
        expired.len()
    }

    /// Zapisuje głos `nick` na wiadomości `msgid` (0 usuwa) i przelicza bilans.
    fn on_vote(&mut self, msgid: &str, nick: &str, vote: i32) {
        let key = user_key(nick);
        let entry = self.votes.entry(msgid.to_string()).or_default();
        if vote == 0 {
            entry.remove(&key);
        } else {
            entry.insert(key.clone(), vote);
        }
        if entry.is_empty() {
            self.votes.remove(msgid);
        }
        if !self.my_nick.is_empty() && key == user_key(&self.my_nick) {
            self.pending_votes.remove(msgid);
        }
        self.refresh_score(msgid);
    }

    /// Bilans netto w `Message::score` (`None`, gdy suma wynosi 0).
    fn refresh_score(&mut self, msgid: &str) {
        let score = score_of(&self.votes, &self.blocked, msgid, Utc::now());
        if let Some(m) = self.timeline.get_mut(msgid)
            && m.score != score
        {
            m.score = score;
            m.touch();
        }
    }

    /// Własna ocena wiadomości (0 = brak głosu).
    pub fn own_vote(&self, msgid: &str) -> i32 {
        self.votes.get(msgid).and_then(|v| v.get(&user_key(&self.my_nick))).copied().unwrap_or(0)
    }

    /// Ustawia własną ocenę od razu (optymistycznie) i czeka na echo serwera albo cofnięcie po timeoucie.
    pub fn begin_vote(&mut self, msgid: &str, value: i32, now: Instant) {
        let prev = self.own_vote(msgid);
        let me = self.my_nick.clone();
        self.on_vote(msgid, &me, value);
        self.pending_votes.insert(msgid.to_string(), PendingVote { prev, sent: now });
    }

    /// Zasila głosy z historii REST (`votes[]`) dla wiadomości już w buforze.
    pub fn apply_history_votes(&mut self, items: &[HistoryItem]) {
        for item in items {
            for (nick, vote) in item.votes.iter().filter(|(_, v)| *v != 0) {
                self.votes.entry(item.id.clone()).or_default().insert(user_key(nick), *vote);
            }
            self.refresh_score(&item.id);
        }
    }

    /// Nicki od najbardziej aktywnych (do dopełniania klawiszem Tab).
    pub fn nicks_by_activity(&self) -> Vec<&str> {
        let mut nicks: Vec<(&str, Option<Instant>)> = self
            .users
            .values()
            .filter(|i| !self.is_blocked(&i.nick))
            .map(|i| (i.nick.as_str(), i.last_active))
            .collect();
        nicks.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        nicks.into_iter().map(|(n, _)| n).collect()
    }

    /// Liczba oczekujących sierot (do testów i statusu).
    pub fn orphan_count(&self) -> usize {
        self.orphans.len()
    }
}

/// Czy wiadomość jest od ignorowanego (do ukrycia); cytat ignorowanego jest z niej usuwany,
/// tak jak w kliencie WWW (`reply = null`).
fn hide_blocked(blocked: &BlockList, m: &mut Message, now: DateTime<Utc>) -> bool {
    if blocked.is_blocked(&m.nick, now) {
        return true;
    }
    if m.reply.as_ref().and_then(|r| r.nick.as_deref()).is_some_and(|n| blocked.is_blocked(n, now)) {
        m.reply = None;
        m.touch();
    }
    false
}

/// Bilans głosów wiadomości (`None`, gdy 0). Głosy ignorowanych nie liczą się (jak w kliencie WWW).
fn score_of(
    votes: &HashMap<String, BTreeMap<String, i32>>,
    blocked: &BlockList,
    msgid: &str,
    now: DateTime<Utc>,
) -> Option<i32> {
    let sum: i32 = votes
        .get(msgid)
        .map_or(0, |v| v.iter().filter(|(nick, _)| !blocked.is_blocked(nick, now)).map(|(_, v)| v).sum());
    (sum != 0).then_some(sum)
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
    use crate::poorchat::{
        decoder::BlockEntry,
        tags::{Attachment, AttachmentKind, Embed, ReplyMeta},
    };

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
    fn votes_sum_into_score_and_zero_hides_it() {
        let mut c = chan();
        let t0 = Instant::now();
        c.apply(&ServerEvent::Message(line("m1", "nick1", "tekst")), t0);
        let vote = |nick: &str, v: i32| ServerEvent::Vote {
            channel: "#pancernik".into(),
            msgid: "m1".into(),
            nick: nick.into(),
            vote: v,
        };
        c.apply(&vote("a", 1), t0);
        c.apply(&vote("b", 1), t0);
        c.apply(&vote("c", -1), t0);
        assert_eq!(c.timeline.get("m1").unwrap().score, Some(1));
        c.apply(&vote("a", 0), t0);
        c.apply(&vote("b", 0), t0);
        assert_eq!(c.timeline.get("m1").unwrap().score, Some(-1));
        c.apply(&vote("c", 0), t0);
        assert_eq!(c.timeline.get("m1").unwrap().score, None, "suma 0 nie pokazuje bilansu");
    }

    #[test]
    fn own_vote_is_reverted_without_echo_and_kept_with_echo() {
        let mut c = chan();
        let t0 = Instant::now();
        c.apply(&ServerEvent::Message(line("m1", "nick1", "tekst")), t0);
        c.begin_vote("m1", 1, t0);
        assert_eq!(c.own_vote("m1"), 1);
        assert_eq!(c.timeline.get("m1").unwrap().score, Some(1));
        assert_eq!(c.tick(t0 + ECHO_TIMEOUT - Duration::from_secs(1)), 0);
        assert_eq!(c.own_vote("m1"), 1);
        assert_eq!(c.tick(t0 + ECHO_TIMEOUT), 1);
        assert_eq!(c.own_vote("m1"), 0);
        assert_eq!(c.timeline.get("m1").unwrap().score, None);

        c.begin_vote("m1", -1, t0);
        c.apply(
            &ServerEvent::Vote { channel: "#pancernik".into(), msgid: "m1".into(), nick: "Wotan91".into(), vote: -1 },
            t0,
        );
        assert_eq!(c.own_vote("m1"), -1);
        assert_eq!(c.tick(t0 + ECHO_TIMEOUT * 2), 0, "echo potwierdza, nic nie cofamy");
        assert_eq!(c.own_vote("m1"), -1);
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
    fn clear_user_ignores_nick_case() {
        let mut c = chan();
        let t0 = Instant::now();
        c.apply(&ServerEvent::Message(line("m1", "Nick1", "a")), t0);
        c.apply(&ServerEvent::Message(line("m2", "nick2", "b")), t0);
        c.apply(&ServerEvent::ClearUser { channel: "#pancernik".into(), nick: "NICK1".into() }, t0);
        assert!(c.timeline.get("m1").is_none());
        assert!(c.timeline.get("m2").is_some());
    }

    fn block(name: &str, expires_at: Option<DateTime<Utc>>) -> BlockEntry {
        BlockEntry { name: name.into(), expires_at }
    }

    fn reply_line(msgid: &str, nick: &str, quoted: &str) -> ChatLine {
        let mut l = line(msgid, nick, "odpowiedź");
        l.reply_to = Some("q1".into());
        l.reply = Some(ReplyMeta { id: "q1".into(), user_name: Some(quoted.into()), text: "cytat".into() });
        l
    }

    #[test]
    fn blocked_nick_ignores_case() {
        let mut c = chan();
        let t0 = Instant::now();
        c.apply(&ServerEvent::Blocks(vec![block("Spamer", None)]), t0);
        c.apply(&ServerEvent::Message(line("m1", "SPAMER", "a")), t0);
        c.apply(&ServerEvent::Message(line("m2", "spamer", "b")), t0);
        c.apply(&ServerEvent::Message(line("m3", "Ktos", "c")), t0);
        assert!(c.timeline.get("m1").is_none() && c.timeline.get("m2").is_none());
        assert!(c.timeline.get("m3").is_some());
    }

    #[test]
    fn expired_block_no_longer_hides() {
        let mut c = chan();
        let t0 = Instant::now();
        let past = Utc::now() - chrono::TimeDelta::seconds(5);
        let future = Utc::now() + chrono::TimeDelta::days(3);
        c.apply(&ServerEvent::Blocks(vec![block("Stary", Some(past)), block("BloodDeath", Some(future))]), t0);
        c.apply(&ServerEvent::Message(line("m1", "Stary", "a")), t0);
        c.apply(&ServerEvent::Message(line("m2", "BloodDeath", "b")), t0);
        assert!(c.timeline.get("m1").is_some(), "wygasły wpis nie ukrywa");
        assert!(c.timeline.get("m2").is_none());
    }

    #[test]
    fn blocks_after_history_purge_buffer_and_quotes() {
        // Historia REST bywa szybsza niż `BLOCKS` po zalogowaniu.
        let mut c = chan();
        let t0 = Instant::now();
        c.apply(&ServerEvent::Message(line("m1", "BloodDeath", "a")), t0);
        c.apply(&ServerEvent::Message(reply_line("m2", "Ktos", "blooddeath")), t0);
        c.apply(&ServerEvent::Message(line("m3", "Ktos", "c")), t0);
        c.apply(&ServerEvent::Blocks(vec![block("BloodDeath", None)]), t0);
        assert!(c.timeline.get("m1").is_none());
        let m2 = c.timeline.get("m2").expect("odpowiedź innej osoby zostaje");
        assert!(m2.reply.is_none(), "cytat ignorowanego znika");
        assert!(c.timeline.get("m3").is_some());
    }

    #[test]
    fn live_reply_quoting_blocked_loses_quote() {
        let mut c = chan();
        let t0 = Instant::now();
        c.apply(&ServerEvent::Block(block("BloodDeath", None)), t0);
        c.apply(&ServerEvent::Message(reply_line("m1", "Ktos", "BloodDeath")), t0);
        c.apply(&ServerEvent::Message(reply_line("m2", "Ktos", "Inny")), t0);
        assert!(c.timeline.get("m1").unwrap().reply.is_none());
        assert!(c.timeline.get("m2").unwrap().reply.is_some());
    }

    #[test]
    fn unblock_shows_new_messages() {
        let mut c = chan();
        let t0 = Instant::now();
        c.apply(&ServerEvent::Block(block("Natret", None)), t0);
        c.apply(&ServerEvent::Message(line("m1", "Natret", "a")), t0);
        c.apply(&ServerEvent::Unblock("NATRET".into()), t0);
        c.apply(&ServerEvent::Message(line("m2", "Natret", "b")), t0);
        assert!(c.timeline.get("m1").is_none() && c.timeline.get("m2").is_some());
    }

    #[test]
    fn history_without_blocked() {
        let mut c = chan();
        c.apply(&ServerEvent::Blocks(vec![block("BloodDeath", None)]), Instant::now());
        let now = Utc::now();
        let msgs = vec![
            Message::from_chat_line(&line("h1", "BloodDeath", "a"), now),
            Message::from_chat_line(&reply_line("h2", "Ktos", "BloodDeath"), now),
            Message::from_chat_line(&line("h3", "Ktos", "c"), now),
        ];
        let kept = c.without_blocked(msgs);
        assert_eq!(kept.iter().filter_map(|m| m.id.as_deref()).collect::<Vec<_>>(), vec!["h2", "h3"]);
        assert!(kept[0].reply.is_none());
    }

    #[test]
    fn blocked_votes_and_completion_are_skipped() {
        let mut c = chan();
        let t0 = Instant::now();
        c.apply(&ServerEvent::Names {
            channel: "#pancernik".into(),
            entries: vec![("BloodDeath".into(), String::new()), ("Ktos".into(), String::new())],
        }, t0);
        c.apply(&ServerEvent::Message(line("m1", "Ktos", "tekst")), t0);
        let vote = |nick: &str, v: i32| ServerEvent::Vote {
            channel: "#pancernik".into(),
            msgid: "m1".into(),
            nick: nick.into(),
            vote: v,
        };
        c.apply(&vote("BloodDeath", -1), t0);
        c.apply(&vote("Inny", 1), t0);
        assert_eq!(c.timeline.get("m1").unwrap().score, None);
        c.apply(&ServerEvent::Block(block("BloodDeath", None)), t0);
        assert_eq!(c.timeline.get("m1").unwrap().score, Some(1), "minus ignorowanego się nie liczy");
        assert_eq!(c.nicks_by_activity(), vec!["Ktos"], "Tab nie podpowiada ignorowanych");
        c.apply(&ServerEvent::Unblock("BloodDeath".into()), t0);
        assert_eq!(c.timeline.get("m1").unwrap().score, None);
    }

    fn history_item(id: &str, nick: &str, secs_ago: i64) -> HistoryItem {
        HistoryItem {
            id: id.into(),
            is_notice: false,
            text: "x".into(),
            nick: Some(nick.into()),
            user_id: None,
            color: None,
            user_status: String::new(),
            created_at: Utc::now() - chrono::TimeDelta::seconds(secs_ago),
            subscription: None,
            gifter: None,
            reply_to: None,
            reply: None,
            embeds: vec![],
            attachments: vec![],
            score: None,
            votes: vec![],
        }
    }

    #[test]
    fn older_cursor_skips_pages_of_only_blocked() {
        let mut c = chan();
        c.apply(&ServerEvent::Blocks(vec![block("Spamer", None)]), Instant::now());
        let page = vec![history_item("h1", "Ktos", 100), history_item("h2", "Ktos", 90)];
        c.note_history(&page);
        c.timeline.merge_history(c.without_blocked(page.iter().map(Message::from_history).collect()));
        assert_eq!(c.older_cursor().as_deref(), Some("h1"));
        // Starsza strona wyłącznie od ignorowanego: nic nie trafia do bufora, ale kursor idzie dalej.
        let older = vec![history_item("s1", "Spamer", 300), history_item("s2", "Spamer", 200)];
        c.note_history(&older);
        assert_eq!(c.timeline.prepend_older(c.without_blocked(older.iter().map(Message::from_history).collect())), 0);
        assert_eq!(c.older_cursor().as_deref(), Some("s1"));
    }

    #[test]
    fn score_returns_after_block_expires() {
        let mut c = chan();
        let t0 = Instant::now();
        c.apply(&ServerEvent::Message(line("m1", "Ktos", "tekst")), t0);
        c.apply(&ServerEvent::Block(block("Zly", Some(Utc::now() + chrono::TimeDelta::milliseconds(50)))), t0);
        c.apply(&ServerEvent::Vote { channel: "#pancernik".into(), msgid: "m1".into(), nick: "Zly".into(), vote: -1 }, t0);
        assert_eq!(c.timeline.get("m1").unwrap().score, None);
        std::thread::sleep(Duration::from_millis(80));
        c.tick(Instant::now());
        assert_eq!(c.timeline.get("m1").unwrap().score, Some(-1), "po wygaśnięciu głos znów się liczy");
    }

    #[test]
    fn carry_over_purges_parked_buffer() {
        let t0 = Instant::now();
        let mut parked = chan();
        parked.apply(&ServerEvent::Message(line("m1", "BloodDeath", "a")), t0);
        let mut active = chan();
        active.apply(&ServerEvent::Block(block("BloodDeath", None)), t0);
        parked.carry_over(&active);
        assert!(parked.timeline.get("m1").is_none());
    }

    #[test]
    fn channel_name_matches_case_insensitively_for_non_ascii() {
        let mut c = Channel::new("#Łódź".into());
        let t0 = Instant::now();
        let mut l = line("m1", "nick1", "cześć");
        l.target = "#łódź".into();
        c.apply(&ServerEvent::Message(l), t0);
        assert!(c.timeline.get("m1").is_some(), "kanał z inną wielkością znaków nie-ASCII ma pasować");
        let mut other = line("m2", "nick1", "x");
        other.target = "#inny".into();
        c.apply(&ServerEvent::Message(other), t0);
        assert!(c.timeline.get("m2").is_none());
    }

    #[test]
    fn compose_escapes_nothing_and_uses_batch_for_long() {
        let mut c = chan();
        let t0 = Instant::now();
        let out = c.compose("pierwsza\nDruga", None, t0).unwrap();
        assert_eq!(out.len(), 1);
        assert!(out[0].ends_with(":pierwsza Druga"), "{out:?}");
        assert!(c.compose("   ", None, t0 + Duration::from_secs(1)).is_none());
        c.set_caps(&ml_caps(4096, 24));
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

    fn ml_caps(max_bytes: usize, max_lines: usize) -> Caps {
        Caps {
            acked: vec!["multiline".into()],
            multiline: Some(MultilineLimits { max_bytes, max_lines }),
        }
    }

    fn label_of(first_line: &str) -> String {
        first_line.split(' ').next().unwrap().trim_start_matches("@label=").split(';').next().unwrap().to_string()
    }

    #[test]
    fn long_text_without_multiline_cap_is_cut_to_one_line() {
        let mut c = chan();
        let t0 = Instant::now();
        let long = "a".repeat(1000);
        let out = c.compose_ex(&long, None, t0).unwrap();
        assert!(out.truncated);
        assert_eq!(out.lines.len(), 1, "{:?}", out.lines);
        assert!(!out.lines[0].contains("BATCH"));
        assert!(out.lines[0].ends_with(&format!(":{}", "a".repeat(SINGLE_LINE_MAX))));
        // Pending pokazuje to, co faktycznie poszło.
        assert_eq!(c.timeline.iter().next().unwrap().text.len(), SINGLE_LINE_MAX);
        // Wrapper `compose` zachowuje stare API.
        assert_eq!(c.compose(&long, None, t0 + Duration::from_secs(1)).unwrap().len(), 1);
    }

    #[test]
    fn short_text_is_not_truncated() {
        let mut c = chan();
        let out = c.compose_ex("krótko", None, Instant::now()).unwrap();
        assert!(!out.truncated);
    }

    #[test]
    fn multiline_cap_enables_batch_within_limits() {
        let mut c = chan();
        c.set_caps(&ml_caps(4096, 24));
        let out = c.compose_ex(&"b".repeat(1000), None, Instant::now()).unwrap();
        assert!(!out.truncated);
        assert!(out.lines[0].contains("BATCH +") && out.lines.last().unwrap().starts_with("BATCH -"));
    }

    #[test]
    fn multiline_limits_truncate_bytes_and_lines() {
        let mut c = chan();
        let t0 = Instant::now();
        c.set_caps(&ml_caps(1000, 24));
        let out = c.compose_ex(&"c".repeat(1500), None, t0).unwrap();
        assert!(out.truncated);
        assert_eq!(c.timeline.iter().next().unwrap().text.len(), 1000);
        // Limit linii: 2 linie po 400 B; 3-bajtowe znaki dają krótsze kawałki, ale nie więcej linii.
        c.set_caps(&ml_caps(4096, 2));
        let out = c.compose_ex(&"€".repeat(500), None, t0 + Duration::from_secs(1)).unwrap();
        assert!(out.truncated);
        let body_lines = out.lines.iter().filter(|l| l.contains("PRIVMSG")).count();
        assert!(body_lines <= 2, "{:?}", out.lines);
    }

    #[test]
    fn multiline_line_limit_cuts_chunks_of_multibyte_text() {
        let mut c = chan();
        // 3-bajtowe znaki: limit bajtów (3 * 400 = 1200) mieści 400 znaków, ale kawałki po <= 400 B
        // mają po 399 B, więc wychodzą 4 kawałki; limit linii (3) musi je przyciąć (`chunks.truncate`).
        c.set_caps(&ml_caps(4096, 3));
        let out = c.compose_ex(&"€".repeat(500), None, Instant::now()).unwrap();
        assert!(out.truncated);
        let body_lines = out.lines.iter().filter(|l| l.contains("PRIVMSG")).count();
        assert_eq!(body_lines, 3, "{:?}", out.lines);
        assert_eq!(c.timeline.iter().next().unwrap().text.len(), 3 * 399);
    }

    #[test]
    fn multiline_zero_limits_are_ignored_like_missing_cap() {
        for (bytes, lines) in [(0, 0), (0, 24), (4096, 0)] {
            let mut c = chan();
            c.set_caps(&ml_caps(bytes, lines));
            let out = c.compose_ex(&"e".repeat(300), None, Instant::now()).unwrap();
            assert!(!out.truncated, "limity {bytes}/{lines}");
            assert_eq!(out.lines.len(), 1, "limity {bytes}/{lines}: zwykły PRIVMSG zamiast BATCH");
            assert!(out.lines[0].ends_with(&format!(":{}", "e".repeat(300))), "{:?}", out.lines);
        }
        // Ten sam tekst przy sensownych limitach i długim tekście idzie jako BATCH.
        let mut c = chan();
        c.set_caps(&ml_caps(4096, 24));
        let out = c.compose_ex(&"e".repeat(1000), None, Instant::now()).unwrap();
        assert!(out.lines.len() > 1 && !out.truncated);
    }

    #[test]
    fn caps_reset_removes_multiline() {
        let mut c = chan();
        c.set_caps(&ml_caps(4096, 24));
        c.set_caps(&Caps::default());
        let out = c.compose_ex(&"d".repeat(1000), None, Instant::now()).unwrap();
        assert!(out.truncated && out.lines.len() == 1);
    }

    #[test]
    fn reply_id_is_validated_before_tag() {
        let t0 = Instant::now();
        let uuid = "9a3c1759-f0e6-11f1-8aa0-6df85ec12e95";
        let mut c = chan();
        let out = c.compose("hej", Some(uuid), t0).unwrap();
        assert!(out[0].starts_with(&format!("@label={};+reply={uuid} PRIVMSG", label_of(&out[0]))), "{out:?}");
        let too_long = "a".repeat(65);
        let bad = ["a b", "a;b", "a\r\nQUIT", "a\nb", "", "a=b", "zażółć", too_long.as_str()];
        for (i, id) in bad.iter().enumerate() {
            let out = c.compose("hej", Some(id), t0 + Duration::from_secs(i as u64 + 1)).unwrap();
            assert_eq!(out.len(), 1);
            assert!(!out[0].contains("+reply"), "id {id:?}: {out:?}");
            assert!(!out[0].contains('\n') && !out[0].contains('\r'));
        }
        let ok64 = "a".repeat(64);
        let out = c.compose("hej", Some(&ok64), t0 + Duration::from_secs(20)).unwrap();
        assert!(out[0].contains(&format!("+reply={ok64}")));
    }

    #[test]
    fn users_are_case_insensitive() {
        let mut c = chan();
        let t0 = Instant::now();
        c.apply(&ServerEvent::Names { channel: "#pancernik".into(), entries: vec![("Nick1".into(), "@".into())] }, t0);
        c.apply(&ServerEvent::Joined { channel: "#pancernik".into(), nick: "NICK1".into(), channel_id: None }, t0);
        assert_eq!(c.users.len(), 1);
        c.apply(&ServerEvent::Message(line("m1", "nick1", "x")), t0);
        assert_eq!(c.timeline.get("m1").unwrap().badges.rank, Some('o'));
        c.apply(&ServerEvent::Mode { channel: "#pancernik".into(), change: "+v".into(), nick: Some("NiCk1".into()) }, t0);
        assert_eq!(c.users.len(), 1);
        assert!(c.users.values().next().unwrap().modes.contains('+'));
        c.apply(&ServerEvent::NickChanged { old: "NICK1".into(), new: "Nowy".into() }, t0);
        assert_eq!(c.nicks_by_activity(), vec!["Nowy"]);
        c.apply(&ServerEvent::Quit { nick: "nowy".into() }, t0);
        assert!(c.users.is_empty());
        c.apply(&ServerEvent::Names { channel: "#pancernik".into(), entries: vec![("Abc".into(), String::new())] }, t0);
        c.apply(&ServerEvent::Parted { channel: "#pancernik".into(), nick: "aBC".into() }, t0);
        assert!(c.users.is_empty());
    }

    #[test]
    fn own_nick_change_is_case_insensitive() {
        let mut c = chan();
        c.apply(&ServerEvent::NickChanged { old: "wotan91".into(), new: "Wotan92".into() }, Instant::now());
        assert_eq!(c.my_nick, "Wotan92");
    }

    #[test]
    fn events_from_other_channels_are_ignored() {
        let mut c = chan();
        let t0 = Instant::now();
        let mut other = line("x1", "nick1", "obce");
        other.target = "#inny".into();
        c.apply(&ServerEvent::Message(other), t0);
        c.apply(&ServerEvent::Names { channel: "#inny".into(), entries: vec![("obcy".into(), "@".into())] }, t0);
        c.apply(&ServerEvent::ClearMessage { channel: "#inny".into(), msgid: "x1".into() }, t0);
        assert!(c.timeline.is_empty() && c.users.is_empty());
        // Wielkość liter nazwy kanału nie ma znaczenia.
        let mut same = line("x2", "nick1", "swoje");
        same.target = "#PANCERNIK".into();
        c.apply(&ServerEvent::Message(same), t0);
        assert_eq!(c.timeline.len(), 1);
    }

    #[test]
    fn joined_does_not_assign_my_nick_to_strangers() {
        let mut c = Channel::new("#pancernik".into());
        c.apply(&ServerEvent::Joined { channel: "#pancernik".into(), nick: "Obcy".into(), channel_id: None }, Instant::now());
        assert_eq!(c.my_nick, "");
        assert_eq!(c.users.len(), 1);
    }

    #[test]
    fn echo_with_msgid_from_history_drops_pending_instead_of_duplicating() {
        let mut c = chan();
        let t0 = Instant::now();
        let id = "9a3c1759-f0e6-11f1-8aa0-6df85ec12e95";
        // Historia REST dostarczyła już tę wiadomość.
        c.timeline.merge_history(vec![Message::from_chat_line(&line(id, "Wotan91", "hej"), Utc::now())]);
        let out = c.compose("hej", None, t0).unwrap();
        assert_eq!(c.timeline.len(), 2);
        let mut echo = line(id, "Wotan91", "hej");
        echo.label = Some(label_of(&out[0]));
        c.apply(&ServerEvent::Message(echo), t0);
        assert_eq!(c.timeline.len(), 1);
        assert_eq!(c.timeline.iter().filter(|m| m.id.as_deref() == Some(id)).count(), 1);
        assert!(c.timeline.iter().all(|m| m.state == MessageState::Confirmed));
    }

    /// UUIDv1 z zadanego czasu (do testów zegara).
    fn uuid_v1_at(t: DateTime<Utc>) -> String {
        const UNIX_OFFSET: u64 = 0x01B2_1DD2_1381_4000;
        let ticks = t.timestamp() as u64 * 10_000_000 + UNIX_OFFSET;
        format!(
            "{:08x}-{:04x}-{:04x}-8aa0-6df85ec12e95",
            ticks & 0xffff_ffff,
            (ticks >> 32) & 0xffff,
            ((ticks >> 48) & 0x0fff) | 0x1000
        )
    }

    #[test]
    fn msgid_time_from_the_future_is_clamped() {
        let mut c = chan();
        let far = Utc::now() + chrono::Duration::days(3650);
        let id = uuid_v1_at(far);
        assert!(msgid_time(&id).unwrap() > Utc::now() + chrono::Duration::days(3000), "pomocnik uuid");
        c.apply(&ServerEvent::Message(line(&id, "nick1", "z przyszłości")), Instant::now());
        let t = c.timeline.get(&id).unwrap().time;
        assert!(t <= Utc::now() + chrono::Duration::minutes(5) + chrono::Duration::seconds(1), "{t}");
        // Niewielkie wyprzedzenie zegara (< 5 min) zostaje bez zmian.
        let near = Utc::now() + chrono::Duration::minutes(2);
        let id2 = uuid_v1_at(near);
        c.apply(&ServerEvent::Message(line(&id2, "nick1", "blisko")), Instant::now());
        let t2 = c.timeline.get(&id2).unwrap().time;
        assert!((t2 - near).num_seconds().abs() <= 1);
    }
}
