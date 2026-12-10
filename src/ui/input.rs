//! Edytor jednej linii (znaki, nie bajty) i dopełnianie Tab nicków i emotek.

use unicode_width::UnicodeWidthChar;

#[derive(Default, Debug)]
pub struct LineEditor {
    chars: Vec<char>,
    cursor: usize,
}

impl LineEditor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, c: char) {
        self.chars.insert(self.cursor, c);
        self.cursor += 1;
    }

    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.chars.remove(self.cursor);
        }
    }

    pub fn delete(&mut self) {
        if self.cursor < self.chars.len() {
            self.chars.remove(self.cursor);
        }
    }

    pub fn left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.chars.len());
    }

    pub fn home(&mut self) {
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.cursor = self.chars.len();
    }

    /// Ctrl+W: usuwa słowo przed kursorem.
    pub fn delete_word_back(&mut self) {
        while self.cursor > 0 && self.chars[self.cursor - 1].is_whitespace() {
            self.backspace();
        }
        while self.cursor > 0 && !self.chars[self.cursor - 1].is_whitespace() {
            self.backspace();
        }
    }

    /// Zwraca tekst i czyści pole.
    pub fn take(&mut self) -> String {
        self.cursor = 0;
        std::mem::take(&mut self.chars).into_iter().collect()
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    /// Kolumna kursora liczona szerokością znaków (np. emoji 2, polskie litery 1).
    pub fn cursor_col(&self) -> u16 {
        self.chars[..self.cursor]
            .iter()
            .map(|c| UnicodeWidthChar::width(*c).unwrap_or(0) as u16)
            .sum()
    }

    /// Zwraca fragment tekstu mieszczący się w `max_cols` z przewijaniem poziomym wokół kursora
    /// oraz pozycję kolumny kursora względem początku tego wycinka.
    pub fn visible_slice(&self, max_cols: u16) -> (String, u16) {
        let max_cols = usize::from(max_cols.max(1));
        let widths: Vec<usize> = self
            .chars
            .iter()
            .map(|c| UnicodeWidthChar::width(*c).unwrap_or(0))
            .collect();
        let cursor_w: usize = widths[..self.cursor].iter().sum();
        // Zostawiamy co najmniej 1 kolumnę na kursor za ostatnim znakiem.
        let mut start = 0;
        let mut skipped_w = 0;
        let limit = max_cols.saturating_sub(1);
        while start < self.cursor && cursor_w - skipped_w > limit {
            skipped_w += widths[start];
            start += 1;
        }
        let mut out = String::new();
        let mut used = 0;
        for (&ch, &w) in self.chars[start..].iter().zip(&widths[start..]) {
            if used + w > max_cols {
                break;
            }
            out.push(ch);
            used += w;
        }
        let rel_cursor = (cursor_w - skipped_w).min(limit) as u16;
        (out, rel_cursor)
    }

    fn cursor(&self) -> usize {
        self.cursor
    }

    /// Początek słowa przed kursorem.
    fn word_start(&self) -> usize {
        let mut i = self.cursor;
        while i > 0 && !self.chars[i - 1].is_whitespace() {
            i -= 1;
        }
        i
    }

    /// Zastępuje znaki z zakresu `start..end` tekstem; kursor ląduje za wstawką.
    fn replace(&mut self, start: usize, end: usize, with: &str) {
        self.chars.splice(start..end, with.chars());
        self.cursor = start + with.chars().count();
    }
}

#[derive(Debug)]
struct Active {
    start: usize,
    matches: Vec<String>,
    idx: usize,
    inserted_len: usize,
}

#[derive(Default, Debug)]
pub struct Completer {
    active: Option<Active>,
}

impl Completer {
    pub fn reset(&mut self) {
        self.active = None;
    }

    /// Tab (`forward`) / Shift+Tab. Kolejne naciśnięcia krążą po dopasowaniach.
    /// Nick na początku linii dostaje `: `, w środku — spację.
    pub fn complete(&mut self, ed: &mut LineEditor, candidates: &[&str], forward: bool) {
        // Kontynuacja cyklu: kursor wciąż stoi za ostatnią wstawką.
        if let Some(act) = self.active.as_mut()
            && ed.cursor() == act.start + act.inserted_len
            && !act.matches.is_empty()
        {
            let n = act.matches.len();
            act.idx = if forward { (act.idx + 1) % n } else { (act.idx + n - 1) % n };
            let suffix = if act.start == 0 { ": " } else { " " };
            let with = format!("{}{suffix}", act.matches[act.idx]);
            let start = act.start;
            let end = start + act.inserted_len;
            act.inserted_len = with.chars().count();
            ed.replace(start, end, &with);
            return;
        }
        self.active = None;

        let start = ed.word_start();
        let prefix: String = ed.chars[start..ed.cursor()].iter().collect();
        if prefix.is_empty() {
            return;
        }
        let matches: Vec<String> = candidates
            .iter()
            .filter(|c| c.starts_with(&prefix) && c.len() > prefix.len())
            .map(|c| (*c).to_string())
            .collect();
        if matches.is_empty() {
            return;
        }
        let idx = if forward { 0 } else { matches.len() - 1 };
        let suffix = if start == 0 { ": " } else { " " };
        let with = format!("{}{suffix}", matches[idx]);
        let end = ed.cursor();
        let inserted_len = with.chars().count();
        ed.replace(start, end, &with);
        self.active = Some(Active { start, matches, idx, inserted_len });
    }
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
    fn tab_completes_nick_with_colon_at_start() {
        let mut ed = typed("Kas");
        let mut c = Completer::default();
        c.complete(&mut ed, &["Kasztan", "kasia"], true);
        assert_eq!(ed.text(), "Kasztan: ");
    }

    #[test]
    fn tab_cycles_and_shift_tab_back() {
        let mut ed = typed("ka");
        let mut c = Completer::default();
        let names = ["kasia", "kaja", "kamil"];
        c.complete(&mut ed, &names, true);
        assert_eq!(ed.text(), "kasia: ");
        // Kursor stoi za wstawką, więc kolejny Tab idzie dalej.
        c.complete(&mut ed, &names, true);
        assert_eq!(ed.text(), "kaja: ");
        c.complete(&mut ed, &names, false);
        assert_eq!(ed.text(), "kasia: ");
        c.complete(&mut ed, &names, false);
        assert_eq!(ed.text(), "kamil: ");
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
}
