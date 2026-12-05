//! Wątek połączenia TLS z ponawianiem.
//!
//! Pętla: odczyt z limitem 100 ms → linie do `Session` i `Decoder` → `on_tick` → opróżnienie
//! kolejki wysyłki. Zerwanie połączenia → `Disconnected` + `Backoff` → nowe połączenie z nową
//! `Session`. `AuthFailed` kończy wątek (decyzję o dalszym kroku podejmuje `run`).
//! Linie użytkownika czekają do potwierdzenia `JOIN`; po zerwaniu połączenia są odrzucane
//! (brak echa zgłosi kolejka wysłanych wiadomości w modelu).

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

use super::proto::{RawMessage, parse_line};
use super::session::{Auth, Backoff, Session, SessionOut, SessionState};
use crate::event::{AppEvent, NetEvent};
use crate::poorchat::decoder::{Decoder, ServerEvent};
use crate::redact::redact;

pub const HOST: &str = "irc.poorchat.net";
pub const PORT: u16 = 6697;

/// Limit czasu pojedynczego odczytu z gniazda (rytm pętli).
const READ_POLL: Duration = Duration::from_millis(100);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// Bufor odczytu bez końca linii, po którego przekroczeniu zrywamy połączenie.
const MAX_PENDING_BYTES: usize = 1024 * 1024;
/// Ile linii użytkownika czeka najwyżej na potwierdzenie `JOIN`.
const MAX_HELD_LINES: usize = 32;
const SERVICE: &str = "Poorchat";

/// Zegar wątku (w testach przyspieszony).
type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

/// Limity czasu pętli połączenia.
struct Timing {
    /// Czas na potwierdzenie `JOIN` po zalogowaniu (np. ban 474 kończy się ciszą).
    join_timeout: Duration,
    /// Po takiej ciszy od serwera wysyłamy własny `PING`.
    ping_after: Duration,
    /// Po takiej ciszy uznajemy połączenie za martwe.
    idle_timeout: Duration,
    clock: Clock,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            join_timeout: Duration::from_secs(10),
            ping_after: Duration::from_secs(120),
            idle_timeout: Duration::from_secs(240),
            clock: Arc::new(Instant::now),
        }
    }
}

/// Źródło strumieni (TLS w programie, atrapa w testach).
/// Odczyt strumienia musi kończyć się błędem `WouldBlock`/`TimedOut` po krótkim limicie czasu.
trait Connect: Send + 'static {
    type Stream: Read + Write;
    fn connect(&mut self) -> io::Result<Self::Stream>;
}

/// Połączenie TLS z `irc.poorchat.net:6697` (rustls + webpki-roots).
struct TlsConnector {
    config: Arc<ClientConfig>,
}

impl TlsConnector {
    fn new() -> Self {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        // Cargo.toml włącza tylko `ring` (bez aws-lc-rs i jego kompilacji C); rustls 0.23.48
        // oznacza go jako przestarzały wyłącznie z powodu braku algorytmów postkwantowych.
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let config = ClientConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .expect("domyślne wersje TLS")
            .with_root_certificates(roots)
            .with_no_client_auth();
        Self {
            config: Arc::new(config),
        }
    }
}

impl Connect for TlsConnector {
    type Stream = StreamOwned<ClientConnection, TcpStream>;

    fn connect(&mut self) -> io::Result<Self::Stream> {
        let mut last_error = io::Error::new(io::ErrorKind::NotFound, "brak adresu serwera");
        let mut tcp = None;
        for addr in (HOST, PORT).to_socket_addrs()? {
            match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
                Ok(stream) => {
                    tcp = Some(stream);
                    break;
                }
                Err(e) => last_error = e,
            }
        }
        let mut tcp = tcp.ok_or(last_error)?;
        tcp.set_write_timeout(Some(WRITE_TIMEOUT))?;
        tcp.set_nodelay(true)?;
        let name = ServerName::try_from(HOST).map_err(io::Error::other)?;
        let mut tls = ClientConnection::new(self.config.clone(), name).map_err(io::Error::other)?;
        // Uzgadnianie kończymy tu, z długim limitem: przy limicie 100 ms pierwszy zapis
        // w pętli mógłby trafić na niedokończony handshake i zwrócić `WouldBlock`.
        tcp.set_read_timeout(Some(CONNECT_TIMEOUT))?;
        while tls.is_handshaking() {
            tls.complete_io(&mut tcp)?;
        }
        tcp.set_read_timeout(Some(READ_POLL))?;
        Ok(StreamOwned::new(tls, tcp))
    }
}

/// Uchwyt wątku połączenia; upuszczenie kończy wątek (`QUIT`).
pub struct IrcHandle {
    commands: Sender<String>,
}

impl IrcHandle {
    /// Kolejkuje linię do wysłania (bez CRLF). Linia z `\r`/`\n` w środku jest odrzucana.
    pub fn send(&self, line: String) {
        let _ = self.commands.send(line);
    }
}

/// Uruchamia wątek połączenia z serwerem Poorchat.
pub fn spawn(
    auth: Auth,
    channel: String,
    events: Sender<AppEvent>,
    log: Option<PathBuf>,
) -> IrcHandle {
    spawn_with(
        TlsConnector::new(),
        Timing::default(),
        auth,
        channel,
        events,
        log,
    )
}

fn spawn_with<C: Connect>(
    connector: C,
    timing: Timing,
    auth: Auth,
    channel: String,
    events: Sender<AppEvent>,
    log: Option<PathBuf>,
) -> IrcHandle {
    let (commands, rx) = mpsc::channel();
    let worker = Worker {
        connector,
        timing,
        auth,
        channel,
        events,
        commands: rx,
        log: log.as_deref().and_then(LineLog::open),
        backoff: Backoff::new(),
    };
    std::thread::Builder::new()
        .name("irc".into())
        .spawn(move || worker.run())
        .expect("uruchomienie wątku IRC");
    IrcHandle { commands }
}

/// Linia gotowa do wysłania albo `None`, gdy zawiera `\r`/`\n`/`\0` w środku lub jest pusta.
/// Końcowe CR/LF są obcinane.
fn sanitize_outgoing(line: &str) -> Option<&str> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.is_empty() || line.contains(['\r', '\n', '\0']) {
        return None;
    }
    Some(line)
}

/// Kopia danych logowania dla nowej `Session` (każde połączenie ma własną).
fn clone_auth(auth: &Auth) -> Auth {
    match auth {
        Auth::Password { user, password } => Auth::Password {
            user: user.clone(),
            password: password.clone(),
        },
        Auth::Token(token) => Auth::Token(token.clone()),
    }
}

/// Usuwa sekrety z echa serwera, zanim wiadomość trafi do dekodera i zdarzeń.
fn scrub_incoming(msg: &mut RawMessage) {
    if msg.command == "AUTHORIZATION" {
        for param in &mut msg.params {
            *param = "***".to_string();
        }
        return;
    }
    let is_login = msg.command == "PRIVMSG"
        && msg.params.len() == 2
        && msg.params[0].eq_ignore_ascii_case(SERVICE)
        && msg.params[1].starts_with("LOGIN ");
    if is_login {
        let user = msg.params[1].split_whitespace().nth(1).unwrap_or("");
        msg.params[1] = format!("LOGIN {user} ***");
    }
}

/// Log linii IRC (plik 600); każda linia przechodzi przez `redact`.
struct LineLog {
    file: File,
}

impl LineLog {
    fn open(path: &Path) -> Option<Self> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)
            .ok()?;
        // plik mógł istnieć wcześniej z szerszymi uprawnieniami
        file.set_permissions(std::fs::Permissions::from_mode(0o600))
            .ok()?;
        Some(Self { file })
    }

    fn write(&mut self, direction: &str, line: &str) {
        let stamp = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%.3f");
        let _ = writeln!(self.file, "{stamp} {direction} {}", redact(line));
    }
}

/// Powód zakończenia pojedynczego połączenia.
enum End {
    Lost(String),
    AuthFailed,
    Shutdown,
}

/// Strumień z buforem niepełnej linii.
struct Wire<S> {
    stream: S,
    pending: Vec<u8>,
}

impl<S: Read + Write> Wire<S> {
    /// Kompletne linie odebrane w jednym odczycie; pusto po upływie limitu czasu.
    fn read_lines(&mut self) -> io::Result<Vec<String>> {
        let mut chunk = [0u8; 16 * 1024];
        match self.stream.read(&mut chunk) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "serwer zamknął połączenie",
                ));
            }
            Ok(n) => self.pending.extend_from_slice(&chunk[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                return Ok(Vec::new());
            }
            Err(e) => return Err(e),
        }
        let mut lines = Vec::new();
        while let Some(pos) = self.pending.iter().position(|&b| b == b'\n') {
            let raw: Vec<u8> = self.pending.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&raw);
            let line = line.trim_end_matches(['\r', '\n']);
            if !line.is_empty() {
                lines.push(line.to_string());
            }
        }
        if self.pending.len() > MAX_PENDING_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "zbyt długa linia od serwera",
            ));
        }
        Ok(lines)
    }

    fn write_line(&mut self, line: &str) -> io::Result<()> {
        let mut data = Vec::with_capacity(line.len() + 2);
        data.extend_from_slice(line.as_bytes());
        data.extend_from_slice(b"\r\n");
        self.stream.write_all(&data)?;
        self.stream.flush()
    }
}

/// Stan jednego połączenia.
struct Link<S> {
    wire: Wire<S>,
    session: Session,
    decoder: Decoder,
    /// Linie użytkownika czekające na potwierdzenie `JOIN`.
    held: Vec<String>,
    last_rx: Instant,
    ping_sent: bool,
    joining_since: Option<Instant>,
    /// Treść ostatniego `ERROR` od serwera (powód rozłączenia).
    server_error: Option<String>,
}

struct Worker<C: Connect> {
    connector: C,
    timing: Timing,
    auth: Auth,
    channel: String,
    events: Sender<AppEvent>,
    commands: Receiver<String>,
    log: Option<LineLog>,
    backoff: Backoff,
}

impl<C: Connect> Worker<C> {
    fn run(mut self) {
        loop {
            if self.emit(NetEvent::Connecting).is_err() {
                return;
            }
            self.note(&format!("łączenie z {HOST}:{PORT}"));
            let end = match self.connector.connect() {
                Ok(stream) => self.run_link(stream),
                Err(e) => End::Lost(format!("nie udało się połączyć: {e}")),
            };
            match end {
                End::Shutdown => return,
                End::AuthFailed => {
                    self.note("logowanie odrzucone — bez ponawiania");
                    let _ = self.emit(NetEvent::AuthFailed);
                    return;
                }
                End::Lost(reason) => {
                    let retry_in = self.backoff.next_delay();
                    self.note(&format!(
                        "rozłączono: {reason}; ponowienie za {} s",
                        retry_in.as_secs()
                    ));
                    if self
                        .emit(NetEvent::Disconnected { reason, retry_in })
                        .is_err()
                        || !self.wait_offline(retry_in)
                    {
                        return;
                    }
                }
            }
        }
    }

    fn now(&self) -> Instant {
        (self.timing.clock)()
    }

    fn emit(&self, event: NetEvent) -> Result<(), End> {
        self.events
            .send(AppEvent::Net(event))
            .map_err(|_| End::Shutdown)
    }

    fn note(&mut self, text: &str) {
        if let Some(log) = &mut self.log {
            log.write("--", text);
        }
    }

    /// Czeka bez połączenia; linie użytkownika z tego czasu są odrzucane.
    /// `false`, gdy uchwyt upuszczono.
    fn wait_offline(&mut self, delay: Duration) -> bool {
        let deadline = Instant::now() + delay;
        let mut dropped = 0usize;
        let alive = loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.commands.recv_timeout(left) {
                Ok(_) => dropped += 1,
                Err(RecvTimeoutError::Timeout) => break true,
                Err(RecvTimeoutError::Disconnected) => break false,
            }
        };
        if dropped > 0 {
            self.note(&format!("odrzucono {dropped} linii — brak połączenia"));
        }
        alive
    }

    fn run_link(&mut self, stream: C::Stream) -> End {
        let now = self.now();
        let mut link = Link {
            wire: Wire {
                stream,
                pending: Vec::new(),
            },
            session: Session::new(clone_auth(&self.auth), self.channel.clone()),
            decoder: Decoder::new(),
            held: Vec::new(),
            last_rx: now,
            ping_sent: false,
            joining_since: None,
            server_error: None,
        };
        let start = link.session.start();
        if let Err(end) = self.step(&mut link, start) {
            return end;
        }
        loop {
            if let Err(end) = self.poll(&mut link) {
                if matches!(end, End::Shutdown) {
                    let _ = self.write(&mut link, "QUIT :poorterm");
                }
                return end;
            }
        }
    }

    /// Jeden obrót pętli: odczyt, limity czasu, kolejka wysyłki.
    fn poll(&mut self, link: &mut Link<C::Stream>) -> Result<(), End> {
        let lines = link.wire.read_lines().map_err(|e| {
            let reason = match (&link.server_error, e.kind()) {
                (Some(text), io::ErrorKind::UnexpectedEof) => {
                    format!("serwer zamknął połączenie: {text}")
                }
                _ => e.to_string(),
            };
            End::Lost(reason)
        })?;
        for line in lines {
            self.on_line(link, &line)?;
        }

        let now = self.now();
        let out = link.session.on_tick(now);
        self.step(link, out)?;
        if link
            .joining_since
            .is_some_and(|since| now.duration_since(since) >= self.timing.join_timeout)
        {
            return Err(End::Lost(format!(
                "serwer nie potwierdził JOIN {} (brak dostępu do kanału?)",
                self.channel
            )));
        }
        let idle = now.duration_since(link.last_rx);
        if idle >= self.timing.idle_timeout {
            return Err(End::Lost(format!(
                "brak odpowiedzi serwera od {} s",
                idle.as_secs()
            )));
        }
        if idle >= self.timing.ping_after && !link.ping_sent {
            link.ping_sent = true;
            self.write(link, "PING :poorterm")?;
        }

        loop {
            match self.commands.try_recv() {
                Ok(line) if link.session.state() == SessionState::Ready => {
                    self.write(link, &line)?;
                }
                Ok(line) => {
                    if link.held.len() < MAX_HELD_LINES {
                        link.held.push(line);
                    } else {
                        self.note("odrzucono linię — przepełniona kolejka przed JOIN");
                    }
                }
                Err(TryRecvError::Empty) => return Ok(()),
                Err(TryRecvError::Disconnected) => return Err(End::Shutdown),
            }
        }
    }

    fn on_line(&mut self, link: &mut Link<C::Stream>, line: &str) -> Result<(), End> {
        if let Some(log) = &mut self.log {
            log.write("<<", line);
        }
        let now = self.now();
        link.last_rx = now;
        link.ping_sent = false;
        let Some(mut msg) = parse_line(line) else {
            return Ok(());
        };
        if msg.command == "ERROR" {
            link.server_error = msg.params.last().cloned();
        }
        let out = link.session.on_message(&msg, now);
        self.step(link, out)?;
        scrub_incoming(&mut msg);
        for event in link.decoder.feed(msg) {
            // na PING odpowiada już sesja
            if !matches!(event, ServerEvent::Ping(_)) {
                self.emit(NetEvent::Server(event))?;
            }
        }
        Ok(())
    }

    /// Realizuje wyjście maszyny stanów sesji.
    fn step(&mut self, link: &mut Link<C::Stream>, out: Vec<SessionOut>) -> Result<(), End> {
        for item in out {
            match item {
                SessionOut::Send(line) => self.write(link, &line)?,
                SessionOut::Ready { nick } => {
                    link.joining_since = Some(self.now());
                    self.emit(NetEvent::Ready { nick })?;
                }
                SessionOut::AuthFailed => return Err(End::AuthFailed),
                SessionOut::Joined => {
                    link.joining_since = None;
                    self.backoff.reset();
                    for line in std::mem::take(&mut link.held) {
                        self.write(link, &line)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Wysyła linię po sprawdzeniu CR/LF; błąd zapisu zrywa połączenie.
    fn write(&mut self, link: &mut Link<C::Stream>, line: &str) -> Result<(), End> {
        let Some(line) = sanitize_outgoing(line) else {
            self.note("odrzucono linię wychodzącą z CR/LF albo pustą");
            return Ok(());
        };
        link.wire
            .write_line(line)
            .map_err(|e| End::Lost(format!("błąd zapisu: {e}")))?;
        if let Some(log) = &mut self.log {
            log.write(">>", line);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::sync::mpsc::{Receiver, RecvTimeoutError};

    use secrecy::SecretString;

    use super::*;
    use crate::event::NetEvent;
    use crate::poorchat::decoder::ServerEvent;

    const WAIT: Duration = Duration::from_secs(3);
    const PASSWORD: &str = "zmyslone-haslo";
    const TOKEN: &str = "zmyslony-token";

    #[derive(Default)]
    struct Pipe {
        incoming: VecDeque<u8>,
        closed: bool,
        written: Vec<u8>,
    }

    /// Atrapa strumienia: linie od „serwera” dopisuje test, zapisy klienta są zbierane.
    #[derive(Clone, Default)]
    struct MockStream(Arc<Mutex<Pipe>>);

    impl MockStream {
        fn push(&self, line: &str) {
            let mut pipe = self.0.lock().unwrap();
            pipe.incoming.extend(line.as_bytes());
            pipe.incoming.extend(b"\r\n");
        }

        fn close(&self) {
            self.0.lock().unwrap().closed = true;
        }

        fn written(&self) -> String {
            String::from_utf8_lossy(&self.0.lock().unwrap().written).into_owned()
        }

        fn wait_written(&self, needle: &str) {
            let deadline = Instant::now() + WAIT;
            while Instant::now() < deadline {
                if self.written().contains(needle) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("brak {needle:?} w zapisanych: {:?}", self.written());
        }
    }

    impl Read for MockStream {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let mut pipe = self.0.lock().unwrap();
            if pipe.incoming.is_empty() {
                if pipe.closed {
                    return Ok(0);
                }
                drop(pipe);
                // odpowiednik limitu czasu odczytu z gniazda
                std::thread::sleep(Duration::from_millis(2));
                return Err(io::Error::new(io::ErrorKind::WouldBlock, "brak danych"));
            }
            let n = buf.len().min(pipe.incoming.len());
            for (slot, byte) in buf.iter_mut().zip(pipe.incoming.drain(..n)) {
                *slot = byte;
            }
            Ok(n)
        }
    }

    impl Write for MockStream {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().written.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct MockConnector(Arc<Mutex<VecDeque<MockStream>>>);

    impl Connect for MockConnector {
        type Stream = MockStream;

        fn connect(&mut self) -> io::Result<MockStream> {
            self.0
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| io::Error::new(io::ErrorKind::ConnectionRefused, "brak atrapy"))
        }
    }

    fn password_auth() -> Auth {
        Auth::Password {
            user: "nick1".into(),
            password: SecretString::from(PASSWORD),
        }
    }

    fn token_auth() -> Auth {
        Auth::Token(SecretString::from(TOKEN))
    }

    /// Uruchomiony wątek z atrapami strumieni i odbiornik zdarzeń.
    struct Harness {
        streams: Vec<MockStream>,
        handle: Option<IrcHandle>,
        events: Receiver<AppEvent>,
        seen: Vec<NetEvent>,
    }

    impl Harness {
        fn start(auth: Auth, timing: Timing, count: usize, log: Option<PathBuf>) -> Self {
            let streams: Vec<MockStream> = (0..count).map(|_| MockStream::default()).collect();
            let queue = Arc::new(Mutex::new(streams.iter().cloned().collect()));
            let (tx, events) = mpsc::channel();
            let handle = spawn_with(MockConnector(queue), timing, auth, "#test".into(), tx, log);
            Self {
                streams,
                handle: Some(handle),
                events,
                seen: Vec::new(),
            }
        }

        fn stream(&self) -> &MockStream {
            &self.streams[0]
        }

        fn send(&self, line: &str) {
            self.handle.as_ref().unwrap().send(line.to_string());
        }

        /// Czeka na zdarzenie spełniające warunek; wszystkie odebrane trafiają do `seen`.
        fn expect(&mut self, what: &str, pred: impl Fn(&NetEvent) -> bool) -> NetEvent {
            let deadline = Instant::now() + WAIT;
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                match self.events.recv_timeout(left) {
                    Ok(AppEvent::Net(event)) => {
                        self.seen.push(event.clone());
                        if pred(&event) {
                            return event;
                        }
                    }
                    Ok(other) => panic!("nieoczekiwane zdarzenie: {other:?}"),
                    Err(_) => panic!("brak zdarzenia {what}; odebrane: {:?}", self.seen),
                }
            }
        }

        /// Czeka, aż wątek się zakończy (nadajnik zdarzeń upuszczony).
        fn expect_thread_end(&mut self) {
            let deadline = Instant::now() + WAIT;
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                match self.events.recv_timeout(left) {
                    Ok(AppEvent::Net(event)) => self.seen.push(event),
                    Ok(other) => panic!("nieoczekiwane zdarzenie: {other:?}"),
                    Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout) => {
                        panic!("wątek nie zakończył się; odebrane: {:?}", self.seen)
                    }
                }
            }
        }

        /// Przeprowadza rejestrację i logowanie hasłem aż do `Ready`.
        fn login_with_password(&mut self) {
            let s = self.stream().clone();
            self.expect("Connecting", |e| *e == NetEvent::Connecting);
            s.wait_written("CAP LS 302\r\nUSER poorterm 0 * :poorterm\r\n");
            s.push(":srv CAP * LS :message-tags");
            s.push(":srv CAP * ACK :message-tags");
            s.push(":srv 001 Guest :Welcome");
            s.wait_written(&format!("PRIVMSG Poorchat :LOGIN nick1 {PASSWORD}\r\n"));
            s.push(":Poorchat!p@srv NOTICE Guest LOGIN :You have been correctly logged in");
            self.expect("Ready", |e| {
                *e == NetEvent::Ready {
                    nick: "nick1".into(),
                }
            });
            s.wait_written("JOIN #test\r\n");
        }
    }

    fn is_joined(event: &NetEvent) -> bool {
        matches!(event, NetEvent::Server(ServerEvent::Joined { channel, .. }) if channel == "#test")
    }

    fn has_text(event: &NetEvent, text: &str) -> bool {
        format!("{event:?}").contains(text)
    }

    #[test]
    fn rejects_line_with_crlf() {
        assert_eq!(sanitize_outgoing("PRIVMSG #a :hej\r\nQUIT :x"), None);
        assert_eq!(sanitize_outgoing("PRIVMSG #a :hej\nJOIN #b"), None);
        assert_eq!(sanitize_outgoing("PRIVMSG #a :a\rb"), None);
        assert_eq!(sanitize_outgoing("PRIVMSG #a :a\0b"), None);
        assert_eq!(sanitize_outgoing(""), None);
        assert_eq!(sanitize_outgoing("\r\n"), None);
        assert_eq!(
            sanitize_outgoing("PRIVMSG #a :hej"),
            Some("PRIVMSG #a :hej")
        );
        // końcowy CRLF jest zbędny, ale nieszkodliwy
        assert_eq!(
            sanitize_outgoing("PRIVMSG #a :hej\r\n"),
            Some("PRIVMSG #a :hej")
        );
    }

    #[test]
    fn password_login_flow_and_user_lines() {
        let mut h = Harness::start(password_auth(), Timing::default(), 1, None);
        let s = h.stream().clone();
        h.login_with_password();
        // przed potwierdzeniem JOIN linie użytkownika czekają
        h.send("PRIVMSG #test :za wcześnie");
        std::thread::sleep(Duration::from_millis(150));
        assert!(!s.written().contains("za wcześnie"));
        s.push(":nick1!u@h JOIN #test");
        h.expect("Joined", is_joined);
        s.wait_written("PRIVMSG #test :za wcześnie\r\n");
        // próba wstrzyknięcia komendy przez CR/LF jest odrzucana w całości
        h.send("PRIVMSG #test :hej\r\nQUIT :wstrzykniete");
        h.send("PRIVMSG #test :ok");
        s.wait_written("PRIVMSG #test :ok\r\n");
        assert!(!s.written().contains("wstrzykniete"), "{}", s.written());
    }

    #[test]
    fn ping_answered_by_session() {
        let mut h = Harness::start(password_auth(), Timing::default(), 1, None);
        let s = h.stream().clone();
        h.expect("Connecting", |e| *e == NetEvent::Connecting);
        s.push("PING :abc123");
        s.wait_written("PONG :abc123\r\n");
    }

    #[test]
    fn incoming_login_echo_never_reaches_events() {
        let mut h = Harness::start(password_auth(), Timing::default(), 1, None);
        let s = h.stream().clone();
        h.login_with_password();
        s.push(&format!(
            "@msgid=e1 :Guest!G@G PRIVMSG Poorchat :LOGIN nick1 {PASSWORD}"
        ));
        s.push(&format!("@msgid=e2 :Guest!G@G AUTHORIZATION :{TOKEN}"));
        s.push(":srv NOTICE * :znacznik-konca");
        h.expect("znacznik", |e| has_text(e, "znacznik-konca"));
        for event in &h.seen {
            assert!(!has_text(event, PASSWORD), "hasło w zdarzeniu: {event:?}");
            assert!(!has_text(event, TOKEN), "token w zdarzeniu: {event:?}");
        }
    }

    #[test]
    fn log_is_redacted_and_private() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("irc.log");
        let mut h = Harness::start(password_auth(), Timing::default(), 1, Some(path.clone()));
        let s = h.stream().clone();
        h.login_with_password();
        s.push(&format!(
            "@msgid=e1 :Guest!G@G PRIVMSG Poorchat :LOGIN nick1 {PASSWORD}"
        ));
        s.push(&format!("@msgid=e2 :Guest!G@G AUTHORIZATION :{TOKEN}"));
        s.push(":srv NOTICE * :znacznik-konca");
        h.expect("znacznik", |e| has_text(e, "znacznik-konca"));
        h.handle.take();
        h.expect_thread_end();

        let log = std::fs::read_to_string(&path).unwrap();
        assert!(!log.contains(PASSWORD), "hasło w logu:\n{log}");
        assert!(!log.contains(TOKEN), "token w logu:\n{log}");
        assert!(
            log.contains(">> PRIVMSG Poorchat :LOGIN nick1 ***"),
            "{log}"
        );
        assert!(log.contains("AUTHORIZATION ***"), "{log}");
        assert!(log.contains("<< :srv NOTICE * :znacznik-konca"), "{log}");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn reconnects_with_new_session_after_eof() {
        let mut h = Harness::start(password_auth(), Timing::default(), 2, None);
        let first = h.streams[0].clone();
        let second = h.streams[1].clone();
        h.expect("Connecting", |e| *e == NetEvent::Connecting);
        first.wait_written("CAP LS 302\r\n");
        first.push("ERROR :Closing link (test)");
        first.close();
        let event = h.expect("Disconnected", |e| {
            matches!(e, NetEvent::Disconnected { .. })
        });
        let NetEvent::Disconnected { reason, retry_in } = event else {
            unreachable!()
        };
        assert_eq!(retry_in, Duration::from_secs(1));
        assert!(reason.contains("Closing link"), "{reason}");
        h.expect("Connecting", |e| *e == NetEvent::Connecting);
        // nowa sesja zaczyna rejestrację od początku
        second.wait_written("CAP LS 302\r\nUSER poorterm 0 * :poorterm\r\n");
    }

    #[test]
    fn auth_failure_stops_without_retry() {
        // zegar przyspieszony 50×: 5 s limitu logowania to ok. 100 ms
        let start = Instant::now();
        let timing = Timing {
            clock: Arc::new(move || start + start.elapsed() * 50),
            ..Timing::default()
        };
        let mut h = Harness::start(token_auth(), timing, 2, None);
        let s = h.stream().clone();
        h.expect("Connecting", |e| *e == NetEvent::Connecting);
        s.push(":srv CAP * LS :message-tags");
        s.push(":srv CAP * ACK :message-tags");
        s.push(":srv 001 Guest :Welcome");
        s.wait_written(&format!("AUTHORIZATION {TOKEN}\r\n"));
        h.expect("AuthFailed", |e| *e == NetEvent::AuthFailed);
        h.expect_thread_end();
        assert!(h.streams[1].written().is_empty(), "ponowiono połączenie");
        assert!(
            !h.seen
                .iter()
                .any(|e| matches!(e, NetEvent::Disconnected { .. }))
        );
    }

    #[test]
    fn join_timeout_disconnects() {
        let timing = Timing {
            join_timeout: Duration::from_millis(300),
            ..Timing::default()
        };
        let mut h = Harness::start(password_auth(), timing, 1, None);
        h.login_with_password();
        let event = h.expect("Disconnected", |e| {
            matches!(e, NetEvent::Disconnected { .. })
        });
        assert!(has_text(&event, "JOIN"), "{event:?}");
    }

    #[test]
    fn idle_connection_pings_then_disconnects() {
        let timing = Timing {
            ping_after: Duration::from_millis(200),
            idle_timeout: Duration::from_millis(500),
            ..Timing::default()
        };
        let mut h = Harness::start(password_auth(), timing, 1, None);
        let s = h.stream().clone();
        h.expect("Connecting", |e| *e == NetEvent::Connecting);
        s.wait_written("PING :poorterm\r\n");
        h.expect("Disconnected", |e| {
            matches!(e, NetEvent::Disconnected { .. })
        });
    }

    #[test]
    fn dropping_handle_sends_quit_and_stops() {
        let mut h = Harness::start(password_auth(), Timing::default(), 1, None);
        let s = h.stream().clone();
        h.expect("Connecting", |e| *e == NetEvent::Connecting);
        s.wait_written("CAP LS 302\r\n");
        h.handle.take();
        h.expect_thread_end();
        assert!(s.written().contains("QUIT"), "{}", s.written());
    }
}
