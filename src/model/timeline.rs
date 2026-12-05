//! Oś czasu wiadomości kanału.
use std::collections::{HashSet, VecDeque};

use crate::model::message::Message;

/// Najwięcej wiadomości w pamięci; nadmiar najstarszych jest usuwany.
pub const TIMELINE_CAP: usize = 2000;

/// Wiadomości od najstarszej do najnowszej. Nigdy więcej niż `TIMELINE_CAP`.
#[derive(Debug, Default)]
pub struct Timeline {
    messages: VecDeque<Message>,
    /// Nicki zablokowane (małymi literami); ich wiadomości są pomijane.
    blocked: HashSet<String>,
}

impl Timeline {
    pub fn new() -> Self {
        Self::default()
    }

    /// Dopisuje na końcu. Pomija zablokowanych i msgid już obecne; usuwa najstarsze ponad limit.
    pub fn push(&mut self, m: Message) {
        if self.is_blocked(&m.nick) || m.id.as_deref().is_some_and(|id| self.contains(id)) {
            return;
        }
        self.messages.push_back(m);
        self.trim_oldest();
    }

    /// Scala historię z REST: bez duplikatów po id, porządek wg czasu.
    /// Wiadomość już obecna (np. z IRC) zostaje; dostaje tylko brakujące osadzenia i załączniki.
    pub fn merge_history(&mut self, items: Vec<Message>) {
        let mut added = false;
        for item in items {
            if self.is_blocked(&item.nick) {
                continue;
            }
            let Some(id) = item.id.as_deref() else {
                continue;
            };
            match self.position(id) {
                Some(i) => fill_missing(&mut self.messages[i], item),
                None => {
                    self.messages.push_back(item);
                    added = true;
                }
            }
        }
        if added {
            // sortowanie stabilne: wiadomości z tym samym czasem zachowują kolejność
            self.messages.make_contiguous().sort_by_key(|m| m.time);
            self.trim_oldest();
        }
    }

    /// Dokłada starsze wiadomości na początku; zwraca liczbę dodanych.
    /// Nie przekracza `TIMELINE_CAP`: przy braku miejsca bierze najnowsze z paczki
    /// (te, które stykają się z obecną historią), a pełny bufor nie przyjmuje nic.
    pub fn prepend_older(&mut self, items: Vec<Message>) -> usize {
        let mut fresh: Vec<Message> = Vec::with_capacity(items.len());
        for item in items {
            let Some(id) = item.id.as_deref() else {
                continue;
            };
            if self.is_blocked(&item.nick)
                || self.contains(id)
                || fresh.iter().any(|m| m.id.as_deref() == Some(id))
            {
                continue;
            }
            fresh.push(item);
        }
        fresh.sort_by_key(|m| m.time);
        let free = TIMELINE_CAP.saturating_sub(self.messages.len());
        let skip = fresh.len().saturating_sub(free);
        let added = fresh.len() - skip;
        for m in fresh.into_iter().skip(skip).rev() {
            self.messages.push_front(m);
        }
        let sorted = self
            .messages
            .iter()
            .zip(self.messages.iter().skip(1))
            .all(|(a, b)| a.time <= b.time);
        if !sorted {
            // serwer zwrócił coś nowszego niż nasza najstarsza — przywróć porządek czasu
            self.messages.make_contiguous().sort_by_key(|m| m.time);
        }
        added
    }

    pub fn get(&self, id: &str) -> Option<&Message> {
        self.position(id).map(|i| &self.messages[i])
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Message> {
        self.position(id).map(|i| &mut self.messages[i])
    }

    pub fn by_label_mut(&mut self, label: &str) -> Option<&mut Message> {
        // własne wiadomości są zwykle na końcu — szukamy od najnowszej
        self.messages
            .iter_mut()
            .rev()
            .find(|m| m.label.as_deref() == Some(label))
    }

    /// Usuwa wiadomość po id; `false`, gdy jej nie było.
    pub fn remove(&mut self, id: &str) -> bool {
        match self.position(id) {
            Some(i) => self.messages.remove(i).is_some(),
            None => false,
        }
    }

    /// Usuwa wiadomość po etykiecie wysyłki; `false`, gdy jej nie było.
    pub fn remove_label(&mut self, label: &str) -> bool {
        match self
            .messages
            .iter()
            .rposition(|m| m.label.as_deref() == Some(label))
        {
            Some(i) => self.messages.remove(i).is_some(),
            None => false,
        }
    }

    /// Usuwa wszystkie wiadomości nicka (bez względu na wielkość liter); zwraca ich id.
    pub fn remove_nick(&mut self, nick: &str) -> Vec<String> {
        let nick = nick.to_lowercase();
        let mut removed = Vec::new();
        self.messages.retain(|m| {
            if m.nick.to_lowercase() != nick {
                return true;
            }
            removed.extend(m.id.clone());
            false
        });
        removed
    }

    /// Ustawia listę zablokowanych i usuwa ich dotychczasowe wiadomości.
    pub fn set_blocked(&mut self, nicks: &[String]) {
        self.blocked = nicks.iter().map(|n| n.to_lowercase()).collect();
        if !self.blocked.is_empty() {
            let blocked = &self.blocked;
            self.messages
                .retain(|m| !blocked.contains(&m.nick.to_lowercase()));
        }
    }

    pub fn is_blocked(&self, nick: &str) -> bool {
        !self.blocked.is_empty() && self.blocked.contains(&nick.to_lowercase())
    }

    pub fn iter(&self) -> impl Iterator<Item = &Message> {
        self.messages.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Message> {
        self.messages.iter_mut()
    }

    pub fn len(&self) -> usize {
        self.messages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// Id najstarszej wiadomości, która je ma (punkt startu dla starszej historii).
    pub fn oldest_id(&self) -> Option<&str> {
        self.messages.iter().find_map(|m| m.id.as_deref())
    }

    fn position(&self, id: &str) -> Option<usize> {
        // nowe zdarzenia dotyczą zwykle świeżych wiadomości — szukamy od końca
        self.messages
            .iter()
            .rposition(|m| m.id.as_deref() == Some(id))
    }

    fn contains(&self, id: &str) -> bool {
        self.position(id).is_some()
    }

    fn trim_oldest(&mut self) {
        while self.messages.len() > TIMELINE_CAP {
            self.messages.pop_front();
        }
    }
}

/// Uzupełnia obecną wiadomość o osadzenia i załączniki, których jeszcze nie miała.
fn fill_missing(existing: &mut Message, item: Message) {
    let mut changed = false;
    if existing.embeds.is_empty() && !item.embeds.is_empty() {
        existing.embeds = item.embeds;
        changed = true;
    }
    if existing.attachments.is_empty() && !item.attachments.is_empty() {
        existing.attachments = item.attachments;
        changed = true;
    }
    if changed {
        existing.touch();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::message::MessageState;
    use crate::model::test_support::history_item;

    fn msg(id: &str, secs: i64) -> Message {
        Message::from_history(&history_item(id, secs, "nick1", id))
    }

    fn ids(t: &Timeline) -> Vec<&str> {
        t.iter().map(|m| m.id.as_deref().unwrap_or("-")).collect()
    }

    #[test]
    fn history_merge_dedupes() {
        let mut t = Timeline::new();
        // wiadomości z IRC przyszły przed historią z REST
        t.push(msg("b", 20));
        t.push(msg("d", 40));
        t.merge_history(vec![msg("c", 30), msg("a", 10), msg("b", 20), msg("c", 30)]);
        assert_eq!(ids(&t), vec!["a", "b", "c", "d"]);
        // ponowne scalenie (np. po ponownym połączeniu) nic nie dubluje
        t.merge_history(vec![msg("a", 10), msg("b", 20), msg("d", 40), msg("e", 50)]);
        assert_eq!(ids(&t), vec!["a", "b", "c", "d", "e"]);
        let times: Vec<_> = t.iter().map(|m| m.time).collect();
        assert!(times.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn history_merge_fills_missing_embeds_and_bumps_rev() {
        let mut t = Timeline::new();
        t.push(msg("a", 10));
        let rev = t.get_mut("a").unwrap().rev;
        let mut rich = history_item("a", 10, "nick1", "a");
        rich.embeds = vec![crate::poorchat::tags::Embed {
            kind: "link".into(),
            url: "https://example.com".into(),
            title: None,
            description: None,
            provider: None,
            color: None,
            image: None,
            player_url: None,
            video_url: None,
            quoted: None,
        }];
        t.merge_history(vec![Message::from_history(&rich)]);
        assert_eq!(t.len(), 1);
        let m = t.get_mut("a").unwrap();
        assert_eq!(m.embeds.len(), 1);
        assert!(m.rev > rev);
    }

    #[test]
    fn push_ignores_duplicate_id() {
        let mut t = Timeline::new();
        t.push(msg("a", 10));
        t.push(msg("a", 10));
        assert_eq!(t.len(), 1);
    }

    #[test]
    fn pending_without_id_keeps_its_place_in_merge() {
        let mut t = Timeline::new();
        let mut p = msg("x", 35);
        p.id = None;
        p.label = Some("lbl00001".into());
        p.state = MessageState::Failed;
        t.push(msg("a", 10));
        t.push(p);
        t.merge_history(vec![msg("b", 20), msg("c", 50)]);
        assert_eq!(ids(&t), vec!["a", "b", "-", "c"]);
        assert!(t.by_label_mut("lbl00001").is_some());
        assert!(t.by_label_mut("inna").is_none());
    }

    #[test]
    fn timeline_cap_2000() {
        let mut t = Timeline::new();
        for i in 0..TIMELINE_CAP + 5 {
            t.push(msg(&format!("m{i}"), i as i64));
        }
        assert_eq!(t.len(), TIMELINE_CAP);
        assert_eq!(t.oldest_id(), Some("m5"));
        // historia ponad limit też jest przycinana od najstarszych
        t.merge_history(
            (0..10)
                .map(|i| msg(&format!("n{i}"), 100_000 + i))
                .collect(),
        );
        assert_eq!(t.len(), TIMELINE_CAP);
        assert_eq!(t.oldest_id(), Some("m15"));
        // pełny bufor nie przyjmuje starszej historii
        assert_eq!(t.prepend_older(vec![msg("old", 0)]), 0);
        assert_eq!(t.len(), TIMELINE_CAP);
    }

    #[test]
    fn prepend_older_counts_and_dedupes() {
        let mut t = Timeline::new();
        t.push(msg("c", 30));
        t.push(msg("d", 40));
        let added = t.prepend_older(vec![msg("a", 10), msg("b", 20), msg("c", 30), msg("a", 10)]);
        assert_eq!(added, 2);
        assert_eq!(ids(&t), vec!["a", "b", "c", "d"]);
        assert_eq!(t.oldest_id(), Some("a"));
        assert_eq!(t.prepend_older(Vec::new()), 0);
    }

    #[test]
    fn prepend_older_fills_only_free_space_with_newest_of_batch() {
        let mut t = Timeline::new();
        for i in 0..TIMELINE_CAP - 2 {
            t.push(msg(&format!("m{i}"), 1000 + i as i64));
        }
        let added = t.prepend_older(vec![msg("o1", 1), msg("o2", 2), msg("o3", 3)]);
        assert_eq!(added, 2);
        assert_eq!(t.len(), TIMELINE_CAP);
        assert_eq!(t.oldest_id(), Some("o2"));
    }

    #[test]
    fn remove_and_remove_nick() {
        let mut t = Timeline::new();
        t.push(msg("a", 1));
        let mut other = Message::from_history(&history_item("b", 2, "Nick2", "x"));
        other.id = Some("b".into());
        t.push(other);
        t.push(msg("c", 3));
        assert!(t.remove("a"));
        assert!(!t.remove("a"));
        assert!(!t.remove("nieznana"));
        assert_eq!(t.remove_nick("nick2"), vec!["b".to_string()]);
        assert_eq!(ids(&t), vec!["c"]);
        assert!(t.get("c").is_some());
    }

    #[test]
    fn blocked_nicks_are_skipped_and_purged() {
        let mut t = Timeline::new();
        t.push(msg("a", 1));
        t.set_blocked(&["NICK1".to_string()]);
        assert!(t.is_empty());
        assert!(t.is_blocked("nick1"));
        t.push(msg("b", 2));
        t.merge_history(vec![msg("c", 3)]);
        assert_eq!(t.prepend_older(vec![msg("d", 0)]), 0);
        assert!(t.is_empty());
        t.set_blocked(&[]);
        t.push(msg("e", 4));
        assert_eq!(t.len(), 1);
    }
}
