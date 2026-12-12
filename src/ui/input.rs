//! Edytor jednej linii (grafemy, nie bajty ani znaki) i dopełnianie Tab nicków i emotek.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Szerokość jednego grafemu w komórkach terminala: 0–2 (klaster emoji nie jest szerszy niż 2).
fn grapheme_width(g: &str) -> usize {
    UnicodeWidthStr::width(g).min(2)
}

#[derive(Default, Debug)]
pub struct LineEditor {
    text: String,
    /// Pozycja kursora w bajtach; zawsze na granicy grafemu.
    cursor: usize,
    /// Pierwszy widoczny grafem (przewijanie poziome jest stanowe, przesuwa się tylko gdy trzeba).
    scroll_offset: usize,
}

impl LineEditor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Wstawia znak w miejscu kursora. Znak dołączający (ZWJ, wariant emoji, modyfikator skóry)
    /// scala się z poprzednim grafemem; kursor ląduje za całym grafemem.
    pub fn insert(&mut self, c: char) {
        let mut buf = [0u8; 4];
        self.insert_str(c.encode_utf8(&mut buf));
    }

    /// Wstawia tekst w miejscu kursora (wklejanie); nie interpretuje znaków sterujących.
    pub fn insert_str(&mut self, s: &str) {
        self.text.insert_str(self.cursor, s);
        self.cursor += s.len();
        self.snap_cursor_forward();
    }

    /// Po wstawce kursor może wypaść w środku klastra (np. ZWJ przed następnym emoji): przesuwamy
    /// go na koniec tego klastra.
    fn snap_cursor_forward(&mut self) {
        let mut pos = 0;
        for g in self.text.graphemes(true) {
            let end = pos + g.len();
            if self.cursor <= pos {
                break;
            }
            if self.cursor < end {
                self.cursor = end;
                break;
            }
            pos = end;
        }
    }

    fn prev_boundary(&self) -> usize {
        self.text[..self.cursor]
            .graphemes(true)
            .next_back()
            .map_or(0, |g| self.cursor - g.len())
    }

    fn next_boundary(&self) -> usize {
        self.text[self.cursor..]
            .graphemes(true)
            .next()
            .map_or(self.cursor, |g| self.cursor + g.len())
    }

    /// Backspace usuwa cały grafem przed kursorem.
    pub fn backspace(&mut self) {
        let start = self.prev_boundary();
        self.text.replace_range(start..self.cursor, "");
        self.cursor = start;
    }

    /// Delete usuwa cały grafem za kursorem.
    pub fn delete(&mut self) {
        let end = self.next_boundary();
        self.text.replace_range(self.cursor..end, "");
    }

    pub fn left(&mut self) {
        self.cursor = self.prev_boundary();
    }

    pub fn right(&mut self) {
        self.cursor = self.next_boundary();
    }

    pub fn home(&mut self) {
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.cursor = self.text.len();
    }

    /// Ctrl+W: usuwa słowo przed kursorem.
    pub fn delete_word_back(&mut self) {
        while self.text[..self.cursor].chars().next_back().is_some_and(char::is_whitespace) {
            self.backspace();
        }
        while self.text[..self.cursor].chars().next_back().is_some_and(|c| !c.is_whitespace()) {
            self.backspace();
        }
    }

    /// Zwraca tekst i czyści pole.
    pub fn take(&mut self) -> String {
        self.cursor = 0;
        self.scroll_offset = 0;
        std::mem::take(&mut self.text)
    }

    pub fn text(&self) -> String {
        self.text.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Kolumna kursora liczona szerokością grafemów (np. emoji 2, polskie litery 1).
    pub fn cursor_col(&self) -> u16 {
        self.text[..self.cursor].graphemes(true).map(grapheme_width).sum::<usize>() as u16
    }

    /// Zwraca fragment tekstu mieszczący się w `max_cols` oraz pozycję kolumny kursora względem
    /// początku tego wycinka. Okno przesuwa się tylko wtedy, gdy kursor z niego wychodzi
    /// (albo gdy po skróceniu tekstu zostaje puste miejsce z lewej).
    pub fn visible_slice(&mut self, max_cols: u16) -> (String, u16) {
        let max_cols = usize::from(max_cols.max(1));
        let graphemes: Vec<&str> = self.text.graphemes(true).collect();
        // Sumy prefiksowe szerokości: `pre[i]` to szerokość grafemów `0..i`, więc szerokość dowolnego
        // zakresu to różnica dwóch wartości, a całość jest liniowa (wklejka 100 tys. znaków).
        let mut pre: Vec<usize> = Vec::with_capacity(graphemes.len() + 1);
        pre.push(0);
        for g in &graphemes {
            pre.push(pre[pre.len() - 1] + grapheme_width(g));
        }
        let span = |from: usize, to: usize| pre[to] - pre[from];
        let mut cursor_idx = 0;
        let mut bytes = 0;
        while cursor_idx < graphemes.len() && bytes < self.cursor {
            bytes += graphemes[cursor_idx].len();
            cursor_idx += 1;
        }
        // Zostawiamy co najmniej 1 kolumnę na kursor za ostatnim znakiem.
        let limit = max_cols.saturating_sub(1);
        let mut offset = self.scroll_offset.min(graphemes.len());
        if cursor_idx < offset {
            offset = cursor_idx;
        }
        while offset < cursor_idx && span(offset, cursor_idx) > limit {
            offset += 1;
        }
        // Po skróceniu tekstu nie zostawiamy pustego miejsca z lewej, jeśli reszta się mieści.
        while offset > 0 && span(offset - 1, graphemes.len()) <= limit {
            offset -= 1;
        }
        self.scroll_offset = offset;

        let mut out = String::new();
        let mut used = 0;
        for (i, g) in graphemes.iter().enumerate().skip(offset) {
            let w = span(i, i + 1);
            if used + w > max_cols {
                break;
            }
            out.push_str(g);
            used += w;
        }
        let rel_cursor = span(offset, cursor_idx).min(limit) as u16;
        (out, rel_cursor)
    }

    fn cursor(&self) -> usize {
        self.cursor
    }

    /// Początek słowa przed kursorem (indeks bajtu).
    fn word_start(&self) -> usize {
        let mut i = self.cursor;
        while let Some(c) = self.text[..i].chars().next_back() {
            if c.is_whitespace() {
                break;
            }
            i -= c.len_utf8();
        }
        i
    }

    /// Zastępuje bajty z zakresu `start..end` tekstem; kursor ląduje za wstawką.
    fn replace(&mut self, start: usize, end: usize, with: &str) {
        self.text.replace_range(start..end, with);
        self.cursor = start + with.len();
    }
}

/// Lista podpowiedzi nad polem (gdy pasuje więcej niż jeden kandydat).
#[derive(Debug)]
struct Popup {
    /// Początek przedrostka w polu (indeks bajtu); przedrostek zostaje w polu do momentu wyboru.
    start: usize,
    matches: Vec<String>,
    idx: usize,
}

#[derive(Default, Debug)]
pub struct Completer {
    popup: Option<Popup>,
}

impl Completer {
    pub fn reset(&mut self) {
        self.popup = None;
    }

    pub fn is_open(&self) -> bool {
        self.popup.is_some()
    }

    /// Kandydaci i indeks zaznaczonego, gdy lista jest otwarta.
    pub fn popup(&self) -> Option<(&[String], usize)> {
        self.popup.as_ref().map(|p| (p.matches.as_slice(), p.idx))
    }

    /// Tab (`forward`) / Shift+Tab. Jedno dopasowanie uzupełnia od razu; kilka otwiera listę
    /// (bez wstawiania), a kolejne Tab/Shift+Tab przesuwają zaznaczenie.
    /// Nick na początku linii dostaje `: `, w środku — spację. Prefiks bez rozróżniania wielkości liter.
    pub fn complete(&mut self, ed: &mut LineEditor, candidates: &[&str], forward: bool) {
        if let Some(p) = self.popup.as_mut() {
            p.idx = step(p.idx, p.matches.len(), forward);
            return;
        }
        let start = ed.word_start();
        let prefix = ed.text[start..ed.cursor()].to_string();
        if prefix.is_empty() {
            return;
        }
        let matches = matching(&prefix, candidates);
        match matches.len() {
            0 => {}
            1 => insert_name(ed, start, &matches[0]),
            n => {
                let idx = if forward { 0 } else { n - 1 };
                self.popup = Some(Popup { start, matches, idx });
            }
        }
    }

    /// Enter przy otwartej liście: wstawia zaznaczonego kandydata i zamyka listę.
    /// Zwraca `false`, gdy listy nie ma (wtedy Enter wysyła wiadomość).
    pub fn accept(&mut self, ed: &mut LineEditor) -> bool {
        let Some(p) = self.popup.take() else {
            return false;
        };
        insert_name(ed, p.start, &p.matches[p.idx]);
        true
    }

    /// Po wpisaniu znaku przy otwartej liście przelicza dopasowania. Gdy nic nie pasuje albo
    /// przedrostek przestał być jednym słowem, lista się zamyka.
    pub fn refresh(&mut self, ed: &LineEditor, candidates: &[&str]) {
        let Some(p) = self.popup.as_ref() else {
            return;
        };
        let start = ed.word_start();
        let prefix = ed.text[start..ed.cursor()].to_string();
        if start != p.start || prefix.is_empty() {
            self.popup = None;
            return;
        }
        let matches = matching(&prefix, candidates);
        self.popup = if matches.is_empty() { None } else { Some(Popup { start, matches, idx: 0 }) };
    }
}

fn step(idx: usize, len: usize, forward: bool) -> usize {
    if forward { (idx + 1) % len } else { (idx + len - 1) % len }
}

/// Kandydaci zaczynający się od `prefix` (bez rozróżniania wielkości liter); identyczny też się liczy.
fn matching(prefix: &str, candidates: &[&str]) -> Vec<String> {
    let lower = prefix.to_lowercase();
    candidates
        .iter()
        .filter(|c| c.to_lowercase().starts_with(&lower))
        .map(|c| (*c).to_string())
        .collect()
}

/// Zamienia przedrostek od `start` do kursora na `name`, dopisując `: ` na początku linii albo spację.
fn insert_name(ed: &mut LineEditor, start: usize, name: &str) {
    let suffix = if start == 0 { ": " } else { " " };
    let end = ed.cursor();
    ed.replace(start, end, &format!("{name}{suffix}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(s: &str) -> LineEditor {
        let mut ed = LineEditor::new();
        for c in s.chars() {
            ed.insert(c);
        }
        ed
    }

    #[test]
    fn edit_with_polish_chars() {
        let mut ed = typed("żółw");
        assert_eq!(ed.cursor_col(), 4);
        ed.left();
        ed.left();
        ed.insert('ą');
        assert_eq!(ed.text(), "żóąłw");
        assert_eq!(ed.cursor_col(), 3);
        ed.backspace();
        assert_eq!(ed.text(), "żółw");
    }

    #[test]
    fn ctrl_w_deletes_word() {
        let mut ed = typed("ala ma kota");
        ed.delete_word_back();
        assert_eq!(ed.text(), "ala ma ");
        ed.delete_word_back();
        assert_eq!(ed.text(), "ala ");
    }

    #[test]
    fn tab_with_several_matches_opens_list_then_enter_inserts() {
        let mut ed = typed("Kas");
        let mut c = Completer::default();
        c.complete(&mut ed, &["Kasztan", "kasia"], true);
        // Kilka dopasowań: pole nie zmienia się, lista jest otwarta na pierwszym.
        assert_eq!(ed.text(), "Kas");
        assert_eq!(c.popup(), Some((&["Kasztan".to_string(), "kasia".to_string()][..], 0)));
        assert!(c.accept(&mut ed));
        assert_eq!(ed.text(), "Kasztan: ");
        assert!(!c.is_open());
    }

    #[test]
    fn tab_moves_highlight_in_list_and_shift_tab_back() {
        let mut ed = typed("ka");
        let mut c = Completer::default();
        let names = ["kasia", "kaja", "kamil"];
        c.complete(&mut ed, &names, true);
        c.complete(&mut ed, &names, true);
        assert_eq!(c.popup().map(|(_, i)| i), Some(1));
        c.complete(&mut ed, &names, false);
        assert_eq!(c.popup().map(|(_, i)| i), Some(0));
        c.complete(&mut ed, &names, false);
        assert!(c.accept(&mut ed));
        assert_eq!(ed.text(), "kamil: ");
    }

    #[test]
    fn typing_narrows_list_and_closes_when_nothing_matches() {
        let mut ed = typed("V");
        let mut c = Completer::default();
        let names = ["VR4Y", "VR4", "VRX", "Kasia"];
        c.complete(&mut ed, &names, true);
        assert_eq!(c.popup().map(|(m, _)| m.len()), Some(3));
        ed.insert('R');
        ed.insert('4');
        c.refresh(&ed, &names);
        assert_eq!(c.popup().map(|(m, _)| m.to_vec()), Some(vec!["VR4Y".to_string(), "VR4".to_string()]));
        ed.insert('Z');
        c.refresh(&ed, &names);
        assert!(!c.is_open());
    }

    #[test]
    fn single_match_completes_immediately() {
        let mut ed = typed("Kas");
        let mut c = Completer::default();
        c.complete(&mut ed, &["Kasztan", "Piotr"], true);
        assert_eq!(ed.text(), "Kasztan: ");
        assert!(!c.is_open());
    }

    #[test]
    fn tab_completes_emote_mid_line_with_space() {
        let mut ed = typed("hej Kap");
        let mut c = Completer::default();
        c.complete(&mut ed, &["Kappa"], true);
        assert_eq!(ed.text(), "hej Kappa ");
    }

    #[test]
    fn take_clears_and_resets_cursor() {
        let mut ed = typed("x");
        assert_eq!(ed.take(), "x");
        assert!(ed.is_empty());
        ed.insert('y');
        assert_eq!(ed.text(), "y");
    }

    #[test]
    fn visible_slice_scrolls_horizontally_around_cursor() {
        let mut ed = typed("abcdefghij");
        let (vis, col) = ed.visible_slice(5);
        assert_eq!(vis, "ghij");
        assert_eq!(col, 4);
        ed.home();
        let (vis, col) = ed.visible_slice(5);
        assert_eq!(vis, "abcde");
        assert_eq!(col, 0);
    }
    const FAMILY: &str = "👨‍👩‍👧";
    const THUMB_TONE: &str = "👍🏽";
    const HEART: &str = "❤️";

    #[test]
    fn grapheme_width_and_cursor_step() {
        for g in [FAMILY, THUMB_TONE, HEART] {
            let mut ed = typed(&format!("a{g}b"));
            assert_eq!(ed.cursor_col(), 4, "{g}: a + emoji(2) + b");
            ed.left();
            assert_eq!(ed.cursor_col(), 3);
            ed.left();
            // Jeden krok w lewo przeskakuje cały grafem, nie pojedynczy punkt kodowy.
            assert_eq!(ed.cursor_col(), 1, "{g}");
            ed.right();
            assert_eq!(ed.cursor_col(), 3);
        }
    }

    #[test]
    fn backspace_and_delete_remove_whole_grapheme() {
        for g in [FAMILY, THUMB_TONE, HEART] {
            let mut ed = typed(&format!("a{g}b"));
            ed.left();
            ed.backspace();
            assert_eq!(ed.text(), "ab", "backspace {g}");
            let mut ed = typed(&format!("a{g}b"));
            ed.home();
            ed.right();
            ed.delete();
            assert_eq!(ed.text(), "ab", "delete {g}");
        }
    }

    #[test]
    fn home_end_and_middle_insert() {
        let mut ed = typed("ab");
        ed.home();
        assert_eq!(ed.cursor_col(), 0);
        ed.insert('x');
        assert_eq!(ed.text(), "xab");
        ed.end();
        assert_eq!(ed.cursor_col(), 3);
        ed.left();
        ed.insert('y');
        assert_eq!(ed.text(), "xayb");
        ed.delete();
        assert_eq!(ed.text(), "xay");
    }

    #[test]
    fn insert_str_pastes_at_cursor() {
        let mut ed = typed("ac");
        ed.left();
        ed.insert_str("b ą");
        assert_eq!(ed.text(), "ab ąc");
        assert_eq!(ed.cursor_col(), 4);
    }

    #[test]
    fn scroll_offset_is_stateful() {
        let mut ed = typed("abcdefghij");
        // Kursor na końcu: okno 5 kolumn pokazuje końcówkę.
        assert_eq!(ed.visible_slice(5), ("ghij".to_string(), 4));
        // Ruch w lewo w obrębie okna nie przesuwa okna (kursor nie jest już przyklejony do prawej).
        ed.left();
        assert_eq!(ed.visible_slice(5), ("ghij".to_string(), 3));
        ed.left();
        ed.left();
        ed.left();
        assert_eq!(ed.visible_slice(5), ("ghij".to_string(), 0));
        // Wyjście poza lewą krawędź przesuwa okno dokładnie o jeden grafem.
        ed.left();
        assert_eq!(ed.visible_slice(5), ("fghij".to_string(), 0));
    }

    #[test]
    fn visible_slice_keeps_wide_graphemes_whole() {
        let mut ed = typed(&format!("{FAMILY}{FAMILY}{FAMILY}"));
        let (vis, col) = ed.visible_slice(5);
        assert_eq!(vis, format!("{FAMILY}{FAMILY}"));
        assert_eq!(col, 4);
    }

    #[test]
    fn completer_is_case_insensitive() {
        let mut ed = typed("ka");
        let mut c = Completer::default();
        c.complete(&mut ed, &["Kasia", "Piotr"], true);
        assert_eq!(ed.text(), "Kasia: ");
        let mut ed = typed("żó");
        c.reset();
        c.complete(&mut ed, &["Żółw", "Żaba"], true);
        assert_eq!(ed.text(), "Żółw: ");
    }

    #[test]
    fn visible_slice_is_linear_for_huge_paste() {
        let mut ed = LineEditor::new();
        ed.insert_str(&"ab ".repeat(40_000)); // 120 tys. znaków w jednej wklejce
        let started = std::time::Instant::now();
        let (vis, col) = ed.visible_slice(40);
        // Wynik: końcówka tekstu, kursor za ostatnim znakiem.
        assert_eq!(vis.chars().count(), 39);
        assert!(vis.ends_with("ab "));
        assert_eq!(col, 39);
        ed.home();
        assert_eq!(ed.visible_slice(40), ("ab ".repeat(14)[..40].to_string(), 0));
        // Wersja kwadratowa potrzebowała na to kilkunastu sekund (debug); liniowa ułamka sekundy.
        assert!(started.elapsed() < std::time::Duration::from_secs(3), "{:?}", started.elapsed());
    }

    #[test]
    fn insert_in_middle_of_cluster_snaps_cursor_forward() {
        // Kursor między dwoma emoji; wstawiony ZWJ skleja je w jeden klaster, a kursor stoi w jego środku.
        let mut ed = typed("👨👩");
        ed.left();
        ed.insert_str("\u{200D}");
        assert_eq!(ed.text(), "👨\u{200D}👩");
        ed.insert('x');
        // Kursor został przesunięty za cały klaster, więc `x` nie rozrywa go.
        assert_eq!(ed.text(), "👨\u{200D}👩x");
        assert_eq!(ed.cursor_col(), 3);
    }

    #[test]
    fn visible_slice_handles_wide_emoji_in_tiny_window() {
        for text in ["😀", "a😀", "😀a", "😀😀"] {
            for cols in 1..=2u16 {
                let mut ed = typed(text);
                for _ in 0..3 {
                    let (vis, col) = ed.visible_slice(cols);
                    assert!(UnicodeWidthStr::width(vis.as_str()) <= usize::from(cols), "{text:?}/{cols}: {vis:?}");
                    assert!(col < cols, "{text:?}/{cols}: kursor {col}");
                    ed.left();
                }
                ed.home();
                let (vis, col) = ed.visible_slice(cols);
                assert_eq!(col, 0);
                assert!(UnicodeWidthStr::width(vis.as_str()) <= usize::from(cols));
            }
        }
    }
}
