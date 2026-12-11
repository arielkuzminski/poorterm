//! Zdarzenia przesyłane do pętli UI z wątków (IRC, REST, pula obrazków, wejście z klawiatury).

use std::time::Duration;

use crate::{
    api::{ChannelInfo, HistoryItem},
    irc::session::Caps,
    media::AnimatedProtocol,
    poorchat::{decoder::ServerEvent, tags::EmoteDef},
};

/// Gotowy obrazek (lub animacja) zakodowany w wątku roboczym `Pool` (nie blokuje pętli UI).
pub enum ImageReady {
    Emote { file: String, proto: Result<AnimatedProtocol, String> },
    Thumb { key: String, result: Result<(AnimatedProtocol, usize), String> },
    Full { key: String, result: Result<AnimatedProtocol, String> },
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
    Channel(Result<ChannelInfo, String>),
    History(Result<Vec<HistoryItem>, String>),
    Older(Result<Vec<HistoryItem>, String>),
    Emotes { global: Vec<EmoteDef>, channel: Vec<EmoteDef> },
}

#[allow(clippy::large_enum_variant)]
pub enum AppEvent {
    Net(NetEvent),
    Data(DataEvent),
    Input(crossterm::event::Event),
    Image(ImageReady),
}
