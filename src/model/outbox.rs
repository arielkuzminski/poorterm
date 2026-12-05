//! Kolejka wysłanych wiadomości czekających na echo serwera.
use std::time::{Duration, Instant};

/// Brak echa w tym czasie = serwer nie przyjął wiadomości.
pub const ECHO_TIMEOUT: Duration = Duration::from_secs(10);
/// Minimalny odstęp między własnymi wiadomościami.
pub const MIN_SEND_INTERVAL: Duration = Duration::from_millis(300);

/// Etykiety (`@label`) wysłanych linii i czas ostatniej wysyłki.
#[derive(Debug, Default)]
pub struct Outbox {
    pending: Vec<(String, Instant)>,
    last_sent: Option<Instant>,
    rng: u64,
}

impl Outbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// Nowa etykieta: 8 znaków `[0-9a-z]`, różna od oczekujących.
    pub fn new_label(&mut self) -> String {
        loop {
            let mut n = self.next_random();
            let label: String = (0..8)
                .map(|_| {
                    let digit = (n % 36) as u32;
                    n /= 36;
                    char::from_digit(digit, 36).unwrap_or('0')
                })
                .collect();
            if !self.pending.iter().any(|(l, _)| *l == label) {
                return label;
            }
        }
    }

    pub fn can_send(&self, now: Instant) -> bool {
        // `now` sprzed ostatniej wysyłki daje 0 — czyli „za wcześnie”
        self.last_sent
            .is_none_or(|t| now.saturating_duration_since(t) >= MIN_SEND_INTERVAL)
    }

    pub fn mark_sent(&mut self, label: &str, now: Instant) {
        self.pending.push((label.to_string(), now));
        self.last_sent = Some(now);
    }

    /// Usuwa etykietę z oczekujących; `false`, gdy jej nie było.
    pub fn confirm(&mut self, label: &str) -> bool {
        let before = self.pending.len();
        self.pending.retain(|(l, _)| l != label);
        self.pending.len() != before
    }

    /// Zwraca i usuwa etykiety bez echa przez `ECHO_TIMEOUT`.
    pub fn expired(&mut self, now: Instant) -> Vec<String> {
        let (old, fresh) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|(_, sent)| now.saturating_duration_since(*sent) >= ECHO_TIMEOUT);
        self.pending = fresh;
        old.into_iter().map(|(l, _)| l).collect()
    }

    /// Zwraca i usuwa wszystkie oczekujące (np. po zerwaniu połączenia).
    pub fn drain(&mut self) -> Vec<String> {
        self.pending.drain(..).map(|(l, _)| l).collect()
    }

    /// splitmix64; ziarno z zegara systemowego przy pierwszym użyciu.
    /// Etykieta nie jest tajna — ma tylko nie powtarzać się między sesjami.
    fn next_random(&mut self) -> u64 {
        if self.rng == 0 {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos() as u64);
            self.rng = nanos ^ 0x9E37_79B9_7F4A_7C15 ^ (std::ptr::from_ref(self) as usize as u64);
        }
        self.rng = self.rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn new_label_format_and_unique() {
        let mut o = Outbox::new();
        let now = Instant::now();
        let mut seen = HashSet::new();
        for _ in 0..200 {
            let l = o.new_label();
            assert_eq!(l.len(), 8, "{l}");
            assert!(
                l.bytes()
                    .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase()),
                "{l}"
            );
            o.mark_sent(&l, now);
            assert!(seen.insert(l));
        }
    }

    #[test]
    fn can_send_respects_interval() {
        let mut o = Outbox::new();
        let t0 = Instant::now();
        assert!(o.can_send(t0));
        o.mark_sent("a", t0);
        assert!(!o.can_send(t0 + Duration::from_millis(299)));
        assert!(o.can_send(t0 + MIN_SEND_INTERVAL));
        assert!(!o.can_send(t0));
        // `now` wcześniejsze niż ostatnia wysyłka nie panikuje
        o.mark_sent("b", t0 + Duration::from_secs(1));
        assert!(!o.can_send(t0));
    }

    #[test]
    fn confirm_and_expire() {
        let mut o = Outbox::new();
        let t0 = Instant::now();
        o.mark_sent("a", t0);
        o.mark_sent("b", t0 + Duration::from_secs(1));
        assert!(o.confirm("a"));
        assert!(!o.confirm("a"));
        assert!(!o.confirm("nieznana"));
        assert!(o.expired(t0 + Duration::from_secs(10)).is_empty());
        assert_eq!(
            o.expired(t0 + Duration::from_secs(11)),
            vec!["b".to_string()]
        );
        assert!(o.expired(t0 + Duration::from_secs(60)).is_empty());
        o.mark_sent("c", t0);
        assert_eq!(o.drain(), vec!["c".to_string()]);
        assert!(o.drain().is_empty());
    }
}
