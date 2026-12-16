//! Oś czasu kanału: najwyżej `TIMELINE_CAP` wiadomości, bez duplikatów po `id`.

use std::collections::VecDeque;

use super::message::Message;

pub const TIMELINE_CAP: usize = 2000;

#[derive(Default)]
pub struct Timeline {
    items: VecDeque<Message>,
    /// Licznik zmian strukturalnych (dodanie, usunięcie, przycięcie, scalenie, dostęp mutujący).
    changes: u64,
}

impl Timeline {
    pub fn new() -> Self {
        Self::default()
    }

    /// Znacznik zawartości osi czasu: zmienia się po każdej mutacji (także po przycięciu przy
    /// limicie, gdy długość i `rev` wiadomości zostają te same) oraz po każdym `touch()` na
    /// wiadomości, również pobranej przez `iter_mut`. Służy tylko do porównania z poprzednią
    /// wartością (cache układu); nie jest ściśle monotoniczny po przepełnieniu licznika.
    pub fn revision(&self) -> u64 {
        let msg_revs = self.items.iter().fold(0u64, |acc, m| acc.wrapping_add(m.rev));
        self.changes.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(msg_revs)
    }

    fn bump(&mut self) {
        self.changes = self.changes.wrapping_add(1);
    }

    /// Dopisuje wiadomość na koniec; najstarsze ponad limit są usuwane.
    pub fn push(&mut self, m: Message) {
        self.items.push_back(m);
        self.bump();
        self.trim();
    }

    fn trim(&mut self) {
        while self.items.len() > TIMELINE_CAP {
            self.items.pop_front();
            self.bump();
        }
    }

    fn contains_id(&self, id: &str) -> bool {
        self.items.iter().any(|m| m.id.as_deref() == Some(id))
    }

    /// Scala historię z REST z tym, co już jest (IRC). Duplikaty po `id` są pomijane,
    /// porządek wg czasu, limit zachowuje najnowsze.
    pub fn merge_history(&mut self, items: Vec<Message>) {
        for m in items {
            let dup = m.id.as_deref().is_some_and(|id| self.contains_id(id));
            if !dup {
                self.items.push_back(m);
            }
        }
        let mut v: Vec<Message> = std::mem::take(&mut self.items).into();
        v.sort_by_key(|m| m.time);
        self.items = v.into();
        self.bump();
        self.trim();
    }

    /// Dokłada starsze wiadomości na początek bez usuwania najnowszych na końcu.
    /// Zwraca liczbę faktycznie dodanych.
    pub fn prepend_older(&mut self, items: Vec<Message>) -> usize {
        let room = TIMELINE_CAP.saturating_sub(self.items.len());
        if room == 0 {
            return 0;
        }
        let mut fresh: Vec<Message> = items
            .into_iter()
            .filter(|m| !m.id.as_deref().is_some_and(|id| self.contains_id(id)))
            .collect();
        fresh.sort_by_key(|m| m.time);
        // Jeśli przekracza wolne miejsce, zachowujemy najnowsze z paczki starszych (styka się z górą).
        if fresh.len() > room {
            let drop_count = fresh.len() - room;
            fresh.drain(..drop_count);
        }
        let added = fresh.len();
        if added > 0 {
            self.bump();
        }
        for m in fresh.into_iter().rev() {
            self.items.push_front(m);
        }
        added
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Message> {
        self.bump();
        self.items.iter_mut().find(|m| m.id.as_deref() == Some(id))
    }

    pub fn by_label_mut(&mut self, label: &str) -> Option<&mut Message> {
        self.bump();
        self.items.iter_mut().find(|m| m.label.as_deref() == Some(label))
    }

    pub fn get(&self, id: &str) -> Option<&Message> {
        self.items.iter().find(|m| m.id.as_deref() == Some(id))
    }

    /// Usuwa wiadomość o `id`; `true`, gdy coś usunięto.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|m| m.id.as_deref() != Some(id));
        if self.items.len() != before {
            self.bump();
        }
        self.items.len() != before
    }

    /// Usuwa wszystkie wiadomości danego nicka (bez rozróżniania wielkości liter, jak `users`).
    /// Zwraca liczbę usuniętych.
    pub fn remove_nick(&mut self, nick: &str) -> usize {
        let before = self.items.len();
        self.items.retain(|m| !crate::text::nick_eq(&m.nick, nick));
        if self.items.len() != before {
            self.bump();
        }
        before - self.items.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Message> {
        self.items.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Message> {
        self.items.iter_mut()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// `id` najstarszej wiadomości z identyfikatorem (punkt startowy dla starszej historii).
    pub fn oldest_id(&self) -> Option<&str> {
        self.items.iter().find_map(|m| m.id.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn msg(id: &str, secs: i64) -> Message {
        let mut m = crate::model::message::Message::from_history(&crate::api::HistoryItem {
            id: id.into(),
            is_notice: false,
            text: "t".into(),
            nick: Some("n".into()),
            user_id: None,
            color: None,
            user_status: String::new(),
            created_at: chrono::Utc.timestamp_opt(secs, 0).unwrap(),
            reply_to: None,
            reply: None,
            subscription: None,
            gifter: None,
            attachments: vec![],
            embeds: vec![],
            score: None,
            votes: vec![],
        });
        m.touch();
        m
    }

    #[test]
    fn history_merge_dedupes() {
        let mut t = Timeline::new();
        t.push(msg("a", 10));
        t.push(msg("b", 20));
        t.merge_history(vec![msg("b", 20), msg("c", 30), msg("0", 5)]);
        let ids: Vec<&str> = t.iter().filter_map(|m| m.id.as_deref()).collect();
        assert_eq!(ids, vec!["0", "a", "b", "c"]);
    }

    #[test]
    fn timeline_cap_2000() {
        let mut t = Timeline::new();
        for i in 0..2010 {
            t.push(msg(&format!("m{i}"), i));
        }
        assert_eq!(t.len(), TIMELINE_CAP);
        assert_eq!(t.oldest_id(), Some("m10"));
    }

    #[test]
    fn prepend_older_skips_duplicates() {
        let mut t = Timeline::new();
        t.push(msg("b", 20));
        let added = t.prepend_older(vec![msg("a", 10), msg("b", 20)]);
        assert_eq!(added, 1);
        assert_eq!(t.oldest_id(), Some("a"));
    }

    #[test]
    fn prepend_older_at_cap_preserves_newest() {
        let mut t = Timeline::new();
        for i in 0..TIMELINE_CAP {
            t.push(msg(&format!("m{i}"), i as i64 + 100));
        }
        assert_eq!(t.prepend_older(vec![msg("old", 1)]), 0);
        assert_eq!(t.len(), TIMELINE_CAP);
        assert_eq!(t.iter().last().and_then(|m| m.id.as_deref()), Some("m1999"));
    }


    #[test]
    fn revision_changes_on_every_mutation() {
        let mut t = Timeline::new();
        let mut seen = vec![t.revision()];
        let mut check = |t: &Timeline, what: &str| {
            let r = t.revision();
            assert!(!seen.contains(&r), "{what}: rewizja się nie zmieniła");
            seen.push(r);
        };
        t.push(msg("a", 10));
        check(&t, "push");
        t.push(msg("b", 20));
        check(&t, "push 2");
        t.merge_history(vec![msg("c", 30)]);
        check(&t, "merge_history");
        t.prepend_older(vec![msg("0", 1)]);
        check(&t, "prepend_older");
        t.get_mut("a").unwrap().touch();
        check(&t, "get_mut + touch");
        for m in t.iter_mut() {
            m.touch();
        }
        check(&t, "iter_mut + touch");
        assert!(t.remove("c"));
        check(&t, "remove");
        t.remove_nick("n");
        check(&t, "remove_nick");
    }

    #[test]
    fn revision_changes_when_cap_trims_oldest() {
        let mut t = Timeline::new();
        for i in 0..TIMELINE_CAP {
            let mut m = msg(&format!("m{i}"), i as i64);
            m.rev = 0;
            t.push(m);
        }
        let before = t.revision();
        let mut m = msg("nowa", 99_999);
        m.rev = 0;
        t.push(m);
        assert_eq!(t.len(), TIMELINE_CAP);
        assert_ne!(t.revision(), before);
    }

    #[test]
    fn revision_is_stable_without_mutation() {
        let mut t = Timeline::new();
        t.push(msg("a", 1));
        assert_eq!(t.revision(), t.revision());
    }

    #[test]
    fn remove_nick_counts() {
        let mut t = Timeline::new();
        t.push(msg("a", 1));
        t.push(msg("b", 2));
        assert_eq!(t.remove_nick("n"), 2);
        assert!(t.is_empty());
        t.push(msg("c", 3));
        assert_eq!(t.remove_nick("N"), 1, "wielkość liter nie ma znaczenia");
    }
}
