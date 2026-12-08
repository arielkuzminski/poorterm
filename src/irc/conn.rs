//! Wątek połączenia: TLS (rustls), odczyt z limitem 100 ms, wysyłka z kolejki i ponawianie.

use std::{
    fs::OpenOptions,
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
    let addr = (HOST, PORT)
        .to_socket_addrs()
        .map_err(|e| format!("DNS: {e}"))?
        .next()
        .ok_or_else(|| String::from("DNS: brak adresu"))?;
    let tcp = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|e| format!("połączenie: {e}"))?;
    tcp.set_read_timeout(Some(READ_TICK)).map_err(|e| e.to_string())?;
    tcp.set_write_timeout(Some(Duration::from_secs(10))).map_err(|e| e.to_string())?;
    let _ = tcp.set_nodelay(true);
    let name = ServerName::try_from(HOST).map_err(|e| e.to_string())?;
    let conn = ClientConnection::new(tls_config()?, name).map_err(|e| format!("TLS: {e}"))?;
    Ok(StreamOwned::new(conn, tcp))
}

fn write_line(stream: &mut StreamOwned<ClientConnection, TcpStream>, line: &str, log: Option<&Path>) -> io::Result<()> {
    log_line(log, ">>", line);
    stream.write_all(line.as_bytes())?;
    stream.write_all(b"\r\n")?;
    stream.flush()
}

/// Zapis do logu wyłącznie po maskowaniu (`redact`), plik 600 gdzie to możliwe.
fn log_line(log: Option<&Path>, dir: &str, line: &str) {
    let Some(path) = log else { return };
    let stamp = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ");
    let opened = OpenOptions::new().create(true).append(true).open(path);
    if let Ok(mut file) = opened {
        let _ = writeln!(file, "{stamp} {dir} {}", redact(line));
    }
}

fn run_connection(
    auth: &Auth,
    channel: &str,
    rx: &mpsc::Receiver<String>,
    events: &mpsc::Sender<AppEvent>,
    log: Option<&Path>,
    backoff: &mut Backoff,
) -> Result<(), ConnError> {
    let mut stream = connect().map_err(ConnError::Lost)?;
    let mut session = Session::new(auth.duplicate(), channel.to_string());
    let mut decoder = Decoder::new();
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut ready = false;

    let send_all = |stream: &mut StreamOwned<ClientConnection, TcpStream>, outs: Vec<SessionOut>| -> Result<(), ConnError> {
        for out in outs {
            if let SessionOut::Send(line) = out {
                write_line(stream, &line, log).map_err(|e| ConnError::Lost(format!("zapis: {e}")))?;
            }
        }
        Ok(())
    };

    send_all(&mut stream, session.start())?;
    loop {
        // Wysyłka z kolejki UI (tylko po rejestracji i logowaniu, bez CRLF).
        while let Ok(line) = rx.try_recv() {
            if session.state() == SessionState::Ready {
                write_line(&mut stream, &line, log).map_err(|e| ConnError::Lost(format!("zapis: {e}")))?;
            }
        }

        match stream.read(&mut chunk) {
            Ok(0) => return Err(ConnError::Lost(String::from("serwer zamknął połączenie"))),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
            Err(e) => return Err(ConnError::Lost(format!("odczyt: {e}"))),
        }

        while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            let raw: Vec<u8> = buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&raw).trim_end_matches(['\r', '\n']).to_string();
            log_line(log, "<<", &line);
            let Some(msg) = parse_line(&line) else { continue };
            let outs = session.on_message(&msg, Instant::now());
            for out in outs {
                match out {
                    SessionOut::Send(l) => {
                        write_line(&mut stream, &l, log).map_err(|e| ConnError::Lost(format!("zapis: {e}")))?;
                    }
                    SessionOut::Ready { nick } => {
                        ready = true;
                        backoff.reset();
                        if !emit(events, NetEvent::Ready { nick }) {
                            return Err(ConnError::UiClosed);
                        }
                    }
                    SessionOut::Joined | SessionOut::AuthFailed => {}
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

        for out in session.on_tick(Instant::now()) {
            if out == SessionOut::AuthFailed {
                return Err(ConnError::AuthFailed);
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
