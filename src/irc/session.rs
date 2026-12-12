//! Maszyna stanów sesji Poorchata: CAP → USER → 001 → LOGIN/AUTHORIZATION → JOIN.
//!
//! Bez I/O: wejściem są linie od serwera i czas, wyjściem są linie do wysłania i zdarzenia.

use std::time::{Duration, Instant};

use secrecy::{ExposeSecret, SecretString};

use super::proto::RawMessage;

/// Limit ciszy na odpowiedź po logowaniu (research 09: zła odpowiedź = brak odpowiedzi).
pub const AUTH_TIMEOUT: Duration = Duration::from_secs(5);
/// Wspólny limit od `start()` do `Ready` (rejestracja, logowanie i `JOIN`).
pub const READY_TIMEOUT: Duration = Duration::from_secs(30);

/// Sposób logowania: hasło przez `LOGIN` albo token REST przez `AUTHORIZATION`.
pub enum Auth {
    Password { user: String, password: SecretString },
    Token(SecretString),
}

impl Auth {
    /// Kopia do ponownego połączenia (`SecretString` nie implementuje `Clone`).
    pub fn duplicate(&self) -> Auth {
        match self {
            Auth::Password { user, password } => Auth::Password {
                user: user.clone(),
                password: SecretString::from(password.expose_secret().to_string()),
            },
            Auth::Token(token) => Auth::Token(SecretString::from(token.expose_secret().to_string())),
        }
    }
}

/// Limity `multiline` ogłoszone przez serwer (`multiline=max-bytes=4096,max-lines=24`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MultilineLimits {
    pub max_bytes: usize,
    pub max_lines: usize,
}

/// Capy faktycznie uzgodnione z serwerem (te, które dostały `ACK`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    /// Nazwy capów z `ACK` (bez wartości), w kolejności potwierdzenia.
    pub acked: Vec<String>,
    /// `Some`, gdy `multiline` dostał `ACK`; limity z `CAP LS` (domyślnie 4096 B / 24 linie).
    pub multiline: Option<MultilineLimits>,
}

impl Caps {
    pub fn has(&self, cap: &str) -> bool {
        self.acked.iter().any(|c| c == cap)
    }
}

/// Domyślne limity, gdy serwer ogłosił `multiline` bez wartości (research 01).
const DEFAULT_MULTILINE: MultilineLimits = MultilineLimits { max_bytes: 4096, max_lines: 24 };

/// Numeryki błędów `JOIN` (brak kanału, ban, hasło, limit…), po których nie ma sensu czekać.
const JOIN_ERRORS: &[&str] = &["403", "405", "471", "473", "474", "475", "476"];

#[derive(Debug, PartialEq)]
pub enum SessionOut {
    Send(String),
    Ready { nick: String },
    /// Uzgodnione capy; wysyłane tuż przy `CAP END`.
    CapsNegotiated(Caps),
    /// Serwer jawnie odrzucił logowanie (`NOTICE … LOGIN` bez „correctly”). Tylko wtedy wolno skasować token.
    AuthRejected,
    /// Brak odpowiedzi po logowaniu w `AUTH_TIMEOUT` (research 09). Nie dowodzi złego tokenu.
    AuthTimedOut,
    /// Przekroczony `READY_TIMEOUT` w `Registering`/`Joining` (lub `Authenticating`).
    RegistrationTimedOut,
    /// Serwer odmówił wejścia na kanał (numeryki z `JOIN_ERRORS`).
    JoinFailed { code: String, reason: String },
    /// Odmowa wejścia po połączeniu (np. `/join` na inny kanał): połączenie zostaje, komunikat idzie do UI.
    ChannelRejected { channel: String, reason: String },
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
    /// Nick docelowy (po zalogowaniu).
    nick: String,
    /// Nick nadany przez serwer przy rejestracji (`Guest`); `NICK` od niego oznacza sukces logowania.
    reg_nick: String,
    offered: Vec<String>,
    offered_values: Vec<(String, String)>,
    collecting: bool,
    caps_pending: usize,
    caps: Caps,
    auth_deadline: Option<Instant>,
    ready_deadline: Option<Instant>,
}

/// Capy, których nie żądamy (research 01: shadowban nie jest potrzebny klientowi).
const SKIPPED_CAPS: &[&str] = &["poorchat.net/shadowban"];

/// Dzieli listę CAP na kawałki ≤ `limit` znaków (jak `chunk_caps` w skryptach).
pub fn chunk_caps(caps: &[String], limit: usize) -> Vec<String> {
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

/// Parsuje wartość capa `multiline`: `max-bytes=4096,max-lines=24`. Brakujące pola → domyślne.
fn parse_multiline_limits(value: &str) -> MultilineLimits {
    let mut limits = DEFAULT_MULTILINE;
    for part in value.split(',') {
        match part.split_once('=') {
            Some(("max-bytes", v)) => {
                if let Ok(n) = v.parse::<usize>() {
                    limits.max_bytes = n;
                }
            }
            Some(("max-lines", v)) => {
                if let Ok(n) = v.parse::<usize>() {
                    limits.max_lines = n;
                }
            }
            _ => {}
        }
    }
    limits
}

impl Session {
    pub fn new(auth: Auth, channel: String) -> Self {
        let nick = match &auth {
            Auth::Password { user, .. } => user.clone(),
            Auth::Token(_) => String::from("Guest"),
        };
        Self {
            auth,
            channel,
            state: SessionState::Registering,
            nick,
            reg_nick: String::from("Guest"),
            offered: Vec::new(),
            offered_values: Vec::new(),
            collecting: false,
            caps_pending: 0,
            caps: Caps::default(),
            auth_deadline: None,
            ready_deadline: None,
        }
    }

    /// Pierwsze linie rejestracji; od `now` liczy się `READY_TIMEOUT`.
    pub fn start(&mut self, now: Instant) -> Vec<SessionOut> {
        self.collecting = true;
        self.ready_deadline = Some(now + READY_TIMEOUT);
        vec![
            SessionOut::Send("CAP LS 302".into()),
            SessionOut::Send("USER poorterm 0 * :poorterm".into()),
        ]
    }

    pub fn state(&self) -> SessionState {
        self.state
    }

    /// Dotychczas uzgodnione capy.
    pub fn caps(&self) -> &Caps {
        &self.caps
    }

    pub fn on_message(&mut self, msg: &RawMessage, now: Instant) -> Vec<SessionOut> {
        if msg.command == "PING" {
            let token = msg.params.last().map(String::as_str).unwrap_or("");
            return vec![SessionOut::Send(format!("PONG :{token}"))];
        }
        if self.state == SessionState::Failed {
            return Vec::new();
        }
        match msg.command.as_str() {
            "CAP" => self.on_cap(msg),
            "001" if self.state == SessionState::Registering => {
                if let Some(nick) = msg.params.first() {
                    self.reg_nick = nick.clone();
                }
                self.begin_auth(now)
            }
            "NICK" if self.state == SessionState::Authenticating && self.is_own_registration_nick(msg) => {
                self.nick = msg.params.first().cloned().unwrap_or_default();
                self.reg_nick = self.nick.clone();
                self.after_auth_success()
            }
            "NICK" if self.state == SessionState::Joining && self.is_own_registration_nick(msg) => {
                self.nick = msg.params.first().cloned().unwrap_or_default();
                self.reg_nick = self.nick.clone();
                Vec::new()
            }
            "NOTICE" if self.state == SessionState::Authenticating && is_login_notice(msg) => {
                if is_login_ok(msg) {
                    self.after_auth_success()
                } else {
                    self.state = SessionState::Failed;
                    self.auth_deadline = None;
                    vec![SessionOut::AuthRejected]
                }
            }
            code if self.state == SessionState::Joining && JOIN_ERRORS.contains(&code) => {
                // `:srv 474 <nick> #kanał :Cannot join channel (+b)`; numeryk bez kanału też dotyczy naszego JOIN.
                let for_us = msg.params.get(1).is_none_or(|c| c.eq_ignore_ascii_case(&self.channel));
                if !for_us {
                    return Vec::new();
                }
                self.state = SessionState::Failed;
                let reason = if msg.params.len() > 2 {
                    msg.params.last().cloned().unwrap_or_default()
                } else {
                    String::new()
                };
                vec![SessionOut::JoinFailed { code: code.to_string(), reason }]
            }
            code if self.state == SessionState::Ready && JOIN_ERRORS.contains(&code) => {
                // Po połączeniu numeryk odmowy dotyczy kanału z pierwszego parametru po nicku.
                let channel = msg.params.get(1).cloned().unwrap_or_default();
                if !channel.starts_with('#') {
                    return Vec::new();
                }
                let reason = if msg.params.len() > 2 {
                    msg.params.last().cloned().unwrap_or_default()
                } else {
                    String::new()
                };
                vec![SessionOut::ChannelRejected { channel, reason }]
            }
            "JOIN" if self.state == SessionState::Joining => {
                let nick_matches = msg.nick().is_some_and(|n| n.eq_ignore_ascii_case(&self.nick));
                let chan_matches = msg
                    .params
                    .first()
                    .is_some_and(|c| c.eq_ignore_ascii_case(&self.channel));
                if nick_matches && chan_matches {
                    if let Some(actual) = msg.nick() {
                        self.nick = actual.to_string();
                    }
                    self.state = SessionState::Ready;
                    self.ready_deadline = None;
                    vec![SessionOut::Ready { nick: self.nick.clone() }]
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }

    /// `NICK` z prefiksem równym nickowi nadanemu przy rejestracji (nie dowolny `NICK` z kanału).
    fn is_own_registration_nick(&self, msg: &RawMessage) -> bool {
        msg.nick().is_some_and(|n| n.eq_ignore_ascii_case(&self.reg_nick))
    }

    /// Wywoływane co jakiś czas: cisza po logowaniu (5 s) i wspólny limit do `Ready` (30 s).
    pub fn on_tick(&mut self, now: Instant) -> Vec<SessionOut> {
        match self.auth_deadline {
            Some(deadline) if self.state == SessionState::Authenticating && now >= deadline => {
                self.state = SessionState::Failed;
                self.auth_deadline = None;
                return vec![SessionOut::AuthTimedOut];
            }
            _ => {}
        }
        match self.ready_deadline {
            Some(deadline)
                if matches!(
                    self.state,
                    SessionState::Registering | SessionState::Authenticating | SessionState::Joining
                ) && now >= deadline =>
            {
                self.state = SessionState::Failed;
                self.ready_deadline = None;
                vec![SessionOut::RegistrationTimedOut]
            }
            _ => Vec::new(),
        }
    }

    fn on_cap(&mut self, msg: &RawMessage) -> Vec<SessionOut> {
        match msg.params.get(1).map(String::as_str) {
            Some("LS") => {
                if let Some(list) = msg.params.last() {
                    for item in list.split_whitespace() {
                        let (name, value) = item.split_once('=').unwrap_or((item, ""));
                        self.offered.push(name.to_string());
                        if !value.is_empty() {
                            self.offered_values.push((name.to_string(), value.to_string()));
                        }
                    }
                }
                // `CAP * LS * :…` zapowiada kolejne linie; ostatnia nie ma `*` na trzecim miejscu.
                let continued = msg.params.get(2).map(String::as_str) == Some("*");
                if continued || !self.collecting {
                    return Vec::new();
                }
                self.collecting = false;
                let wanted: Vec<String> = self
                    .offered
                    .iter()
                    .filter(|c| !SKIPPED_CAPS.contains(&c.as_str()))
                    .cloned()
                    .collect();
                let chunks = chunk_caps(&wanted, 400);
                if chunks.is_empty() {
                    return self.finish_caps();
                }
                self.caps_pending = chunks.len();
                chunks.into_iter().map(|c| SessionOut::Send(format!("CAP REQ :{c}"))).collect()
            }
            Some("ACK") => {
                if let Some(list) = msg.params.last() {
                    for item in list.split_whitespace() {
                        // `-cap` oznacza wyłączenie, nie włączenie.
                        if let Some(disabled) = item.strip_prefix('-') {
                            self.caps.acked.retain(|c| c != disabled);
                            if disabled == "multiline" {
                                self.caps.multiline = None;
                            }
                            continue;
                        }
                        let name = item.split_once('=').map_or(item, |(n, _)| n);
                        if !self.caps.has(name) {
                            self.caps.acked.push(name.to_string());
                        }
                        if name == "multiline" {
                            let value = self
                                .offered_values
                                .iter()
                                .find(|(n, _)| n == name)
                                .map(|(_, v)| v.as_str())
                                .unwrap_or("");
                            self.caps.multiline = Some(parse_multiline_limits(value));
                        }
                    }
                }
                self.cap_reply_done()
            }
            // `NAK`: żaden cap z tej paczki nie jest włączony, więc nic nie zapamiętujemy.
            Some("NAK") => self.cap_reply_done(),
            _ => Vec::new(),
        }
    }

    fn cap_reply_done(&mut self) -> Vec<SessionOut> {
        self.caps_pending = self.caps_pending.saturating_sub(1);
        if self.caps_pending == 0 && self.state == SessionState::Registering {
            self.finish_caps()
        } else {
            Vec::new()
        }
    }

    fn finish_caps(&self) -> Vec<SessionOut> {
        vec![SessionOut::CapsNegotiated(self.caps.clone()), SessionOut::Send("CAP END".into())]
    }

    fn begin_auth(&mut self, now: Instant) -> Vec<SessionOut> {
        self.state = SessionState::Authenticating;
        self.auth_deadline = Some(now + AUTH_TIMEOUT);
        let line = match &self.auth {
            Auth::Password { user, password } => {
                format!("PRIVMSG Poorchat :LOGIN {user} {}", password.expose_secret())
            }
            Auth::Token(token) => format!("AUTHORIZATION {}", token.expose_secret()),
        };
        vec![SessionOut::Send(line)]
    }

    fn after_auth_success(&mut self) -> Vec<SessionOut> {
        self.state = SessionState::Joining;
        self.auth_deadline = None;
        vec![SessionOut::Send(format!("JOIN {}", self.channel))]
    }
}

/// `NOTICE <nick> LOGIN :…` od `Poorchat` — odpowiedź serwera na `LOGIN` (sukces albo odmowa).
/// NOTICE od kogokolwiek innego (np. użytkownika z `LOGIN` w treści) jest ignorowany, bo
/// jego odrzucenie kasowałoby token.
fn is_login_notice(msg: &RawMessage) -> bool {
    msg.nick().is_some_and(|n| n.eq_ignore_ascii_case("Poorchat")) && msg.params.iter().any(|p| p == "LOGIN")
}

/// `NOTICE <nick> LOGIN :…correctly…` (research 09).
fn is_login_ok(msg: &RawMessage) -> bool {
    is_login_notice(msg) && msg.params.last().is_some_and(|t| t.contains("correctly"))
}

/// Wykładniczy backoff ponownego łączenia: 1, 2, 4, 8, 16, 30, 30… s.
pub struct Backoff {
    attempts: u32,
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new()
    }
}

impl Backoff {
    pub fn new() -> Self {
        Self { attempts: 0 }
    }

    pub fn next_delay(&mut self) -> Duration {
        let secs = 1u64.checked_shl(self.attempts).unwrap_or(u64::MAX).min(30);
        self.attempts = self.attempts.saturating_add(1);
        Duration::from_secs(secs)
    }

    pub fn reset(&mut self) {
        self.attempts = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::irc::proto::parse_line;

    fn msg(line: &str) -> RawMessage {
        parse_line(line).unwrap()
    }

    fn sends(out: &[SessionOut]) -> Vec<String> {
        out.iter()
            .filter_map(|o| match o {
                SessionOut::Send(s) => Some(s.clone()),
                _ => None,
            })
            .collect()
    }

    fn password_session() -> Session {
        Session::new(
            Auth::Password { user: "Wotan91".into(), password: SecretString::from("tajne") },
            "#pancernik".into(),
        )
    }

    /// Przeprowadza rejestrację CAP do końca (bez 001).
    fn negotiate_caps(s: &mut Session, now: Instant) {
        s.start(now);
        s.on_message(&msg(":srv CAP * LS :message-tags batch multiline-concat poorchat.net/shadowban"), now);
        s.on_message(&msg(":srv CAP * ACK :message-tags batch multiline-concat"), now);
    }

    #[test]
    fn password_flow_reaches_ready() {
        let now = Instant::now();
        let mut s = password_session();
        assert_eq!(sends(&s.start(now)), vec!["CAP LS 302", "USER poorterm 0 * :poorterm"]);
        let out = s.on_message(&msg(":srv CAP * LS :message-tags batch"), now);
        assert_eq!(sends(&out), vec!["CAP REQ :message-tags batch"]);
        assert_eq!(sends(&s.on_message(&msg(":srv CAP * ACK :message-tags batch"), now)), vec!["CAP END"]);
        let out = s.on_message(&msg(":srv 001 Guest :welcome"), now);
        assert_eq!(sends(&out), vec!["PRIVMSG Poorchat :LOGIN Wotan91 tajne"]);
        assert_eq!(s.state(), SessionState::Authenticating);
        let out = s.on_message(&msg(":Poorchat!s@h NOTICE Wotan91 LOGIN :You have been correctly logged in"), now);
        assert_eq!(sends(&out), vec!["JOIN #pancernik"]);
        assert_eq!(s.state(), SessionState::Joining);
        s.on_message(&msg(":Wotan91!u@h NICK Wotan91"), now);
        let out = s.on_message(&msg(":Wotan91!u@h JOIN #pancernik"), now);
        assert!(out.contains(&SessionOut::Ready { nick: "Wotan91".into() }));
        assert_eq!(s.state(), SessionState::Ready);
    }

    #[test]
    fn token_flow_uses_authorization_and_nick_change() {
        let now = Instant::now();
        let mut s = Session::new(Auth::Token(SecretString::from("sekret-token")), "#pancernik".into());
        negotiate_caps(&mut s, now);
        let out = s.on_message(&msg(":srv 001 Guest :welcome"), now);
        assert_eq!(sends(&out), vec!["AUTHORIZATION sekret-token"]);
        let out = s.on_message(&msg(":Guest!u@h NICK Wotan91"), now);
        assert_eq!(sends(&out), vec!["JOIN #pancernik"]);
        let out = s.on_message(&msg(":Wotan91!u@h JOIN #pancernik"), now);
        assert!(out.contains(&SessionOut::Ready { nick: "Wotan91".into() }));
    }

    #[test]
    fn silence_after_login_times_out_after_5s() {
        let now = Instant::now();
        let mut s = password_session();
        negotiate_caps(&mut s, now);
        s.on_message(&msg(":srv 001 Guest :welcome"), now);
        assert!(s.on_tick(now + Duration::from_secs(4)).is_empty());
        let out = s.on_tick(now + Duration::from_millis(5_100));
        assert_eq!(out, vec![SessionOut::AuthTimedOut]);
        assert_eq!(s.state(), SessionState::Failed);
    }

    #[test]
    fn ping_answered_in_any_state() {
        let now = Instant::now();
        let mut s = password_session();
        let out = s.on_message(&msg("PING :abc123"), now);
        assert_eq!(sends(&out), vec!["PONG :abc123"]);
        negotiate_caps(&mut s, now);
        s.on_message(&msg(":srv 001 Guest :welcome"), now);
        let out = s.on_message(&msg("PING :xyz"), now);
        assert_eq!(sends(&out), vec!["PONG :xyz"]);
    }

    #[test]
    fn caps_chunked_and_shadowban_skipped() {
        let caps: Vec<String> = (0..60).map(|i| format!("poorchat.net/cap{i:02}")).collect();
        let chunks = chunk_caps(&caps, 400);
        assert!(chunks.len() >= 2 || caps.join(" ").len() <= 400);
        assert!(chunks.iter().all(|c| c.len() <= 400));
        assert_eq!(chunks.join(" ").split_whitespace().count(), 60);

        let now = Instant::now();
        let mut s = password_session();
        s.start(now);
        let out = s.on_message(&msg(":srv CAP * LS :message-tags poorchat.net/shadowban"), now);
        let reqs = sends(&out);
        assert_eq!(reqs, vec!["CAP REQ :message-tags"]);
        assert!(!reqs.iter().any(|r| r.contains("shadowban")));
    }

    #[test]
    fn reconnect_backoff_grows() {
        let mut b = Backoff::new();
        let got: Vec<u64> = (0..7).map(|_| b.next_delay().as_secs()).collect();
        assert_eq!(got, vec![1, 2, 4, 8, 16, 30, 30]);
        b.reset();
        assert_eq!(b.next_delay().as_secs(), 1);
    }

    #[test]
    fn join_matches_nick_case_insensitively() {
        let now = Instant::now();
        let mut s = Session::new(
            Auth::Password { user: "wotan91".into(), password: SecretString::from("tajne") },
            "#Pancernik".into(),
        );
        negotiate_caps(&mut s, now);
        s.on_message(&msg(":srv 001 Guest :welcome"), now);
        s.on_message(&msg(":Poorchat!s@h NOTICE wotan91 LOGIN :You have been correctly logged in"), now);
        let out = s.on_message(&msg(":Wotan91!u@h JOIN #pancernik"), now);
        assert_eq!(out, vec![SessionOut::Ready { nick: "Wotan91".into() }]);
        assert_eq!(s.state(), SessionState::Ready);
    }

    fn registered(auth: Auth, now: Instant) -> Session {
        let mut s = Session::new(auth, "#pancernik".into());
        negotiate_caps(&mut s, now);
        s
    }

    #[test]
    fn stuck_in_registering_times_out_after_30s() {
        let now = Instant::now();
        let mut s = password_session();
        s.start(now);
        assert!(s.on_tick(now + Duration::from_secs(29)).is_empty());
        assert_eq!(s.on_tick(now + Duration::from_secs(30)), vec![SessionOut::RegistrationTimedOut]);
        assert_eq!(s.state(), SessionState::Failed);
        // Po awarii kolejne ticki są ciche.
        assert!(s.on_tick(now + Duration::from_secs(60)).is_empty());
    }

    #[test]
    fn stuck_in_joining_times_out_after_30s_from_start() {
        let now = Instant::now();
        let mut s = password_session();
        negotiate_caps(&mut s, now);
        s.on_message(&msg(":srv 001 Guest :welcome"), now);
        s.on_message(&msg(":Poorchat!s@h NOTICE Wotan91 LOGIN :You have been correctly logged in"), now);
        assert_eq!(s.state(), SessionState::Joining);
        assert!(s.on_tick(now + Duration::from_secs(29)).is_empty());
        assert_eq!(s.on_tick(now + Duration::from_secs(31)), vec![SessionOut::RegistrationTimedOut]);
    }

    #[test]
    fn ready_session_has_no_registration_timeout() {
        let now = Instant::now();
        let mut s = password_session();
        negotiate_caps(&mut s, now);
        s.on_message(&msg(":srv 001 Guest :welcome"), now);
        s.on_message(&msg(":Poorchat!s@h NOTICE Wotan91 LOGIN :You have been correctly logged in"), now);
        s.on_message(&msg(":Wotan91!u@h JOIN #pancernik"), now);
        assert_eq!(s.state(), SessionState::Ready);
        assert!(s.on_tick(now + Duration::from_secs(600)).is_empty());
    }

    #[test]
    fn rejection_after_ready_is_reported_without_dropping_connection() {
        let now = Instant::now();
        let mut s = password_session();
        negotiate_caps(&mut s, now);
        s.on_message(&msg(":srv 001 Guest :welcome"), now);
        s.on_message(&msg(":Poorchat!s@h NOTICE Wotan91 LOGIN :You have been correctly logged in"), now);
        s.on_message(&msg(":Wotan91!u@h JOIN #pancernik"), now);
        let out = s.on_message(&msg(":srv 474 Wotan91 #biedaczattv :Cannot join channel (+b)"), now);
        assert!(
            matches!(out.as_slice(), [SessionOut::ChannelRejected { channel, reason }] if channel == "#biedaczattv" && reason.contains("+b")),
            "{out:?}"
        );
        assert_eq!(s.state(), SessionState::Ready, "odmowa nie zrywa połączenia");
    }

    #[test]
    fn join_errors_fail_with_reason() {
        for code in ["403", "405", "471", "473", "474", "475", "476"] {
            let now = Instant::now();
            let mut s = registered(Auth::Token(SecretString::from("t")), now);
            s.on_message(&msg(":srv 001 Guest :welcome"), now);
            s.on_message(&msg(":Guest!u@h NICK Wotan91"), now);
            let out = s.on_message(&msg(&format!(":srv {code} Wotan91 #pancernik :Cannot join channel")), now);
            assert_eq!(
                out,
                vec![SessionOut::JoinFailed { code: code.into(), reason: "Cannot join channel".into() }],
                "{code}"
            );
            assert_eq!(s.state(), SessionState::Failed);
        }
    }

    #[test]
    fn join_error_for_other_channel_is_ignored() {
        let now = Instant::now();
        let mut s = registered(Auth::Token(SecretString::from("t")), now);
        s.on_message(&msg(":srv 001 Guest :welcome"), now);
        s.on_message(&msg(":Guest!u@h NICK Wotan91"), now);
        assert!(s.on_message(&msg(":srv 474 Wotan91 #inny :Banned"), now).is_empty());
        assert_eq!(s.state(), SessionState::Joining);
    }

    #[test]
    fn explicit_login_rejection_is_auth_rejected_not_timeout() {
        let now = Instant::now();
        let mut s = password_session();
        negotiate_caps(&mut s, now);
        s.on_message(&msg(":srv 001 Guest :welcome"), now);
        let out = s.on_message(&msg(":Poorchat!s@h NOTICE Guest LOGIN :Invalid username or password"), now);
        assert_eq!(out, vec![SessionOut::AuthRejected]);
        assert_eq!(s.state(), SessionState::Failed);
        assert!(s.on_tick(now + Duration::from_secs(10)).is_empty());
    }

    #[test]
    fn login_notice_from_other_nick_is_ignored() {
        let now = Instant::now();
        let mut s = password_session();
        negotiate_caps(&mut s, now);
        s.on_message(&msg(":srv 001 Guest :welcome"), now);
        for line in [
            ":Oszust!u@h NOTICE Guest LOGIN :Invalid username or password",
            ":Oszust!u@h NOTICE Guest LOGIN :You have been correctly logged in",
            "NOTICE Guest LOGIN :Invalid username or password",
        ] {
            assert!(s.on_message(&msg(line), now).is_empty(), "{line}");
            assert_eq!(s.state(), SessionState::Authenticating, "{line}");
        }
        // Prawdziwy Poorchat (wielkość liter bez znaczenia) nadal działa.
        let out = s.on_message(&msg(":poorchat!s@h NOTICE Guest LOGIN :Invalid username or password"), now);
        assert_eq!(out, vec![SessionOut::AuthRejected]);
    }

    #[test]
    fn foreign_nick_does_not_complete_token_auth() {
        let now = Instant::now();
        let mut s = registered(Auth::Token(SecretString::from("t")), now);
        s.on_message(&msg(":srv 001 Guest :welcome"), now);
        // Zmiana nicka kogoś innego nie jest odpowiedzią na AUTHORIZATION.
        let out = s.on_message(&msg(":Ktos!u@h NICK Inny"), now);
        assert!(out.is_empty());
        assert_eq!(s.state(), SessionState::Authenticating);
        let out = s.on_message(&msg(":Guest!u@h NICK Wotan91"), now);
        assert_eq!(sends(&out), vec!["JOIN #pancernik"]);
    }

    #[test]
    fn caps_ack_is_remembered_with_multiline_limits() {
        let now = Instant::now();
        let mut s = password_session();
        s.start(now);
        s.on_message(&msg(":srv CAP * LS * :message-tags multiline=max-bytes=2048,max-lines=8"), now);
        s.on_message(&msg(":srv CAP * LS :batch server-time"), now);
        let out = s.on_message(&msg(":srv CAP * ACK :message-tags multiline batch"), now);
        assert_eq!(sends(&out), vec!["CAP END"]);
        let caps = out
            .iter()
            .find_map(|o| match o {
                SessionOut::CapsNegotiated(c) => Some(c.clone()),
                _ => None,
            })
            .expect("CapsNegotiated przy CAP END");
        assert_eq!(caps.multiline, Some(MultilineLimits { max_bytes: 2048, max_lines: 8 }));
        assert!(caps.has("batch") && caps.has("message-tags") && !caps.has("server-time"));
        assert_eq!(s.caps(), &caps);
    }

    #[test]
    fn nak_does_not_enable_multiline() {
        let now = Instant::now();
        let mut s = password_session();
        s.start(now);
        s.on_message(&msg(":srv CAP * LS :message-tags multiline=max-bytes=4096,max-lines=24"), now);
        let out = s.on_message(&msg(":srv CAP * NAK :message-tags multiline"), now);
        assert_eq!(sends(&out), vec!["CAP END"]);
        assert_eq!(s.caps().multiline, None);
        assert!(s.caps().acked.is_empty());
    }

    #[test]
    fn multiline_without_value_uses_defaults() {
        let now = Instant::now();
        let mut s = password_session();
        s.start(now);
        s.on_message(&msg(":srv CAP * LS :multiline"), now);
        s.on_message(&msg(":srv CAP * ACK :multiline"), now);
        assert_eq!(s.caps().multiline, Some(MultilineLimits { max_bytes: 4096, max_lines: 24 }));
    }
}
