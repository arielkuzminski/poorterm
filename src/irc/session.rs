//! Maszyna stanów sesji Poorchata: CAP → USER → 001 → LOGIN/AUTHORIZATION → JOIN.
//!
//! Bez I/O: wejściem są linie od serwera i czas, wyjściem są linie do wysłania i zdarzenia.

use std::time::{Duration, Instant};

use secrecy::{ExposeSecret, SecretString};

use super::proto::RawMessage;

/// Limit ciszy na odpowiedź po logowaniu (research 09: zła odpowiedź = brak odpowiedzi).
pub const AUTH_TIMEOUT: Duration = Duration::from_secs(5);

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

#[derive(Debug, PartialEq)]
pub enum SessionOut {
    Send(String),
    Ready { nick: String },
    AuthFailed,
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
    nick: String,
    offered: Vec<String>,
    collecting: bool,
    caps_pending: usize,
    auth_deadline: Option<Instant>,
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
            offered: Vec::new(),
            collecting: false,
            caps_pending: 0,
            auth_deadline: None,
        }
    }

    /// Pierwsze linie rejestracji.
    pub fn start(&mut self) -> Vec<SessionOut> {
        self.collecting = true;
        vec![
            SessionOut::Send("CAP LS 302".into()),
            SessionOut::Send("USER poorterm 0 * :poorterm".into()),
        ]
    }

    pub fn state(&self) -> SessionState {
        self.state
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
            "001" if self.state == SessionState::Registering => self.begin_auth(now),
            "NICK" if self.state == SessionState::Authenticating => {
                let new = msg.params.first().cloned().unwrap_or_default();
                self.nick = new;
                self.after_auth_success()
            }
            "NOTICE" if self.state == SessionState::Authenticating && is_login_ok(msg) => {
                self.after_auth_success()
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
                    vec![SessionOut::Ready { nick: self.nick.clone() }]
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }

    /// Wywoływane co jakiś czas: wykrywa ciszę po logowaniu.
    pub fn on_tick(&mut self, now: Instant) -> Vec<SessionOut> {
        match self.auth_deadline {
            Some(deadline) if self.state == SessionState::Authenticating && now >= deadline => {
                self.state = SessionState::Failed;
                self.auth_deadline = None;
                vec![SessionOut::AuthFailed]
            }
            _ => Vec::new(),
        }
    }

    fn on_cap(&mut self, msg: &RawMessage) -> Vec<SessionOut> {
        match msg.params.get(1).map(String::as_str) {
            Some("LS") => {
                if let Some(list) = msg.params.last() {
                    self.offered.extend(list.split_whitespace().map(|c| c.split('=').next().unwrap_or(c).to_string()));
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
                    return vec![SessionOut::Send("CAP END".into())];
                }
                self.caps_pending = chunks.len();
                chunks.into_iter().map(|c| SessionOut::Send(format!("CAP REQ :{c}"))).collect()
            }
            Some("ACK") | Some("NAK") => {
                self.caps_pending = self.caps_pending.saturating_sub(1);
                if self.caps_pending == 0 && self.state == SessionState::Registering {
                    vec![SessionOut::Send("CAP END".into())]
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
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

/// `NOTICE <nick> LOGIN :…correctly…` (research 09).
fn is_login_ok(msg: &RawMessage) -> bool {
    msg.params.iter().any(|p| p == "LOGIN")
        && msg.params.last().is_some_and(|t| t.contains("correctly"))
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
        s.start();
        s.on_message(&msg(":srv CAP * LS :message-tags batch multiline-concat poorchat.net/shadowban"), now);
        s.on_message(&msg(":srv CAP * ACK :message-tags batch multiline-concat"), now);
    }

    #[test]
    fn password_flow_reaches_ready() {
        let now = Instant::now();
        let mut s = password_session();
        assert_eq!(sends(&s.start()), vec!["CAP LS 302", "USER poorterm 0 * :poorterm"]);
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
    fn silence_after_login_fails_after_5s() {
        let now = Instant::now();
        let mut s = password_session();
        negotiate_caps(&mut s, now);
        s.on_message(&msg(":srv 001 Guest :welcome"), now);
        assert!(s.on_tick(now + Duration::from_secs(4)).is_empty());
        let out = s.on_tick(now + Duration::from_millis(5_100));
        assert_eq!(out, vec![SessionOut::AuthFailed]);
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
        s.start();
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
}
