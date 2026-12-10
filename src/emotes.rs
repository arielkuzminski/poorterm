//! Zestaw emotek kanału: lista globalna, nadpisywana przez kanałową (ta sama nazwa).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::poorchat::tags::EmoteDef;

#[derive(Default)]
pub struct EmoteSet {
    global: BTreeMap<String, EmoteDef>,
    channel: BTreeMap<String, EmoteDef>,
    /// Indeks po pierwszym znaku: nazwy posortowane od najdłuższej (do szybkiego `tokenize`).
    by_first_char: HashMap<char, Vec<String>>,
    generation: u64,
}

impl EmoteSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_global(&mut self, list: Vec<EmoteDef>) {
        self.global = list
            .into_iter()
            .filter(|e| !e.name.is_empty())
            .map(|e| (e.name.clone(), e))
            .collect();
        self.rebuild_index();
    }

    pub fn set_channel(&mut self, list: Vec<EmoteDef>) {
        self.channel = list
            .into_iter()
            .filter(|e| !e.name.is_empty())
            .map(|e| (e.name.clone(), e))
            .collect();
        self.rebuild_index();
    }

    /// `remove` usuwa kanałową emotkę o tym samym pliku; inne akcje dodają lub nadpisują.
    pub fn apply(&mut self, action: &str, def: EmoteDef) {
        if action == "remove" {
            self.channel.retain(|_, e| e.file != def.file);
        } else if !def.name.is_empty() {
            self.channel.insert(def.name.clone(), def);
        }
        self.rebuild_index();
    }

    fn rebuild_index(&mut self) {
        self.by_first_char.clear();
        let names: BTreeSet<&str> = self
            .global
            .keys()
            .chain(self.channel.keys())
            .map(String::as_str)
            .filter(|n| !n.is_empty())
            .collect();
        for name in names {
            if let Some(first) = name.chars().next() {
                self.by_first_char.entry(first).or_default().push(name.to_string());
            }
        }
        for list in self.by_first_char.values_mut() {
            list.sort_by_key(|n| std::cmp::Reverse(n.len()));
        }
        self.generation += 1;
    }

    /// Nazwy zaczynające się od `ch`, posortowane od najdłuższej.
    pub fn candidates_for(&self, ch: char) -> &[String] {
        self.by_first_char.get(&ch).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Kanałowa wygrywa z globalną.
    pub fn lookup(&self, name: &str) -> Option<&EmoteDef> {
        self.channel.get(name).or_else(|| self.global.get(name))
    }

    /// Posortowane nazwy bez duplikatów (do dopełniania klawiszem Tab).
    pub fn names(&self) -> Vec<&str> {
        let set: BTreeSet<&str> = self.global.keys().chain(self.channel.keys()).map(String::as_str).collect();
        set.into_iter().collect()
    }

    /// Rośnie przy każdej zmianie zestawu (unieważnia cache układu).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Efektywny zestaw: globalne z podmienionymi kanałowymi (do pobierania w tle).
    pub fn all(&self) -> Vec<&EmoteDef> {
        let mut merged: BTreeMap<&str, &EmoteDef> = BTreeMap::new();
        for (name, e) in &self.global {
            merged.insert(name.as_str(), e);
        }
        for (name, e) in &self.channel {
            merged.insert(name.as_str(), e);
        }
        merged.into_values().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(name: &str, file: &str) -> EmoteDef {
        EmoteDef { name: name.into(), file: file.into(), subscribers_only: false }
    }

    #[test]
    fn channel_emote_wins_over_global() {
        let mut set = EmoteSet::new();
        set.set_global(vec![def("Kappa", "global.png")]);
        set.set_channel(vec![def("Kappa", "kanal.png")]);
        assert_eq!(set.lookup("Kappa").unwrap().file, "kanal.png");
        assert_eq!(set.names(), vec!["Kappa"]);
        assert_eq!(set.all().len(), 1);
    }

    #[test]
    fn remove_action_removes_channel_emote() {
        let mut set = EmoteSet::new();
        set.set_global(vec![def("Kappa", "global.png")]);
        set.apply("add", def("Moja", "moja.png"));
        assert!(set.lookup("Moja").is_some());
        set.apply("remove", def("Inna", "moja.png"));
        assert!(set.lookup("Moja").is_none());
        assert!(set.lookup("Kappa").is_some());
    }

    #[test]
    fn generation_increments() {
        let mut set = EmoteSet::new();
        let g0 = set.generation();
        set.set_global(vec![]);
        assert!(set.generation() > g0);
        let g1 = set.generation();
        set.apply("add", def("X", "x.png"));
        assert!(set.generation() > g1);
    }
}
