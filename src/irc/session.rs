//! Maszyna stanów rejestracji i logowania (bez wejścia-wyjścia).
//!
//! Sekwencja: `CAP LS 302` + `USER` → negocjacja CAP → `CAP END` → `001` →
//! `AUTHORIZATION <token>` albo `PRIVMSG Poorchat :LOGIN <user> <hasło>` → `JOIN`.
//! Na logowanie jest limit 5 s, bo błędne dane kończą się ciszą (research 09).

use std::collections::BTreeSet;
use std::fmt;
use std::time::{Duration, Instant};

use secrecy::{ExposeSecret, SecretString};

use super::proto::RawMessage;

/// Cap, którego klient celowo nie żąda.
const SKIPPED_CAP: &str = "poorchat.net/shadowban";
/// Maksymalna długość listy w jednym `CAP REQ`.
const CAP_CHUNK_LIMIT: usize = 400;
/// Limit czasu na logowanie liczony od `001`.
const AUTH_TIMEOUT: Duration = Duration::from_secs(5);
/// Czas oczekiwania na `CAP LS`, po którym wysyłamy `CAP END` bez negocjacji.
const CAP_LS_TIMEOUT: Duration = Duration::from_secs(5);
/// Czas oczekiwania na ACK/NAK po ostatnim `CAP REQ`, po którym wysyłamy `CAP END`.
const CAP_REQ_TIMEOUT: Duration = Duration::from_secs(2);

/// Dane logowania. Sekrety nigdy nie trafiają do `Debug`.
pub enum Auth {
    Password {
        user: String,
        password: SecretString,
    },
    Token(SecretString),
}

impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Auth::Password { user, .. } => f
                .debug_struct("Password")
                .field("user", user)
                .field("password", &"<ukryte>")
                .finish(),
            Auth::Token(_) => f.write_str("Token(<ukryte>)"),
        }
    }
}

/// Zdarzenie wyjściowe maszyny stanów.
#[derive(PartialEq)]
pub enum SessionOut {
    /// Linia do wysłania (bez CRLF).
    Send(String),
    /// Zalogowano; `nick` to nick konta.
    Ready { nick: String },
    /// Logowanie nie powiodło się (cisza po upływie limitu).
    AuthFailed,
    /// Serwer potwierdził wejście na kanał.
    Joined,
}

impl fmt::Debug for SessionOut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SessionOut::Send(line) if is_secret_line(line) => {
                f.write_str("Send(<linia z danymi logowania ukryta>)")
            }
            SessionOut::Send(line) => f.debug_tuple("Send").field(line).finish(),
            SessionOut::Ready { nick } => f.debug_struct("Ready").field("nick", nick).finish(),
            SessionOut::AuthFailed => f.write_str("AuthFailed"),
            SessionOut::Joined => f.write_str("Joined"),
        }
    }
}

fn is_secret_line(line: &str) -> bool {
    line.starts_with("AUTHORIZATION ") || line.starts_with("PRIVMSG Poorchat :LOGIN ")
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum SessionState {
    Registering,
    Authenticating,
    Joining,
    Ready,
    Failed,
}

pub struct Session {
    auth: Auth,
    channel: String,
    state: SessionState,
    /// Zebrane nazwy capów z `CAP LS` (po odjęciu wartości).
    offered: Vec<String>,
    /// Capy zażądane, a jeszcze niepotwierdzone (ACK/NAK).
    pending: BTreeSet<String>,
    cap_requested: bool,
    cap_ended: bool,
    nick: Option<String>,
    /// Nick tymczasowy nadany przez serwer w `001` (np. `Guest123`).
    temp_nick: Option<String>,
    auth_deadline: Option<Instant>,
    /// Chwila pierwszego zdarzenia (start odliczania `CAP LS`).
    registering_since: Option<Instant>,
    /// Termin awaryjnego `CAP END`.
    cap_deadline: Option<Instant>,
}

fn cap_name(item: &str) -> &str {
    item.split_once('=').map_or(item, |(name, _)| name)
}

/// Dzieli nazwy capów na kawałki o długości listy ≤ `limit`.
fn chunk_caps(caps: &[String], limit: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    for cap in caps {
        if !current.is_empty() && current.len() + 1 + cap.len() > limit {
            chunks.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(cap);
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

impl Session {
    pub fn new(auth: Auth, channel: String) -> Self {
        Self {
            auth,
            channel,
            state: SessionState::Registering,
            offered: Vec::new(),
            pending: BTreeSet::new(),
            cap_requested: false,
            cap_ended: false,
            nick: None,
            temp_nick: None,
            auth_deadline: None,
            registering_since: None,
            cap_deadline: None,
        }
    }

    pub fn state(&self) -> SessionState {
        self.state
    }

    /// Pierwsze linie po nawiązaniu połączenia.
    pub fn start(&mut self) -> Vec<SessionOut> {
        vec![
            SessionOut::Send("CAP LS 302".to_string()),
            SessionOut::Send("USER poorterm 0 * :poorterm".to_string()),
        ]
    }

    pub fn on_message(&mut self, msg: &RawMessage, now: Instant) -> Vec<SessionOut> {
        self.registering_since.get_or_insert(now);
        if msg.command == "PING" {
            let token = msg.params.last().map_or("", String::as_str);
            return vec![SessionOut::Send(format!("PONG :{token}"))];
        }
        if self.state == SessionState::Failed {
            return Vec::new();
        }
        match msg.command.as_str() {
            "CAP" => self.on_cap(msg, now),
            "001" => self.on_welcome(msg, now),
            "NOTICE" => self.on_notice(msg),
            "NICK" => self.on_nick(msg),
            "JOIN" => self.on_join(msg),
            _ => Vec::new(),
        }
    }

    /// Wywoływać okresowo; po upływie limitu logowania zgłasza `AuthFailed`.
    pub fn on_tick(&mut self, now: Instant) -> Vec<SessionOut> {
        let since = *self.registering_since.get_or_insert(now);
        if self.state == SessionState::Registering && !self.cap_ended {
            let deadline = self.cap_deadline.unwrap_or(since + CAP_LS_TIMEOUT);
            if now >= deadline {
                // serwer nie dokończył negocjacji CAP — kończymy ją bezwarunkowo
                self.cap_requested = true;
                return self.end_cap();
            }
        }
        if self.state == SessionState::Authenticating
            && self.auth_deadline.is_some_and(|deadline| now >= deadline)
        {
            self.state = SessionState::Failed;
            return vec![SessionOut::AuthFailed];
        }
        Vec::new()
    }

    fn on_cap(&mut self, msg: &RawMessage, now: Instant) -> Vec<SessionOut> {
        let Some(sub) = msg.params.get(1) else {
            return Vec::new();
        };
        match sub.to_ascii_uppercase().as_str() {
            "LS" if !self.cap_requested => {
                let list = msg.params.last().map_or("", String::as_str);
                self.offered
                    .extend(list.split_whitespace().map(|c| cap_name(c).to_string()));
                // `*` na trzeciej pozycji oznacza, że lista jest ciągiem dalszym
                let is_continued = msg.params.len() >= 4 && msg.params[2] == "*";
                if is_continued {
                    return Vec::new();
                }
                self.cap_requested = true;
                let wanted: Vec<String> = self
                    .offered
                    .iter()
                    .filter(|c| c.as_str() != SKIPPED_CAP)
                    .cloned()
                    .collect();
                if wanted.is_empty() {
                    return self.end_cap();
                }
                self.pending = wanted.iter().cloned().collect();
                self.cap_deadline = Some(now + CAP_REQ_TIMEOUT);
                chunk_caps(&wanted, CAP_CHUNK_LIMIT)
                    .into_iter()
                    .map(|chunk| SessionOut::Send(format!("CAP REQ :{chunk}")))
                    .collect()
            }
            "ACK" | "NAK" => {
                let list = msg.params.last().map_or("", String::as_str);
                for item in list.split_whitespace() {
                    let name = cap_name(item.trim_start_matches(['-', '~', '=']));
                    self.pending.remove(name);
                }
                if self.cap_requested && self.pending.is_empty() {
                    self.end_cap()
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }

    fn end_cap(&mut self) -> Vec<SessionOut> {
        if self.cap_ended {
            return Vec::new();
        }
        self.cap_ended = true;
        vec![SessionOut::Send("CAP END".to_string())]
    }

    fn on_welcome(&mut self, msg: &RawMessage, now: Instant) -> Vec<SessionOut> {
        if self.state != SessionState::Registering {
            return Vec::new();
        }
        self.temp_nick = msg.params.first().cloned();
        self.state = SessionState::Authenticating;
        self.auth_deadline = Some(now + AUTH_TIMEOUT);
        let line = match &self.auth {
            Auth::Token(token) => format!("AUTHORIZATION {}", token.expose_secret()),
            Auth::Password { user, password } => {
                format!(
                    "PRIVMSG Poorchat :LOGIN {user} {}",
                    password.expose_secret()
                )
            }
        };
        vec![SessionOut::Send(line)]
    }

    /// Sukces logowania hasłem: `NOTICE <nick> LOGIN :… correctly …`.
    fn on_notice(&mut self, msg: &RawMessage) -> Vec<SessionOut> {
        if self.state != SessionState::Authenticating {
            return Vec::new();
        }
        let Auth::Password { user, .. } = &self.auth else {
            return Vec::new();
        };
        let is_login_ok = msg.params.iter().skip(1).any(|p| p == "LOGIN")
            && msg.params.last().is_some_and(|p| p.contains("correctly"));
        if !is_login_ok {
            return Vec::new();
        }
        // `NICK` z nickiem konta przychodzi zaraz po `NOTICE`; do tego czasu znamy tylko login
        let nick = user.clone();
        self.finish_auth(nick)
    }

    fn on_nick(&mut self, msg: &RawMessage) -> Vec<SessionOut> {
        let Some(new_nick) = msg.params.first() else {
            return Vec::new();
        };
        let Some(from) = msg.nick() else {
            return Vec::new();
        };
        let from_temp = self.temp_nick.as_deref() == Some(from);
        if from_temp
            && self.state == SessionState::Authenticating
            && matches!(self.auth, Auth::Token(_))
            && new_nick != from
        {
            self.temp_nick = None;
            return self.finish_auth(new_nick.clone());
        }
        // zmiana własnego nicka: z nicka tymczasowego (po `LOGIN`) albo z bieżącego
        let from_current = self
            .nick
            .as_deref()
            .is_some_and(|own| own.eq_ignore_ascii_case(from));
        if from_temp || from_current {
            self.temp_nick = None;
            self.nick = Some(new_nick.clone());
        }
        Vec::new()
    }

    fn finish_auth(&mut self, nick: String) -> Vec<SessionOut> {
        self.state = SessionState::Joining;
        self.auth_deadline = None;
        self.nick = Some(nick.clone());
        vec![
            SessionOut::Ready { nick },
            SessionOut::Send(format!("JOIN {}", self.channel)),
        ]
    }

    fn on_join(&mut self, msg: &RawMessage) -> Vec<SessionOut> {
        if self.state != SessionState::Joining {
            return Vec::new();
        }
        let is_own = matches!((&self.nick, msg.nick()),
            (Some(own), Some(from)) if own.eq_ignore_ascii_case(from));
        let is_channel = msg
            .params
            .first()
            .is_some_and(|c| c.eq_ignore_ascii_case(&self.channel));
        if is_own && is_channel {
            self.state = SessionState::Ready;
            return vec![SessionOut::Joined];
        }
        Vec::new()
    }
}

/// Opóźnienia ponownego łączenia: 1, 2, 4, 8, 16, 30, 30… s.
pub struct Backoff {
    attempt: u32,
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new()
    }
}

impl Backoff {
    pub fn new() -> Self {
        Self { attempt: 0 }
    }

    pub fn next_delay(&mut self) -> Duration {
        let secs = if self.attempt >= 5 {
            30
        } else {
            1u64 << self.attempt
        };
        self.attempt = self.attempt.saturating_add(1);
        Duration::from_secs(secs)
    }

    pub fn reset(&mut self) {
        self.attempt = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::irc::proto::parse_line;

    fn msg(line: &str) -> RawMessage {
        parse_line(line).expect("poprawna linia")
    }

    fn sent(out: &[SessionOut]) -> Vec<&str> {
        out.iter()
            .filter_map(|o| match o {
                SessionOut::Send(l) => Some(l.as_str()),
                _ => None,
            })
            .collect()
    }

    fn password_session() -> Session {
        Session::new(
            Auth::Password {
                user: "Tester".into(),
                password: SecretString::from("zmyslone-haslo"),
            },
            "#test".into(),
        )
    }

    fn token_session() -> Session {
        Session::new(
            Auth::Token(SecretString::from("zmyslony-token")),
            "#test".into(),
        )
    }

    /// Doprowadza sesję do stanu po `001` (rejestracja z jednym capem).
    fn register(s: &mut Session, now: Instant) -> Vec<SessionOut> {
        s.start();
        s.on_message(&msg(":srv CAP * LS :message-tags"), now);
        s.on_message(&msg(":srv CAP * ACK :message-tags"), now);
        s.on_message(&msg(":srv 001 Guest :Welcome"), now)
    }

    #[test]
    fn password_flow_reaches_ready() {
        let now = Instant::now();
        let mut s = password_session();
        assert_eq!(
            sent(&s.start()),
            ["CAP LS 302", "USER poorterm 0 * :poorterm"]
        );
        assert_eq!(s.state(), SessionState::Registering);
        let out = s.on_message(&msg(":srv CAP * LS :message-tags echo-message"), now);
        assert_eq!(sent(&out), ["CAP REQ :message-tags echo-message"]);
        let out = s.on_message(&msg(":srv CAP * ACK :message-tags echo-message"), now);
        assert_eq!(sent(&out), ["CAP END"]);
        let out = s.on_message(&msg(":srv 001 Guest :Welcome"), now);
        assert_eq!(
            out,
            [SessionOut::Send(
                "PRIVMSG Poorchat :LOGIN Tester zmyslone-haslo".into()
            )]
        );
        assert_eq!(s.state(), SessionState::Authenticating);
        let out = s.on_message(
            &msg(":Poorchat!p@srv NOTICE Guest LOGIN :You have been correctly logged in"),
            now,
        );
        assert_eq!(
            out,
            [
                SessionOut::Ready {
                    nick: "Tester".into()
                },
                SessionOut::Send("JOIN #test".into())
            ]
        );
        assert_eq!(s.state(), SessionState::Joining);
        assert!(
            s.on_message(&msg(":Guest!u@h NICK :Tester"), now)
                .is_empty()
        );
        let out = s.on_message(&msg(":Tester!u@h JOIN #test"), now);
        assert_eq!(out, [SessionOut::Joined]);
        assert_eq!(s.state(), SessionState::Ready);
    }

    #[test]
    fn token_flow_uses_authorization_and_nick_change() {
        let now = Instant::now();
        let mut s = token_session();
        let out = register(&mut s, now);
        assert_eq!(sent(&out), ["AUTHORIZATION zmyslony-token"]);
        // NOTICE nie kończy logowania tokenem
        assert!(
            s.on_message(&msg(":Poorchat NOTICE Guest LOGIN :correctly"), now)
                .is_empty()
        );
        assert_eq!(s.state(), SessionState::Authenticating);
        let out = s.on_message(&msg(":Guest!u@h NICK :Wotan"), now);
        assert_eq!(
            out,
            [
                SessionOut::Ready {
                    nick: "Wotan".into()
                },
                SessionOut::Send("JOIN #test".into())
            ]
        );
        let out = s.on_message(&msg(":wotan!u@h JOIN :#TEST"), now);
        assert_eq!(out, [SessionOut::Joined]);
    }

    #[test]
    fn silence_after_login_fails_after_5s() {
        let now = Instant::now();
        let mut s = password_session();
        register(&mut s, now);
        assert!(s.on_tick(now + Duration::from_millis(4900)).is_empty());
        let out = s.on_tick(now + Duration::from_millis(5100));
        assert_eq!(out, [SessionOut::AuthFailed]);
        assert_eq!(s.state(), SessionState::Failed);
        assert!(s.on_tick(now + Duration::from_secs(60)).is_empty());
    }

    #[test]
    fn ping_answered_in_any_state() {
        let now = Instant::now();
        let mut s = token_session();
        let ping = msg("PING :abc123");
        let expected = [SessionOut::Send("PONG :abc123".into())];
        assert_eq!(s.on_message(&ping, now), expected);
        register(&mut s, now);
        assert_eq!(s.on_message(&ping, now), expected);
        s.on_tick(now + Duration::from_secs(6));
        assert_eq!(s.state(), SessionState::Failed);
        assert_eq!(s.on_message(&ping, now), expected);
    }

    #[test]
    fn caps_chunked_and_shadowban_skipped() {
        let now = Instant::now();
        let mut s = token_session();
        s.start();
        let names: Vec<String> = (0..60).map(|i| format!("example.org/cap-{i:02}")).collect();
        let first = format!(":srv CAP * LS * :{}", names[..30].join(" "));
        let second = format!(
            ":srv CAP * LS :poorchat.net/shadowban sasl=PLAIN {}",
            names[30..].join(" ")
        );
        assert!(s.on_message(&msg(&first), now).is_empty());
        let out = s.on_message(&msg(&second), now);
        let lines = sent(&out);
        assert!(lines.len() >= 2, "oczekiwano kilku kawałków: {lines:?}");
        let mut requested = Vec::new();
        for line in &lines {
            let list = line.strip_prefix("CAP REQ :").expect("CAP REQ");
            assert!(list.len() <= 400, "kawałek za długi: {}", list.len());
            requested.extend(list.split(' ').map(str::to_string));
        }
        assert!(!requested.iter().any(|c| c == "poorchat.net/shadowban"));
        assert!(
            requested.contains(&"sasl".to_string()),
            "wartość capa odcięta"
        );
        assert_eq!(requested.len(), 61);
        // CAP END dopiero po potwierdzeniu wszystkich
        let (head, tail) = requested.split_at(10);
        let ack = format!(":srv CAP * ACK :{}", head.join(" "));
        assert!(s.on_message(&msg(&ack), now).is_empty());
        let nak = format!(":srv CAP * NAK :{}", tail.join(" "));
        assert_eq!(sent(&s.on_message(&msg(&nak), now)), ["CAP END"]);
    }

    #[test]
    fn missing_cap_ack_ends_cap_after_timeout() {
        let now = Instant::now();
        let mut s = token_session();
        s.start();
        let out = s.on_message(&msg(":srv CAP * LS :a b"), now);
        assert_eq!(sent(&out), ["CAP REQ :a b"]);
        // ACK tylko dla jednego capa
        s.on_message(&msg(":srv CAP * ACK :a"), now);
        assert!(s.on_tick(now + Duration::from_millis(1900)).is_empty());
        let out = s.on_tick(now + Duration::from_millis(2100));
        assert_eq!(sent(&out), ["CAP END"]);
        assert!(s.on_tick(now + Duration::from_secs(3)).is_empty());
    }

    #[test]
    fn silent_cap_ls_ends_cap_after_timeout() {
        let now = Instant::now();
        let mut s = token_session();
        s.start();
        assert!(s.on_tick(now).is_empty());
        assert!(s.on_tick(now + Duration::from_millis(4900)).is_empty());
        let out = s.on_tick(now + Duration::from_millis(5100));
        assert_eq!(sent(&out), ["CAP END"]);
        assert_eq!(s.state(), SessionState::Registering);
    }

    #[test]
    fn foreign_guest_nick_change_is_ignored() {
        let now = Instant::now();
        let mut s = token_session();
        register(&mut s, now);
        // obcy użytkownik Guest999 nie kończy logowania
        assert!(
            s.on_message(&msg(":Guest999!u@h NICK :inny"), now)
                .is_empty()
        );
        assert_eq!(s.state(), SessionState::Authenticating);
        s.on_message(&msg(":Guest!u@h NICK :Wotan"), now);
        assert_eq!(s.state(), SessionState::Joining);
        // zmiana nicka obcego Guest nie rusza naszego nicka
        s.on_message(&msg(":Guest777!u@h NICK :cudzy"), now);
        let out = s.on_message(&msg(":Wotan!u@h JOIN #test"), now);
        assert_eq!(out, [SessionOut::Joined]);
    }

    #[test]
    fn foreign_guest_nick_change_keeps_password_nick() {
        let now = Instant::now();
        let mut s = password_session();
        register(&mut s, now);
        s.on_message(&msg(":Poorchat NOTICE Guest LOGIN :correctly logged"), now);
        s.on_message(&msg(":Guest999!u@h NICK :inny"), now);
        s.on_message(&msg(":Guest!u@h NICK :Tester2"), now);
        let out = s.on_message(&msg(":Tester2!u@h JOIN #test"), now);
        assert_eq!(out, [SessionOut::Joined]);
    }

    #[test]
    fn reconnect_backoff_grows() {
        let mut b = Backoff::new();
        let secs: Vec<u64> = (0..7).map(|_| b.next_delay().as_secs()).collect();
        assert_eq!(secs, [1, 2, 4, 8, 16, 30, 30]);
        b.reset();
        assert_eq!(b.next_delay(), Duration::from_secs(1));
    }

    #[test]
    fn secrets_never_in_debug() {
        let auth = Auth::Password {
            user: "u".into(),
            password: SecretString::from("tajne-haslo"),
        };
        assert!(!format!("{auth:?}").contains("tajne-haslo"));
        let out = SessionOut::Send("AUTHORIZATION tajny-token".into());
        assert!(!format!("{out:?}").contains("tajny-token"));
        let out = SessionOut::Send("PRIVMSG Poorchat :LOGIN u tajne-haslo".into());
        assert!(!format!("{out:?}").contains("tajne-haslo"));
    }
}
