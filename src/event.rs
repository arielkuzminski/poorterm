//! Zdarzenia przesyłane do pętli UI z wątków (IRC, REST, pula obrazków, wejście z klawiatury).

use std::time::Duration;

use crate::{
    api::{ChannelInfo, HistoryItem, HotPage},
    irc::session::Caps,
    media::AnimatedProtocol,
    poorchat::{decoder::ServerEvent, tags::EmoteDef},
};

/// Błąd przygotowania obrazka. `transient`: warto spróbować ponownie później (sieć, 5xx, 429);
/// inaczej błąd jest trwały (zły format, za duży obrazek, panika dekodera).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageError {
    pub transient: bool,
    pub message: String,
}

impl ImageError {
    pub fn transient(message: impl Into<String>) -> Self {
        Self { transient: true, message: message.into() }
    }

    pub fn permanent(message: impl Into<String>) -> Self {
        Self { transient: false, message: message.into() }
    }
}

impl std::fmt::Display for ImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// Gotowy obrazek (lub animacja) zakodowany w wątku roboczym `Pool` (nie blokuje pętli UI).
pub enum ImageReady {
    Emote { file: String, proto: Result<AnimatedProtocol, ImageError> },
    Thumb { key: String, result: Result<(AnimatedProtocol, usize), ImageError> },
    Full { key: String, result: Result<AnimatedProtocol, ImageError> },
    /// Zadanie wypadło z kolejki puli bez uruchomienia: klucz trzeba zwolnić z `inflight`.
    Dropped { key: String },
}

// Zdarzenia są krótkotrwałe (kolejka mpsc), więc różnica rozmiarów wariantów nie ma znaczenia.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum NetEvent {
    Connecting,
    Ready { nick: String },
    Server(ServerEvent),
    /// Serwer jawnie odrzucił logowanie (tylko wtedy wolno skasować token).
    AuthFailed,
    /// Cisza po logowaniu (5 s); token nie jest dowodnie zły.
    AuthTimeout,
    /// Serwer odmówił wejścia na kanał (komunikat gotowy do pokazania).
    JoinFailed(String),
    /// Uzgodnione capy (m.in. limity `multiline`); do `Channel::set_caps`.
    CapsNegotiated(Caps),
    /// Ostrzeżenie niekrytyczne (np. nie udało się otworzyć logu IRC).
    Warning(String),
    Disconnected { reason: String, retry_in: Duration },
}

/// Wyniki zapytań REST (w tle).
#[derive(Debug)]
pub enum DataEvent {
    /// `for_channel` — kanał, którego dotyczy wynik (wynik spóźniony po zmianie kanału nie może trafić w inny bufor).
    Channel { for_channel: String, result: Result<ChannelInfo, String> },
    History { for_channel: String, result: Result<Vec<HistoryItem>, String> },
    Older { for_channel: String, result: Result<Vec<HistoryItem>, String> },
    Hot { for_channel: String, page: u32, result: Result<HotPage, String> },
    Emotes { for_channel: String, global: Vec<EmoteDef>, channel: Vec<EmoteDef> },
}

#[allow(clippy::large_enum_variant)]
pub enum AppEvent {
    Net(NetEvent),
    Data(DataEvent),
    Input(crossterm::event::Event),
    Image(ImageReady),
}
