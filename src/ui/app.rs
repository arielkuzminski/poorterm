//! Stan aplikacji i obsługa klawiszy: tryb zwykły, wybór wiadomości i podgląd.

use std::{collections::HashMap, time::Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::{
    chat_view::{Scroll, scroll_by, scroll_to_msg, visible_range},
    input::{Completer, LineEditor},
    layout::{LayoutCache, LayoutOpts, VisualRow},
};
use crate::{
    model::{Channel, Message},
    poorchat::{decoder::ServerEvent, tags::AttachmentKind},
    text::{plain_text, strip_controls, urls_in_text},
};

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    Normal,
    /// Wybrana wiadomość (klucz: `id` albo `label`).
    Select { msg_id: String },
    /// Duży podgląd obrazka: klucz wiadomości, adres obrazka, strona do otwarcia i ewentualny
    /// błąd pobrania (pokazywany zamiast „ładowanie…").
    Preview { key: String, image_url: String, open_url: Option<String>, error: Option<String> },
    /// Okno wyboru kanału (`Ctrl+G` domyślnie): wpisany filtr i zaznaczona pozycja listy.
    Channels { filter: String, idx: usize },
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
    /// Przejście na inny kanał (IRC PART/JOIN i pobranie danych nowego kanału).
    SwitchChannel(String),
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
    /// Bufory kanałów, które nie są teraz widoczne (klucz: nazwa małymi literami).
    pub parked: HashMap<String, Channel>,
    /// Kanały do wyboru w oknie kanałów: z `config.toml` oraz otwarte w tej sesji.
    pub choices: Vec<String>,
    /// Litera `Ctrl+<litera>` otwierająca okno kanałów.
    pub picker_key: char,
}

/// Argument komendy `/join` (`None`, gdy wiersz nie jest `/join`). Pusty oznacza samo `/join`.
fn join_argument(line: &str) -> Option<&str> {
    if line == "/join" {
        return Some("");
    }
    line.strip_prefix("/join ").map(str::trim)
}

/// Nazwa kanału z wpisu użytkownika: brakujący `#` dopisujemy, niepoprawną nazwę odrzucamy.
fn normalize_channel(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let name = if raw.starts_with('#') { raw.to_string() } else { format!("#{raw}") };
    crate::config::valid_channel_name(&name).then_some(name)
}

/// Adresy w tekście wiadomości, osadzeniach i załącznikach (bez duplikatów).
pub fn urls_of(m: &Message) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    let mut push_unique = |u: String| {
        if !urls.contains(&u) {
            urls.push(u);
        }
    };
    // Te same adresy i ta sama kolejność co wyświetlane linki (tokenizacja z layoutu).
    for u in urls_in_text(&m.text) {
        push_unique(u);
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
            parked: HashMap::new(),
            choices: Vec::new(),
            picker_key: crate::config::DEFAULT_PICKER_KEY,
        }
    }

    /// Przełącza widok na kanał `name` (bufor odłożony albo nowy). Zwraca nazwę poprzedniego kanału.
    pub fn enter_channel(&mut self, name: &str) -> String {
        let mut next = self.parked.remove(&name.to_lowercase()).unwrap_or_else(|| Channel::new(name.to_string()));
        next.carry_over(&self.channel);
        let prev = std::mem::replace(&mut self.channel, next);
        let prev_name = prev.name.clone();
        self.parked.insert(prev.name.to_lowercase(), prev);
        if !self.choices.iter().any(|c| c.eq_ignore_ascii_case(name)) {
            self.choices.push(name.to_string());
        }
        self.scroll = Scroll::Bottom;
        self.new_since_scroll = 0;
        self.reply_to = None;
        self.mode = Mode::Normal;
        // Żądanie starszej historii dotyczyło poprzedniego kanału; wynik i tak trafi do jego bufora.
        self.older_loading = false;
        // Pamięć układu jest kluczowana rewizją osi czasu, więc po zmianie bufora czyścimy ją.
        self.layout = LayoutCache::new();
        self.status = format!("kanał: {name}");
        prev_name
    }

    /// Kanały pasujące do filtra (bez rozróżniania wielkości liter): bieżący i zapisane w `choices`.
    pub fn channel_options(&self, filter: &str) -> Vec<String> {
        let mut all: Vec<String> = vec![self.channel.name.clone()];
        for c in &self.choices {
            if !all.iter().any(|x| x.eq_ignore_ascii_case(c)) {
                all.push(c.clone());
            }
        }
        let needle = filter.to_lowercase();
        all.into_iter().filter(|c| c.to_lowercase().contains(&needle)).collect()
    }

    fn open_channel_picker(&mut self) {
        self.mode = Mode::Channels { filter: String::new(), idx: 0 };
    }

    /// Klawisze okna kanałów: `↑`/`↓` wybór, wpisywanie filtruje, `Enter` przechodzi, `Esc` zamyka.
    fn channels_key(&mut self, key: KeyEvent, filter: String, idx: usize) -> Vec<Action> {
        let options = self.channel_options(&filter);
        let mut next_filter = filter.clone();
        let mut next_idx = idx;
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                return Vec::new();
            }
            KeyCode::Up => next_idx = idx.saturating_sub(1),
            KeyCode::Down => next_idx = (idx + 1).min(options.len().saturating_sub(1)),
            KeyCode::Backspace => {
                next_filter.pop();
                next_idx = 0;
            }
            KeyCode::Char(c) if !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                next_filter.push(c);
                next_idx = 0;
            }
            KeyCode::Enter => {
                self.mode = Mode::Normal;
                // Zaznaczona pozycja, a jeśli filtr jest poprawną nazwą spoza listy, wejście na nią.
                let target = options.get(idx).cloned().or_else(|| normalize_channel(&filter));
                return match target {
                    Some(name) if name.eq_ignore_ascii_case(&self.channel.name) => {
                        self.status = format!("już jesteś na {name}");
                        Vec::new()
                    }
                    Some(name) => vec![Action::SwitchChannel(name)],
                    None => {
                        self.status = String::from("brak kanału do wyboru");
                        Vec::new()
                    }
                };
            }
            _ => {}
        }
        self.mode = Mode::Channels { filter: next_filter, idx: next_idx };
        Vec::new()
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

    /// Upływ czasu. Zwraca `true`, gdy zmieniło się coś widocznego (np. oczekująca → nieudana),
    /// a więc trzeba przerysować ekran.
    pub fn on_tick(&mut self, now: Instant) -> bool {
        let before = self.channel.timeline.revision();
        self.channel.tick(now);
        self.channel.timeline.revision() != before
    }

    /// Wklejony tekst (bracketed paste): nowe linie i tabulatory → spacje, znaki sterujące
    /// usunięte; trafia do edytora bez wysyłania i bez dopełniania Tab. Tylko w trybie zwykłym.
    pub fn on_paste(&mut self, text: &str) {
        if self.mode != Mode::Normal {
            return;
        }
        let flattened = text.replace("\r\n", " ");
        let clean = strip_controls(&flattened);
        if clean.is_empty() {
            return;
        }
        self.completer.reset();
        let (kept, truncated) = truncate_at_grapheme(&clean, crate::model::channel::MAX_SEND_BYTES);
        self.editor.insert_str(kept);
        self.status = if truncated {
            format!("wklejka obcięta do {} B", crate::model::channel::MAX_SEND_BYTES)
        } else {
            String::new()
        };
    }

    /// Błąd pobrania pełnego obrazka dla podglądu `key`; ignorowany, gdy podgląd już zamknięto
    /// albo dotyczy innej wiadomości.
    pub fn set_preview_error(&mut self, key: &str, msg: &str) {
        if let Mode::Preview { key: active, error, .. } = &mut self.mode
            && active == key
        {
            *error = Some(strip_controls(msg));
        }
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
        let text = format!("↩ {}: {}", strip_controls(&m.nick), plain_text(&m.text));
        Some(super::layout::truncate_width(&text, 60))
    }

    pub fn on_key(&mut self, key: KeyEvent, now: Instant, view_height: u16) -> Vec<Action> {
        if key.kind == KeyEventKind::Release {
            return Vec::new();
        }
        self.view_height = view_height.max(1);
        // Ctrl+C kończy program w każdym trybie. AltGr (Windows: Ctrl+Alt) pisze litery, nie skrót.
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT) {
            return vec![Action::Quit];
        }
        match self.mode.clone() {
            Mode::Normal => self.normal_key(key, now),
            Mode::Select { msg_id } => self.select_key(key, &msg_id),
            Mode::Preview { key: msg_key, open_url, .. } => self.preview_key(key, &msg_key, open_url),
            Mode::Channels { filter, idx } => self.channels_key(key, filter, idx),
        }
    }

    fn normal_key(&mut self, key: KeyEvent, now: Instant) -> Vec<Action> {
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        // AltGr na Windows to Ctrl+Alt: traktujemy jak zwykłe wpisywanie znaku, nie skrót Ctrl.
        let altgr = key.modifiers.contains(KeyModifiers::CONTROL) && alt;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL) && !altgr;
        if self.completer.is_open() {
            if let Some(actions) = self.popup_key(key, ctrl, altgr) {
                return actions;
            }
        } else if !matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            self.completer.reset();
        }
        match key.code {
            KeyCode::Char('w') if ctrl => self.editor.delete_word_back(),
            KeyCode::Char('a') if ctrl => self.editor.home(),
            KeyCode::Char('e') if ctrl => self.editor.end(),
            KeyCode::Char('u') if ctrl => return self.scroll_page(-i32::from((self.view_height / 2).max(1))),
            KeyCode::Char('d') if ctrl => return self.scroll_page(i32::from((self.view_height / 2).max(1))),
            // Alt+znak (na macOS Option jako Meta) nie wstawia znaku; AltGr tak.
            KeyCode::Char(c) if altgr || (!ctrl && !alt) => {
                self.editor.insert(c);
                self.status.clear();
            }
            KeyCode::Enter => return self.submit(now),
            KeyCode::Char(c) if ctrl && c == self.picker_key => self.open_channel_picker(),
            KeyCode::Backspace => self.editor.backspace(),
            KeyCode::Delete => self.editor.delete(),
            // Pusta linia w trybie odpowiedzi: `←` wraca do zaznaczenia tej samej wiadomości.
            KeyCode::Left if self.editor.is_empty() && self.reply_to.is_some() => self.back_to_select(),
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
                let candidates = self.completion_candidates();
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

    /// Anuluje odpowiedź i wraca do zaznaczenia wiadomości, na którą odpowiadano.
    fn back_to_select(&mut self) {
        if let Some(key) = self.reply_to.take().filter(|key| self.message_keys().contains(key)) {
            self.ensure_selected_visible(&key);
            self.mode = Mode::Select { msg_id: key };
        }
    }

    /// Nicki (wg aktywności) i emotki, z których Tab wybiera podpowiedź.
    fn completion_candidates(&self) -> Vec<String> {
        let mut candidates: Vec<String> =
            self.channel.nicks_by_activity().into_iter().map(str::to_string).collect();
        candidates.extend(self.channel.emotes.names().into_iter().map(str::to_string));
        candidates
    }

    /// Klawisze przy otwartej liście podpowiedzi. `None` = lista się zamyka, a klawisz idzie dalej normalnie.
    fn popup_key(&mut self, key: KeyEvent, ctrl: bool, altgr: bool) -> Option<Vec<Action>> {
        let plain_char = matches!(key.code, KeyCode::Char(_)) && (altgr || !ctrl);
        match key.code {
            KeyCode::Enter => {
                self.completer.accept(&mut self.editor);
            }
            KeyCode::Esc => self.completer.reset(),
            KeyCode::Tab | KeyCode::Down | KeyCode::BackTab | KeyCode::Up => {
                let candidates = self.completion_candidates();
                let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
                let forward = matches!(key.code, KeyCode::Tab | KeyCode::Down);
                self.completer.complete(&mut self.editor, &refs, forward);
            }
            KeyCode::Backspace => {
                self.editor.backspace();
                self.refresh_popup();
            }
            KeyCode::Char(c) if plain_char => {
                self.editor.insert(c);
                self.status.clear();
                self.refresh_popup();
            }
            _ => {
                self.completer.reset();
                return None;
            }
        }
        Some(Vec::new())
    }

    fn refresh_popup(&mut self) {
        let candidates = self.completion_candidates();
        let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
        self.completer.refresh(&self.editor, &refs);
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
        if let Some(arg) = join_argument(text.trim()) {
            if arg.is_empty() {
                self.editor.take();
                self.open_channel_picker();
                return Vec::new();
            }
            let Some(name) = normalize_channel(arg) else {
                self.status = format!("niepoprawna nazwa kanału: {arg}");
                return Vec::new();
            };
            self.editor.take();
            if name.eq_ignore_ascii_case(&self.channel.name) {
                self.status = format!("już jesteś na {name}");
                return Vec::new();
            }
            return vec![Action::SwitchChannel(name)];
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
        match self.channel.compose_ex(&text, reply_id.as_deref(), now) {
            Some(composed) => {
                self.editor.take();
                self.reply_to = None;
                self.scroll = Scroll::Bottom;
                self.new_since_scroll = 0;
                if composed.truncated {
                    self.status = String::from("wiadomość za długa — została obcięta");
                }
                composed.lines.into_iter().map(Action::SendLine).collect()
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
        self.scroll = scroll_by(&self.scroll, rows, delta, height);
        if self.scroll == Scroll::Bottom {
            self.new_since_scroll = 0;
        }
        // Doczytujemy historię, gdy widok jest na pierwszej stronie od góry, a nie dopiero po dojściu do samego końca.
        let near_top = visible_range(&self.scroll, rows, height).start <= usize::from(height);
        if delta < 0 && near_top {
            return self.request_older();
        }
        Vec::new()
    }

    /// Prosi o starszą stronę historii, o ile poprzednia prośba jeszcze trwa lub nie ma czego doczytać.
    fn request_older(&self) -> Vec<Action> {
        if self.older_loading || self.channel.timeline.oldest_id().is_none() {
            return Vec::new();
        }
        vec![Action::LoadOlder]
    }

    fn select_key(&mut self, key: KeyEvent, msg_id: &str) -> Vec<Action> {
        let keys = self.message_keys();
        let pos = keys.iter().position(|k| k == msg_id);
        // Litery, cyfry i → działają tylko bez Ctrl/Alt (Ctrl+R itp. nie mogą wywołać akcji).
        let plain = !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let code = match key.code {
            KeyCode::Char(_) | KeyCode::Left | KeyCode::Right if !plain => return Vec::new(),
            other => other,
        };
        match code {
            KeyCode::Esc | KeyCode::Left => self.mode = Mode::Normal,
            KeyCode::Up | KeyCode::Char('k') => {
                if let Some(p) = pos.filter(|p| *p > 0) {
                    let next = keys[p - 1].clone();
                    self.ensure_selected_visible(&next);
                    self.mode = Mode::Select { msg_id: next };
                } else if pos == Some(0) {
                    // Na pierwszej wiadomości `↑` sięga po starszą historię.
                    return self.request_older();
                }
            }
            KeyCode::PageUp => return self.scroll_page(-i32::from(self.view_height)),
            KeyCode::PageDown => return self.scroll_page(i32::from(self.view_height)),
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
            KeyCode::Char('r') | KeyCode::Right => {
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
                        self.mode = Mode::Preview {
                            key: msg_id.to_string(),
                            image_url: image_url.clone(),
                            open_url,
                            error: None,
                        };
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
        let plain = !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let code = match key.code {
            KeyCode::Char(_) if !plain => return Vec::new(),
            other => other,
        };
        match code {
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

/// Obcina tekst do `max` bajtów na granicy grafemu (nigdy w środku znaku ani klastra emoji).
fn truncate_at_grapheme(text: &str, max: usize) -> (&str, bool) {
    if text.len() <= max {
        return (text, false);
    }
    let mut end = 0;
    for g in unicode_segmentation::UnicodeSegmentation::graphemes(text, true) {
        if end + g.len() > max {
            break;
        }
        end += g.len();
    }
    (&text[..end], true)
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
    fn select_right_arrow_starts_reply() {
        let mut app = app_with(&["@msgid=m1 :nick1!u@h PRIVMSG #pancernik :pierwsza"]);
        let t0 = Instant::now();
        app.on_key(key(KeyCode::Up), t0, 20);
        app.on_key(key(KeyCode::Right), t0, 20);
        assert_eq!(app.reply_to.as_deref(), Some("m1"));
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn select_left_arrow_returns_to_typing() {
        let mut app = app_with(&["@msgid=m1 :nick1!u@h PRIVMSG #pancernik :pierwsza"]);
        let t0 = Instant::now();
        app.on_key(key(KeyCode::Up), t0, 20);
        app.on_key(key(KeyCode::Left), t0, 20);
        assert_eq!(app.mode, Mode::Normal);
        assert!(app.reply_to.is_none());
    }

    #[test]
    fn left_on_empty_reply_returns_to_same_message() {
        let mut app = app_with(&[
            "@msgid=m0 :n!u@h PRIVMSG #pancernik :t0",
            "@msgid=m1 :n!u@h PRIVMSG #pancernik :t1",
            "@msgid=m2 :n!u@h PRIVMSG #pancernik :t2",
        ]);
        let t0 = Instant::now();
        app.mode = Mode::Select { msg_id: "m1".into() };
        app.on_key(key(KeyCode::Right), t0, 20);
        assert_eq!(app.reply_to.as_deref(), Some("m1"));
        app.on_key(key(KeyCode::Left), t0, 20);
        assert!(app.reply_to.is_none());
        assert_eq!(app.mode, Mode::Select { msg_id: "m1".into() });
    }

    #[test]
    fn left_with_text_in_reply_moves_cursor_only() {
        let mut app = app_with(&["@msgid=m1 :nick1!u@h PRIVMSG #pancernik :pierwsza"]);
        let t0 = Instant::now();
        app.reply_to = Some("m1".into());
        typing(&mut app, "ab", t0);
        app.on_key(key(KeyCode::Left), t0, 20);
        assert_eq!(app.reply_to.as_deref(), Some("m1"));
        assert_eq!(app.mode, Mode::Normal);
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
    fn pgup_near_top_requests_older_before_reaching_it() {
        let lines: Vec<String> = (0..8).map(|i| format!("@msgid=m{i} :n!u@h PRIVMSG #pancernik :t{i}")).collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let mut app = app_with(&refs);
        app.view_height = 2;
        app.scroll = Scroll::Anchored { msg_id: "m4".into(), row_offset: 0 };
        // Start z wiersza 4 na 2: po przewinięciu start = 2 (≤ wysokość), więc już doczytujemy.
        let actions = app.on_key(key(KeyCode::PageUp), Instant::now(), 2);
        assert_eq!(actions, vec![Action::LoadOlder]);
    }

    #[test]
    fn pgup_in_select_mode_scrolls_and_keeps_selection() {
        let lines: Vec<String> = (0..8).map(|i| format!("@msgid=m{i} :n!u@h PRIVMSG #pancernik :t{i}")).collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let mut app = app_with(&refs);
        app.view_height = 2;
        app.mode = Mode::Select { msg_id: "m7".into() };
        let before = app.scroll.clone();
        let actions = app.on_key(key(KeyCode::PageUp), Instant::now(), 2);
        assert!(actions.is_empty());
        assert_ne!(app.scroll, before);
        assert_eq!(app.mode, Mode::Select { msg_id: "m7".into() });
    }

    #[test]
    fn up_on_first_message_requests_older() {
        let mut app = app_with(&["@msgid=m0 :n!u@h PRIVMSG #pancernik :t0", "@msgid=m1 :n!u@h PRIVMSG #pancernik :t1"]);
        app.view_height = 2;
        app.mode = Mode::Select { msg_id: "m0".into() };
        let actions = app.on_key(key(KeyCode::Up), Instant::now(), 2);
        assert_eq!(actions, vec![Action::LoadOlder]);
        assert_eq!(app.mode, Mode::Select { msg_id: "m0".into() });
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
    fn key_mod(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new_with_kind_and_state(code, modifiers, KeyEventKind::Press, KeyEventState::NONE)
    }

    #[test]
    fn ctrl_c_quits_in_every_mode() {
        let ctrl_c = key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL);
        let t0 = Instant::now();
        let mut app = app_with(&["@msgid=m1 :nick1!u@h PRIVMSG #pancernik :x"]);
        assert_eq!(app.on_key(ctrl_c, t0, 20), vec![Action::Quit], "Normal");
        app.mode = Mode::Select { msg_id: "m1".into() };
        assert_eq!(app.on_key(ctrl_c, t0, 20), vec![Action::Quit], "Select");
        app.mode = Mode::Preview { key: "m1".into(), image_url: "u".into(), open_url: None, error: None };
        assert_eq!(app.on_key(ctrl_c, t0, 20), vec![Action::Quit], "Preview");
    }

    #[test]
    fn select_letters_ignore_ctrl_and_alt() {
        let t0 = Instant::now();
        let mut app = app_with(&["@msgid=m1 :nick1!u@h PRIVMSG #pancernik :patrz https://youtu.be/abc"]);
        app.mode = Mode::Select { msg_id: "m1".into() };
        for m in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
            for c in ['r', 's', 'o', 'p', 'j', 'k', '1'] {
                assert!(app.on_key(key_mod(KeyCode::Char(c), m), t0, 20).is_empty(), "{c} {m:?}");
                assert_eq!(app.mode, Mode::Select { msg_id: "m1".into() });
            }
        }
        assert!(app.reply_to.is_none());
        assert!(!app.channel.timeline.get("m1").unwrap().spoiler_revealed);
        // Bez modyfikatora nadal działa.
        assert_eq!(app.on_key(key(KeyCode::Char('o')), t0, 20).len(), 1);
    }

    #[test]
    fn preview_letters_ignore_ctrl_and_alt() {
        let t0 = Instant::now();
        let mut app = app_with(&[]);
        app.mode = Mode::Preview {
            key: "m1".into(),
            image_url: "u".into(),
            open_url: Some("https://x.pl".into()),
            error: None,
        };
        for m in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
            for c in ['q', 'o', 'p'] {
                assert!(app.on_key(key_mod(KeyCode::Char(c), m), t0, 20).is_empty(), "{c} {m:?}");
                assert!(matches!(app.mode, Mode::Preview { .. }));
            }
        }
        assert_eq!(app.on_key(key(KeyCode::Char('o')), t0, 20), vec![Action::OpenUrl("https://x.pl".into())]);
    }

    #[test]
    fn alt_char_is_not_inserted_but_shortcuts_remain() {
        let t0 = Instant::now();
        let mut app = app_with(&[]);
        app.on_key(key_mod(KeyCode::Char('b'), KeyModifiers::ALT), t0, 20);
        assert!(app.editor.is_empty(), "Alt+b nie wstawia znaku");
        typing(&mut app, "abc", t0);
        app.on_key(key_mod(KeyCode::Char('a'), KeyModifiers::CONTROL), t0, 20);
        app.on_key(key(KeyCode::Char('x')), t0, 20);
        assert_eq!(app.editor.text(), "xabc", "Ctrl+A = Home");
        app.on_key(key_mod(KeyCode::Char('e'), KeyModifiers::CONTROL), t0, 20);
        app.on_key(key(KeyCode::Char('y')), t0, 20);
        assert_eq!(app.editor.text(), "xabcy", "Ctrl+E = End");
    }

    #[test]
    fn alt_up_still_selects_message() {
        let mut app = app_with(&["@msgid=m1 :nick1!u@h PRIVMSG #pancernik :x"]);
        let t0 = Instant::now();
        typing(&mut app, "tekst", t0);
        app.on_key(key_mod(KeyCode::Up, KeyModifiers::ALT), t0, 20);
        assert!(matches!(app.mode, Mode::Select { .. }));
    }

    #[test]
    fn altgr_letters_are_inserted() {
        // Windows zgłasza AltGr jako Ctrl+Alt: litery polskie muszą trafić do pola.
        let mut app = app_with(&[]);
        app.on_key(key_mod(KeyCode::Char('ą'), KeyModifiers::CONTROL | KeyModifiers::ALT), Instant::now(), 20);
        assert_eq!(app.editor.text(), "ą");
    }

    #[test]
    fn on_tick_reports_pending_turning_failed() {
        let mut app = app_with(&[]);
        let t0 = Instant::now();
        typing(&mut app, "hej", t0);
        app.on_key(key(KeyCode::Enter), t0, 20);
        assert!(!app.on_tick(t0), "nic się nie zmieniło");
        assert!(app.on_tick(t0 + std::time::Duration::from_secs(600)), "Pending -> Failed");
        assert!(!app.on_tick(t0 + std::time::Duration::from_secs(601)), "już nic");
    }

    #[test]
    fn paste_flattens_newlines_and_does_not_send() {
        let mut app = app_with(&[]);
        let t0 = Instant::now();
        typing(&mut app, "a ", t0);
        app.on_paste("linia1\r\nlinia2\nlinia3\tkoniec\x1b[31m\x07");
        assert_eq!(app.editor.text(), "a linia1 linia2 linia3 koniec[31m");
        assert!(app.channel.timeline.is_empty(), "wklejenie nie wysyła");
        assert_eq!(app.channel.timeline.len(), 0);
    }

    #[test]
    fn join_command_switches_or_opens_picker() {
        let mut app = app_with(&[]);
        let t0 = Instant::now();
        typing(&mut app, "/join #biedaczattv", t0);
        let actions = app.on_key(key(KeyCode::Enter), t0, 20);
        assert_eq!(actions, vec![Action::SwitchChannel("#biedaczattv".into())]);
        assert!(app.editor.is_empty());
        typing(&mut app, "/join", t0);
        app.on_key(key(KeyCode::Enter), t0, 20);
        assert!(matches!(app.mode, Mode::Channels { .. }));
        app.on_key(key(KeyCode::Esc), t0, 20);
        typing(&mut app, "/join bad name", t0);
        assert!(app.on_key(key(KeyCode::Enter), t0, 20).is_empty());
        assert!(app.status.contains("niepoprawna"), "{}", app.status);
        assert_eq!(app.editor.text(), "/join bad name", "zły wpis zostaje w polu do poprawy");
    }

    #[test]
    fn ctrl_k_picker_filters_and_switches() {
        let mut app = app_with(&[]);
        let t0 = Instant::now();
        app.choices = vec!["#biedaczattv".into(), "#pancernik3".into()];
        app.on_key(key_mod(KeyCode::Char('g'), KeyModifiers::CONTROL), t0, 20);
        assert!(matches!(app.mode, Mode::Channels { .. }));
        typing(&mut app, "bied", t0);
        assert_eq!(app.channel_options("bied"), vec!["#biedaczattv".to_string()]);
        let actions = app.on_key(key(KeyCode::Enter), t0, 20);
        assert_eq!(actions, vec![Action::SwitchChannel("#biedaczattv".into())]);
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn picker_on_current_channel_only_reports() {
        let mut app = app_with(&[]);
        let t0 = Instant::now();
        app.on_key(key_mod(KeyCode::Char('g'), KeyModifiers::CONTROL), t0, 20);
        assert!(app.on_key(key(KeyCode::Enter), t0, 20).is_empty());
        assert!(app.status.contains("już jesteś"));
    }

    #[test]
    fn enter_channel_parks_old_buffer_and_restores_it() {
        let mut app = app_with(&["@msgid=m1 :nick1!u@h PRIVMSG #pancernik :hej"]);
        app.channel.my_nick = "Wotan91".into();
        let prev = app.enter_channel("#biedaczattv");
        assert_eq!(prev, "#pancernik");
        assert_eq!(app.channel.name, "#biedaczattv");
        assert_eq!(app.channel.my_nick, "Wotan91", "nick przechodzi na nowy kanał");
        assert!(app.channel.timeline.is_empty(), "nowy kanał ma pusty bufor");
        assert!(app.parked.get("#pancernik").is_some_and(|c| !c.timeline.is_empty()));
        assert!(app.choices.iter().any(|c| c == "#biedaczattv"));
        app.enter_channel("#pancernik");
        assert_eq!(app.channel.name, "#pancernik");
        assert_eq!(app.channel.timeline.len(), 1, "powrót przywraca bufor z wiadomościami");
        assert!(!app.parked.contains_key("#biedaczattv") || app.parked["#biedaczattv"].timeline.is_empty());
    }

    #[test]
    fn completion_list_keys_move_accept_and_close() {
        let mut app = app_with(&[]);
        let t0 = Instant::now();
        let names = ["VR4Y", "VR4", "Kasia"];
        app.apply(
            &ServerEvent::Names {
                channel: "#pancernik".into(),
                entries: names.iter().map(|n| ((*n).into(), String::new())).collect(),
            },
            t0,
        );
        typing(&mut app, "VR", t0);
        app.on_key(key(KeyCode::Tab), t0, 20);
        assert!(app.completer.is_open());
        assert_eq!(app.editor.text(), "VR", "lista nie wstawia od razu");
        app.on_key(key(KeyCode::Down), t0, 20);
        assert_eq!(app.completer.popup().map(|(_, i)| i), Some(1));
        app.on_key(key(KeyCode::Enter), t0, 20);
        // Kolejność: aktywność, potem alfabetycznie — więc `VR4` przed `VR4Y`; Down wybiera `VR4Y`.
        assert_eq!(app.editor.text(), "VR4Y: ");
        assert!(!app.completer.is_open());
        // Jedno dopasowanie („Ka” → Kasia) uzupełnia od razu, bez listy.
        typing(&mut app, "Ka", t0);
        app.on_key(key(KeyCode::Tab), t0, 20);
        assert_eq!(app.editor.text(), "VR4Y: Kasia ");
        assert!(!app.completer.is_open());
        // Esc przy otwartej liście zamyka ją i nie zmienia trybu.
        typing(&mut app, "V", t0);
        app.on_key(key(KeyCode::Tab), t0, 20);
        assert!(app.completer.is_open());
        app.on_key(key(KeyCode::Esc), t0, 20);
        assert!(!app.completer.is_open());
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn paste_does_not_trigger_tab_completion_cycle() {
        let mut app = app_with(&[]);
        let t0 = Instant::now();
        let names = ["Kasia", "Kama"];
        app.apply(
            &ServerEvent::Names {
                channel: "#pancernik".into(),
                entries: names.iter().map(|n| ((*n).into(), String::new())).collect(),
            },
            t0,
        );
        typing(&mut app, "ka", t0);
        // Dwa dopasowania: Tab otwiera listę, Enter wstawia zaznaczonego.
        app.on_key(key(KeyCode::Tab), t0, 20);
        app.on_key(key(KeyCode::Enter), t0, 20);
        let completed = app.editor.text();
        assert!(completed == "Kasia: " || completed == "Kama: ", "{completed}");
        // Wklejka na początku linii o tej samej długości co wstawka: kursor trafia dokładnie tam,
        // gdzie stoi koniec ostatniego dopełnienia, więc bez resetu Tab kontynuowałby stary cykl.
        // Kursor przesuwamy bezpośrednio w edytorze: klawisz (Home) sam zresetowałby dopełnianie.
        app.editor.home();
        let filler = "x".repeat(completed.len());
        app.on_paste(&filler);
        let before = app.editor.text();
        assert_eq!(before, format!("{filler}{completed}"));
        app.on_key(key(KeyCode::Tab), t0, 20);
        assert_eq!(app.editor.text(), before, "Tab po wklejce nie może podmienić tekstu starym cyklem");
    }

    #[test]
    fn paste_is_truncated_at_grapheme_boundary_to_send_limit() {
        use crate::model::channel::MAX_SEND_BYTES;
        let mut app = app_with(&[]);
        app.on_paste(&"a".repeat(MAX_SEND_BYTES + 500));
        assert_eq!(app.editor.text().len(), MAX_SEND_BYTES);
        assert!(app.status.contains("obcięta"), "{}", app.status);

        // Wielobajtowe klastry: 4096 nie dzieli się przez 25 (rodzina emoji), więc cięcie musi cofnąć się do granicy.
        let mut app = app_with(&[]);
        let family = "👨\u{200D}👩\u{200D}👧"; // 18 B
        app.on_paste(&family.repeat(400));
        let text = app.editor.text();
        assert!(text.len() <= MAX_SEND_BYTES);
        assert_eq!(text.len() % family.len(), 0, "nie rozcięto klastra");
        assert_eq!(text.len(), (MAX_SEND_BYTES / family.len()) * family.len());

        // Wklejka w limicie przechodzi bez zmian i bez ostrzeżenia.
        let mut app = app_with(&[]);
        app.on_paste("żółw");
        assert_eq!(app.editor.text(), "żółw");
        assert!(app.status.is_empty());
    }

    #[test]
    fn paste_ignored_outside_normal_mode() {
        let mut app = app_with(&[]);
        app.mode = Mode::Select { msg_id: "m1".into() };
        app.on_paste("x");
        assert!(app.editor.is_empty());
    }

    #[test]
    fn preview_error_is_stored_for_matching_key_only() {
        let mut app = app_with(&[]);
        app.mode = Mode::Preview { key: "m1".into(), image_url: "u".into(), open_url: None, error: None };
        app.set_preview_error("inny", "x");
        assert!(matches!(&app.mode, Mode::Preview { error: None, .. }));
        app.set_preview_error("m1", "HTTP 404\x1b[2J");
        assert!(matches!(&app.mode, Mode::Preview { error: Some(e), .. } if e == "HTTP 404[2J"));
        // Po zamknięciu podglądu spóźniony błąd nic nie robi.
        app.mode = Mode::Normal;
        app.set_preview_error("m1", "x");
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn reply_bar_has_no_irc_codes() {
        let mut app = app_with(&["@msgid=m1 :nick1!u@h PRIVMSG #pancernik :\x0304czerwony\x0f tekst"]);
        app.reply_to = Some("m1".into());
        assert_eq!(app.reply_bar().as_deref(), Some("↩ nick1: czerwony tekst"));
    }

    #[test]
    fn urls_of_matches_displayed_links() {
        let mut app = app_with(&["@msgid=m1 :nick1!u@h PRIVMSG #pancernik :\x0304https://a.pl/x\x03 i (https://b.pl/y)."]);
        let m = app.channel.timeline.get_mut("m1").unwrap().clone();
        assert_eq!(urls_of(&m), vec!["https://a.pl/x".to_string(), "https://b.pl/y".to_string()]);
    }

}
