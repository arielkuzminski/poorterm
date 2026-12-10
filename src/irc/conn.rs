//! Wątek połączenia: TLS (rustls), odczyt z limitem 100 ms, wysyłka z kolejki i ponawianie.

use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, mpsc},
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
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const IDLE_PING: Duration = Duration::from_secs(90);
const PING_DEADLINE: Duration = Duration::from_secs(30);
const MAX_LINE_BUF: usize = 64 * 1024;

/// Uchwyt do wysyłki: linie trafiają do kolejki wątku połączenia.
#[derive(Clone)]
pub struct IrcHandle {
    tx: mpsc::Sender<String>,
}

impl IrcHandle {
    /// Dodaje linię (bez CRLF) do kolejki wysyłki. Linie z CR/LF są odrzucane.
    pub fn send(&self, line: String) {
        if let Some(clean) = sanitize_outgoing(&line) {
            let _ = self.tx.send(clean.to_string());
        }
    }
}

/// Odrzuca linie z wewnętrznymi znakami końca wiersza (ochrona przed wstrzyknięciem komend).
pub fn sanitize_outgoing(line: &str) -> Option<&str> {
    if line.contains(['\r', '\n', '\0']) || line.is_empty() {
        None
    } else {
        Some(line)
    }
}

/// Uruchamia wątek połączenia z ponawianiem. Zwraca uchwyt do wysyłki.
pub fn spawn(auth: Auth, channel: String, events: mpsc::Sender<AppEvent>, log: Option<PathBuf>) -> IrcHandle {
    let (tx, rx) = mpsc::channel::<String>();
    thread::spawn(move || {
        let mut backoff = Backoff::new();
        loop {
            if !emit(&events, NetEvent::Connecting) {
                return;
            }
            let outcome = run_connection(&auth, &channel, &rx, &events, log.as_deref(), &mut backoff);
            match outcome {
                Ok(()) => {
                    // Zakończenie bez błędu: AuthFailed albo zamknięcie przez UI — nie ponawiamy.
                    return;
                }
                Err(ConnError::AuthFailed) => {
                    emit(&events, NetEvent::AuthFailed);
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
    IrcHandle { tx }
}

enum ConnError {
    AuthFailed,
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

fn connect() -> Result<StreamOwned<ClientConnection, TcpStream>, String> {
    let addrs: Vec<_> = (HOST, PORT)
        .to_socket_addrs()
        .map_err(|e| format!("DNS: {e}"))?
        .collect();
    if addrs.is_empty() {
        return Err(String::from("DNS: brak adresu"));
    }
    let mut last_err = None;
    let mut tcp = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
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
    Ok(StreamOwned::new(conn, tcp))
}

fn open_log(path: &Path) -> io::Result<File> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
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

fn write_line(
    stream: &mut StreamOwned<ClientConnection, TcpStream>,
    line: &str,
    log: &mut Option<File>,
) -> io::Result<()> {
    log_line(log, ">>", line);
    stream.write_all(line.as_bytes())?;
    stream.write_all(b"\r\n")?;
    stream.flush()
}

/// Zapis do logu wyłącznie po maskowaniu (`redact`), plik 600 na Unixie.
fn log_line(log: &mut Option<File>, dir: &str, line: &str) {
    let Some(file) = log.as_mut() else { return };
    let stamp = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ");
    let _ = writeln!(file, "{stamp} {dir} {}", redact(line));
}

fn run_connection(
    auth: &Auth,
    channel: &str,
    rx: &mpsc::Receiver<String>,
    events: &mpsc::Sender<AppEvent>,
    log_path: Option<&Path>,
    backoff: &mut Backoff,
) -> Result<(), ConnError> {
    let mut stream = connect().map_err(ConnError::Lost)?;
    let mut log_file = log_path.and_then(|p| open_log(p).ok());
    let mut session = Session::new(auth.duplicate(), channel.to_string());
    let mut decoder = Decoder::new();
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut ready = false;
    let mut last_rx = Instant::now();
    let mut ping_sent: Option<Instant> = None;

    let send_all = |stream: &mut StreamOwned<ClientConnection, TcpStream>,
                    log_file: &mut Option<File>,
                    outs: Vec<SessionOut>|
     -> Result<(), ConnError> {
        for out in outs {
            if let SessionOut::Send(line) = out {
                write_line(stream, &line, log_file).map_err(|e| ConnError::Lost(format!("zapis: {e}")))?;
            }
        }
        Ok(())
    };

    send_all(&mut stream, &mut log_file, session.start())?;
    loop {
        // Wysyłka z kolejki UI (tylko po rejestracji i logowaniu, bez CRLF).
        while let Ok(line) = rx.try_recv() {
            if session.state() == SessionState::Ready {
                write_line(&mut stream, &line, &mut log_file)
                    .map_err(|e| ConnError::Lost(format!("zapis: {e}")))?;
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
            log_line(&mut log_file, "<<", &line);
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
                    SessionOut::AuthFailed => {}
                }
            }
            if session.state() == SessionState::Failed {
                return Err(ConnError::AuthFailed);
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
        for out in session.on_tick(now) {
            if out == SessionOut::AuthFailed {
                return Err(ConnError::AuthFailed);
            }
        }
        if ready {
            if let Some(sent) = ping_sent {
                if now.duration_since(sent) >= PING_DEADLINE {
                    return Err(ConnError::Lost(String::from("brak odpowiedzi na PING")));
                }
            } else if now.duration_since(last_rx) >= IDLE_PING {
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
    fn rejects_line_with_crlf() {
        assert_eq!(sanitize_outgoing("PRIVMSG #k :ok"), Some("PRIVMSG #k :ok"));
        assert_eq!(sanitize_outgoing("PRIVMSG #k :a\r\nQUIT"), None);
        assert_eq!(sanitize_outgoing("PRIVMSG #k :a\nQUIT"), None);
        assert_eq!(sanitize_outgoing(""), None);
    }
}
