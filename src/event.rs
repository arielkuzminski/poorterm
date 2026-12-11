//! Zdarzenia przesyłane do pętli UI z wątków (IRC, REST, pula obrazków, wejście z klawiatury).

use std::time::Duration;

use crate::{
    api::{ChannelInfo, HistoryItem},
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
    AuthFailed,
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
