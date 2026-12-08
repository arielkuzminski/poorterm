//! Kolejka wysyłki: etykiety `label` do echa, odstęp między wiadomościami, limit czasu na echo.

use std::time::{Duration, Instant};

/// Brak echa po tym czasie = „serwer nie przyjął”.
pub const ECHO_TIMEOUT: Duration = Duration::from_secs(10);
/// Minimalny odstęp między własnymi wiadomościami.
pub const MIN_SEND_INTERVAL: Duration = Duration::from_millis(300);

const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";

#[derive(Default)]
pub struct Outbox {
    counter: u64,
    last_sent: Option<Instant>,
    pending: Vec<(String, Instant)>,
}

fn base36(mut n: u64, width: usize) -> String {
    let mut out = Vec::with_capacity(width);
    for _ in 0..width {
        out.push(ALPHABET[(n % 36) as usize]);
        n /= 36;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

impl Outbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// 8 znaków `[0-9a-z]`, unikalnych w obrębie sesji.
    pub fn new_label(&mut self) -> String {
        self.counter += 1;
        // Mieszanie licznika, żeby etykiety nie wyglądały jak 00000001, 00000002…
        let mixed = self.counter.wrapping_mul(0x9E37_79B9_7F4A_7C15) % 36u64.pow(8);
        base36(mixed, 8)
    }

    pub fn can_send(&self, now: Instant) -> bool {
        self.last_sent.is_none_or(|t| now.duration_since(t) >= MIN_SEND_INTERVAL)
    }

    pub fn mark_sent(&mut self, label: &str, now: Instant) {
        self.last_sent = Some(now);
        self.pending.push((label.to_string(), now));
    }

    /// Echo przyszło: usuwa oczekiwanie. `true`, gdy ta etykieta była oczekująca.
    pub fn confirm(&mut self, label: &str) -> bool {
        let before = self.pending.len();
        self.pending.retain(|(l, _)| l != label);
        self.pending.len() != before
    }

    /// Etykiety bez echa po `ECHO_TIMEOUT` (są usuwane z kolejki).
    pub fn expired(&mut self, now: Instant) -> Vec<String> {
        let mut out = Vec::new();
        self.pending.retain(|(label, sent)| {
            if now.duration_since(*sent) >= ECHO_TIMEOUT {
                out.push(label.clone());
                false
            } else {
                true
            }
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_eight_base36_chars_and_unique() {
        let mut ob = Outbox::new();
        let labels: Vec<String> = (0..500).map(|_| ob.new_label()).collect();
        assert!(labels.iter().all(|l| l.len() == 8 && l.bytes().all(|b| ALPHABET.contains(&b))));
        let unique: std::collections::HashSet<&String> = labels.iter().collect();
        assert_eq!(unique.len(), labels.len());
    }

    #[test]
    fn send_rate_limited_300ms() {
        let mut ob = Outbox::new();
        let t0 = Instant::now();
        assert!(ob.can_send(t0));
        ob.mark_sent("a", t0);
        assert!(!ob.can_send(t0 + Duration::from_millis(299)));
        assert!(ob.can_send(t0 + Duration::from_millis(300)));
    }

    #[test]
    fn pending_fails_after_10s() {
        let mut ob = Outbox::new();
        let t0 = Instant::now();
        ob.mark_sent("a", t0);
        ob.mark_sent("b", t0);
        assert!(ob.confirm("b"));
        assert!(ob.expired(t0 + Duration::from_secs(9)).is_empty());
        assert_eq!(ob.expired(t0 + Duration::from_secs(10)), vec!["a".to_string()]);
    }
}
