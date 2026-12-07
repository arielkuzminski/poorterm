//! Odznaki przy nicku jako znaki z kolorem.
//!
//! Znaki wybrane w spike'u (`docs/research/08-terminal-graphics.md`, „Spike v1”): każdy ma
//! szerokość 1 w Windows Terminal i rysuje się w kolorze tekstu. Bez U+FE0F — z nim WT
//! rysuje znak na 2 kolumny i przesuwa resztę wiersza.
use ratatui::style::{Color, Style};

use crate::model::message::Badges;

/// Ranga (`q`/`o`/`h`), kolor zależny od rangi.
pub const RANK_CHAR: char = '†';
/// Subskrypcja, kolor zależny od liczby miesięcy.
pub const SUB_CHAR: char = '◆';
/// Darczyńca subskrypcji.
pub const GIFT_CHAR: char = '♥';
/// Niebieska gwiazda z interfejsu WWW (znaczenie niepotwierdzone, `Badges` jej nie niesie).
pub const STAR_CHAR: char = '●';

/// Kolory rombu subskrypcji wg miesięcy: 1–5, 6–11, 12–23, 24–47, ≥ 48.
pub const SUB_GREEN: Color = Color::Rgb(76, 175, 80);
pub const SUB_BLUE: Color = Color::Rgb(66, 165, 245);
pub const SUB_PURPLE: Color = Color::Rgb(171, 71, 188);
pub const SUB_ORANGE: Color = Color::Rgb(255, 152, 0);
pub const SUB_RED: Color = Color::Rgb(229, 57, 53);

/// Kolor rangi: właściciel złoty, moderator zielony (jak miecz w WWW), wyróżniony niebieski.
pub fn rank_color(rank: char) -> Color {
    match rank {
        'q' => Color::Rgb(255, 193, 7),
        'o' => Color::Rgb(76, 175, 80),
        _ => Color::Rgb(66, 165, 245),
    }
}

/// Kolor rombu subskrypcji (decyzja koordynatora): 1–5 zielony, 6–11 niebieski,
/// 12–23 fioletowy, 24–47 pomarańczowy, ≥ 48 czerwony. Zero traktujemy jak pierwszy próg.
pub fn sub_color(months: u32) -> Color {
    match months {
        0..=5 => SUB_GREEN,
        6..=11 => SUB_BLUE,
        12..=23 => SUB_PURPLE,
        24..=47 => SUB_ORANGE,
        _ => SUB_RED,
    }
}

const GIFT_COLOR: Color = Color::Rgb(240, 98, 146);

/// Tło cyfry miejsca w tygodniowym rankingu darczyńców: złoto, srebro, brąz.
fn top_gift_background(place: u32) -> Color {
    match place {
        1 => Color::Rgb(255, 193, 7),
        2 => Color::Rgb(192, 192, 192),
        _ => Color::Rgb(205, 127, 50),
    }
}

/// Odznaki w kolejności: ranga, subskrypcja, darczyńca. Miejsce 1–3 w rankingu darczyńców
/// zastępuje serce cyfrą na kolorowym tle (jak `top_gift_N` w kliencie WWW).
pub fn badge_spans(b: &Badges) -> Vec<(String, Style)> {
    let mut out = Vec::new();
    if let Some(rank) = b.rank {
        out.push((RANK_CHAR.to_string(), Style::default().fg(rank_color(rank))));
    }
    if let Some(months) = b.sub_months {
        out.push((SUB_CHAR.to_string(), Style::default().fg(sub_color(months))));
    }
    match (b.top_gift, b.gifts) {
        (Some(place), _) => out.push((
            place.to_string(),
            Style::default()
                .fg(Color::Black)
                .bg(top_gift_background(place)),
        )),
        (None, Some(gifts)) if gifts > 0 => {
            out.push((GIFT_CHAR.to_string(), Style::default().fg(GIFT_COLOR)));
        }
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn badges() -> Badges {
        Badges::default()
    }

    #[test]
    fn no_badges_no_spans() {
        assert!(badge_spans(&badges()).is_empty());
    }

    #[test]
    fn sub_color_follows_month_thresholds() {
        let color = |months| {
            let b = Badges {
                sub_months: Some(months),
                ..badges()
            };
            let spans = badge_spans(&b);
            assert_eq!(spans.len(), 1);
            assert_eq!(spans[0].0, SUB_CHAR.to_string());
            spans[0].1.fg
        };
        assert_eq!(color(1), Some(SUB_GREEN));
        assert_eq!(color(5), Some(SUB_GREEN));
        assert_eq!(color(6), Some(SUB_BLUE));
        assert_eq!(color(11), Some(SUB_BLUE));
        assert_eq!(color(12), Some(SUB_PURPLE));
        assert_eq!(color(23), Some(SUB_PURPLE));
        assert_eq!(color(24), Some(SUB_ORANGE));
        assert_eq!(color(47), Some(SUB_ORANGE));
        assert_eq!(color(48), Some(SUB_RED));
        assert_eq!(color(400), Some(SUB_RED));
    }

    #[test]
    fn rank_sub_and_gifter_in_order() {
        let b = Badges {
            rank: Some('o'),
            sub_months: Some(30),
            gifts: Some(62),
            top_gift: None,
        };
        let text: Vec<String> = badge_spans(&b).into_iter().map(|(s, _)| s).collect();
        assert_eq!(text, vec!["†", "◆", "♥"]);
        // rangi różnią się kolorem
        let fg = |rank| {
            badge_spans(&Badges {
                rank: Some(rank),
                ..badges()
            })[0]
                .1
                .fg
        };
        assert_ne!(fg('q'), fg('o'));
        assert_ne!(fg('o'), fg('h'));
    }

    #[test]
    fn top_gift_replaces_heart_with_digit_on_background() {
        let b = Badges {
            gifts: Some(10),
            top_gift: Some(2),
            ..badges()
        };
        let spans = badge_spans(&b);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].0, "2");
        assert!(spans[0].1.bg.is_some());
        // zero podarowanych nie daje odznaki
        let none = Badges {
            gifts: Some(0),
            ..badges()
        };
        assert!(badge_spans(&none).is_empty());
    }

    #[test]
    fn badge_chars_are_single_column_without_vs16() {
        use unicode_width::UnicodeWidthStr;
        for c in [RANK_CHAR, SUB_CHAR, GIFT_CHAR, STAR_CHAR] {
            let s = c.to_string();
            assert_eq!(s.width(), 1, "{c}");
            assert!(!s.contains('\u{FE0F}'));
        }
    }
}
