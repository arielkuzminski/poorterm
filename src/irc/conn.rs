//! Wątek połączenia: TLS (rustls), odczyt z limitem 100 ms, wysyłka z kolejki i ponawianie.

use std::{
    fmt,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock, mpsc},
    thread,
    time::{Duration, Instant},
};

use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned, pki_types::ServerName};

use super::{
    proto::parse_line,
    session::{Auth, Backoff, Session, SessionOut, SessionState},
};
use crate::{
    event::{AppEvent, NetEvent},
    poorchat::decoder::Decoder,
    redact::redact,
};

pub const HOST: &str = "irc.poorchat.net";
pub const PORT: u16 = 6697;
const READ_TICK: Duration = Duration::from_millis(100);
/// Ile maksymalnie trwa handshake TLS (przy czym każdy odczyt gniazda i tak ma limit `READ_TICK`).
const TLS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Limit na jeden adres (TCP).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Łączny budżet na DNS i wszystkie próby połączenia.
const CONNECT_TOTAL: Duration = Duration::from_secs(20);
/// Ile maksymalnie czekamy na wynik DNS (system nie daje własnego limitu).
const DNS_TIMEOUT: Duration = Duration::from_secs(10);
const IDLE_PING: Duration = Duration::from_secs(90);
const PING_DEADLINE: Duration = Duration::from_secs(30);
const MAX_LINE_BUF: usize = 64 * 1024;
/// Po przekroczeniu tego rozmiaru log jest rotowany do `<plik>.1`.
const LOG_MAX_BYTES: u64 = 10 * 1024 * 1024;

/// Błąd wysyłki do kolejki połączenia.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendError {
    /// Linia o numerze `index` jest niedozwolona (pusta albo z CR/LF/NUL); nic nie zostało wysłane.
    Invalid { index: usize, reason: &'static str },
    /// Wątek połączenia już nie działa.
    Closed,
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SendError::Invalid { index, reason } => write!(f, "linia {} odrzucona: {reason}", index + 1),
            SendError::Closed => f.write_str("połączenie zamknięte"),
        }
    }
}

impl std::error::Error for SendError {}

/// Uchwyt do wysyłki: linie trafiają do kolejki wątku połączenia.
#[derive(Clone)]
pub struct IrcHandle {
    /// Każdy element kolejki to grupa linii zapisywana bez przerwy (batch nie rozrywa się z innymi wysyłkami).
    tx: mpsc::Sender<Vec<String>>,
    /// Kanał, na którym połączenie ma być po ponownym połączeniu (zmieniany przez `switch_channel`).
    current: Arc<Mutex<String>>,
}

impl IrcHandle {
    /// Wychodzi z `from` i wchodzi na `to`. Kolejne połączenia (po zerwaniu) łączą się już z `to`.
    pub fn switch_channel(&self, from: &str, to: &str) -> Result<(), SendError> {
        *lock_current(&self.current) = to.to_string();
        self.send_all(&[format!("PART {from}"), format!("JOIN {to}")])
    }

    /// Dodaje linię (bez CRLF) do kolejki wysyłki. Linie z CR/LF/NUL albo puste kończą się błędem.
    pub fn send(&self, line: String) -> Result<(), SendError> {
        self.send_all(std::slice::from_ref(&line))
    }

    /// Wszystko albo nic: waliduje WSZYSTKIE linie przed wysłaniem pierwszej, a potem
    /// kolejkuje je jako jedną grupę (wątek połączenia zapisuje ją bez wtrąceń innych linii).
    pub fn send_all(&self, lines: &[String]) -> Result<(), SendError> {
        for (index, line) in lines.iter().enumerate() {
            check_outgoing(line).map_err(|reason| SendError::Invalid { index, reason })?;
        }
        if lines.is_empty() {
            return Ok(());
        }
        self.tx.send(lines.to_vec()).map_err(|_| SendError::Closed)
    }
}

/// Blokada bieżącego kanału; zatruta blokada nie blokuje połączenia (wartość i tak jest prosta).
fn lock_current(current: &Mutex<String>) -> MutexGuard<'_, String> {
    current.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Powód odrzucenia linii wychodzącej albo `Ok`.
fn check_outgoing(line: &str) -> Result<(), &'static str> {
    if line.is_empty() {
        Err("pusta linia")
    } else if line.contains(['\r', '\n', '\0']) {
        Err("niedozwolony znak końca wiersza")
    } else {
        Ok(())
    }
}

/// Odrzuca linie z wewnętrznymi znakami końca wiersza (ochrona przed wstrzyknięciem komend).
pub fn sanitize_outgoing(line: &str) -> Option<&str> {
    check_outgoing(line).ok().map(|_| line)
}

/// Uruchamia wątek połączenia z ponawianiem. Zwraca uchwyt do wysyłki.
pub fn spawn(auth: Auth, channel: String, events: mpsc::Sender<AppEvent>, log: Option<PathBuf>) -> IrcHandle {
    let (tx, rx) = mpsc::channel::<Vec<String>>();
    let current = Arc::new(Mutex::new(channel));
    let current_for_thread = Arc::clone(&current);
    thread::spawn(move || {
        let mut backoff = Backoff::new();
        loop {
            if !emit(&events, NetEvent::Connecting) {
                return;
            }
            let channel = lock_current(&current_for_thread).clone();
            let outcome = guard_connection(|| run_connection(&auth, &channel, &rx, &events, log.as_deref(), &mut backoff));
            match outcome {
                Ok(()) => {
                    // Zakończenie bez błędu: zamknięcie przez UI — nie ponawiamy.
                    return;
                }
                Err(ConnError::AuthFailed) => {
                    emit(&events, NetEvent::AuthFailed);
                    return;
                }
                Err(ConnError::AuthTimeout) => {
                    emit(&events, NetEvent::AuthTimeout);
                    return;
                }
                Err(ConnError::JoinFailed(reason)) => {
                    emit(&events, NetEvent::JoinFailed(reason));
                    return;
                }
                Err(ConnError::Lost(reason)) => {
                    let retry_in = backoff.next_delay();
                    if !emit(&events, NetEvent::Disconnected { reason, retry_in }) {
                        return;
                    }
                    thread::sleep(retry_in);
                    // Wiadomości wysłane w czasie przerwy nie trafiają na nowe połączenie.
                    while rx.try_recv().is_ok() {}
                }
                Err(ConnError::UiClosed) => return,
            }
        }
    });
    IrcHandle { tx, current }
}

/// Panika w ciele połączenia nie może uśmiercić wątku bez zdarzenia (UI zostałoby na „połączono”):
/// zamieniamy ją w `Lost`, co daje `Disconnected` i ponowienie z opóźnieniem.
fn guard_connection(f: impl FnOnce() -> Result<(), ConnError>) -> Result<(), ConnError> {
    crate::text::catch_panic(f)
        .unwrap_or_else(|detail| Err(ConnError::Lost(format!("panika wątku połączenia: {detail}"))))
}

enum ConnError {
    /// Serwer jawnie odrzucił logowanie (wolno skasować token).
    AuthFailed,
    /// Cisza po logowaniu; nie dowodzi złego tokenu.
    AuthTimeout,
    /// Serwer odmówił wejścia na kanał.
    JoinFailed(String),
    Lost(String),
    UiClosed,
}

fn emit(events: &mpsc::Sender<AppEvent>, ev: NetEvent) -> bool {
    events.send(AppEvent::Net(ev)).is_ok()
}

#[allow(deprecated)] // domyślny dostawca `ring`; zmiana na inny wymaga osobnej decyzji (ADR)
fn tls_config() -> Result<Arc<ClientConfig>, String> {
    static CONFIG: OnceLock<Result<Arc<ClientConfig>, String>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let mut roots = RootCertStore::empty();
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let config = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .with_root_certificates(roots)
                .with_no_client_auth();
            Ok(Arc::new(config))
        })
        .clone()
}

/// Adresy IPv4 przed IPv6 (kolejność wewnątrz rodziny zostaje).
fn order_addrs(mut addrs: Vec<SocketAddr>) -> Vec<SocketAddr> {
    addrs.sort_by_key(|a| a.is_ipv6());
    addrs
}

/// Rozwiązuje nazwę w osobnym wątku, żeby zawieszony resolver nie blokował połączenia ponad `DNS_TIMEOUT`.
fn resolve(host: &'static str, port: u16, timeout: Duration) -> Result<Vec<SocketAddr>, String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send((host, port).to_socket_addrs().map(|it| it.collect::<Vec<_>>()));
    });
    match rx.recv_timeout(timeout) {
        Ok(Ok(addrs)) => Ok(addrs),
        Ok(Err(e)) => Err(format!("DNS: {e}")),
        Err(_) => Err(String::from("DNS: przekroczono limit czasu")),
    }
}

fn connect() -> Result<StreamOwned<ClientConnection, TcpStream>, String> {
    let started = Instant::now();
    let addrs = order_addrs(resolve(HOST, PORT, DNS_TIMEOUT.min(CONNECT_TOTAL))?);
    if addrs.is_empty() {
        return Err(String::from("DNS: brak adresu"));
    }
    let mut last_err = None;
    let mut tcp = None;
    for addr in addrs {
        let remaining = CONNECT_TOTAL.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            last_err = Some(io::Error::new(io::ErrorKind::TimedOut, "przekroczono łączny limit czasu"));
            break;
        }
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT.min(remaining)) {
            Ok(stream) => {
                tcp = Some(stream);
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    let tcp = tcp.ok_or_else(|| {
        format!("połączenie: {}", last_err.map(|e| e.to_string()).unwrap_or_default())
    })?;
    tcp.set_read_timeout(Some(READ_TICK)).map_err(|e| e.to_string())?;
    tcp.set_write_timeout(Some(Duration::from_secs(10))).map_err(|e| e.to_string())?;
    let _ = tcp.set_nodelay(true);
    let name = ServerName::try_from(HOST).map_err(|e| e.to_string())?;
    let conn = ClientConnection::new(tls_config()?, name).map_err(|e| format!("TLS: {e}"))?;
    let mut stream = StreamOwned::new(conn, tcp);
    complete_handshake(&mut stream, Instant::now() + TLS_HANDSHAKE_TIMEOUT)?;
    Ok(stream)
}

/// Kończy handshake TLS przed pierwszym zapisem. Gniazdo ma `read_timeout` 100 ms, a rustls zwraca
/// z `complete_io` błąd `WouldBlock`/`TimedOut`, gdy odpowiedź serwera nie zdąży w tym czasie, więc bez tej
/// pętli pierwszy `write_line` padał przy RTT > ~100 ms (`zapis: …`) i klient wpadał w pętlę reconnectów.
/// Częściowo odebrane dane zostają w buforze rustls, więc ponawianie jest bezpieczne.
fn complete_handshake(
    stream: &mut StreamOwned<ClientConnection, TcpStream>,
    deadline: Instant,
) -> Result<(), String> {
    while stream.conn.is_handshaking() {
        if Instant::now() >= deadline {
            return Err(String::from("TLS: przekroczono limit czasu handshake"));
        }
        match stream.conn.complete_io(&mut stream.sock) {
            Ok((0, 0)) if stream.conn.is_handshaking() => {
                return Err(String::from("TLS: handshake utknął (brak postępu)"));
            }
            Ok(_) => {}
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
            Err(e) => return Err(format!("TLS: {e}")),
        }
    }
    Ok(())
}

/// Plik logu z limitem rozmiaru: po przekroczeniu `limit` stary log trafia do `<plik>.1`.
struct LogFile {
    file: Option<File>,
    path: PathBuf,
    size: u64,
    limit: u64,
}

fn rotated_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".1");
    PathBuf::from(name)
}

fn open_append(path: &Path) -> io::Result<File> {
    // Nie podążamy za dowiązaniem symbolicznym (log zawiera ruch sesji). Sprawdzenie nie jest atomowe;
    // pełne `O_NOFOLLOW` wymagałoby crate `libc` (nie jest bezpośrednią zależnością).
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "log jest dowiązaniem symbolicznym"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let file = OpenOptions::new().create(true).append(true).mode(0o600).open(path)?;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        Ok(file)
    }
    #[cfg(not(unix))]
    {
        OpenOptions::new().create(true).append(true).open(path)
    }
}

impl LogFile {
    fn open(path: &Path, limit: u64) -> io::Result<LogFile> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = std::fs::create_dir_all(parent);
        }
        let file = open_append(path)?;
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        Ok(LogFile { file: Some(file), path: path.to_path_buf(), size, limit })
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.file = None; // zamknięcie uchwytu przed zmianą nazwy (Windows)
        let rotated = rotated_path(&self.path);
        let _ = std::fs::remove_file(&rotated);
        std::fs::rename(&self.path, &rotated)?;
        self.file = Some(open_append(&self.path)?);
        self.size = 0;
        Ok(())
    }

    fn append(&mut self, text: &str) -> io::Result<()> {
        if self.size > 0 && self.size + text.len() as u64 > self.limit {
            self.rotate()?;
        }
        let file = self.file.as_mut().ok_or_else(|| io::Error::other("log zamknięty"))?;
        file.write_all(text.as_bytes())?;
        self.size += text.len() as u64;
        Ok(())
    }
}

/// Log IRC: błędy otwarcia i zapisu nie są połykane, tylko zgłaszane przez `take_warning`.
struct LogSink {
    file: Option<LogFile>,
    warning: Option<String>,
}

impl LogSink {
    fn open(path: Option<&Path>) -> LogSink {
        match path.map(|p| LogFile::open(p, LOG_MAX_BYTES)) {
            None => LogSink { file: None, warning: None },
            Some(Ok(file)) => LogSink { file: Some(file), warning: None },
            Some(Err(e)) => LogSink { file: None, warning: Some(format!("log IRC wyłączony: {e}")) },
        }
    }

    /// Zapis wyłącznie po maskowaniu (`redact`) i wycięciu znaków sterujących (ESC itd.).
    fn line(&mut self, dir: &str, line: &str) {
        let Some(file) = self.file.as_mut() else { return };
        let stamp = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ");
        let text = format!("{stamp} {dir} {}\n", strip_control(&redact(line)));
        if let Err(e) = file.append(&text) {
            self.warning = Some(format!("zapis logu IRC nie powiódł się, log wyłączony: {e}"));
            self.file = None;
        }
    }

    fn take_warning(&mut self) -> Option<String> {
        self.warning.take()
    }
}

/// Usuwa znaki sterujące (w tym ESC i CR/LF), żeby serwer nie wstrzykiwał sekwencji do pliku logu.
fn strip_control(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

fn write_line(
    stream: &mut StreamOwned<ClientConnection, TcpStream>,
    line: &str,
    log: &mut LogSink,
) -> io::Result<()> {
    log.line(">>", line);
    stream.write_all(line.as_bytes())?;
    stream.write_all(b"\r\n")?;
    stream.flush()
}

/// Decyzja strażnika połączenia po ciszy od serwera.
#[derive(Debug, PartialEq, Eq)]
enum Keepalive {
    Idle,
    SendPing,
    TimedOut,
}

/// Keepalive działa także przed `Ready` (zawieszona rejestracja nie może wisieć bez końca).
fn keepalive(now: Instant, last_rx: Instant, ping_sent: Option<Instant>) -> Keepalive {
    match ping_sent {
        Some(sent) if now.duration_since(sent) >= PING_DEADLINE => Keepalive::TimedOut,
        Some(_) => Keepalive::Idle,
        None if now.duration_since(last_rx) >= IDLE_PING => Keepalive::SendPing,
        None => Keepalive::Idle,
    }
}

fn run_connection(
    auth: &Auth,
    channel: &str,
    rx: &mpsc::Receiver<Vec<String>>,
    events: &mpsc::Sender<AppEvent>,
    log_path: Option<&Path>,
    backoff: &mut Backoff,
) -> Result<(), ConnError> {
    let mut stream = connect().map_err(ConnError::Lost)?;
    let mut log_file = LogSink::open(log_path);
    let mut session = Session::new(auth.duplicate(), channel.to_string());
    let mut decoder = Decoder::new();
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut ready = false;
    let mut last_rx = Instant::now();
    let mut ping_sent: Option<Instant> = None;

    let flush_outs = |stream: &mut StreamOwned<ClientConnection, TcpStream>,
                      log_file: &mut LogSink,
                      outs: Vec<SessionOut>|
     -> Result<(), ConnError> {
        for out in outs {
            if let SessionOut::Send(line) = out {
                write_line(stream, &line, log_file).map_err(|e| ConnError::Lost(format!("zapis: {e}")))?;
            }
        }
        Ok(())
    };

    flush_outs(&mut stream, &mut log_file, session.start(Instant::now()))?;
    loop {
        if let Some(warning) = log_file.take_warning()
            && !emit(events, NetEvent::Warning(warning))
        {
            return Err(ConnError::UiClosed);
        }
        // Wysyłka z kolejki UI (tylko po rejestracji i logowaniu, bez CRLF); grupa idzie bez wtrąceń.
        while let Ok(lines) = rx.try_recv() {
            if session.state() == SessionState::Ready {
                for line in lines {
                    write_line(&mut stream, &line, &mut log_file)
                        .map_err(|e| ConnError::Lost(format!("zapis: {e}")))?;
                }
            }
        }

        match stream.read(&mut chunk) {
            Ok(0) => return Err(ConnError::Lost(String::from("serwer zamknął połączenie"))),
            Ok(n) => {
                last_rx = Instant::now();
                ping_sent = None;
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > MAX_LINE_BUF {
                    return Err(ConnError::Lost(String::from("zbyt długa linia od serwera")));
                }
            }
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
            Err(e) => return Err(ConnError::Lost(format!("odczyt: {e}"))),
        }

        while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            let raw: Vec<u8> = buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&raw).trim_end_matches(['\r', '\n']).to_string();
            log_file.line("<<", &line);
            let Some(msg) = parse_line(&line) else { continue };
            let outs = session.on_message(&msg, Instant::now());
            for out in outs {
                match out {
                    SessionOut::Send(l) => {
                        write_line(&mut stream, &l, &mut log_file)
                            .map_err(|e| ConnError::Lost(format!("zapis: {e}")))?;
                    }
                    SessionOut::Ready { nick } => {
                        ready = true;
                        backoff.reset();
                        if !emit(events, NetEvent::Ready { nick }) {
                            return Err(ConnError::UiClosed);
                        }
                    }
                    SessionOut::CapsNegotiated(caps) => {
                        if !emit(events, NetEvent::CapsNegotiated(caps)) {
                            return Err(ConnError::UiClosed);
                        }
                    }
                    SessionOut::AuthRejected => return Err(ConnError::AuthFailed),
                    SessionOut::AuthTimedOut => return Err(ConnError::AuthTimeout),
                    SessionOut::RegistrationTimedOut => {
                        return Err(ConnError::Lost(String::from("timeout rejestracji")));
                    }
                    SessionOut::ChannelRejected { channel, reason } => {
                        let why = if reason.is_empty() { "odmowa serwera" } else { reason.as_str() };
                        if !emit(events, NetEvent::Warning(format!("nie udało się wejść na {channel}: {why}"))) {
                            return Err(ConnError::UiClosed);
                        }
                    }
                    SessionOut::JoinFailed { code, reason } => {
                        return Err(ConnError::JoinFailed(format!(
                            "nie można wejść na {channel}: {} ({code})",
                            if reason.is_empty() { "odmowa serwera" } else { reason.as_str() }
                        )));
                    }
                }
            }
            if ready {
                // Zdarzenia czatu płyną dopiero po wejściu na kanał (włącznie z echem własnego JOIN).
                for ev in decoder.feed(msg) {
                    if !emit(events, NetEvent::Server(ev)) {
                        return Err(ConnError::UiClosed);
                    }
                }
            }
        }

        let now = Instant::now();
        if ready {
            // Cichy tik: wygaś batche po TTL, nawet gdy serwer nic nie wysyła.
            for ev in decoder.tick(now) {
                if !emit(events, NetEvent::Server(ev)) {
                    return Err(ConnError::UiClosed);
                }
            }
        }
        for out in session.on_tick(now) {
            match out {
                SessionOut::AuthTimedOut => return Err(ConnError::AuthTimeout),
                SessionOut::RegistrationTimedOut => {
                    return Err(ConnError::Lost(String::from("timeout rejestracji")));
                }
                _ => {}
            }
        }
        match keepalive(now, last_rx, ping_sent) {
            Keepalive::Idle => {}
            Keepalive::TimedOut => return Err(ConnError::Lost(String::from("brak odpowiedzi na PING"))),
            Keepalive::SendPing => {
                write_line(&mut stream, "PING :poorterm", &mut log_file)
                    .map_err(|e| ConnError::Lost(format!("zapis: {e}")))?;
                ping_sent = Some(now);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_survives_read_timeouts_until_deadline() {
        // Serwer, który przyjmuje połączenie i milczy: odczyty gniazda kończą się timeoutem co 50 ms,
        // a `complete_handshake` ma czekać do `deadline`, a nie wracać z błędem przy pierwszym timeoucie.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let tcp = TcpStream::connect(addr).unwrap();
        let (_peer, _) = listener.accept().unwrap();
        tcp.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let name = ServerName::try_from(HOST).unwrap();
        let conn = ClientConnection::new(tls_config().unwrap(), name).unwrap();
        let mut stream = StreamOwned::new(conn, tcp);
        let started = Instant::now();
        let result = complete_handshake(&mut stream, started + Duration::from_millis(400));
        let err = result.unwrap_err();
        assert!(err.contains("limit czasu"), "{err}");
        assert!(started.elapsed() >= Duration::from_millis(400), "wrócił za wcześnie: {:?}", started.elapsed());
    }

    #[test]
    fn connection_panic_becomes_lost_with_safe_message() {
        let result = guard_connection(|| panic!("zły\x1b[31m stan\n"));
        match result {
            Err(ConnError::Lost(msg)) => {
                assert!(msg.starts_with("panika wątku połączenia"), "{msg}");
                assert!(!msg.chars().any(char::is_control), "{msg:?}");
            }
            _ => panic!("oczekiwano Lost"),
        }
        assert!(matches!(guard_connection(|| Err(ConnError::UiClosed)), Err(ConnError::UiClosed)));
        assert!(guard_connection(|| Ok(())).is_ok());
    }

    #[test]
    fn switch_channel_parts_old_joins_new_and_remembers_it() {
        let (h, rx) = handle();
        h.switch_channel("#pancernik", "#biedaczattv").unwrap();
        assert_eq!(rx.try_recv().unwrap(), vec!["PART #pancernik".to_string(), "JOIN #biedaczattv".to_string()]);
        assert_eq!(*lock_current(&h.current), "#biedaczattv");
    }

    fn handle() -> (IrcHandle, mpsc::Receiver<Vec<String>>) {
        let (tx, rx) = mpsc::channel();
        (IrcHandle { tx, current: Arc::new(Mutex::new(String::from("#pancernik"))) }, rx)
    }

    fn temp_log(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("poorterm-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("irc.log")
    }

    #[test]
    fn rejects_line_with_crlf() {
        assert_eq!(sanitize_outgoing("PRIVMSG #k :ok"), Some("PRIVMSG #k :ok"));
        assert_eq!(sanitize_outgoing("PRIVMSG #k :a\r\nQUIT"), None);
        assert_eq!(sanitize_outgoing("PRIVMSG #k :a\nQUIT"), None);
        assert_eq!(sanitize_outgoing(""), None);
    }

    #[test]
    fn send_returns_error_instead_of_silent_drop() {
        let (h, rx) = handle();
        assert!(h.send("PRIVMSG #k :ok".into()).is_ok());
        assert_eq!(h.send("PRIVMSG #k :a\r\nQUIT".into()), Err(SendError::Invalid { index: 0, reason: "niedozwolony znak końca wiersza" }));
        assert_eq!(rx.try_recv().unwrap(), vec!["PRIVMSG #k :ok".to_string()]);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn send_all_is_all_or_nothing() {
        let (h, rx) = handle();
        let lines = vec!["BATCH +a multiline #k".to_string(), "PRIVMSG #k :x\nQUIT".to_string(), "BATCH -a".to_string()];
        let err = h.send_all(&lines).unwrap_err();
        assert!(matches!(err, SendError::Invalid { index: 1, .. }), "{err:?}");
        assert!(rx.try_recv().is_err(), "żadna linia nie może zostać wysłana");
    }

    #[test]
    fn send_all_queues_group_as_one_item() {
        let (h, rx) = handle();
        let lines = vec!["BATCH +a multiline #k".to_string(), "PRIVMSG #k :x".to_string(), "BATCH -a".to_string()];
        h.send_all(&lines).unwrap();
        h.send("PING :x".into()).unwrap();
        assert_eq!(rx.try_recv().unwrap(), lines);
        assert_eq!(rx.try_recv().unwrap(), vec!["PING :x".to_string()]);
    }

    #[test]
    fn send_all_reports_closed_connection() {
        let (h, rx) = handle();
        drop(rx);
        assert_eq!(h.send("PING :x".into()), Err(SendError::Closed));
    }

    #[test]
    fn ipv4_addresses_come_first() {
        let v6: SocketAddr = "[2001:db8::1]:6697".parse().unwrap();
        let v4a: SocketAddr = "192.0.2.1:6697".parse().unwrap();
        let v4b: SocketAddr = "192.0.2.2:6697".parse().unwrap();
        assert_eq!(order_addrs(vec![v6, v4a, v4b]), vec![v4a, v4b, v6]);
    }

    #[test]
    fn keepalive_works_before_ready_too() {
        let t0 = Instant::now();
        assert_eq!(keepalive(t0 + Duration::from_secs(89), t0, None), Keepalive::Idle);
        assert_eq!(keepalive(t0 + Duration::from_secs(90), t0, None), Keepalive::SendPing);
        let sent = t0 + Duration::from_secs(90);
        assert_eq!(keepalive(sent + Duration::from_secs(29), t0, Some(sent)), Keepalive::Idle);
        assert_eq!(keepalive(sent + Duration::from_secs(30), t0, Some(sent)), Keepalive::TimedOut);
    }

    #[test]
    fn log_strips_control_characters() {
        assert_eq!(strip_control("a\x1b[31mb\rc\nd\x07"), "a[31mbcd");
        let path = temp_log("ctrl");
        let mut sink = LogSink::open(Some(&path));
        sink.line("<<", "PRIVMSG #k :\x1b]0;tytul\x07zly");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains('\x1b') && !text.contains('\x07'), "{text:?}");
        assert_eq!(text.matches('\n').count(), 1);
    }

    #[test]
    fn log_rotates_after_limit() {
        let path = temp_log("rot");
        let mut log = LogFile::open(&path, 100).unwrap();
        for i in 0..10 {
            log.append(&format!("{i:0>30}\n")).unwrap();
        }
        let rotated = rotated_path(&path);
        assert!(rotated.exists(), "brak pliku .1");
        assert!(std::fs::metadata(&path).unwrap().len() <= 100);
        assert!(std::fs::metadata(&rotated).unwrap().len() <= 100);
    }

    #[test]
    fn log_open_error_is_reported_not_swallowed() {
        let path = temp_log("err");
        // Katalog w miejscu pliku: otwarcie do dopisywania się nie uda.
        std::fs::create_dir_all(&path).unwrap();
        let mut sink = LogSink::open(Some(&path));
        let warning = sink.take_warning().expect("ostrzeżenie o błędzie otwarcia");
        assert!(warning.contains("log IRC"), "{warning}");
        assert!(sink.take_warning().is_none());
        sink.line("<<", "x"); // nie panikuje
    }
}
