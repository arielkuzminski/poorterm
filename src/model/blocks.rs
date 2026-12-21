//! Lista ignorowanych osób konta (`BLOCKS`, `BLOCK`, `UNBLOCK`; research 16, ADR-0017).
//!
//! Lista żyje na serwerze i przychodzi po zalogowaniu. Wpis z `expires_at` przestaje działać
//! po tej chwili bez żadnego komunikatu serwera, więc ważność sprawdzamy przy każdym pytaniu.

use std::collections::HashMap;

use chrono::{DateTime, Utc};

use crate::poorchat::decoder::BlockEntry;

/// Ignorowani: klucz to nick małymi literami (porównanie nie zależy od wielkości liter).
#[derive(Clone, Debug, Default)]
pub struct BlockList {
    entries: HashMap<String, BlockEntry>,
}

fn key(nick: &str) -> String {
    nick.to_lowercase()
}

impl BlockList {
    /// Zastępuje całą listę (ramka `BLOCKS`).
    pub fn replace(&mut self, list: &[BlockEntry]) {
        self.entries = list.iter().map(|e| (key(&e.name), e.clone())).collect();
    }

    /// Dodaje albo odświeża wpis (ramka `BLOCK` albo własne `/ignore`).
    pub fn add(&mut self, entry: BlockEntry) {
        self.entries.insert(key(&entry.name), entry);
    }

    /// Usuwa wpis; `true`, gdy był na liście.
    pub fn remove(&mut self, nick: &str) -> bool {
        self.entries.remove(&key(nick)).is_some()
    }

    /// Czy wiadomości `nick` mają być ukryte w chwili `now`.
    pub fn is_blocked(&self, nick: &str, now: DateTime<Utc>) -> bool {
        self.entries.get(&key(nick)).is_some_and(|e| e.expires_at.is_none_or(|t| t > now))
    }

    /// Najbliższe wygaśnięcie po `now` (do przeliczenia bilansu głosów, gdy blokada minie).
    pub fn next_expiry(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        self.entries.values().filter_map(|e| e.expires_at).filter(|t| *t > now).min()
    }

    /// Wpisy ważne w chwili `now`, alfabetycznie.
    pub fn active(&self, now: DateTime<Utc>) -> Vec<&BlockEntry> {
        let mut list: Vec<&BlockEntry> =
            self.entries.values().filter(|e| e.expires_at.is_none_or(|t| t > now)).collect();
        list.sort_by_key(|e| key(&e.name));
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeDelta;

    fn entry(name: &str, expires_at: Option<DateTime<Utc>>) -> BlockEntry {
        BlockEntry { name: name.into(), expires_at }
    }

    #[test]
    fn blocked_until_expiry_and_case_insensitive() {
        let now = Utc::now();
        let mut b = BlockList::default();
        b.replace(&[entry("BloodDeath", Some(now + TimeDelta::days(3))), entry("Stary", Some(now - TimeDelta::seconds(1)))]);
        assert!(b.is_blocked("blooddeath", now));
        assert!(b.is_blocked("BLOODDEATH", now + TimeDelta::days(2)));
        assert!(!b.is_blocked("BloodDeath", now + TimeDelta::days(3)), "po wygaśnięciu znów widoczny");
        assert!(!b.is_blocked("Stary", now), "wygasły wpis nie działa");
        assert!(!b.is_blocked("Ktoś", now));
        assert_eq!(b.active(now).iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["BloodDeath"]);
        assert_eq!(b.next_expiry(now), Some(now + TimeDelta::days(3)));
        assert_eq!(b.next_expiry(now + TimeDelta::days(4)), None);
    }

    #[test]
    fn add_remove_and_replace() {
        let now = Utc::now();
        let mut b = BlockList::default();
        b.add(entry("Natręt", None));
        assert!(b.is_blocked("NATRĘT", now), "bez wygaśnięcia = na zawsze");
        assert!(b.remove("natręt"));
        assert!(!b.remove("natręt"));
        b.add(entry("A", None));
        b.replace(&[entry("B", None)]);
        assert!(!b.is_blocked("A", now) && b.is_blocked("B", now), "BLOCKS zastępuje całą listę");
    }
}
