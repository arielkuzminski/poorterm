//! Odznaki wiadomości jako znaki o szerokości 1 (ostateczny wybór po zrzucie w WT: do sprawdzenia).

use ratatui::style::{Color, Style};

use crate::model::Badges;

/// Kolor rombu subskrypcji wg liczby miesięcy (decyzja koordynatora).
pub fn sub_color(months: u32) -> Color {
    match months {
        0..=5 => Color::Green,
        6..=11 => Color::Blue,
        12..=23 => Color::Magenta,
        24..=47 => Color::Rgb(255, 165, 0),
        _ => Color::Red,
    }
}

/// Lista odznak: każda to (znak, styl), zakończona spacją w układzie.
pub fn badge_spans(b: &Badges) -> Vec<(String, Style)> {
    let mut out = Vec::new();
    match b.rank {
        Some('q') => out.push((String::from("♦"), Style::default().fg(Color::Yellow))),
        Some('o') => out.push((String::from("◆"), Style::default().fg(Color::Green))),
        Some('h') => out.push((String::from("◇"), Style::default().fg(Color::Cyan))),
        _ => {}
    }
    if let Some(months) = b.sub_months {
        out.push((String::from("★"), Style::default().fg(sub_color(months))));
    }
    if let Some(gifts) = b.gifts.filter(|g| *g > 0) {
        out.push((format!("✚{gifts}"), Style::default().fg(Color::LightMagenta)));
    }
    if b.top_gift.is_some() {
        out.push((String::from("✦"), Style::default().fg(Color::Yellow)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sub_color_steps() {
        assert_eq!(sub_color(3), Color::Green);
        assert_eq!(sub_color(6), Color::Blue);
        assert_eq!(sub_color(12), Color::Magenta);
        assert_eq!(sub_color(30), Color::Rgb(255, 165, 0));
        assert_eq!(sub_color(60), Color::Red);
    }

    #[test]
    fn rank_and_sub_badges() {
        let b = Badges { rank: Some('o'), sub_months: Some(7), gifts: None, top_gift: None };
        let spans = badge_spans(&b);
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].0, "◆");
        assert_eq!(spans[1].0, "★");
    }
}
