//! Edytor linii i dopełnianie klawiszem Tab.
//!
//! Kursor to przesunięcie w bajtach zawsze leżące na granicy znaku. Ruch kursora i
//! kasowanie obejmują znak razem z następującymi po nim znakami o zerowej szerokości
//! (akcenty łączące), więc nie rozrywamy skupisk wizualnych. Tekst nigdy nie zawiera
//! znaków sterujących: `\n`, `\r` i `\t` zamieniamy na spację, pozostałe sterujące
//! odrzucamy. Dzięki temu wklejenie wielu linii nie wstrzyknie komend IRC.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Normalizuje znak wejściowy: sterujące białe znaki -> spacja, inne sterujące -> `None`.
fn sanitize_char(c: char) -> Option<char> {
    match c {
        '\n' | '\r' | '\t' => Some(' '),
        c if c.is_control() => None,
        c => Some(c),
    }
}

fn sanitize(s: &str) -> String {
    s.chars().filter_map(sanitize_char).collect()
}

fn is_zero_width(c: char) -> bool {
    c.width().unwrap_or(0) == 0
}

/// Początek słowa kończącego się w `end` (po ostatnim białym znaku).
fn word_start(text: &str, end: usize) -> usize {
    let before = &text[..end];
    before
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, c)| i + c.len_utf8())
}

/// Jednoliniowy edytor tekstu.
#[derive(Debug, Default, Clone)]
pub struct LineEditor {
    text: String,
    /// Przesunięcie kursora w bajtach (granica znaku).
    cursor: usize,
}

impl LineEditor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, c: char) {
        if let Some(c) = sanitize_char(c) {
            self.text.insert(self.cursor, c);
            self.cursor += c.len_utf8();
        }
    }

    /// Wstawia ciąg (np. wklejenie), po sanityzacji.
    pub fn insert_str(&mut self, s: &str) {
        let clean = sanitize(s);
        self.text.insert_str(self.cursor, &clean);
        self.cursor += clean.len();
    }

    /// Początek skupiska kończącego się przed `pos`.
    fn prev_boundary(&self, pos: usize) -> usize {
        let mut idx = pos;
        for (i, c) in self.text[..pos].char_indices().rev() {
            idx = i;
            if !is_zero_width(c) {
                break;
            }
        }
        idx
    }

    /// Koniec skupiska zaczynającego się w `pos`.
    fn next_boundary(&self, pos: usize) -> usize {
        let mut chars = self.text[pos..].char_indices();
        if chars.next().is_none() {
            return pos;
        }
        for (i, c) in chars {
            if !is_zero_width(c) {
                return pos + i;
            }
        }
        self.text.len()
    }

    pub fn backspace(&mut self) {
        let start = self.prev_boundary(self.cursor);
        self.text.replace_range(start..self.cursor, "");
        self.cursor = start;
    }

    pub fn delete(&mut self) {
        let end = self.next_boundary(self.cursor);
        self.text.replace_range(self.cursor..end, "");
    }

    pub fn left(&mut self) {
        self.cursor = self.prev_boundary(self.cursor);
    }

    pub fn right(&mut self) {
        self.cursor = self.next_boundary(self.cursor);
    }

    pub fn home(&mut self) {
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.cursor = self.text.len();
    }

    /// Ctrl+W: kasuje spacje przed kursorem, potem poprzednie słowo.
    pub fn delete_word_back(&mut self) {
        let trimmed_len = self.text[..self.cursor]
            .trim_end_matches(char::is_whitespace)
            .len();
        let start = word_start(&self.text, trimmed_len);
        self.text.replace_range(start..self.cursor, "");
        self.cursor = start;
    }

    /// Zwraca tekst i czyści edytor.
    pub fn take(&mut self) -> String {
        self.cursor = 0;
        std::mem::take(&mut self.text)
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Kolumna kursora według szerokości `unicode-width`.
    pub fn cursor_col(&self) -> u16 {
        u16::try_from(self.text[..self.cursor].width()).unwrap_or(u16::MAX)
    }

    /// Zastępuje zakres bajtów (na granicach znaków) i ustawia kursor za wstawką.
    fn replace_range(&mut self, start: usize, end: usize, with: &str) {
        let clean = sanitize(with);
        self.text.replace_range(start..end, &clean);
        self.cursor = start + clean.len();
    }
}

/// Stan trwającego cyklu dopełniania.
#[derive(Debug, Clone)]
struct Cycle {
    /// Początek zastępowanego zakresu (bajty).
    start: usize,
    /// Koniec wstawionego tekstu (bajty) — tu musi stać kursor, by kontynuować cykl.
    end: usize,
    /// Gotowe zamienniki (kandydat + sufiks).
    replacements: Vec<String>,
    idx: usize,
}

/// Dopełnianie Tab: nicki, potem emotki. Kolejne wywołania krążą po dopasowaniach.
#[derive(Debug, Default, Clone)]
pub struct Completer {
    cycle: Option<Cycle>,
}

impl Completer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Dopełnia, traktując wszystkich kandydatów jak nicki (": " na początku linii).
    pub fn complete(&mut self, ed: &mut LineEditor, candidates: &[&str], forward: bool) {
        self.complete_split(ed, candidates, candidates.len(), forward);
    }

    /// Jak `complete`, ale tylko pierwsze `nick_count` kandydatów to nicki; emotki
    /// (reszta) na początku linii dostają spację zamiast ": ".
    pub fn complete_split(
        &mut self,
        ed: &mut LineEditor,
        candidates: &[&str],
        nick_count: usize,
        forward: bool,
    ) {
        if let Some(c) = &mut self.cycle {
            let current = &c.replacements[c.idx];
            let valid = ed.cursor == c.end && ed.text.get(c.start..c.end) == Some(current.as_str());
            if valid {
                let n = c.replacements.len();
                c.idx = if forward {
                    (c.idx + 1) % n
                } else {
                    (c.idx + n - 1) % n
                };
                let rep = c.replacements[c.idx].clone();
                ed.replace_range(c.start, c.end, &rep);
                c.end = ed.cursor;
                return;
            }
        }
        self.cycle = None;

        let start = word_start(&ed.text, ed.cursor);
        let prefix = &ed.text[start..ed.cursor];
        if prefix.is_empty() {
            return;
        }
        let at_line_start = start == 0;
        let lower = prefix.to_lowercase();
        let mut replacements: Vec<String> = Vec::new();
        for (i, cand) in candidates.iter().enumerate() {
            if !cand.to_lowercase().starts_with(&lower) {
                continue;
            }
            let suffix = if at_line_start && i < nick_count {
                ": "
            } else {
                " "
            };
            let rep = format!("{cand}{suffix}");
            if !replacements.contains(&rep) {
                replacements.push(rep);
            }
        }
        if replacements.is_empty() {
            return;
        }
        let idx = if forward { 0 } else { replacements.len() - 1 };
        let end_old = ed.cursor;
        ed.replace_range(start, end_old, &replacements[idx].clone());
        self.cycle = Some(Cycle {
            start,
            end: ed.cursor,
            replacements,
            idx,
        });
    }

    /// Przerywa cykl (wołać po każdym innym klawiszu niż Tab).
    pub fn reset(&mut self) {
        self.cycle = None;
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
        let mut ed = typed("żółć");
        assert_eq!(ed.cursor_col(), 4);
        ed.left();
        ed.left();
        assert_eq!(ed.cursor_col(), 2);
        ed.backspace();
        assert_eq!(ed.text(), "żłć");
        ed.delete();
        assert_eq!(ed.text(), "żć");
        ed.home();
        ed.right();
        assert_eq!(ed.cursor_col(), 1);
        ed.end();
        ed.insert('ą');
        assert_eq!(ed.text(), "żćą");
    }

    #[test]
    fn wide_and_combining_chars() {
        let mut ed = typed("a漢");
        assert_eq!(ed.cursor_col(), 3);
        ed.left();
        assert_eq!(ed.cursor_col(), 1);
        let mut ed2 = typed("e\u{301}x");
        ed2.left();
        ed2.left(); // przeskakuje całe skupisko e + akcent
        assert_eq!(ed2.cursor_col(), 0);
        ed2.right();
        ed2.backspace();
        assert_eq!(ed2.text(), "x");
        // brak paniki na brzegach
        let mut e = LineEditor::new();
        e.left();
        e.right();
        e.backspace();
        e.delete();
        e.delete_word_back();
    }

    #[test]
    fn ctrl_w_deletes_word() {
        let mut ed = typed("ala ma  kota");
        ed.delete_word_back();
        assert_eq!(ed.text(), "ala ma  ");
        ed.delete_word_back();
        assert_eq!(ed.text(), "ala ");
        ed.delete_word_back();
        assert_eq!(ed.text(), "");
    }

    #[test]
    fn newlines_never_reach_output() {
        let mut ed = LineEditor::new();
        ed.insert_str("a\r\nPRIVMSG x :y\n\u{7}b");
        ed.insert('\n');
        ed.insert('\r');
        let out = ed.take();
        assert!(!out.contains('\r') && !out.contains('\n') && !out.contains('\u{7}'));
        assert_eq!(out, "a  PRIVMSG x :y b  ");
        assert_eq!(ed.text(), "");
        assert_eq!(ed.cursor_col(), 0);
    }

    #[test]
    fn tab_completes_nick_with_colon_at_start() {
        let mut ed = typed("kas");
        let mut c = Completer::new();
        c.complete(&mut ed, &["Kasia", "Marek"], true);
        assert_eq!(ed.text(), "Kasia: ");
        assert_eq!(ed.cursor_col(), 7);
    }

    #[test]
    fn tab_cycles_and_shift_tab_back() {
        let mut ed = typed("ma");
        let mut c = Completer::new();
        let cands = ["Marek", "Mati", "Maja"];
        c.complete(&mut ed, &cands, true);
        assert_eq!(ed.text(), "Marek: ");
        c.complete(&mut ed, &cands, true);
        assert_eq!(ed.text(), "Mati: ");
        c.complete(&mut ed, &cands, true);
        c.complete(&mut ed, &cands, true);
        assert_eq!(ed.text(), "Marek: ");
        c.complete(&mut ed, &cands, false);
        assert_eq!(ed.text(), "Maja: ");
        c.reset();
        let mut ed = typed("x ma");
        c.complete(&mut ed, &cands, false);
        assert_eq!(ed.text(), "x Maja ");
    }

    #[test]
    fn tab_completes_emote_mid_line_with_space() {
        let mut ed = typed("hej kap");
        let mut c = Completer::new();
        c.complete(&mut ed, &["Kasia", "Kappa"], true);
        assert_eq!(ed.text(), "hej Kappa ");
    }

    #[test]
    fn emote_at_line_start_gets_space_when_split() {
        let mut ed = typed("kap");
        let mut c = Completer::new();
        c.complete_split(&mut ed, &["Kasia", "Kappa"], 1, true);
        assert_eq!(ed.text(), "Kappa ");
    }

    #[test]
    fn no_match_or_empty_prefix_changes_nothing() {
        let mut c = Completer::new();
        let mut ed = typed("zzz");
        c.complete(&mut ed, &["Kasia"], true);
        assert_eq!(ed.text(), "zzz");
        let mut ed = typed("hej ");
        c.complete(&mut ed, &["Kasia"], true);
        assert_eq!(ed.text(), "hej ");
    }

    #[test]
    fn editing_between_tabs_restarts_cycle() {
        let mut ed = typed("ma");
        let mut c = Completer::new();
        let cands = ["Marek", "Mati"];
        c.complete(&mut ed, &cands, true);
        ed.insert('x');
        c.complete(&mut ed, &cands, true);
        assert_eq!(ed.text(), "Marek: x");
    }
}
