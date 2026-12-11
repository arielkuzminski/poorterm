//! Stan aplikacji i obsługa klawiszy: tryb zwykły, wybór wiadomości i podgląd.

use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::{
    chat_view::{Scroll, scroll_by, scroll_to_msg, visible_range},
    input::{Completer, LineEditor},
    layout::{LayoutCache, LayoutOpts, VisualRow},
};
use crate::{
    model::{Channel, Message},
    poorchat::{decoder::ServerEvent, tags::AttachmentKind},
};

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    Normal,
    /// Wybrana wiadomość (klucz: `id` albo `label`).
    Select { msg_id: String },
    /// Duży podgląd obrazka: klucz wiadomości, adres obrazka i strona do otwarcia.
    Preview { key: String, image_url: String, open_url: Option<String> },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    SendLine(String),
    Quit,
    OpenUrl(String),
    OpenPlayer(String),
    LoadOlder,
    FetchFull { key: String, url: String },
    Redraw,
}

pub struct App {
    pub channel: Channel,
    pub editor: LineEditor,
    pub mode: Mode,
    pub scroll: Scroll,
    /// Klucz wiadomości, na którą odpowiadamy.
    pub reply_to: Option<String>,
    pub status: String,
    pub completer: Completer,
    pub layout: LayoutCache,
    pub opts: LayoutOpts,
    pub view_height: u16,
    pub connection: String,
    pub older_loading: bool,
    pub new_since_scroll: usize,
}

/// Adresy w tekście wiadomości, osadzeniach i załącznikach (bez duplikatów).
pub fn urls_of(m: &Message) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    let mut push_unique = |u: String| {
        if !urls.contains(&u) {
            urls.push(u);
        }
    };
    for w in m.text.split_whitespace() {
        if w.starts_with("https://") || w.starts_with("http://") {
            push_unique(w.to_string());
        }
    }
    for e in &m.embeds {
        push_unique(e.url.clone());
    }
    for a in &m.attachments {
        push_unique(a.url.clone());
    }
    urls
}

/// Preferowany adres dla zewnętrznego odtwarzacza (wideo/audio, potem pierwszy link).
pub fn media_url_of(m: &Message) -> Option<String> {
    m.embeds
        .iter()
        .find_map(|e| e.video_url.clone().or_else(|| e.audio_url.clone()))
        .or_else(|| {
            m.attachments
                .iter()
                .find(|a| matches!(a.kind, AttachmentKind::Video | AttachmentKind::Audio))
                .map(|a| a.url.clone())
        })
        .or_else(|| urls_of(m).into_iter().next())
}

/// Obrazek wiadomości (załącznik albo osadzenie), do podglądu.
pub fn image_of(m: &Message) -> Option<String> {
    m.attachments
        .iter()
        .find(|a| a.kind == AttachmentKind::Image)
        .and_then(|a| a.image.as_ref())
        .map(|i| i.best_url().to_string())
        .or_else(|| m.embeds.iter().find_map(|e| e.image.as_ref().map(|i| i.best_url().to_string())))
}

impl App {
    pub fn new(channel: Channel, opts: LayoutOpts) -> Self {
        Self {
            channel,
            editor: LineEditor::new(),
            mode: Mode::Normal,
            scroll: Scroll::Bottom,
            reply_to: None,
            status: String::new(),
            completer: Completer::default(),
            layout: LayoutCache::new(),
            opts,
            view_height: 20,
            connection: String::from("łączenie…"),
            older_loading: false,
            new_since_scroll: 0,
        }
    }

    /// Układ wierszy dla aktualnego stanu (przebudowa tylko po zmianach).
    pub fn rows(&mut self) -> &[VisualRow] {
        self.layout.rows(&self.channel.timeline, &self.channel.emotes, &self.opts, &self.channel.my_nick)
    }

    /// Zdarzenie serwera; licznik „↓ N nowych” rośnie, gdy nie jesteśmy na dole.
    pub fn apply(&mut self, ev: &ServerEvent, now: Instant) {
        let before = self.channel.timeline.len();
        self.channel.apply(ev, now);
        if matches!(ev, ServerEvent::Message(_)) && self.scroll != Scroll::Bottom {
            self.new_since_scroll += self.channel.timeline.len().saturating_sub(before);
        }
    }

    pub fn on_tick(&mut self, now: Instant) {
        self.channel.tick(now);
    }

    /// Klucze wiadomości w kolejności wyświetlania (dla wyboru strzałkami).
    pub fn message_keys(&self) -> Vec<String> {
        self.channel
            .timeline
            .iter()
            .filter_map(|m| m.id.clone().or_else(|| m.label.clone()))
            .collect()
    }

    fn find_msg(&self, key: &str) -> Option<&Message> {
        self.channel
            .timeline
            .iter()
            .find(|m| m.id.as_deref() == Some(key) || m.label.as_deref() == Some(key))
    }

    fn find_msg_mut(&mut self, key: &str) -> Option<&mut Message> {
        self.channel
            .timeline
            .iter_mut()
            .find(|m| m.id.as_deref() == Some(key) || m.label.as_deref() == Some(key))
    }

    fn ensure_selected_visible(&mut self, msg_id: &str) {
        let height = self.view_height;
        let rows = self.layout.rows(&self.channel.timeline, &self.channel.emotes, &self.opts, &self.channel.my_nick);
        self.scroll = scroll_to_msg(&self.scroll, rows, msg_id, height);
        if self.scroll == Scroll::Bottom {
            self.new_since_scroll = 0;
        }
    }

    /// Przewijanie (np. kółkiem myszy); nie działa w trybie pełnego podglądu.
    pub fn on_scroll(&mut self, delta: i32) -> Vec<Action> {
        if matches!(self.mode, Mode::Preview { .. }) {
            return Vec::new();
        }
        self.scroll_page(delta)
    }

    /// Pasek odpowiedzi: `↩ nick: tekst…`.
    pub fn reply_bar(&self) -> Option<String> {
        let key = self.reply_to.as_deref()?;
        let m = self.find_msg(key)?;
        Some(super::layout::truncate_width(&format!("↩ {}: {}", m.nick, m.text), 60))
    }

    pub fn on_key(&mut self, key: KeyEvent, now: Instant, view_height: u16) -> Vec<Action> {
        if key.kind == KeyEventKind::Release {
            return Vec::new();
        }
        self.view_height = view_height.max(1);
        match self.mode.clone() {
            Mode::Normal => self.normal_key(key, now),
            Mode::Select { msg_id } => self.select_key(key, &msg_id),
            Mode::Preview { key: msg_key, open_url, .. } => self.preview_key(key, &msg_key, open_url),
        }
    }

    fn normal_key(&mut self, key: KeyEvent, now: Instant) -> Vec<Action> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        if !matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            self.completer.reset();
        }
        match key.code {
            KeyCode::Char('c') if ctrl => return vec![Action::Quit],
            KeyCode::Char('w') if ctrl => self.editor.delete_word_back(),
            KeyCode::Char('a') if ctrl => self.editor.home(),
            KeyCode::Char('e') if ctrl => self.editor.end(),
            KeyCode::Char('u') if ctrl => return self.scroll_page(-i32::from((self.view_height / 2).max(1))),
            KeyCode::Char('d') if ctrl => return self.scroll_page(i32::from((self.view_height / 2).max(1))),
            KeyCode::Char(c) if !ctrl => {
                self.editor.insert(c);
                self.status.clear();
            }
            KeyCode::Enter => return self.submit(now),
            KeyCode::Backspace => self.editor.backspace(),
            KeyCode::Delete => self.editor.delete(),
            KeyCode::Left => self.editor.left(),
            KeyCode::Right => self.editor.right(),
            KeyCode::Home => self.editor.home(),
            KeyCode::End => self.editor.end(),
            KeyCode::Up if ctrl || alt || self.editor.is_empty() => {
                if let Some(key) = self.message_keys().last().cloned() {
                    self.ensure_selected_visible(&key);
                    self.mode = Mode::Select { msg_id: key };
                }
            }
            KeyCode::PageUp => return self.scroll_page(-(i32::from(self.view_height))),
            KeyCode::PageDown => return self.scroll_page(i32::from(self.view_height)),
            KeyCode::Tab | KeyCode::BackTab => {
                let mut candidates: Vec<String> =
                    self.channel.nicks_by_activity().into_iter().map(str::to_string).collect();
                candidates.extend(self.channel.emotes.names().into_iter().map(str::to_string));
                let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
                self.completer.complete(&mut self.editor, &refs, key.code == KeyCode::Tab);
            }
            KeyCode::Esc => {
                self.reply_to = None;
            }
            _ => {}
        }
        Vec::new()
    }

    fn submit(&mut self, now: Instant) -> Vec<Action> {
        let text = self.editor.text();
        if text.trim().is_empty() {
            return Vec::new();
        }
        if text.trim() == "/quit" {
            self.editor.take();
            return vec![Action::Quit];
        }
        if !self.channel.outbox.can_send(now) {
            self.status = String::from("za szybko — poczekaj chwilę");
            return Vec::new();
        }
        // Odpowiedź wymaga `msgid` z serwera; wysyłana wiadomość jeszcze go nie ma.
        let reply_id = match self.reply_to.clone() {
            Some(key) => match self.find_msg(&key).and_then(|m| m.id.clone()) {
                Some(id) => Some(id),
                None => {
                    self.status = String::from("tej wiadomości nie można jeszcze przypisać do odpowiedzi");
                    return Vec::new();
                }
            },
            None => None,
        };
        match self.channel.compose(&text, reply_id.as_deref(), now) {
            Some(lines) => {
                self.editor.take();
                self.reply_to = None;
                self.scroll = Scroll::Bottom;
                self.new_since_scroll = 0;
                lines.into_iter().map(Action::SendLine).collect()
            }
            None => {
                self.status = String::from("za szybko — poczekaj chwilę");
                Vec::new()
            }
        }
    }

    fn scroll_page(&mut self, delta: i32) -> Vec<Action> {
        let height = self.view_height;
        let rows = self.layout.rows(&self.channel.timeline, &self.channel.emotes, &self.opts, &self.channel.my_nick);
        let range = visible_range(&self.scroll, rows, height);
        let at_top = range.start == 0 && delta < 0;
        self.scroll = scroll_by(&self.scroll, rows, delta, height);
        if self.scroll == Scroll::Bottom {
            self.new_since_scroll = 0;
        }
        if at_top && !self.older_loading && self.channel.timeline.oldest_id().is_some() {
            return vec![Action::LoadOlder];
        }
        Vec::new()
    }

    fn select_key(&mut self, key: KeyEvent, msg_id: &str) -> Vec<Action> {
        let keys = self.message_keys();
        let pos = keys.iter().position(|k| k == msg_id);
        match key.code {
            KeyCode::Esc => self.mode = Mode::Normal,
            KeyCode::Up | KeyCode::Char('k') => {
                if let Some(p) = pos.filter(|p| *p > 0) {
                    let next = keys[p - 1].clone();
                    self.ensure_selected_visible(&next);
                    self.mode = Mode::Select { msg_id: next };
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if let Some(p) = pos {
                    if p + 1 < keys.len() {
                        let next = keys[p + 1].clone();
                        self.ensure_selected_visible(&next);
                        self.mode = Mode::Select { msg_id: next };
                    } else {
                        self.mode = Mode::Normal;
                    }
                }
            }
            KeyCode::Char('r') => {
                self.reply_to = Some(msg_id.to_string());
                self.mode = Mode::Normal;
            }
            KeyCode::Char('s') => {
                if let Some(m) = self.find_msg_mut(msg_id) {
                    m.spoiler_revealed = !m.spoiler_revealed;
                    m.touch();
                }
            }
            KeyCode::Enter | KeyCode::Char('v') => {
                let Some(m) = self.find_msg(msg_id).cloned() else {
                    self.mode = Mode::Normal;
                    return Vec::new();
                };
                let urls = urls_of(&m);
                match image_of(&m) {
                    Some(image_url) => {
                        let open_url = urls.first().cloned();
                        self.mode = Mode::Preview { key: msg_id.to_string(), image_url: image_url.clone(), open_url };
                        return vec![Action::FetchFull { key: msg_id.to_string(), url: image_url }];
                    }
                    None => {
                        self.mode = Mode::Normal;
                        if let Some(url) = urls.first() {
                            return vec![Action::OpenUrl(url.clone())];
                        }
                    }
                }
            }
            KeyCode::Char('o') => {
                self.mode = Mode::Normal;
                if let Some(m) = self.find_msg(msg_id) && let Some(url) = urls_of(m).first() {
                    return vec![Action::OpenUrl(url.clone())];
                }
            }
            KeyCode::Char('p') => {
                self.mode = Mode::Normal;
                if let Some(m) = self.find_msg(msg_id) && let Some(url) = media_url_of(m) {
                    return vec![Action::OpenPlayer(url)];
                }
            }
            KeyCode::Char(d @ '1'..='9') => {
                self.mode = Mode::Normal;
                let index = d as usize - '1' as usize;
                if let Some(m) = self.find_msg(msg_id) && let Some(url) = urls_of(m).get(index) {
                    return vec![Action::OpenUrl(url.clone())];
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn preview_key(&mut self, key: KeyEvent, msg_key: &str, open_url: Option<String>) -> Vec<Action> {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.mode = Mode::Select { msg_id: msg_key.to_string() };
                vec![Action::Redraw]
            }
            KeyCode::Char('o') => match open_url {
                Some(url) => vec![Action::OpenUrl(url)],
                None => Vec::new(),
            },
            KeyCode::Char('p') => match open_url {
                Some(url) => vec![Action::OpenPlayer(url)],
                None => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    /// Pasek stanu: kanał (z liczbą osób), nick, połączenie, nowe wiadomości, status.
    pub fn status_line(&self) -> String {
        let chan = if self.channel.users.is_empty() {
            self.channel.name.clone()
        } else {
            format!("{} ({})", self.channel.name, self.channel.users.len())
        };
        let mut parts = vec![chan];
        if !self.channel.my_nick.is_empty() {
            parts.push(self.channel.my_nick.clone());
        }
        parts.push(self.connection.clone());
        if self.new_since_scroll > 0 {
            parts.push(format!("↓ {} nowych", self.new_since_scroll));
        }
        if !self.status.is_empty() {
            parts.push(self.status.clone());
        }
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        emotes::EmoteSet,
        irc::proto::parse_line,
        poorchat::{
            decoder::{ChatLine, Decoder},
            tags::{ImageRef, ReplyMeta},
        },
    };
    use crossterm::event::KeyEventState;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new_with_kind_and_state(code, KeyModifiers::NONE, KeyEventKind::Press, KeyEventState::NONE)
    }

    fn opts() -> LayoutOpts {
        LayoutOpts { width: 80, font: (10, 20), images: true, emotes_as_images: true }
    }

    fn app_with(lines: &[&str]) -> App {
        let mut channel = Channel::new("#pancernik".into());
        channel.my_nick = "Wotan91".into();
        let mut dec = Decoder::new();
        let now = Instant::now();
        let mut app = App::new(channel, opts());
        for l in lines {
            for ev in dec.feed(parse_line(l).unwrap()) {
                app.apply(&ev, now);
            }
        }
        app
    }

    fn typing(app: &mut App, text: &str, now: Instant) {
        for c in text.chars() {
            app.on_key(key(KeyCode::Char(c)), now, 20);
        }
    }

    #[test]
    fn validate_url_cases_are_in_opener() {
        assert!(crate::opener::validate_url("javascript:x").is_none());
    }

    #[test]
    fn enter_sends_and_clears() {
        let mut app = app_with(&[]);
        let t0 = Instant::now();
        typing(&mut app, "hej", t0);
        let actions = app.on_key(key(KeyCode::Enter), t0, 20);
        assert!(matches!(&actions[0], Action::SendLine(l) if l.ends_with(":hej")), "{actions:?}");
        assert!(app.editor.is_empty());
    }

    #[test]
    fn select_reply_then_send_has_reply_tag() {
        let mut app = app_with(&["@msgid=m1 :nick1!u@h PRIVMSG #pancernik :pierwsza"]);
        let t0 = Instant::now();
        app.on_key(key(KeyCode::Up), t0, 20);
        assert!(matches!(app.mode, Mode::Select { .. }));
        app.on_key(key(KeyCode::Char('r')), t0, 20);
        assert_eq!(app.reply_to.as_deref(), Some("m1"));
        typing(&mut app, "odp", t0);
        let actions = app.on_key(key(KeyCode::Enter), t0, 20);
        assert!(matches!(&actions[0], Action::SendLine(l) if l.contains(";+reply=m1 PRIVMSG")), "{actions:?}");
        assert!(app.reply_to.is_none());
    }

    #[test]
    fn escape_cancels_reply() {
        let mut app = app_with(&["@msgid=m1 :nick1!u@h PRIVMSG #pancernik :x"]);
        app.reply_to = Some("m1".into());
        app.on_key(key(KeyCode::Esc), Instant::now(), 20);
        assert!(app.reply_to.is_none());
    }

    #[test]
    fn o_opens_first_url() {
        let mut app = app_with(&["@msgid=m1 :nick1!u@h PRIVMSG #pancernik :patrz https://youtu.be/abc"]);
        let t0 = Instant::now();
        app.on_key(key(KeyCode::Up), t0, 20);
        let actions = app.on_key(key(KeyCode::Char('o')), t0, 20);
        assert_eq!(actions, vec![Action::OpenUrl("https://youtu.be/abc".into())]);
    }

    #[test]
    fn preview_from_attachment() {
        let mut app = app_with(&["@msgid=m1 :nick1!u@h PRIVMSG #pancernik :"]);
        let line = ChatLine {
            target: "#pancernik".into(),
            msgid: Some("m2".into()),
            label: None,
            nick: "nick2".into(),
            user_id: None,
            color: None,
            subscription: None,
            gifter: None,
            reply_to: None,
            reply: Some(ReplyMeta { id: "m1".into(), user_name: None, text: "x".into() }),
            attachments: vec![crate::poorchat::tags::Attachment {
                id: "a".into(),
                kind: AttachmentKind::Image,
                name: "c.png".into(),
                size: 1,
                url: "https://cdn.poorchat.net/c.png".into(),
                image: Some(ImageRef {
                    url: "https://cdn.poorchat.net/c.png".into(),
                    signed_url: Some("https://attachments.poorchat.net/c.png".into()),
                    width: 704,
                    height: 332,
                }),
            }],
            text: String::new(),
            is_notice: false,
        };
        app.apply(&ServerEvent::Message(line), Instant::now());
        app.mode = Mode::Select { msg_id: "m2".into() };
        let actions = app.on_key(key(KeyCode::Enter), Instant::now(), 20);
        assert!(matches!(&actions[0], Action::FetchFull { url, .. } if url.contains("attachments")));
        assert!(matches!(app.mode, Mode::Preview { .. }));
    }

    #[test]
    fn pgup_at_top_requests_older() {
        let lines: Vec<String> = (0..5).map(|i| format!("@msgid=m{i} :n!u@h PRIVMSG #pancernik :t{i}")).collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let mut app = app_with(&refs);
        app.view_height = 2;
        app.scroll = Scroll::Anchored { msg_id: "m0".into(), row_offset: 0 };
        let actions = app.on_key(key(KeyCode::PageUp), Instant::now(), 2);
        assert_eq!(actions, vec![Action::LoadOlder]);
    }

    #[test]
    fn quit_command() {
        let mut app = app_with(&[]);
        let t0 = Instant::now();
        typing(&mut app, "/quit", t0);
        assert_eq!(app.on_key(key(KeyCode::Enter), t0, 20), vec![Action::Quit]);
        let _ = EmoteSet::new();
    }

    #[test]
    fn select_scrolls_and_toggles_spoiler() {
        let lines: Vec<String> = (0..10).map(|i| format!("@msgid=m{i} :n!u@h PRIVMSG #pancernik :t{i}")).collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let mut app = app_with(&refs);
        let t0 = Instant::now();
        app.on_key(key(KeyCode::Up), t0, 3);
        for _ in 0..8 {
            app.on_key(key(KeyCode::Char('k')), t0, 3);
        }
        assert_eq!(app.mode, Mode::Select { msg_id: "m1".into() });
        assert!(matches!(app.scroll, Scroll::Anchored { .. }));
        app.on_key(key(KeyCode::Char('s')), t0, 3);
        assert!(app.channel.timeline.get("m1").unwrap().spoiler_revealed);
    }

    #[test]
    fn status_line_shows_user_count_in_parens() {
        let mut app = app_with(&[]);
        let t0 = Instant::now();
        assert!(app.status_line().starts_with("#pancernik · "));

        app.apply(
            &ServerEvent::Names {
                channel: "#pancernik".into(),
                entries: vec![("ala".into(), "@".into()), ("ola".into(), String::new())],
            },
            t0,
        );
        assert!(app.status_line().starts_with("#pancernik (2) · "));

        app.apply(&ServerEvent::Joined { channel: "#pancernik".into(), nick: "jan".into(), channel_id: None }, t0);
        assert!(app.status_line().starts_with("#pancernik (3) · "));

        app.apply(&ServerEvent::Parted { channel: "#pancernik".into(), nick: "ola".into() }, t0);
        app.apply(&ServerEvent::Quit { nick: "jan".into() }, t0);
        assert!(app.status_line().starts_with("#pancernik (1) · "));
    }
}
