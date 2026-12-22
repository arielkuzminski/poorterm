//! Stan aplikacji i obsługa klawiszy: tryb zwykły, wybór wiadomości i podgląd.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::{
    chat_view::{Scroll, scroll_by, scroll_to_msg, visible_range},
    input::{Completer, LineEditor},
    layout::{LayoutCache, LayoutOpts, VisualRow},
};
use crate::{
    api::HotPage,
    model::{Channel, Message, Timeline},
    poorchat::{
        decoder::{BlockEntry, ServerEvent},
        tags::AttachmentKind,
    },
    text::{plain_text, strip_controls, urls_in_text},
};

/// Okno czasowe parzących wiadomości (w godzinach).
pub const HOT_RANGE_HOURS: u32 = 24;

/// Maksymalny odstęp między dwoma `←`, żeby zadziałały jak `←←` (powrót na najnowsze, ADR-0016).
pub const DOUBLE_LEFT_WINDOW: Duration = Duration::from_millis(400);

/// Stan widoku parzących wiadomości z ostatnich 24h (`/hot`, `Ctrl+T`).
pub struct HotView {
    pub channel: String,
    pub page: u32,
    pub last_page: u32,
    pub total: u32,
    /// Numer strony aktualnie pobieranej w tle (`None`, gdy nic nie jest ładowane).
    pub loading_page: Option<u32>,
    pub error: Option<String>,
    pub timeline: Timeline,
    pub layout: LayoutCache,
    pub scroll: Scroll,
    pub selected: Option<String>,
}

impl HotView {
    pub fn loading(channel: &str, page: u32) -> Self {
        let page = page.max(1);
        Self {
            channel: channel.to_string(),
            page,
            last_page: page,
            total: 0,
            loading_page: Some(page),
            error: None,
            timeline: Timeline::new(),
            layout: LayoutCache::new(),
            scroll: Scroll::Bottom,
            selected: None,
        }
    }

    pub fn is_loading(&self) -> bool {
        self.loading_page.is_some()
    }

    pub fn message_keys(&self) -> Vec<String> {
        self.timeline.iter().filter_map(|m| m.id.clone()).collect()
    }

    fn selected_message(&self) -> Option<&Message> {
        self.selected.as_deref().and_then(|id| self.timeline.get(id))
    }

    fn request_page(&mut self, page: u32) -> Vec<Action> {
        self.loading_page = Some(page);
        self.error = None;
        vec![Action::LoadHot { page }]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    Normal,
    /// Wybrana wiadomość (klucz: `id` albo `label`).
    Select { msg_id: String },
    /// Duży podgląd obrazka: klucz wiadomości, adres obrazka, strona do otwarcia, ewentualny
    /// błąd pobrania oraz czy po zamknięciu wrócić do widoku parzących.
    Preview {
        key: String,
        image_url: String,
        open_url: Option<String>,
        error: Option<String>,
        from_hot: bool,
    },
    /// Okno wyboru kanału (`Ctrl+G` domyślnie): wpisany filtr i zaznaczona pozycja listy.
    Channels { filter: String, idx: usize },
    /// Widok parzących wiadomości z ostatnich 24h (`/hot`, `Ctrl+T`).
    Hot,
    /// Okno listy ignorowanych (`/ignored`, ADR-0017): zaznaczona pozycja.
    Ignored { idx: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    SendLine(String),
    Quit,
    OpenUrl(String),
    OpenPlayer(String),
    LoadOlder,
    LoadHot { page: u32 },
    FetchFull { key: String, url: String },
    ClearScreen,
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
    /// Bieżący stan widoku parzących wiadomości (gdy był otwierany na aktualnym kanale).
    pub hot: Option<HotView>,
    /// Chwila ostatniego `←`, które uzbroiło gest `←←` (ADR-0016).
    last_left: Option<Instant>,
}

/// Komendy klienta. Nazwy porównujemy bez wielkości liter; inny wiersz w postaci `/słowo`
/// nie trafia na kanał (literówka w `/ignore` zdradziłaby, kogo ignorujesz). Tekst zaczynający
/// się od `/` wysyła się jako `//tekst` (ADR-0017).
const COMMANDS: &[&str] = &["/quit", "/exit", "/hot", "/join", "/ignore", "/ignored", "/unignore"];

/// Dzieli wiersz na komendę (małymi literami) i resztę, jeśli zaczyna się od `/litery`.
fn split_command(line: &str) -> Option<(String, &str)> {
    let rest = line.strip_prefix('/')?;
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let word = &rest[..end];
    (!word.is_empty() && word.chars().all(|c| c.is_ascii_alphabetic()))
        .then(|| (format!("/{}", word.to_ascii_lowercase()), rest[end..].trim()))
}

/// Wiersz `/słowo` spoza listy komend: `Some(słowo)`; `//tekst` i `/r/polska` to zwykły tekst.
fn unknown_command(line: &str) -> Option<String> {
    let (cmd, _) = split_command(line)?;
    (!COMMANDS.contains(&cmd.as_str())).then_some(cmd)
}

/// Argument komendy `/hot` (`None`, gdy wiersz nie jest `/hot`). Zwraca numer strony (domyślnie 1).
fn hot_argument(line: &str) -> Option<Result<u32, String>> {
    let (cmd, arg) = split_command(line)?;
    if cmd != "/hot" {
        return None;
    }
    if arg.is_empty() {
        return Some(Ok(1));
    }
    Some(
        arg.parse::<u32>()
            .ok()
            .filter(|&n| n >= 1)
            .ok_or_else(|| format!("niepoprawny numer strony: {arg}")),
    )
}

/// Argument komendy `/join` (`None`, gdy wiersz nie jest `/join`). Pusty oznacza samo `/join`.
fn join_argument(line: &str) -> Option<&str> {
    let (cmd, arg) = split_command(line)?;
    (cmd == "/join").then_some(arg)
}

/// Czasy ignorowania jak w menu klienta WWW (1 godzina, 1 dzień, 7 dni, 30 dni); brak = na zawsze.
const IGNORE_DURATIONS: &[(&str, i64)] = &[("1h", 3600), ("1d", 86_400), ("7d", 604_800), ("30d", 2_592_000)];

/// Polecenie listy ignorowanych (ADR-0017).
#[derive(Debug, PartialEq)]
enum IgnoreCommand<'a> {
    List,
    Add { nick: &'a str, seconds: Option<i64> },
    Remove(&'a str),
}

/// Nick do `BLOCK`/`UNBLOCK`: bez spacji i znaków sterujących, nie kanał, nie parametr końcowy IRC.
fn valid_ignore_nick(nick: &str) -> bool {
    !nick.is_empty()
        && nick.len() <= 64
        && !nick.starts_with(['#', '&', ':'])
        && !nick.chars().any(|c| c.is_whitespace() || c.is_control() || c == ',')
}

/// Rozpoznaje `/ignore [nick [1h|1d|7d|30d]]`, `/ignored` i `/unignore nick` (`None` = inny wiersz).
fn ignore_command(line: &str) -> Option<Result<IgnoreCommand<'_>, String>> {
    let (cmd, rest) = split_command(line)?;
    let cmd = cmd.as_str();
    let args: Vec<&str> = rest.split_whitespace().collect();
    fn nick(raw: &str) -> &str {
        raw.strip_prefix('@').unwrap_or(raw)
    }
    let result = match (cmd, args.as_slice()) {
        ("/ignored", []) | ("/ignore", []) => Ok(IgnoreCommand::List),
        ("/ignore", [who]) => Ok(IgnoreCommand::Add { nick: nick(who), seconds: None }),
        ("/ignore", [who, time]) => match IGNORE_DURATIONS.iter().find(|(k, _)| k.eq_ignore_ascii_case(time)) {
            Some((_, secs)) => Ok(IgnoreCommand::Add { nick: nick(who), seconds: Some(*secs) }),
            None => Err(format!("nieznany czas: {time} (dozwolone: 1h, 1d, 7d, 30d albo nic = na zawsze)")),
        },
        ("/unignore", [who]) => Ok(IgnoreCommand::Remove(nick(who))),
        ("/ignore" | "/ignored" | "/unignore", _) => {
            Err(String::from("użycie: /ignore nick [1h|1d|7d|30d], /unignore nick, /ignored"))
        }
        _ => return None,
    };
    Some(result.and_then(|c| match c {
        IgnoreCommand::Add { nick, .. } | IgnoreCommand::Remove(nick) if !valid_ignore_nick(nick) => {
            Err(format!("niepoprawny nick: {nick}"))
        }
        c => Ok(c),
    }))
}

/// Chwila wygaśnięcia do paska stanu: „do 24.12 10:41” albo „na zawsze”.
fn describe_expiry(expires_at: Option<chrono::DateTime<chrono::Utc>>) -> String {
    match expires_at {
        Some(t) => format!("do {}", t.with_timezone(&chrono::Local).format("%d.%m %H:%M")),
        None => String::from("na zawsze"),
    }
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
            hot: None,
            last_left: None,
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
        self.hot = None;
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

    /// Otwiera widok parzących wiadomości z ostatnich 24h na wskazanej stronie.
    pub fn open_hot(&mut self, page: u32) -> Vec<Action> {
        let page = page.max(1);
        self.completer.reset();
        self.status.clear();
        self.hot = Some(HotView::loading(&self.channel.name, page));
        self.mode = Mode::Hot;
        vec![Action::ClearScreen, Action::LoadHot { page }]
    }

    /// Wstawia pobraną stronę parzących (ignoruje spóźnioną odpowiedź z innego kanału/strony).
    /// Zwraca `true`, gdy ekran jest w trybie parzących i wymaga wyczyszczenia z poprzednich obrazków.
    pub fn apply_hot_page(&mut self, for_channel: &str, page: u32, result: Result<HotPage, String>) -> bool {
        let Some(hot) = self.hot.as_mut() else {
            return false;
        };
        if !hot.channel.eq_ignore_ascii_case(for_channel) || hot.loading_page != Some(page) {
            return false;
        }
        hot.loading_page = None;
        match result {
            Ok(data) => {
                let mut timeline = Timeline::new();
                let messages: Vec<Message> = data.items.iter().map(Message::from_history).collect();
                for m in self.channel.without_blocked(messages) {
                    timeline.push(m);
                }
                let first_key = timeline.iter().find_map(|m| m.id.clone());
                hot.page = data.page;
                hot.last_page = data.last_page;
                hot.total = data.total;
                hot.error = None;
                hot.timeline = timeline;
                hot.layout = LayoutCache::new();
                hot.selected = first_key.clone();
                hot.scroll = match first_key {
                    Some(msg_id) => Scroll::Anchored { msg_id, row_offset: 0 },
                    None => Scroll::Bottom,
                };
                matches!(self.mode, Mode::Hot)
            }
            Err(msg) => {
                hot.error = Some(strip_controls(&msg));
                false
            }
        }
    }

    /// Zwraca aktywne wiersze i stan przewijania (widok parzących albo główny czat).
    pub fn active_rows_and_scroll(&mut self) -> (&[VisualRow], Scroll) {
        if matches!(self.mode, Mode::Hot)
            && let Some(hot) = self.hot.as_mut()
        {
            let scroll = hot.scroll.clone();
            let rows = hot.layout.rows(&hot.timeline, &self.channel.emotes, &self.opts, &self.channel.my_nick);
            return (rows, scroll);
        }
        let scroll = self.scroll.clone();
        let rows = self.layout.rows(&self.channel.timeline, &self.channel.emotes, &self.opts, &self.channel.my_nick);
        (rows, scroll)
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
        // Zdarzenia, które usuwają wiadomości: zapamiętujemy kolejność kluczy, żeby kotwica widoku
        // i zaznaczenie przeszły na sąsiada zamiast skoczyć na dół.
        let removes = matches!(
            ev,
            ServerEvent::Blocks(_) | ServerEvent::Block(_) | ServerEvent::ClearUser { .. } | ServerEvent::ClearMessage { .. }
        );
        let keys: Vec<String> = if removes { self.message_keys() } else { Vec::new() };
        self.channel.apply(ev, now);
        if removes {
            self.keep_position(&keys);
        }
        if matches!(ev, ServerEvent::Blocks(_) | ServerEvent::Block(_))
            && let Some(hot) = self.hot.as_mut()
        {
            let hidden: Vec<String> =
                hot.timeline.iter().filter(|m| self.channel.is_blocked(&m.nick)).map(|m| m.nick.clone()).collect();
            for nick in hidden {
                hot.timeline.remove_nick(&nick);
            }
        }
        if matches!(ev, ServerEvent::Message(_)) && self.scroll != Scroll::Bottom {
            self.new_since_scroll += self.channel.timeline.len().saturating_sub(before);
        }
    }

    /// Gdy kotwica widoku albo zaznaczenie wskazują usuniętą wiadomość, przenosi je na najbliższą
    /// zachowaną (najpierw nowszą, potem starszą); bez sąsiadów widok wraca na dół.
    fn keep_position(&mut self, keys_before: &[String]) {
        let replacement = |app: &Self, key: &str| -> Option<Option<String>> {
            if app.find_msg(key).is_some() {
                return None;
            }
            let pos = keys_before.iter().position(|k| k == key)?;
            Some(
                keys_before[pos + 1..]
                    .iter()
                    .chain(keys_before[..pos].iter().rev())
                    .find(|k| app.find_msg(k).is_some())
                    .cloned(),
            )
        };
        if let Scroll::Anchored { msg_id, .. } = &self.scroll
            && let Some(next) = replacement(self, msg_id)
        {
            self.scroll = match next {
                Some(msg_id) => Scroll::Anchored { msg_id, row_offset: 0 },
                None => Scroll::Bottom,
            };
        }
        if let Mode::Select { msg_id } = &self.mode
            && let Some(next) = replacement(self, msg_id)
        {
            self.mode = match next {
                Some(msg_id) => Mode::Select { msg_id },
                None => Mode::Normal,
            };
        }
    }

    /// Upływ czasu. Zwraca `true`, gdy zmieniło się coś widocznego (np. oczekująca → nieudana),
    /// a więc trzeba przerysować ekran.
    pub fn on_tick(&mut self, now: Instant) -> bool {
        let before = self.channel.timeline.revision();
        if self.channel.tick(now) > 0 {
            self.status = String::from("serwer nie przyjął oceny");
        }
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

    /// `+`/`-` na zaznaczonej wiadomości w trybie wyboru: wysyła `.votemessage`; ta sama wartość drugi raz cofa głos.
    fn vote_selected(&mut self, msg_id: &str, value: i32) -> Vec<Action> {
        let Some(m) = self.find_msg(msg_id).cloned() else {
            return Vec::new();
        };
        self.vote_on(&m, value)
    }

    /// `+`/`-` na zaznaczonej wiadomości w widoku parzących (`Mode::Hot`).
    fn vote_hot_selected(&mut self, value: i32) -> Vec<Action> {
        let Some(m) = self.hot.as_ref().and_then(|hot| hot.selected_message()).cloned() else {
            return Vec::new();
        };
        self.vote_on(&m, value)
    }

    /// Wspólna ścieżka głosowania: walidacja, optymistyczny bilans i `.votemessage`.
    fn vote_on(&mut self, m: &Message, value: i32) -> Vec<Action> {
        let Some(id) = m.id.clone() else {
            self.status = String::from("ta wiadomość nie ma jeszcze numeru z serwera, poczekaj chwilę");
            return Vec::new();
        };
        if !self.channel.my_nick.is_empty() && m.nick.eq_ignore_ascii_case(&self.channel.my_nick) {
            self.status = String::from("nie oceniasz własnych wiadomości");
            return Vec::new();
        }
        let prev = self.channel.own_vote(&id);
        let desired = if prev == value { 0 } else { value };
        self.channel.begin_vote(&id, desired, Instant::now());
        // Widok parzących ma własną oś czasu z bilansem z REST; korygujemy go o zmianę własnego głosu.
        if let Some(hm) = self.hot.as_mut().and_then(|hot| hot.timeline.get_mut(&id)) {
            hm.score = Some(hm.score.unwrap_or(0) + (desired - prev));
            hm.touch();
        }
        self.status = match desired {
            1 => String::from("+1 wysłane"),
            -1 => String::from("-1 wysłane"),
            _ => String::from("głos cofnięty"),
        };
        vec![Action::SendLine(format!("PRIVMSG {} :.votemessage {desired} {id}", self.channel.name))]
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
        if matches!(self.mode, Mode::Hot) {
            self.scroll_hot(delta);
            return Vec::new();
        }
        self.scroll_page(delta)
    }

    fn scroll_hot(&mut self, delta: i32) {
        let height = self.view_height;
        if let Some(hot) = self.hot.as_mut() {
            let rows = hot.layout.rows(&hot.timeline, &self.channel.emotes, &self.opts, &self.channel.my_nick);
            hot.scroll = scroll_by(&hot.scroll, rows, delta, height);
        }
    }

    fn ensure_hot_selected_visible(&mut self, msg_id: &str) {
        let height = self.view_height;
        if let Some(hot) = self.hot.as_mut() {
            let rows = hot.layout.rows(&hot.timeline, &self.channel.emotes, &self.opts, &self.channel.my_nick);
            hot.scroll = scroll_to_msg(&hot.scroll, rows, msg_id, height);
        }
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
        if self.double_left(&key, now) {
            self.jump_to_latest();
            return Vec::new();
        }
        match self.mode.clone() {
            Mode::Normal => self.normal_key(key, now),
            Mode::Select { msg_id } => self.select_key(key, &msg_id),
            Mode::Preview { key: msg_key, open_url, from_hot, .. } => {
                self.preview_key(key, &msg_key, open_url, from_hot)
            }
            Mode::Channels { filter, idx } => self.channels_key(key, filter, idx),
            Mode::Hot => self.hot_key(key),
            Mode::Ignored { idx } => self.ignored_key(key, idx),
        }
    }

    /// Pozycje okna ignorowanych: nick i opis wygaśnięcia, alfabetycznie.
    pub fn ignored_entries(&self) -> Vec<(String, String)> {
        self.channel
            .blocked
            .active(chrono::Utc::now())
            .into_iter()
            .map(|e| (e.name.clone(), describe_expiry(e.expires_at)))
            .collect()
    }

    /// Klawisze okna ignorowanych: `↑`/`↓` wybór, `Del`/`u` przestań ignorować, `Esc`/`Enter`/`q` zamknij.
    fn ignored_key(&mut self, key: KeyEvent, idx: usize) -> Vec<Action> {
        // Litery tylko bez Ctrl/Alt: Ctrl+U (przewijanie w czacie) nie może zdjąć ignora.
        if matches!(key.code, KeyCode::Char(_)) && key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return Vec::new();
        }
        let entries = self.ignored_entries();
        let last = entries.len().saturating_sub(1);
        let idx = idx.min(last);
        let mut actions = Vec::new();
        let next = match key.code {
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => {
                self.mode = Mode::Normal;
                return Vec::new();
            }
            KeyCode::Up | KeyCode::Char('k') => idx.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => (idx + 1).min(last),
            KeyCode::Delete | KeyCode::Char('u') => {
                if let Some((name, _)) = entries.get(idx) {
                    actions = self.run_ignore(IgnoreCommand::Remove(name));
                }
                idx.min(entries.len().saturating_sub(2))
            }
            _ => idx,
        };
        self.mode = Mode::Ignored { idx: next };
        actions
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
            KeyCode::Char('t') if ctrl => return self.open_hot(1),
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

    /// Rozpoznaje `←←` w czacie: drugie zwykłe `←` w ciągu `DOUBLE_LEFT_WINDOW` od pierwszego.
    /// Gest uzbraja tylko `←`, które nie przesuwa kursora (tryb wyboru albo puste pole),
    /// więc szybkie `←←` przy edycji tekstu dalej przesuwa kursor. Inny klawisz rozbraja gest.
    fn double_left(&mut self, key: &KeyEvent, now: Instant) -> bool {
        let plain_left = key.code == KeyCode::Left
            && !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT);
        let in_chat = matches!(self.mode, Mode::Normal | Mode::Select { .. });
        if !plain_left || !in_chat {
            self.last_left = None;
            return false;
        }
        if let Some(prev) = self.last_left.take()
            && now.saturating_duration_since(prev) <= DOUBLE_LEFT_WINDOW
        {
            return true;
        }
        if matches!(self.mode, Mode::Select { .. }) || self.editor.is_empty() {
            self.last_left = Some(now);
        }
        false
    }

    /// Powrót na najnowsze wiadomości i do pisania (`←←`): bez odpowiedzi i zaznaczenia; tekst w polu zostaje.
    pub fn jump_to_latest(&mut self) {
        self.mode = Mode::Normal;
        self.reply_to = None;
        self.completer.reset();
        self.scroll = Scroll::Bottom;
        self.new_since_scroll = 0;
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
        if split_command(text.trim()).is_some_and(|(cmd, rest)| matches!(cmd.as_str(), "/quit" | "/exit") && rest.is_empty()) {
            self.editor.take();
            return vec![Action::Quit];
        }
        if let Some(cmd) = unknown_command(text.trim()) {
            self.status = format!("nieznana komenda {cmd} — tekst zaczynający się od / wyślesz jako //…");
            return Vec::new();
        }
        if let Some(res) = hot_argument(text.trim()) {
            return match res {
                Ok(page) => {
                    self.editor.take();
                    self.open_hot(page)
                }
                Err(msg) => {
                    self.status = msg;
                    Vec::new()
                }
            };
        }
        if let Some(res) = ignore_command(text.trim()) {
            return match res {
                Ok(cmd) => {
                    self.editor.take();
                    self.run_ignore(cmd)
                }
                Err(msg) => {
                    self.status = msg;
                    Vec::new()
                }
            };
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
        let text = match text.strip_prefix("//") {
            Some(rest) => format!("/{rest}"),
            None => text,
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

    /// Wykonuje `/ignore`, `/unignore` albo `/ignored`. Lista zmienia się od razu (jak w kliencie WWW),
    /// a serwer dostaje `BLOCK <nick> [sekundy]` / `UNBLOCK <nick>`.
    fn run_ignore(&mut self, cmd: IgnoreCommand<'_>) -> Vec<Action> {
        let now = chrono::Utc::now();
        match cmd {
            IgnoreCommand::List => {
                self.completer.reset();
                self.status.clear();
                self.mode = Mode::Ignored { idx: 0 };
                Vec::new()
            }
            IgnoreCommand::Add { nick, seconds } => {
                if crate::text::nick_eq(nick, &self.channel.my_nick) {
                    self.status = String::from("nie możesz ignorować samego siebie");
                    return Vec::new();
                }
                // Nick w pisowni serwera, jeśli ktoś taki jest na kanale.
                let name = self
                    .channel
                    .users
                    .get(&nick.to_lowercase())
                    .map_or_else(|| nick.to_string(), |u| u.nick.clone());
                let expires_at = seconds.map(|s| now + chrono::TimeDelta::seconds(s));
                let entry = BlockEntry { name: name.clone(), expires_at };
                self.apply(&ServerEvent::Block(entry), Instant::now());
                self.status = format!("ignorujesz {name} ({}) — wiadomości tej osoby są ukryte", describe_expiry(expires_at));
                let line = match seconds {
                    Some(s) => format!("BLOCK {name} {s}"),
                    None => format!("BLOCK {name}"),
                };
                vec![Action::SendLine(line)]
            }
            IgnoreCommand::Remove(nick) => {
                if !valid_ignore_nick(nick) {
                    self.status = format!("niepoprawny nick: {nick}");
                    return Vec::new();
                }
                let Some(name) = self
                    .channel
                    .blocked
                    .active(now)
                    .into_iter()
                    .find(|e| crate::text::nick_eq(&e.name, nick))
                    .map(|e| e.name.clone())
                else {
                    self.status = format!("{nick} nie jest na liście ignorowanych");
                    return Vec::new();
                };
                self.apply(&ServerEvent::Unblock(name.clone()), Instant::now());
                self.status = format!("{name} usunięty z ignorowanych — nowe wiadomości będą widoczne");
                vec![Action::SendLine(format!("UNBLOCK {name}"))]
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
            // `=` to ten sam klawisz bez Shift na wielu układach (`+` wymaga wtedy Shift).
            KeyCode::Char('+' | '=') => return self.vote_selected(msg_id, 1),
            KeyCode::Char('-') => return self.vote_selected(msg_id, -1),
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
                return self.open_message_preview(msg_id, &m, false);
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

    fn preview_key(&mut self, key: KeyEvent, msg_key: &str, open_url: Option<String>, from_hot: bool) -> Vec<Action> {
        let plain = !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let code = match key.code {
            KeyCode::Char(_) if !plain => return Vec::new(),
            other => other,
        };
        match code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.mode = if from_hot {
                    Mode::Hot
                } else {
                    Mode::Select { msg_id: msg_key.to_string() }
                };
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

    /// Otwiera duży podgląd obrazka wiadomości (lub pierwszy link, gdy nie ma obrazka).
    fn open_message_preview(&mut self, msg_id: &str, m: &Message, from_hot: bool) -> Vec<Action> {
        let urls = urls_of(m);
        match image_of(m) {
            Some(image_url) => {
                let open_url = urls.first().cloned();
                self.mode = Mode::Preview {
                    key: msg_id.to_string(),
                    image_url: image_url.clone(),
                    open_url,
                    error: None,
                    from_hot,
                };
                vec![Action::FetchFull { key: msg_id.to_string(), url: image_url }]
            }
            None => {
                if !from_hot {
                    self.mode = Mode::Normal;
                }
                match urls.first() {
                    Some(url) => vec![Action::OpenUrl(url.clone())],
                    None => Vec::new(),
                }
            }
        }
    }

    /// Klawisze widoku parzących 24h: `↑`/`↓` wybór, `←`/`→` (`b`/`n`) strony, `Enter`/`v` podgląd, `+`/`-` ocena, `Esc`/`q` wyjście.
    fn hot_key(&mut self, key: KeyEvent) -> Vec<Action> {
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL) && !alt;
        match key.code {
            KeyCode::Char('u') if ctrl => {
                self.scroll_hot(-i32::from((self.view_height / 2).max(1)));
                return Vec::new();
            }
            KeyCode::Char('d') if ctrl => {
                self.scroll_hot(i32::from((self.view_height / 2).max(1)));
                return Vec::new();
            }
            KeyCode::PageUp => {
                self.scroll_hot(-i32::from(self.view_height));
                return Vec::new();
            }
            KeyCode::PageDown => {
                self.scroll_hot(i32::from(self.view_height));
                return Vec::new();
            }
            _ => {}
        }
        let plain = !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let code = match key.code {
            KeyCode::Char(_) | KeyCode::Left | KeyCode::Right if !plain => return Vec::new(),
            other => other,
        };
        match code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.mode = Mode::Normal;
                self.hot = None;
                return vec![Action::ClearScreen];
            }
            KeyCode::Up | KeyCode::Char('k') | KeyCode::Down | KeyCode::Char('j') => {
                let delta = if matches!(code, KeyCode::Up | KeyCode::Char('k')) { -1 } else { 1 };
                let next = self
                    .hot
                    .as_ref()
                    .and_then(|hot| step_selection(&hot.message_keys(), hot.selected.as_deref(), delta));
                if let Some(id) = next {
                    if let Some(hot) = self.hot.as_mut() {
                        hot.selected = Some(id.clone());
                    }
                    self.ensure_hot_selected_visible(&id);
                }
            }
            KeyCode::Right | KeyCode::Char('n') | KeyCode::Char(']') => {
                if let Some(hot) = self.hot.as_mut()
                    && !hot.is_loading()
                    && hot.page < hot.last_page
                {
                    let target = hot.page + 1;
                    return hot.request_page(target);
                }
            }
            KeyCode::Left | KeyCode::Char('b') | KeyCode::Char('[') => {
                if let Some(hot) = self.hot.as_mut()
                    && !hot.is_loading()
                    && hot.page > 1
                {
                    let target = (hot.page - 1).min(hot.last_page.max(1));
                    return hot.request_page(target);
                }
            }
            KeyCode::Char('g') => {
                if let Some(hot) = self.hot.as_mut()
                    && !hot.is_loading()
                {
                    let target = hot.page;
                    return hot.request_page(target);
                }
            }
            // `=` to ten sam klawisz bez Shift, co w trybie wyboru.
            KeyCode::Char('+' | '=') => return self.vote_hot_selected(1),
            KeyCode::Char('-') => return self.vote_hot_selected(-1),
            KeyCode::Char('s') => {
                if let Some(hot) = self.hot.as_mut()
                    && let Some(id) = hot.selected.clone()
                    && let Some(m) = hot.timeline.get_mut(&id)
                {
                    m.spoiler_revealed = !m.spoiler_revealed;
                    m.touch();
                }
            }
            KeyCode::Enter | KeyCode::Char('v') => {
                let selected = self
                    .hot
                    .as_ref()
                    .and_then(|hot| hot.selected_message().and_then(|m| m.id.clone().map(|id| (id, m.clone()))));
                if let Some((msg_id, m)) = selected {
                    return self.open_message_preview(&msg_id, &m, true);
                }
            }
            KeyCode::Char('o') => {
                if let Some(url) = self
                    .hot
                    .as_ref()
                    .and_then(|hot| hot.selected_message())
                    .and_then(|m| urls_of(m).into_iter().next())
                {
                    return vec![Action::OpenUrl(url)];
                }
            }
            KeyCode::Char('p') => {
                if let Some(url) = self
                    .hot
                    .as_ref()
                    .and_then(|hot| hot.selected_message())
                    .and_then(media_url_of)
                {
                    return vec![Action::OpenPlayer(url)];
                }
            }
            KeyCode::Char(d @ '1'..='9') => {
                let index = d as usize - '1' as usize;
                if let Some(url) = self
                    .hot
                    .as_ref()
                    .and_then(|hot| hot.selected_message())
                    .and_then(|m| urls_of(m).into_iter().nth(index))
                {
                    return vec![Action::OpenUrl(url)];
                }
            }
            _ => {}
        }
        Vec::new()
    }

    /// Pasek stanu: kanał (z liczbą osób), nick, połączenie, status.
    /// Licznik nowych wiadomości pokazuje znacznik pozycji (`ui::latest_chip`, ADR-0016).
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
        if !self.status.is_empty() {
            parts.push(self.status.clone());
        }
        parts.join(" · ")
    }
}

/// Wyznacza kolejny wybrany klucz listy (`delta < 0` w górę, `delta > 0` w dół).
fn step_selection(keys: &[String], current: Option<&str>, delta: i32) -> Option<String> {
    let pos = current.and_then(|s| keys.iter().position(|k| k == s));
    if delta < 0 {
        match pos {
            Some(p) if p > 0 => Some(keys[p - 1].clone()),
            None => keys.first().cloned(),
            _ => None,
        }
    } else if delta > 0 {
        match pos {
            Some(p) if p + 1 < keys.len() => Some(keys[p + 1].clone()),
            None => keys.first().cloned(),
            _ => None,
        }
    } else {
        None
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
    fn plus_and_minus_send_votemessage_and_repeat_cancels() {
        let mut app = app_with(&["@msgid=m1 :nick1!u@h PRIVMSG #pancernik :pierwsza"]);
        let t0 = Instant::now();
        app.on_key(key(KeyCode::Up), t0, 20);
        let actions = app.on_key(key(KeyCode::Char('+')), t0, 20);
        assert_eq!(actions, vec![Action::SendLine("PRIVMSG #pancernik :.votemessage 1 m1".into())]);
        assert_eq!(app.channel.own_vote("m1"), 1);
        assert_eq!(app.channel.timeline.get("m1").unwrap().score, Some(1));
        let actions = app.on_key(key(KeyCode::Char('+')), t0, 20);
        assert_eq!(actions, vec![Action::SendLine("PRIVMSG #pancernik :.votemessage 0 m1".into())]);
        assert_eq!(app.channel.own_vote("m1"), 0);
        let actions = app.on_key(key(KeyCode::Char('-')), t0, 20);
        assert_eq!(actions, vec![Action::SendLine("PRIVMSG #pancernik :.votemessage -1 m1".into())]);
    }

    #[test]
    fn equals_key_also_votes_plus_one() {
        let mut app = app_with(&["@msgid=m1 :nick1!u@h PRIVMSG #pancernik :pierwsza"]);
        let t0 = Instant::now();
        app.on_key(key(KeyCode::Up), t0, 20);
        let actions = app.on_key(key(KeyCode::Char('=')), t0, 20);
        assert_eq!(actions, vec![Action::SendLine("PRIVMSG #pancernik :.votemessage 1 m1".into())]);
    }

    #[test]
    fn own_message_cannot_be_voted() {
        let mut app = app_with(&["@msgid=m2 :Wotan91!u@h PRIVMSG #pancernik :moja"]);
        let t0 = Instant::now();
        app.on_key(key(KeyCode::Up), t0, 20);
        assert!(app.on_key(key(KeyCode::Char('+')), t0, 20).is_empty());
        assert_eq!(app.status, "nie oceniasz własnych wiadomości");
    }

    #[test]
    fn vote_without_server_echo_is_reverted_on_tick() {
        let mut app = app_with(&["@msgid=m1 :nick1!u@h PRIVMSG #pancernik :pierwsza"]);
        let t0 = Instant::now();
        app.on_key(key(KeyCode::Up), t0, 20);
        app.on_key(key(KeyCode::Char('+')), t0, 20);
        app.on_tick(t0 + std::time::Duration::from_secs(60));
        assert_eq!(app.channel.own_vote("m1"), 0);
        assert_eq!(app.status, "serwer nie przyjął oceny");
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
        // `/exit` to alias `/quit`.
        let mut app = app_with(&[]);
        typing(&mut app, "/exit", t0);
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

    /// 10 wiadomości, okno na 3 wiersze, zaznaczona `m1` (widok zakotwiczony daleko od dołu).
    fn app_selecting_old_message(t0: Instant) -> App {
        let lines: Vec<String> = (0..10).map(|i| format!("@msgid=m{i} :n!u@h PRIVMSG #pancernik :t{i}")).collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let mut app = app_with(&refs);
        app.on_key(key(KeyCode::Up), t0, 3);
        for _ in 0..8 {
            app.on_key(key(KeyCode::Char('k')), t0, 3);
        }
        assert_eq!(app.mode, Mode::Select { msg_id: "m1".into() });
        assert!(matches!(app.scroll, Scroll::Anchored { .. }));
        app
    }

    #[test]
    fn double_left_from_select_jumps_to_latest_and_typing() {
        let t0 = Instant::now();
        let mut app = app_selecting_old_message(t0);
        app.new_since_scroll = 4;
        // Pierwsze `←` tylko wychodzi z trybu wyboru — widok zostaje wyżej.
        app.on_key(key(KeyCode::Left), t0, 3);
        assert_eq!(app.mode, Mode::Normal);
        assert!(matches!(app.scroll, Scroll::Anchored { .. }));
        // Drugie `←` w oknie czasu: na dół, licznik nowych wyzerowany, tryb pisania.
        app.on_key(key(KeyCode::Left), t0 + Duration::from_millis(150), 3);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.scroll, Scroll::Bottom);
        assert_eq!(app.new_since_scroll, 0);
        assert_eq!(app.reply_to, None);
    }

    #[test]
    fn double_left_from_reply_cancels_reply_and_jumps_to_latest() {
        let t0 = Instant::now();
        let mut app = app_selecting_old_message(t0);
        app.on_key(key(KeyCode::Right), t0, 3);
        assert_eq!(app.reply_to.as_deref(), Some("m1"));
        // `←` w pustym polu odpowiedzi wraca do zaznaczenia, kolejne `←` robi reset.
        app.on_key(key(KeyCode::Left), t0 + Duration::from_millis(1000), 3);
        assert_eq!(app.mode, Mode::Select { msg_id: "m1".into() });
        app.on_key(key(KeyCode::Left), t0 + Duration::from_millis(1200), 3);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.reply_to, None);
        assert_eq!(app.scroll, Scroll::Bottom);
    }

    #[test]
    fn slow_or_interrupted_left_does_not_jump() {
        let t0 = Instant::now();
        let mut app = app_selecting_old_message(t0);
        app.on_key(key(KeyCode::Left), t0, 3);
        // Za wolno: drugie `←` jest zwykłym naciśnięciem (puste pole — tylko uzbraja gest od nowa).
        app.on_key(key(KeyCode::Left), t0 + DOUBLE_LEFT_WINDOW + Duration::from_millis(1), 3);
        assert!(matches!(app.scroll, Scroll::Anchored { .. }));

        // Inny klawisz między dwoma `←` rozbraja gest.
        let mut app = app_selecting_old_message(t0);
        app.on_key(key(KeyCode::Left), t0, 3);
        assert_eq!(app.mode, Mode::Normal);
        app.on_key(key(KeyCode::Down), t0 + Duration::from_millis(10), 3);
        app.on_key(key(KeyCode::Left), t0 + Duration::from_millis(20), 3);
        assert!(matches!(app.scroll, Scroll::Anchored { .. }), "przerwany gest nie przewija");
    }

    #[test]
    fn double_left_while_editing_text_only_moves_cursor() {
        let t0 = Instant::now();
        let mut app = app_selecting_old_message(t0);
        app.on_key(key(KeyCode::Esc), t0, 3);
        typing(&mut app, "abc", t0);
        let before = app.editor.cursor_col();
        app.on_key(key(KeyCode::Left), t0, 3);
        app.on_key(key(KeyCode::Left), t0 + Duration::from_millis(50), 3);
        assert_eq!(app.editor.cursor_col(), before - 2);
        assert!(matches!(app.scroll, Scroll::Anchored { .. }), "edycja tekstu nie przewija widoku");

        // Z tekstem w polu: `Alt+↑` do wyboru i w górę historii, `←←` wraca na dół, a tekst zostaje.
        app.on_key(key_mod(KeyCode::Up, KeyModifiers::ALT), t0, 3);
        for _ in 0..8 {
            app.on_key(key(KeyCode::Char('k')), t0, 3);
        }
        assert_eq!(app.mode, Mode::Select { msg_id: "m1".into() });
        assert!(matches!(app.scroll, Scroll::Anchored { .. }));
        app.on_key(key(KeyCode::Left), t0 + Duration::from_millis(100), 3);
        app.on_key(key(KeyCode::Left), t0 + Duration::from_millis(200), 3);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.scroll, Scroll::Bottom);
        assert_eq!(app.editor.text(), "abc");
    }

    #[test]
    fn status_line_no_longer_carries_new_message_counter() {
        let mut app = app_with(&[]);
        app.new_since_scroll = 3;
        assert!(!app.status_line().contains("nowych"), "{}", app.status_line());
        assert_eq!(latest_chip_text(3), " ↓ 3 nowych · ←← na dół ");
    }

    fn latest_chip_text(n: usize) -> String {
        crate::ui::latest_chip(n)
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
        app.mode = Mode::Preview {
            key: "m1".into(),
            image_url: "u".into(),
            open_url: None,
            error: None,
            from_hot: false,
        };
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
            from_hot: false,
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
        app.mode = Mode::Preview {
            key: "m1".into(),
            image_url: "u".into(),
            open_url: None,
            error: None,
            from_hot: false,
        };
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

    fn hot_sample_page(page: u32, last_page: u32) -> HotPage {
        use crate::api::HistoryItem;
        use crate::poorchat::tags::{Attachment, AttachmentKind, ImageRef};
        let item = |id: &str, text: &str, score: i32, with_img: bool| HistoryItem {
            id: id.into(),
            is_notice: false,
            text: text.into(),
            nick: Some("nick1".into()),
            user_id: Some(1),
            color: Some((255, 100, 0)),
            user_status: String::new(),
            created_at: chrono::Utc::now(),
            subscription: None,
            gifter: None,
            reply_to: None,
            reply: None,
            embeds: vec![],
            attachments: if with_img {
                vec![Attachment {
                    id: "att1".into(),
                    kind: AttachmentKind::Image,
                    name: "pic.png".into(),
                    url: "https://cdn.poorchat.net/attachments/24/x/pic.png".into(),
                    size: 100,
                    image: Some(ImageRef {
                        url: "https://cdn.poorchat.net/attachments/24/x/pic.png".into(),
                        signed_url: None,
                        width: 200,
                        height: 200,
                    }),
                }]
            } else {
                vec![]
            },
            score: Some(score),
            votes: vec![],
        };
        HotPage {
            page,
            last_page,
            total: 40,
            items: vec![
                item(&format!("h{page}-1"), "pierwsza ||tajne|| https://example.com/1", 22, true),
                item(&format!("h{page}-2"), "druga", 10, false),
            ],
        }
    }

    #[test]
    fn ignore_command_parsing() {
        assert_eq!(ignore_command("/ignored"), Some(Ok(IgnoreCommand::List)));
        assert_eq!(ignore_command("/ignore"), Some(Ok(IgnoreCommand::List)));
        assert_eq!(ignore_command("/ignore @Natret"), Some(Ok(IgnoreCommand::Add { nick: "Natret", seconds: None })));
        assert_eq!(ignore_command("/ignore Natret 7D"), Some(Ok(IgnoreCommand::Add { nick: "Natret", seconds: Some(604_800) })));
        assert_eq!(ignore_command("/unignore Natret"), Some(Ok(IgnoreCommand::Remove("Natret"))));
        assert!(matches!(ignore_command("/ignore Natret 2h"), Some(Err(_))));
        assert!(matches!(ignore_command("/ignore #kanal"), Some(Err(_))));
        assert!(matches!(ignore_command("/unignore"), Some(Err(_))));
        assert_eq!(ignore_command("/ignorek x"), None);
        assert_eq!(ignore_command("hej /ignore x"), None);
    }

    #[test]
    fn ignore_hides_at_once_and_sends_block() {
        let t0 = Instant::now();
        let mut app = app_with(&[
            ":srv 353 Wotan91 = #pancernik :BloodDeath Ktos",
            "@msgid=m1 :BloodDeath!u@h PRIVMSG #pancernik :wysryw",
            "@msgid=m2 :Ktos!u@h PRIVMSG #pancernik :ok",
        ]);
        typing(&mut app, "/ignore blooddeath 1d", t0);
        let actions = app.on_key(key(KeyCode::Enter), t0, 20);
        assert_eq!(actions, vec![Action::SendLine("BLOCK BloodDeath 86400".into())], "pisownia nicka z listy kanału");
        assert!(app.channel.timeline.get("m1").is_none() && app.channel.timeline.get("m2").is_some());
        assert!(app.editor.text().is_empty());
        typing(&mut app, "/ignored", t0);
        app.on_key(key(KeyCode::Enter), t0, 20);
        assert_eq!(app.mode, Mode::Ignored { idx: 0 });
        let entries = app.ignored_entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0, "BloodDeath");
        assert!(entries[0].1.starts_with("do "), "{entries:?}");
        app.on_key(key(KeyCode::Esc), t0, 20);
        assert_eq!(app.mode, Mode::Normal);
        typing(&mut app, "/unignore BLOODDEATH", t0);
        let actions = app.on_key(key(KeyCode::Enter), t0, 20);
        assert_eq!(actions, vec![Action::SendLine("UNBLOCK BloodDeath".into())]);
        assert!(app.ignored_entries().is_empty());
    }

    #[test]
    fn commands_ignore_case_and_unknown_ones_stay_local() {
        let t0 = Instant::now();
        let mut app = app_with(&[]);
        typing(&mut app, "/Ignore Natret", t0);
        assert_eq!(app.on_key(key(KeyCode::Enter), t0, 20), vec![Action::SendLine("BLOCK Natret".into())]);
        // Literówka nie może pójść na kanał.
        typing(&mut app, "/ignroe Natret", t0);
        assert!(app.on_key(key(KeyCode::Enter), t0, 20).is_empty());
        assert!(app.status.starts_with("nieznana komenda /ignroe"), "{}", app.status);
        assert_eq!(app.editor.text(), "/ignroe Natret", "wpis zostaje do poprawy");
        app.editor.take();
        // `//` wysyła tekst zaczynający się od `/`, a `/r/polska` to zwykły tekst.
        let t1 = t0 + Duration::from_secs(1);
        typing(&mut app, "//ignore to żart", t1);
        let actions = app.on_key(key(KeyCode::Enter), t1, 20);
        assert!(matches!(&actions[..], [Action::SendLine(l)] if l.ends_with(" :/ignore to żart")), "{actions:?}");
        let t2 = t0 + Duration::from_secs(2);
        typing(&mut app, "/r/polska", t2);
        let actions = app.on_key(key(KeyCode::Enter), t2, 20);
        assert!(matches!(&actions[..], [Action::SendLine(l)] if l.ends_with(" :/r/polska")), "{actions:?}");
        typing(&mut app, "/QUIT", t2);
        assert_eq!(app.on_key(key(KeyCode::Enter), t2, 20), vec![Action::Quit]);
    }

    #[test]
    fn ctrl_letters_do_nothing_in_ignored_window() {
        let t0 = Instant::now();
        let mut app = app_with(&[r#":Wotan91!u@h BLOCKS :[{"name": "Beta", "expires_at": null}]"#]);
        app.mode = Mode::Ignored { idx: 0 };
        assert!(app.on_key(key_mod(KeyCode::Char('u'), KeyModifiers::CONTROL), t0, 20).is_empty());
        assert_eq!(app.mode, Mode::Ignored { idx: 0 });
        assert_eq!(app.ignored_entries().len(), 1, "Ctrl+U nie zdejmuje ignora");
    }

    #[test]
    fn ignoring_anchored_message_keeps_view_nearby() {
        let t0 = Instant::now();
        let mut app = app_with(&[
            "@msgid=m1 :Ktos!u@h PRIVMSG #pancernik :a",
            "@msgid=m2 :Spamer!u@h PRIVMSG #pancernik :b",
            "@msgid=m3 :Inny!u@h PRIVMSG #pancernik :c",
            "@msgid=m4 :Spamer!u@h PRIVMSG #pancernik :d",
        ]);
        app.scroll = Scroll::Anchored { msg_id: "m2".into(), row_offset: 0 };
        app.mode = Mode::Select { msg_id: "m4".into() };
        typing(&mut app, "", t0);
        app.apply(&ServerEvent::Block(BlockEntry { name: "Spamer".into(), expires_at: None }), t0);
        assert_eq!(app.scroll, Scroll::Anchored { msg_id: "m3".into(), row_offset: 0 }, "kotwica na nowszym sąsiedzie");
        assert_eq!(app.mode, Mode::Select { msg_id: "m3".into() }, "zaznaczenie na starszym, gdy nowszego brak");
    }

    #[test]
    fn block_while_hot_view_open_hides_there_too() {
        let mut app = app_with(&[]);
        app.open_hot(1);
        app.apply_hot_page("#pancernik", 1, Ok(hot_sample_page(1, 1)));
        assert!(!app.hot.as_ref().unwrap().timeline.is_empty());
        app.apply(&ServerEvent::Block(BlockEntry { name: "NICK1".into(), expires_at: None }), Instant::now());
        assert!(app.hot.as_ref().unwrap().timeline.is_empty());
    }

    #[test]
    fn ignored_window_navigates_and_unignores() {
        let t0 = Instant::now();
        let mut app = app_with(&[r#":Wotan91!u@h BLOCKS :[{"name": "Beta", "expires_at": null}, {"name": "Alfa", "expires_at": null}, {"name": "Gamma", "expires_at": null}]"#]);
        typing(&mut app, "/ignore", t0);
        app.on_key(key(KeyCode::Enter), t0, 20);
        app.on_key(key(KeyCode::Down), t0, 20);
        app.on_key(key(KeyCode::Down), t0, 20);
        app.on_key(key(KeyCode::Down), t0, 20);
        assert_eq!(app.mode, Mode::Ignored { idx: 2 }, "zatrzymuje się na ostatniej");
        let actions = app.on_key(key(KeyCode::Delete), t0, 20);
        assert_eq!(actions, vec![Action::SendLine("UNBLOCK Gamma".into())]);
        assert_eq!(app.mode, Mode::Ignored { idx: 1 }, "zaznaczenie przechodzi na nową ostatnią");
        app.on_key(key(KeyCode::Up), t0, 20);
        let actions = app.on_key(key(KeyCode::Char('u')), t0, 20);
        assert_eq!(actions, vec![Action::SendLine("UNBLOCK Alfa".into())]);
        assert_eq!(app.ignored_entries().iter().map(|e| e.0.as_str()).collect::<Vec<_>>(), vec!["Beta"]);
        app.on_key(key(KeyCode::Enter), t0, 20);
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn ignore_refuses_self_and_unknown_unignore() {
        let t0 = Instant::now();
        let mut app = app_with(&[]);
        typing(&mut app, "/ignore wotan91", t0);
        assert!(app.on_key(key(KeyCode::Enter), t0, 20).is_empty());
        assert_eq!(app.status, "nie możesz ignorować samego siebie");
        app.editor.take();
        typing(&mut app, "/unignore Nikt", t0);
        assert!(app.on_key(key(KeyCode::Enter), t0, 20).is_empty());
        assert_eq!(app.status, "Nikt nie jest na liście ignorowanych");
    }

    #[test]
    fn blocks_frame_hides_existing_and_hot_messages() {
        let mut app = app_with(&[
            "@msgid=m1 :nick1!u@h PRIVMSG #pancernik :x",
            r#":Wotan91!u@h BLOCKS :[{"name": "nick1", "expires_at": null}]"#,
        ]);
        assert!(app.channel.timeline.is_empty());
        app.open_hot(1);
        app.apply_hot_page("#pancernik", 1, Ok(hot_sample_page(1, 1)));
        assert!(app.hot.as_ref().unwrap().timeline.is_empty(), "parzące od ignorowanego też ukryte");
    }

    #[test]
    fn plus_and_minus_vote_in_hot_view() {
        let t0 = Instant::now();
        let mut app = app_with(&[]);
        app.open_hot(1);
        assert!(app.apply_hot_page("#pancernik", 1, Ok(hot_sample_page(1, 1))));
        // h1-1 ma bilans 22 z REST; `+` wysyła 1 i podnosi bilans do 23.
        let actions = app.on_key(key(KeyCode::Char('+')), t0, 20);
        assert_eq!(actions, vec![Action::SendLine("PRIVMSG #pancernik :.votemessage 1 h1-1".into())]);
        assert_eq!(app.hot.as_ref().unwrap().timeline.get("h1-1").unwrap().score, Some(23));
        // Ponowny `+` cofa głos: bilans wraca do 22.
        let actions = app.on_key(key(KeyCode::Char('+')), t0, 20);
        assert_eq!(actions, vec![Action::SendLine("PRIVMSG #pancernik :.votemessage 0 h1-1".into())]);
        assert_eq!(app.hot.as_ref().unwrap().timeline.get("h1-1").unwrap().score, Some(22));
        // `-` daje -1 i obniża bilans do 21.
        let actions = app.on_key(key(KeyCode::Char('-')), t0, 20);
        assert_eq!(actions, vec![Action::SendLine("PRIVMSG #pancernik :.votemessage -1 h1-1".into())]);
        assert_eq!(app.hot.as_ref().unwrap().timeline.get("h1-1").unwrap().score, Some(21));
        assert_eq!(app.mode, Mode::Hot);
    }

    #[test]
    fn hot_command_and_shortcut_open_and_navigate() {
        let t0 = Instant::now();
        let ctrl_t = KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL);
        let mut app = app_with(&[]);

        // /hot 0 odrzuca niepoprawny numer strony i zostawia wpis do poprawy.
        app.editor.insert_str("/hot 0");
        assert!(app.on_key(key(KeyCode::Enter), t0, 20).is_empty());
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.editor.text(), "/hot 0");
        assert!(app.status.contains("niepoprawny numer strony"), "{}", app.status);
        app.editor.take();

        // /hot 2 otwiera widok na stronie 2.
        app.editor.insert_str("/hot 2");
        let actions = app.on_key(key(KeyCode::Enter), t0, 20);
        assert_eq!(app.mode, Mode::Hot);
        assert_eq!(actions, vec![Action::ClearScreen, Action::LoadHot { page: 2 }]);

        // Spóźniona odpowiedź dla innego kanału lub strony jest ignorowana.
        assert!(!app.apply_hot_page("#inny", 2, Ok(hot_sample_page(2, 3))));
        assert!(!app.apply_hot_page("#pancernik", 1, Ok(hot_sample_page(1, 3))));
        assert!(app.hot.as_ref().unwrap().is_loading());

        // Właściwa odpowiedź ładuje stronę i zaznacza pierwszą wiadomość.
        assert!(app.apply_hot_page("#pancernik", 2, Ok(hot_sample_page(2, 3))));
        let hot = app.hot.as_ref().unwrap();
        assert!(!hot.is_loading());
        assert_eq!(hot.loading_page, None);
        assert_eq!(hot.page, 2);
        assert_eq!(hot.selected.as_deref(), Some("h2-1"));
        assert_eq!(hot.total, 40);

        // Strzałka w dół przesuwa zaznaczenie, w górę wraca.
        app.on_key(key(KeyCode::Down), t0, 20);
        assert_eq!(app.hot.as_ref().unwrap().selected.as_deref(), Some("h2-2"));
        app.on_key(key(KeyCode::Up), t0, 20);
        assert_eq!(app.hot.as_ref().unwrap().selected.as_deref(), Some("h2-1"));

        // `s` przełącza spoiler zaznaczonej wiadomości.
        app.on_key(key(KeyCode::Char('s')), t0, 20);
        assert!(app.hot.as_ref().unwrap().timeline.get("h2-1").unwrap().spoiler_revealed);

        // Enter otwiera podgląd obrazka z powrotem do Hot (`from_hot: true`).
        let actions = app.on_key(key(KeyCode::Enter), t0, 20);
        assert!(matches!(app.mode, Mode::Preview { from_hot: true, .. }));
        assert!(matches!(actions.as_slice(), [Action::FetchFull { key, .. }] if key == "h2-1"));
        let actions = app.on_key(key(KeyCode::Esc), t0, 20);
        assert_eq!(app.mode, Mode::Hot);
        assert_eq!(actions, vec![Action::Redraw]);

        // Błąd przejścia na stronę 3 zachowuje aktualną stronę 2 i treść.
        let actions = app.on_key(key(KeyCode::Right), t0, 20);
        assert_eq!(actions, vec![Action::LoadHot { page: 3 }]);
        assert_eq!(app.hot.as_ref().unwrap().page, 2);
        assert_eq!(app.hot.as_ref().unwrap().loading_page, Some(3));
        assert!(app.on_key(key(KeyCode::Right), t0, 20).is_empty());
        assert!(!app.apply_hot_page("#pancernik", 3, Err("timeout".into())));
        let hot = app.hot.as_ref().unwrap();
        assert_eq!(hot.page, 2);
        assert_eq!(hot.loading_page, None);
        assert_eq!(hot.error.as_deref(), Some("timeout"));
        assert!(hot.timeline.get("h2-1").is_some());

        // Udane przejście na stronę 3; na ostatniej stronie `→` nic nie robi; `←` cofa do 2.
        assert_eq!(app.on_key(key(KeyCode::Right), t0, 20), vec![Action::LoadHot { page: 3 }]);
        assert!(app.apply_hot_page("#pancernik", 3, Ok(hot_sample_page(3, 3))));
        assert_eq!(app.hot.as_ref().unwrap().page, 3);
        assert!(app.on_key(key(KeyCode::Right), t0, 20).is_empty());
        assert_eq!(app.on_key(key(KeyCode::Left), t0, 20), vec![Action::LoadHot { page: 2 }]);
        assert_eq!(app.hot.as_ref().unwrap().page, 3);

        // Esc w trakcie ładowania wraca do Normal i czyści stan `hot`; spóźniona odpowiedź jest ignorowana.
        let actions = app.on_key(key(KeyCode::Esc), t0, 20);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(actions, vec![Action::ClearScreen]);
        assert!(app.hot.is_none());
        assert!(!app.apply_hot_page("#pancernik", 2, Ok(hot_sample_page(2, 3))));
        assert!(app.hot.is_none());

        // Gdy otwarto stronę poza zakresem (np. 999 przy last_page=32), `←` cofa od razu do 32.
        assert_eq!(app.open_hot(999), vec![Action::ClearScreen, Action::LoadHot { page: 999 }]);
        assert!(app.apply_hot_page(
            "#pancernik",
            999,
            Ok(HotPage { page: 999, last_page: 32, total: 783, items: Vec::new() }),
        ));
        assert_eq!(app.on_key(key(KeyCode::Left), t0, 20), vec![Action::LoadHot { page: 32 }]);
        assert_eq!(app.on_key(key(KeyCode::Esc), t0, 20), vec![Action::ClearScreen]);

        // Ctrl+T otwiera stronę 1, a zmiana kanału czyści stan Hot.
        let actions = app.on_key(ctrl_t, t0, 20);
        assert_eq!(app.mode, Mode::Hot);
        assert_eq!(actions, vec![Action::ClearScreen, Action::LoadHot { page: 1 }]);
        app.enter_channel("#inny");
        assert!(app.hot.is_none());
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn custom_picker_key_t_wins_over_hot_shortcut() {
        let mut app = app_with(&[]);
        app.picker_key = 't';
        let ctrl_t = KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL);
        let actions = app.on_key(ctrl_t, Instant::now(), 20);
        assert!(actions.is_empty());
        assert!(matches!(app.mode, Mode::Channels { .. }));
    }

}
