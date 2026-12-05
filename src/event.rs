//! Zdarzenia przekazywane do pętli głównej (sieć, wejście, HTTP).

use std::time::Duration;

use crate::net::HttpDone;
use crate::poorchat::decoder::ServerEvent;

/// Zdarzenie wątku połączenia IRC.
// Interfejs z planu (bez `Box`): zdarzenia płyną kanałem w tempie czatu, kopia ~330 B jest
// pomijalna, a dopasowanie wzorców pozostaje proste.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum NetEvent {
    /// Rozpoczęto (ponowne) łączenie z serwerem.
    Connecting,
    /// Zalogowano; `nick` to nick konta.
    Ready { nick: String },
    /// Zdarzenie zdekodowane z linii serwera.
    Server(ServerEvent),
    /// Serwer nie przyjął danych logowania; wątek kończy pracę bez ponawiania.
    AuthFailed,
    /// Połączenie zerwane; kolejna próba za `retry_in`.
    Disconnected { reason: String, retry_in: Duration },
}

/// Zdarzenie pętli głównej programu.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum AppEvent {
    Net(NetEvent),
    Input(crossterm::event::Event),
    Http(HttpDone),
    Tick,
}
