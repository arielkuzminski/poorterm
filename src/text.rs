//! Formatowanie IRC i podział tekstu na fragmenty, emotki i adresy.
use crate::emotes::EmoteSet;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub fg: Option<u8>,
    pub bg: Option<u8>,
    pub spoiler: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text { text: String, style: TextStyle },
    Emote { name: String, file: String },
    Url { url: String, style: TextStyle },
}

const PALETTE: [u32; 99] = [
    0xffffff, 0x000000, 0x00007f, 0x009300, 0xff0000, 0x7f0000, 0x9c009c, 0xfc7f00, 0xffff00,
    0x00fc00, 0x009393, 0x00ffff, 0x0000fc, 0xff00ff, 0x7f7f7f, 0xd2d2d2, //
    0x470000, 0x472100, 0x474700, 0x324700, 0x004700, 0x00472c, 0x004747, 0x002747, 0x000047,
    0x2e0047, 0x470047, 0x47002a, //
    0x740000, 0x743a00, 0x747400, 0x517400, 0x007400, 0x007449, 0x007474, 0x004074, 0x000074,
    0x4b0074, 0x740074, 0x740045, //
    0xb50000, 0xb56300, 0xb5b500, 0x7db500, 0x00b500, 0x00b571, 0x00b5b5, 0x0063b5, 0x0000b5,
    0x7500b5, 0xb500b5, 0xb5006b, //
    0xff0000, 0xff8c00, 0xffff00, 0xb2ff00, 0x00ff00, 0x00ffa0, 0x00ffff, 0x008cff, 0x0000ff,
    0xa500ff, 0xff00ff, 0xff0098, //
    0xff5959, 0xffb459, 0xffff71, 0xcfff60, 0x6fff6f, 0x65ffc9, 0x6dffff, 0x59b4ff, 0x5959ff,
    0xc459ff, 0xff66ff, 0xff59bc, //
    0xff9c9c, 0xffd39c, 0xffff9c, 0xe2ff9c, 0x9cff9c, 0x9cffdb, 0x9cffff, 0x9cd3ff, 0x9c9cff,
    0xdc9cff, 0xff9cff, 0xff94d3, //
    0x000000, 0x131313, 0x282828, 0x363636, 0x4d4d4d, 0x656565, 0x818181, 0x9f9f9f, 0xbcbcbc,
    0xe2e2e2, 0xffffff,
];

/// Paleta mIRC 0–15 i rozszerzona 16–98; kody spoza zakresu dają szary.
pub fn irc_color_rgb(code: u8) -> (u8, u8, u8) {
    let v = PALETTE.get(code as usize).copied().unwrap_or(0x7f7f7f);
    ((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

type CharIter<'a> = std::iter::Peekable<std::str::Chars<'a>>;

/// Czyta do dwóch cyfr (numer koloru).
fn take_digits(chars: &mut CharIter<'_>) -> Option<u8> {
    let mut n: Option<u8> = None;
    for _ in 0..2 {
        match chars.peek().and_then(|c| c.to_digit(10)) {
            Some(d) => {
                n = Some(n.unwrap_or(0) * 10 + d as u8);
                chars.next();
            }
            None => break,
        }
    }
    n
}

fn flush_segment(out: &mut Vec<(String, TextStyle)>, buf: &mut String, style: TextStyle) {
    if buf.is_empty() {
        return;
    }
    match out.last_mut() {
        Some((t, st)) if *st == style => t.push_str(buf),
        _ => out.push((buf.clone(), style)),
    }
    buf.clear();
}

/// Zamienia kody `\x02 \x1d \x1f \x03fg[,bg] \x0f` na segmenty ze stylem.
/// Spoiler = kolor tekstu 14 i tła 14. Niepełne kody na końcu nie powodują paniki.
pub fn parse_irc_formatting(s: &str) -> Vec<(String, TextStyle)> {
    let mut out: Vec<(String, TextStyle)> = Vec::new();
    let mut style = TextStyle::default();
    let mut buf = String::new();
    let mut chars = s.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '\x02' | '\x1d' | '\x1f' | '\x0f' | '\x03' => {
                flush_segment(&mut out, &mut buf, style);
                match c {
                    '\x02' => style.bold = !style.bold,
                    '\x1d' => style.italic = !style.italic,
                    '\x1f' => style.underline = !style.underline,
                    '\x0f' => style = TextStyle::default(),
                    _ => {
                        match take_digits(&mut chars) {
                            None => {
                                style.fg = None;
                                style.bg = None;
                            }
                            Some(fg) => {
                                style.fg = Some(fg);
                                // przecinek należy do kodu tylko, gdy po nim jest cyfra
                                let mut look = chars.clone();
                                if look.next() == Some(',')
                                    && look.peek().is_some_and(|d| d.is_ascii_digit())
                                {
                                    chars.next();
                                    style.bg = take_digits(&mut chars);
                                }
                            }
                        }
                        style.spoiler = style.fg == Some(14) && style.bg == Some(14);
                    }
                }
            }
            // odwrócenie i monospace: pomijamy
            '\x16' | '\x11' => {}
            _ => buf.push(c),
        }
    }
    flush_segment(&mut out, &mut buf, style);
    out
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
}

/// Dzieli tekst na fragmenty, emotki i adresy. Złożoność liniowa względem długości
/// (koszt dopasowania emotki ograniczony długością najdłuższej nazwy).
pub fn tokenize(s: &str, emotes: &EmoteSet) -> Vec<Inline> {
    let mut out = Vec::new();
    for (seg, style) in parse_irc_formatting(s) {
        tokenize_segment(&seg, style, emotes, &mut out);
    }
    out
}

fn tokenize_segment(seg: &str, style: TextStyle, emotes: &EmoteSet, out: &mut Vec<Inline>) {
    let max_len = emotes.max_name_len();
    let mut plain_start = 0usize; // początek jeszcze niewypisanego tekstu
    let mut i = 0usize;
    let mut prev: Option<char> = None;

    let flush = |out: &mut Vec<Inline>, from: usize, to: usize| {
        if from < to {
            out.push(Inline::Text {
                text: seg[from..to].to_string(),
                style,
            });
        }
    };

    while let Some(c) = seg[i..].chars().next() {
        let rest = &seg[i..];

        // adres do pierwszej spacji
        if rest.starts_with("http://") || rest.starts_with("https://") {
            let len = rest.find(char::is_whitespace).unwrap_or(rest.len());
            flush(out, plain_start, i);
            out.push(Inline::Url {
                url: rest[..len].to_string(),
                style,
            });
            prev = rest[..len].chars().last();
            i += len;
            plain_start = i;
            continue;
        }
        // blok kodu zostaje zwykłym tekstem
        if c == '`'
            && let Some(end) = rest[1..].find('`')
        {
            let len = end + 2;
            prev = rest[..len].chars().last();
            i += len;
            continue;
        }
        // emotka: tylko na granicy słowa, najdłuższa nazwa wygrywa
        if max_len > 0 && !prev.is_some_and(is_word_char) {
            let found = rest
                .char_indices()
                .map(|(b, ch)| b + ch.len_utf8())
                .take_while(|&e| e <= max_len)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .find_map(|e| {
                    let after_ok = !rest[e..].chars().next().is_some_and(is_word_char);
                    match emotes.lookup(&rest[..e]) {
                        Some(def) if after_ok => Some((e, def)),
                        _ => None,
                    }
                });
            if let Some((e, def)) = found {
                flush(out, plain_start, i);
                out.push(Inline::Emote {
                    name: def.name.clone(),
                    file: def.file.clone(),
                });
                prev = rest[..e].chars().last();
                i += e;
                plain_start = i;
                continue;
            }
        }
        prev = Some(c);
        i += c.len_utf8();
    }
    flush(out, plain_start, seg.len());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::poorchat::tags::EmoteDef;

    fn set(names: &[&str]) -> EmoteSet {
        let mut s = EmoteSet::new();
        s.set_channel(
            names
                .iter()
                .map(|n| EmoteDef {
                    name: (*n).into(),
                    file: format!("{n}.webp"),
                    subscribers_only: false,
                })
                .collect(),
        );
        s
    }

    fn emote_names(v: &[Inline]) -> Vec<&str> {
        v.iter()
            .filter_map(|i| match i {
                Inline::Emote { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn tokenize_longest_name_wins() {
        let s = set(&["haHAA", "haHAAA"]);
        assert_eq!(emote_names(&tokenize("haHAAA", &s)), vec!["haHAAA"]);
        assert_eq!(emote_names(&tokenize("haHAA", &s)), vec!["haHAA"]);
        let s = set(&["Ka", "Kappa"]);
        assert_eq!(emote_names(&tokenize("Kappa Ka", &s)), vec!["Kappa", "Ka"]);
    }

    #[test]
    fn tokenize_case_sensitive() {
        let s = set(&["haHAA"]);
        assert!(emote_names(&tokenize("HAhaa", &s)).is_empty());
        assert!(emote_names(&tokenize("HAHAA", &s)).is_empty());
        assert_eq!(emote_names(&tokenize("haHAA", &s)), vec!["haHAA"]);
    }

    #[test]
    fn tokenize_requires_word_boundary() {
        let s = set(&["Kappa"]);
        for t in ["xKappa", "Kappa1", "ąKappa", "Kappaą"] {
            assert!(emote_names(&tokenize(t, &s)).is_empty(), "{t}");
        }
        for t in ["Kappa!", "(Kappa)", "a Kappa b"] {
            assert_eq!(emote_names(&tokenize(t, &s)), vec!["Kappa"], "{t}");
        }
    }

    #[test]
    fn tokenize_skips_urls_and_code() {
        let s = set(&["Kappa"]);
        let v = tokenize("zobacz https://x.pl/Kappa Kappa", &s);
        assert!(
            v.iter()
                .any(|i| matches!(i, Inline::Url { url, .. } if url == "https://x.pl/Kappa"))
        );
        assert_eq!(emote_names(&v), vec!["Kappa"]);
        let v = tokenize("`Kappa` Kappa", &s);
        assert_eq!(emote_names(&v), vec!["Kappa"]);
        match &v[0] {
            Inline::Text { text, .. } => assert_eq!(text, "`Kappa` "),
            x => panic!("{x:?}"),
        }
    }

    #[test]
    fn irc_bold_and_color() {
        let v = parse_irc_formatting("\x02\x0309Race Control\x0f po");
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].0, "Race Control");
        assert!(v[0].1.bold);
        assert_eq!(v[0].1.fg, Some(9));
        assert_eq!(v[0].1.bg, None);
        assert_eq!(v[1], (" po".to_string(), TextStyle::default()));
        let v = parse_irc_formatting("\x034,12a\x03b\x1dc\x1fd");
        assert_eq!(v[0].1.fg, Some(4));
        assert_eq!(v[0].1.bg, Some(12));
        assert_eq!(v[1].1.fg, None);
        assert!(v[2].1.italic && v[3].1.underline);
    }

    #[test]
    fn spoiler_14_14() {
        let v = parse_irc_formatting("\x0314,14ukryte\x0f jawne");
        assert!(v[0].1.spoiler);
        assert!(!v[1].1.spoiler);
        let v = parse_irc_formatting("\x0314,4nie");
        assert!(!v[0].1.spoiler);
    }

    #[test]
    fn malformed_and_spam_do_not_panic() {
        let s = set(&["Kappa"]);
        for t in [
            "\x03",
            "\x0399,",
            "\x03,5x",
            "\x03123456",
            "a\x03",
            "\x0314,",
        ] {
            let _ = tokenize(t, &s);
        }
        let spam = "Kappa ".repeat(500);
        assert_eq!(emote_names(&tokenize(&spam, &s)).len(), 500);
        let long = "ą".repeat(200_000);
        assert_eq!(tokenize(&long, &s).len(), 1);
    }

    #[test]
    fn palette_ends() {
        assert_eq!(irc_color_rgb(0), (255, 255, 255));
        assert_eq!(irc_color_rgb(98), (255, 255, 255));
        assert_eq!(irc_color_rgb(88), (0, 0, 0));
    }
}
