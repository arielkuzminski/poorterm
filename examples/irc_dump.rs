//! Weryfikacja ręczna połączenia (tylko odczyt): logowanie hasłem z `POORTERM_USER` /
//! `POORTERM_PASSWORD`, wejście na `#pancernik`, wypisanie 20 zdarzeń i wyjście.
//! Log linii (zamaskowany) trafia do `cache/irc_dump.log`; sprawdzenie:
//! `grep -cF "$POORTERM_PASSWORD" cache/irc_dump.log` ma dać 0.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use poorterm::event::{AppEvent, NetEvent};
use poorterm::irc::conn;
use poorterm::irc::session::Auth;
use secrecy::SecretString;

const EVENT_LIMIT: usize = 20;

fn main() {
    let user = std::env::var("POORTERM_USER").expect("brak POORTERM_USER");
    let password = std::env::var("POORTERM_PASSWORD").expect("brak POORTERM_PASSWORD");
    let auth = Auth::Password {
        user,
        password: SecretString::from(password),
    };
    let log = PathBuf::from("cache/irc_dump.log");
    if let Some(dir) = log.parent() {
        std::fs::create_dir_all(dir).expect("katalog cache/");
    }
    let (tx, rx) = mpsc::channel();
    let handle = conn::spawn(auth, "#pancernik".into(), tx, Some(log));
    let mut count = 0;
    while count < EVENT_LIMIT {
        let Ok(AppEvent::Net(event)) = rx.recv_timeout(Duration::from_secs(60)) else {
            eprintln!("brak zdarzeń przez 60 s");
            break;
        };
        println!("{event:?}");
        count += 1;
        if event == NetEvent::AuthFailed {
            break;
        }
    }
    drop(handle);
    // chwila na wysłanie QUIT przez wątek połączenia
    std::thread::sleep(Duration::from_millis(300));
}
