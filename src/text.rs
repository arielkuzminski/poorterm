//! Tekst wiadomości: kody formatowania IRC, adresy, dopasowanie emotek (research 03, 04).

use crate::emotes::EmoteSet;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub monospace: bool,
    pub fg: Option<u8>,
    pub bg: Option<u8>,
    pub spoiler: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text { text: String, style: TextStyle },
    Emote { name: String, file: String, style: TextStyle },
    Url { url: String, style: TextStyle },
}

/// Kolor IRC `14,14` oznacza spoiler (tekst ukryty kolorem tła).
const SPOILER_COLOR: u8 = 14;

/// Znaki sterujące kierunkiem tekstu (bidi) i separatory linii/akapitu: mogą zmienić
/// kolejność wyświetlania albo złamać układ, więc nie trafiają na ekran.
fn is_bidi_or_separator(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}')
}

/// Usuwa znaki sterujące (w tym ESC/BEL/C1 i bidi) z metadanych wyświetlanych w terminalu.
pub fn strip_controls(s: &str) -> String {
    s.chars()
        .map(|c| if matches!(c, '\n' | '\r' | '\t') { ' ' } else { c })
        .filter(|c| !c.is_control() && !is_bidi_or_separator(*c))
        .collect()
}

/// Treść paniki bez znaków sterujących i krótka (trafia na ekran).
pub fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    let raw = payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_default();
    strip_controls(&raw).chars().take(120).collect()
}

/// Wykonuje `f`; panikę zamienia w `Err` z krótką, bezpieczną treścią (wątki robocze nie mogą
/// ginąć po cichu, bo hook paniki w wątkach pobocznych niczego nie wypisuje).
pub fn catch_panic<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|p| panic_message(p.as_ref()))
}

/// Tekst bez kodów formatowania IRC i znaków sterujących, w jednej linii (do paska odpowiedzi,
/// cytatów). Kody kolorów nie zostawiają cyfr.
pub fn plain_text(s: &str) -> String {
    let joined: String = parse_irc_formatting(s).into_iter().map(|(t, _)| t).collect();
    strip_controls(&joined)
}

/// Porównanie nicków bez rozróżniania wielkości liter (Unicode), używane wszędzie jednakowo.
pub fn nick_eq(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// Końcowe znaki interpunkcji nie należą do adresu: `.` `,` `;` `:` `!` `?` oraz `)` bez
/// pasującego `(` w środku adresu.
pub fn trim_url_end(url: &str) -> &str {
    let mut end = url.len();
    while let Some(c) = url[..end].chars().next_back() {
        let strip = match c {
            '.' | ',' | ';' | '!' | '?' => true,
            ')' => url[..end].matches(')').count() > url[..end].matches('(').count(),
            _ => false,
        };
        if !strip {
            break;
        }
        end -= c.len_utf8();
    }
    &url[..end]
}

/// Adresy z tekstu wiadomości w kolejności wyświetlania, tak jak je widzi `tokenize`.
pub fn urls_in_text(s: &str) -> Vec<String> {
    tokenize(s, &EmoteSet::new())
        .into_iter()
        .filter_map(|t| match t {
            Inline::Url { url, .. } => Some(url),
            _ => None,
        })
        .collect()
}

/// Dzieli tekst na fragmenty o jednakowym stylu. Obsługuje `\x02` (pogrubienie),
/// `\x1d` (kursywa), `\x1f` (podkreślenie), `\x1e` (przekreślenie), `\x11` (monospace),
/// `\x03fg[,bg]` (kolor) i `\x0f` (reset). Pozostałe znaki sterujące (poza `\n`) są usuwane.
pub fn parse_irc_formatting(s: &str) -> Vec<(String, TextStyle)> {
    let mut out: Vec<(String, TextStyle)> = Vec::new();
    let mut style = TextStyle::default();
    let mut buf = String::new();
    let mut chars = s.chars().peekable();

    let flush = |buf: &mut String, out: &mut Vec<(String, TextStyle)>, style: TextStyle| {
        if !buf.is_empty() {
            out.push((std::mem::take(buf), style));
        }
    };

    while let Some(c) = chars.next() {
        match c {
            '\x02' | '\x1d' | '\x1f' | '\x1e' | '\x11' | '\x0f' => {
                flush(&mut buf, &mut out, style);
                match c {
                    '\x02' => style.bold = !style.bold,
                    '\x1d' => style.italic = !style.italic,
                    '\x1f' => style.underline = !style.underline,
                    '\x1e' => style.strikethrough = !style.strikethrough,
                    '\x11' => style.monospace = !style.monospace,
                    _ => style = TextStyle::default(),
                }
            }
            '\x03' => {
                flush(&mut buf, &mut out, style);
                let fg = take_digits(&mut chars);
                let bg = if fg.is_some() && chars.peek() == Some(&',') {
                    chars.next();
                    take_digits(&mut chars)
                } else {
                    None
                };
                style.fg = fg;
                style.bg = bg;
                style.spoiler = fg == Some(SPOILER_COLOR) && bg == Some(SPOILER_COLOR);
            }
            '\n' => buf.push('\n'),
            '\t' => buf.push(' '),
            other if other.is_control() || is_bidi_or_separator(other) => {}
            other => buf.push(other),
        }
    }
    flush(&mut buf, &mut out, style);
    out
}

/// Do dwóch cyfr koloru; brak cyfr = `None` (reset koloru).
fn take_digits(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<u8> {
    let mut value: Option<u8> = None;
    for _ in 0..2 {
        match chars.peek().and_then(|c| c.to_digit(10)) {
            Some(d) => {
                value = Some(value.unwrap_or(0) * 10 + d as u8);
                chars.next();
            }
            None => break,
        }
    }
    value
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
}

/// Dzieli tekst na fragmenty tekstowe, adresy i emotki. Najdłuższa nazwa wygrywa,
/// wielkość liter ma znaczenie, emotka musi być otoczona znakami niebędącymi literą/cyfrą.
pub fn tokenize(s: &str, emotes: &EmoteSet) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    // Stan przechodzi przez granice segmentów formatowania: `a\x02Kappa` to wciąż jedno słowo.
    let mut in_code = false;
    let mut carry: Option<char> = None;

    for (segment, style) in parse_irc_formatting(s) {
        let mut plain = String::new();
        let mut i = 0;
        let bytes = segment.as_str();
        while i < bytes.len() {
            let rest = &bytes[i..];
            let prev = bytes[..i].chars().next_back().or(carry);
            let at_word_start = prev.is_none_or(|p| !is_word_char(p));
            let ch = rest.chars().next().unwrap_or('\0');

            if ch == '`' {
                in_code = !in_code;
                plain.push(ch);
                i += ch.len_utf8();
                continue;
            }
            if !in_code && at_word_start && (rest.starts_with("http://") || rest.starts_with("https://")) {
                let raw_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                let url = trim_url_end(&rest[..raw_end]);
                // Sam schemat (po przycięciu) nie jest adresem.
                if url.len() > "https://".len() || (url.len() > "http://".len() && url.starts_with("http://")) {
                    flush_text(&mut plain, style, &mut out);
                    out.push(Inline::Url { url: url.to_string(), style });
                    i += url.len();
                    continue;
                }
            }
            if !in_code && at_word_start {
                let hit = emotes.candidates_for(ch).iter().find(|name| {
                    rest.starts_with(name.as_str())
                        && rest[name.len()..].chars().next().is_none_or(|c| !is_word_char(c))
                });
                if let Some(name) = hit {
                    let file = emotes.lookup(name).map(|e| e.file.clone()).unwrap_or_default();
                    flush_text(&mut plain, style, &mut out);
                    out.push(Inline::Emote { name: name.clone(), file, style });
                    i += name.len();
                    continue;
                }
            }
            plain.push(ch);
            i += ch.len_utf8();
        }
        flush_text(&mut plain, style, &mut out);
        carry = segment.chars().next_back().or(carry);
    }
    out
}

fn flush_text(plain: &mut String, style: TextStyle, out: &mut Vec<Inline>) {
    if !plain.is_empty() {
        out.push(Inline::Text { text: std::mem::take(plain), style });
    }
}

/// Kolory mIRC 0–15 oraz rozszerzona paleta 6×6×6 dla kodów 16–98 (i dalej do 231).
pub fn irc_color_rgb(code: u8) -> (u8, u8, u8) {
    const BASE: [(u8, u8, u8); 16] = [
        (0xFF, 0xFF, 0xFF), (0x00, 0x00, 0x00), (0x00, 0x00, 0x7F), (0x00, 0x93, 0x00),
        (0xFF, 0x00, 0x00), (0x7F, 0x00, 0x00), (0x9C, 0x00, 0x9C), (0xFC, 0x7F, 0x00),
        (0xFF, 0xFF, 0x00), (0x00, 0xFC, 0x00), (0x00, 0x93, 0x93), (0x00, 0xFF, 0xFF),
        (0x00, 0x00, 0xFC), (0xFF, 0x00, 0xFF), (0x7F, 0x7F, 0x7F), (0xD2, 0xD2, 0xD2),
    ];
    const LEVELS: [u8; 6] = [0x00, 0x5F, 0x87, 0xAF, 0xD7, 0xFF];
    if (code as usize) < BASE.len() {
        return BASE[code as usize];
    }
    let n = code.saturating_sub(16);
    let r = LEVELS[(n / 36 % 6) as usize];
    let g = LEVELS[(n / 6 % 6) as usize];
    let b = LEVELS[(n % 6) as usize];
    (r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::poorchat::tags::EmoteDef;

    fn set_with(names: &[&str]) -> EmoteSet {
        let mut set = EmoteSet::new();
        set.set_global(
            names
                .iter()
                .map(|n| EmoteDef { name: (*n).into(), file: format!("{n}.png"), subscribers_only: false })
                .collect(),
        );
        set
    }

    fn emote_names(tokens: &[Inline]) -> Vec<&str> {
        tokens
            .iter()
            .filter_map(|t| match t {
                Inline::Emote { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn tokenize_longest_name_wins() {
        let set = set_with(&["Kappa", "KappaPride"]);
        assert_eq!(emote_names(&tokenize("KappaPride tak", &set)), vec!["KappaPride"]);
    }

    #[test]
    fn tokenize_case_sensitive() {
        let set = set_with(&["haHAA"]);
        assert!(emote_names(&tokenize("HAhaa", &set)).is_empty());
        assert_eq!(emote_names(&tokenize("haHAA", &set)), vec!["haHAA"]);
    }

    #[test]
    fn tokenize_requires_word_boundary() {
        let set = set_with(&["Kappa"]);
        assert!(emote_names(&tokenize("xKappa", &set)).is_empty());
        assert!(emote_names(&tokenize("Kappa1", &set)).is_empty());
        assert!(emote_names(&tokenize("ąKappa", &set)).is_empty());
        assert_eq!(emote_names(&tokenize("Kappa!", &set)), vec!["Kappa"]);
        assert_eq!(emote_names(&tokenize("(Kappa)", &set)), vec!["Kappa"]);
    }

    #[test]
    fn tokenize_skips_urls_and_code() {
        let set = set_with(&["Kappa"]);
        let tokens = tokenize("https://x.pl/Kappa `Kappa` Kappa", &set);
        assert!(matches!(&tokens[0], Inline::Url { url, .. } if url == "https://x.pl/Kappa"));
        assert_eq!(emote_names(&tokens), vec!["Kappa"]);
    }

    #[test]
    fn irc_bold_and_color() {
        let parts = parse_irc_formatting("\x02\x0309Race Control\x0f zwykły");
        assert_eq!(parts[0].0, "Race Control");
        assert!(parts[0].1.bold);
        assert_eq!(parts[0].1.fg, Some(9));
        assert_eq!(parts[1].0, " zwykły");
        assert!(!parts[1].1.bold);
    }

    #[test]
    fn spoiler_14_14() {
        let parts = parse_irc_formatting("\x0314,14tajne\x03 jawne");
        assert!(parts[0].1.spoiler);
        assert!(!parts[1].1.spoiler);
    }

    #[test]
    fn palette_basics() {
        assert_eq!(irc_color_rgb(4), (0xFF, 0, 0));
        assert_eq!(irc_color_rgb(16), (0, 0, 0));
        assert_eq!(irc_color_rgb(231), (0xFF, 0xFF, 0xFF));
    }

    #[test]
    fn strips_terminal_control_chars_and_handles_empty_emote() {
        let parts = parse_irc_formatting("hej\x1b[31m\x07\x1eprzekreślone\x1e");
        assert_eq!(parts[0].0, "hej[31m");
        assert!(parts[1].1.strikethrough);
        assert_eq!(strip_controls("nick\x1b[2J\r\n"), "nick[2J  ");
        let set = set_with(&["", "Kappa"]);
        assert_eq!(emote_names(&tokenize("Kappa", &set)), vec!["Kappa"]);
    }
    #[test]
    fn strips_bidi_and_line_separators() {
        assert_eq!(strip_controls("a\u{202E}b\u{2066}c\u{2069}d\u{2028}e\u{2029}f"), "abcdef");
        let parts = parse_irc_formatting("x\u{202D}y\u{2067}z");
        assert_eq!(parts[0].0, "xyz");
    }

    #[test]
    fn plain_text_drops_color_codes() {
        assert_eq!(plain_text("\x0304czerwony\x0f i \x02tłusty\x02\nlinia"), "czerwony i tłusty\nlinia".replace('\n', " "));
    }

    #[test]
    fn nick_eq_is_unicode_case_insensitive() {
        assert!(nick_eq("Żółw", "żółw"));
        assert!(nick_eq("Wotan91", "wotan91"));
        assert!(!nick_eq("Wotan91", "Wotan92"));
    }

    #[test]
    fn emote_not_recognised_across_format_segments() {
        let set = set_with(&["Kappa"]);
        assert!(emote_names(&tokenize("a\x02Kappa", &set)).is_empty());
        assert_eq!(emote_names(&tokenize("a \x02Kappa", &set)), vec!["Kappa"]);
        assert_eq!(emote_names(&tokenize("\x02Kappa", &set)), vec!["Kappa"]);
    }

    #[test]
    fn url_excludes_trailing_punctuation() {
        let set = set_with(&[]);
        for (text, url) in [
            ("(patrz https://x.pl/a)", "https://x.pl/a"),
            ("https://x.pl/a.", "https://x.pl/a"),
            ("https://x.pl/a, dalej", "https://x.pl/a"),
            ("https://x.pl/a?!", "https://x.pl/a"),
            ("https://x.pl/a;", "https://x.pl/a"),
            ("https://pl.wikipedia.org/wiki/Foo_(bar)", "https://pl.wikipedia.org/wiki/Foo_(bar)"),
        ] {
            let urls: Vec<String> = tokenize(text, &set)
                .into_iter()
                .filter_map(|t| if let Inline::Url { url, .. } = t { Some(url) } else { None })
                .collect();
            assert_eq!(urls, vec![url.to_string()], "{text}");
        }
        // Interpunkcja zostaje jako zwykły tekst po adresie.
        let tokens = tokenize("https://x.pl/a)", &set);
        assert!(matches!(&tokens[1], Inline::Text { text, .. } if text == ")"));
    }

    #[test]
    fn urls_in_text_matches_display_and_ignores_color_codes() {
        assert_eq!(
            urls_in_text("\x0304https://a.pl/x\x03 oraz (https://b.pl/y). `https://c.pl`"),
            vec!["https://a.pl/x".to_string(), "https://b.pl/y".to_string()]
        );
    }

}
