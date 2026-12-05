//! Zestaw emotek kanału (kanałowe wygrywają z globalnymi).
use crate::poorchat::tags::EmoteDef;

use std::collections::HashMap;

/// Emotki globalne i kanałowe; wyszukiwanie po dokładnej nazwie (wielkość liter ma znaczenie).
#[derive(Debug, Default)]
pub struct EmoteSet {
    global: HashMap<String, EmoteDef>,
    channel: HashMap<String, EmoteDef>,
    generation: u64,
    max_name_len: usize,
}

impl EmoteSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_global(&mut self, list: Vec<EmoteDef>) {
        self.global = list.into_iter().map(|e| (e.name.clone(), e)).collect();
        self.changed();
    }

    pub fn set_channel(&mut self, list: Vec<EmoteDef>) {
        self.channel = list.into_iter().map(|e| (e.name.clone(), e)).collect();
        self.changed();
    }

    /// `"remove"` usuwa emotkę kanałową po `file`; każda inna akcja dodaje lub nadpisuje.
    pub fn apply(&mut self, action: &str, def: EmoteDef) {
        if action == "remove" {
            self.channel.retain(|_, e| e.file != def.file);
        } else {
            self.channel.insert(def.name.clone(), def);
        }
        self.changed();
    }

    /// Kanałowa wygrywa z globalną.
    pub fn lookup(&self, name: &str) -> Option<&EmoteDef> {
        self.channel.get(name).or_else(|| self.global.get(name))
    }

    /// Posortowane nazwy bez duplikatów (do podpowiedzi Tab).
    pub fn names(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self
            .channel
            .keys()
            .chain(self.global.keys())
            .map(String::as_str)
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Rośnie przy każdej zmianie zestawu.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Efektywny zestaw (kanałowe przesłaniają globalne), posortowany po nazwie.
    pub fn all(&self) -> Vec<&EmoteDef> {
        let mut v: Vec<&EmoteDef> = self.channel.values().collect();
        v.extend(
            self.global
                .values()
                .filter(|e| !self.channel.contains_key(&e.name)),
        );
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    }

    /// Długość (w bajtach) najdłuższej nazwy; ogranicza koszt dopasowania w tekście.
    pub fn max_name_len(&self) -> usize {
        self.max_name_len
    }

    fn changed(&mut self) {
        self.generation += 1;
        self.max_name_len = self
            .channel
            .keys()
            .chain(self.global.keys())
            .map(String::len)
            .max()
            .unwrap_or(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(name: &str, file: &str) -> EmoteDef {
        EmoteDef {
            name: name.into(),
            file: file.into(),
            subscribers_only: false,
        }
    }

    #[test]
    fn channel_emote_wins_over_global() {
        let mut s = EmoteSet::new();
        s.set_global(vec![def("Kappa", "global.webp"), def("Pog", "pog.webp")]);
        s.set_channel(vec![def("Kappa", "chan.webp")]);
        assert_eq!(s.lookup("Kappa").unwrap().file, "chan.webp");
        assert_eq!(s.lookup("Pog").unwrap().file, "pog.webp");
        assert_eq!(s.names(), vec!["Kappa", "Pog"]);
        let all = s.all();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].file, "chan.webp");
    }

    #[test]
    fn remove_action_removes_channel_emote() {
        let mut s = EmoteSet::new();
        s.set_global(vec![def("Kappa", "global.webp")]);
        s.apply("add", def("Kappa", "chan.webp"));
        assert_eq!(s.lookup("Kappa").unwrap().file, "chan.webp");
        s.apply("remove", def("Kappa", "chan.webp"));
        assert_eq!(s.lookup("Kappa").unwrap().file, "global.webp");
        s.apply("remove", def("Nieistnieje", "x.webp"));
        assert!(s.lookup("Nieistnieje").is_none());
    }

    #[test]
    fn generation_increments() {
        let mut s = EmoteSet::new();
        let g0 = s.generation();
        s.set_global(vec![]);
        let g1 = s.generation();
        s.set_channel(vec![]);
        let g2 = s.generation();
        s.apply("add", def("a", "a.webp"));
        let g3 = s.generation();
        s.apply("remove", def("a", "a.webp"));
        assert!(g0 < g1 && g1 < g2 && g2 < g3 && g3 < s.generation());
    }
}
