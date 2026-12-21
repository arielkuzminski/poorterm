//! Spięcie całości: autoryzacja na starcie, wątki (IRC, REST, obrazki, wejście) i pętla UI.

use std::{
    collections::HashSet,
    io::{self, Write},
    panic::AssertUnwindSafe,
    sync::{Arc, mpsc},
    thread::{self, ThreadId},
    time::{Duration, Instant},
};

use crossterm::{
    event::{
        DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event, KeyEventKind,
        MouseEventKind,
    },
    execute,
    terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate},
};
use ratatui_image::{
    FontSize,
    picker::{Capability, Picker, ProtocolType, cap_parser::QueryStdioOptions},
};
use secrecy::{ExposeSecret, SecretString};

use crate::{
    api,
    auth::{self, LoginOutcome, SecretError},
    config::{self, Config, ImageProtocol},
    event::{AppEvent, DataEvent, ImageError, ImageReady, NetEvent},
    irc::{
        conn::{self, IrcHandle, SendError},
        session::{Auth, Caps},
    },
    media::{self, AnimatedProtocol, EncodeTarget, ImageStore},
    model::{Channel, Message},
    net::{
        Http, UreqHttp,
        cache::{DEFAULT_CACHE_LIMIT, DiskCache},
        NetError, fetch_image,
        pool::{Pool, Priority},
    },
    opener, paths,
    poorchat::decoder::ServerEvent,
    sound::{self, Pip},
    ui::{
        self,
        app::{Action, App, HOT_RANGE_HOURS, Mode},
        chat_view::{missing_images, next_anim_delay, visible_range},
        layout::LayoutOpts,
    },
};

/// Co zrobić z logowaniem przy starcie (bez I/O, żeby test był prosty).
#[derive(Debug, PartialEq)]
pub enum AuthPlan {
    UseToken,
    RestLogin,
    AskPassword,
}

/// Plan autoryzacji: token z pliku → login i hasło z env (REST) → pytanie o hasło (REST + zapis tokenu).
pub fn plan_auth(token_ok: bool, env_user: Option<String>, env_pass: Option<String>) -> AuthPlan {
    if token_ok {
        AuthPlan::UseToken
    } else if env_user.is_some() && env_pass.is_some() {
        AuthPlan::RestLogin
    } else {
        AuthPlan::AskPassword
    }
}

const IMAGE_WORKERS: usize = 4;
const THUMB_BUDGET: usize = 16 * 1024 * 1024;
const MAX_THUMB_ROWS: u16 = 6;
const MIN_ANIM_TICK: Duration = Duration::from_millis(33);
const IDLE_TICK: Duration = Duration::from_millis(100);

/// Rodzaj zadania dekodowania i kodowania w wątku `Pool`.
enum JobKind {
    Emote { file: String, font: media::FontSize },
    Thumb { key: String, font: media::FontSize, width: u16 },
    Full { key: String, font: media::FontSize, max_cols: u16, max_rows: u16 },
}

impl JobKind {
    /// Klucz w `inflight` zarezerwowany przez zgłaszającego to zadanie.
    fn inflight_key(&self) -> String {
        match self {
            JobKind::Emote { file, .. } => format!("emote:{file}"),
            JobKind::Thumb { key, .. } | JobKind::Full { key, .. } => key.clone(),
        }
    }
}

/// Uruchamia całego klienta. `args`: argumenty wiersza poleceń (bez nazwy programu).
pub fn run(args: Vec<String>) -> Result<(), String> {
    // Wątek główny zapisujemy przed `ratatui::init()`: tylko on może przywracać terminal przy panice.
    let main_thread = thread::current().id();
    let config_text = match std::fs::read_to_string(paths::config_dir().join("config.toml")) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("config.toml: {e}")),
    };
    let config = config::load(&args, config_text.as_deref())?;
    let http: Arc<dyn Http> = Arc::new(UreqHttp::new());
    let cache = Arc::new(DiskCache::new(paths::cache_dir()));
    // Przycinanie cache dyskowego w tle na starcie (nie blokuje uruchomienia).
    {
        let cache = Arc::clone(&cache);
        thread::spawn(move || {
            let _ = cache.prune(DEFAULT_CACHE_LIMIT);
        });
    }

    let (auth, startup_warning) = resolve_auth(&config, http.as_ref())?;
    let token_for_history = match &auth {
        Auth::Token(t) => Some(SecretString::from(t.expose_secret().to_string())),
        Auth::Password { .. } => None,
    };

    let picker = Arc::new(build_picker(config.protocol));
    let cell = picker.font_size();
    let font: media::FontSize = (cell.width, cell.height);
    let emotes_as_images = picker.protocol_type() != ProtocolType::Halfblocks;

    let (tx, rx) = mpsc::channel::<AppEvent>();
    spawn_input_thread(tx.clone());
    let irc: IrcHandle = conn::spawn(auth, config.channel.clone(), tx.clone(), config.irc_log.clone());
    spawn_history_refresh(Arc::clone(&http), Arc::clone(&cache), config.channel.clone(), tx.clone());

    let channel = Channel::new(config.channel.clone());
    let opts = LayoutOpts { width: 80, font, images: true, emotes_as_images };
    let mut app = App::new(channel, opts);
    let remembered = crate::channel_memory::load(&crate::channel_memory::path());
    app.choices = crate::channel_memory::merge(&config.channels, &remembered);
    app.picker_key = config.picker_key;
    if let Some(warning) = startup_warning {
        app.status = warning;
    }
    // Bitmapy nadpróbkowane (Orca) zajmują `density²` więcej: budżet rośnie tak samo, żeby w pamięci
    // mieściło się tyle samo miniatur (ADR-0018).
    let density = usize::from(image_density());
    let mut images = ImageStore::new(THUMB_BUDGET * density * density);
    let mut preview: Option<AnimatedProtocol> = None;
    let mut ctx = Ctx {
        http,
        cache,
        picker,
        pool: Pool::new(IMAGE_WORKERS),
        tx,
        inflight: HashSet::new(),
        ready_once: false,
        token: token_for_history,
        player: config.player,
        term_size: (80, 24),
        quit_error: None,
        pip: config.sound.then(|| Pip::new(&paths::state_dir())),
    };

    let mut terminal = ratatui::init();
    if let Ok(size) = terminal.size() {
        ctx.term_size = (size.width, size.height);
    }
    install_panic_hook(main_thread, config.mouse);
    let _ = execute!(io::stdout(), EnableBracketedPaste);
    if config.mouse {
        let _ = execute!(io::stdout(), EnableMouseCapture);
    }
    let result = event_loop(&mut terminal, &mut app, &mut images, &mut preview, &mut ctx, &rx, &irc);
    leave_terminal_modes(config.mouse);
    ratatui::restore();
    result?;
    match ctx.quit_error.take() {
        Some(msg) => Err(msg),
        None => Ok(()),
    }
}

/// Czy ten wątek może przywracać terminal przy panice: tylko wątek główny. Hook `ratatui::init()`
/// robi `restore()` w KAŻDYM wątku, więc panika zadania w puli (połknięta przez `catch_unwind`)
/// zniszczyłaby ekran, a aplikacja działałaby dalej.
fn should_restore_terminal(current: ThreadId, main: ThreadId) -> bool {
    current == main
}

/// Wyłącza tryby terminala włączane przez nas (wklejanie, mysz); resztę robi `ratatui::restore()`.
fn leave_terminal_modes(mouse: bool) {
    let _ = execute!(io::stdout(), DisableBracketedPaste);
    if mouse {
        let _ = execute!(io::stdout(), DisableMouseCapture);
    }
}

/// Zastępuje hook paniki z `ratatui::init()`: w wątku głównym przywraca terminal i woła poprzedni hook,
/// w pozostałych wątkach nie dotyka terminala (wątki robocze zgłaszają błędy zdarzeniami, np. `ImageError`;
/// na stderr nie piszemy, bo zepsułoby to ekran TUI). Wołać po `ratatui::init()`.
fn install_panic_hook(main: ThreadId, mouse: bool) {
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if should_restore_terminal(thread::current().id(), main) {
            leave_terminal_modes(mouse);
            prev_hook(info);
        }
    }));
}

/// Stan pomocniczy pętli: wątki, cache i flagi.
struct Ctx {
    http: Arc<dyn Http>,
    cache: Arc<DiskCache>,
    picker: Arc<Picker>,
    pool: Pool,
    tx: mpsc::Sender<AppEvent>,
    inflight: HashSet<String>,
    ready_once: bool,
    token: Option<SecretString>,
    player: Option<Vec<String>>,
    term_size: (u16, u16),
    quit_error: Option<String>,
    /// Pipnięcie przy wzmiance (ADR-0010); `None`, gdy wyłączone w konfiguracji.
    pip: Option<Pip>,
}

fn visible_anim_delay(
    app: &mut App,
    images: &ImageStore,
    preview: Option<&AnimatedProtocol>,
    elapsed: Duration,
) -> Option<Duration> {
    if matches!(app.mode, Mode::Preview { .. }) {
        return preview.and_then(|p| p.next_change_in(elapsed));
    }
    let height = app.view_height;
    let (rows, scroll) = app.active_rows_and_scroll();
    let range = visible_range(&scroll, rows, height);
    next_anim_delay(rows, range, images, elapsed)
}

fn event_loop(
    terminal: &mut ratatui::DefaultTerminal,
    app: &mut App,
    images: &mut ImageStore,
    preview: &mut Option<AnimatedProtocol>,
    ctx: &mut Ctx,
    rx: &mpsc::Receiver<AppEvent>,
    irc: &IrcHandle,
) -> Result<(), String> {
    let anim_epoch = Instant::now();
    let mut dirty = true;
    loop {
        if dirty {
            let elapsed = Instant::now().duration_since(anim_epoch);
            let _ = execute!(io::stdout(), BeginSynchronizedUpdate);
            let mut out = ui::DrawOutput::default();
            let draw_res = terminal.draw(|f| {
                out = ui::draw(f, app, images, preview.as_ref(), elapsed);
            });
            if draw_res.is_ok() && !out.links.is_empty() {
                let _ = ui::chat_view::write_osc8_links(&mut io::stdout(), &out.links, out.cursor);
            }
            let _ = execute!(io::stdout(), EndSynchronizedUpdate);
            draw_res.map_err(|e| e.to_string())?;
            dirty = false;
        }
        let anim_delay = visible_anim_delay(
            app,
            images,
            preview.as_ref(),
            Instant::now().duration_since(anim_epoch),
        );
        let timeout = anim_delay
            .map(|d| d.clamp(MIN_ANIM_TICK, IDLE_TICK))
            .unwrap_or(IDLE_TICK);
        let first = rx.recv_timeout(timeout);
        let mut quit = false;
        let mut events: Vec<AppEvent> = Vec::new();
        match first {
            Ok(ev) => events.push(ev),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if anim_delay.is_some_and(|d| d <= IDLE_TICK) {
                    dirty = true;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        while let Ok(ev) = rx.try_recv() {
            events.push(ev);
        }
        let had_events = !events.is_empty();
        let now = Instant::now();
        for ev in events {
            match ev {
                AppEvent::Input(Event::Key(k)) if k.kind != KeyEventKind::Release => {
                    dirty = true;
                    let actions = app.on_key(k, now, app.view_height);
                    if run_actions(actions, app, terminal, images, preview, ctx, irc) {
                        quit = true;
                    }
                }
                AppEvent::Input(Event::Mouse(m)) => {
                    let delta = match m.kind {
                        MouseEventKind::ScrollUp => Some(-3),
                        MouseEventKind::ScrollDown => Some(3),
                        _ => None,
                    };
                    if let Some(d) = delta {
                        dirty = true;
                        let actions = app.on_scroll(d);
                        if run_actions(actions, app, terminal, images, preview, ctx, irc) {
                            quit = true;
                        }
                    }
                }
                AppEvent::Input(Event::Resize(w, h)) => {
                    dirty = true;
                    ctx.term_size = (w, h);
                    let _ = terminal.clear();
                    if let Mode::Preview { key, image_url, .. } = app.mode.clone() {
                        *preview = None;
                        let full_key = format!("full:{key}");
                        ctx.inflight.remove(&full_key);
                        submit_full(ctx, full_key, image_url, app.opts.font);
                    }
                }
                AppEvent::Input(Event::Paste(text)) => {
                    dirty = true;
                    app.on_paste(&text);
                }
                AppEvent::Input(_) => {}
                AppEvent::Net(net) => {
                    dirty = true;
                    handle_net(net, app, ctx, now);
                }
                AppEvent::Data(data) => {
                    dirty = true;
                    if handle_data(data, app, ctx) {
                        let _ = terminal.clear();
                    }
                }
                AppEvent::Image(ready) => {
                    dirty = true;
                    handle_image(ready, app, images, preview, ctx);
                }
            }
            if quit || ctx.quit_error.is_some() {
                break;
            }
        }
        if quit || ctx.quit_error.is_some() {
            break;
        }
        if app.on_tick(Instant::now()) {
            dirty = true;
        }
        // Po wygaśnięciu backoffu błędu tymczasowego ponawiamy widoczne obrazki także na bezczynnym ekranie.
        let backoff_expired = images.take_expired_failures(Instant::now());
        if had_events || backoff_expired {
            request_visible_images(app, images, ctx);
        }
    }
    Ok(())
}

/// Krok wykonania: paczka linii IRC jednej wiadomości albo pojedyncza akcja.
#[derive(Debug, PartialEq)]
enum Step {
    Send(Vec<String>),
    Other(Action),
}

/// Zbija kolejne `Action::SendLine` w jedną paczkę (kolejność zachowana), żeby `compose`
/// (np. `BATCH multiline`) poszło do `send_all` bez wtrąceń innych linii.
fn group_actions(actions: Vec<Action>) -> Vec<Step> {
    let mut steps: Vec<Step> = Vec::new();
    for action in actions {
        match action {
            Action::SendLine(line) => match steps.last_mut() {
                Some(Step::Send(lines)) => lines.push(line),
                _ => steps.push(Step::Send(vec![line])),
            },
            other => steps.push(Step::Other(other)),
        }
    }
    steps
}

/// Komunikat dla użytkownika po nieudanej wysyłce.
fn send_error_status(err: &SendError) -> String {
    match err {
        SendError::Invalid { index, reason } => {
            format!("nie wysłano wiadomości: linia {} odrzucona ({reason})", index + 1)
        }
        SendError::Closed => String::from("nie wysłano wiadomości: brak połączenia z serwerem"),
    }
}

fn send_lines(irc: &IrcHandle, lines: &[String], app: &mut App) {
    if let Err(e) = irc.send_all(lines) {
        app.status = send_error_status(&e);
    }
}

/// Wykonuje akcje z zachowaniem kolejności; zwraca `true`, gdy trzeba zakończyć program.
fn run_actions(
    actions: Vec<Action>,
    app: &mut App,
    terminal: &mut ratatui::DefaultTerminal,
    images: &mut ImageStore,
    preview: &mut Option<AnimatedProtocol>,
    ctx: &mut Ctx,
    irc: &IrcHandle,
) -> bool {
    let mut quit = false;
    for step in group_actions(actions) {
        match step {
            Step::Send(lines) => send_lines(irc, &lines, app),
            Step::Other(action) => {
                if handle_action(action, app, terminal, images, preview, ctx, irc) {
                    quit = true;
                }
            }
        }
    }
    quit
}

/// Zwraca `true`, gdy trzeba zakończyć program.
fn handle_action(
    action: Action,
    app: &mut App,
    terminal: &mut ratatui::DefaultTerminal,
    images: &mut ImageStore,
    preview: &mut Option<AnimatedProtocol>,
    ctx: &mut Ctx,
    irc: &IrcHandle,
) -> bool {
    match action {
        Action::SendLine(line) => send_lines(irc, &[line], app),
        Action::Quit => return true,
        Action::SwitchChannel(name) => {
            let known = app.choices.len();
            let prev = app.enter_channel(&name);
            if app.choices.len() != known
                && let Err(e) = crate::channel_memory::save(&crate::channel_memory::path(), &app.choices)
            {
                app.status = format!("{} (nie zapisano listy kanałów: {e})", app.status);
            }
            if let Err(e) = irc.switch_channel(&prev, &name) {
                app.status = format!("zmiana kanału: {e}");
            }
            spawn_history_refresh(Arc::clone(&ctx.http), Arc::clone(&ctx.cache), name, ctx.tx.clone());
        }
        Action::OpenUrl(url) => {
            if let Err(e) = opener::open(&url) {
                app.status = format!("nie udało się otworzyć linku: {e}");
            }
        }
        Action::OpenPlayer(url) => {
            if let Err(e) = opener::open_with_player(ctx.player.as_deref(), &url) {
                let program = ctx.player.as_deref().and_then(|p| p.first()).map_or("odtwarzacz", String::as_str);
                app.status = format!("nie udało się uruchomić odtwarzacza „{program}”: {e}");
            }
        }
        Action::LoadOlder => match (&ctx.token, app.channel.older_cursor(), app.channel.id) {
            (Some(token), Some(before), Some(id)) => {
                app.older_loading = true;
                let http = Arc::clone(&ctx.http);
                let tx = ctx.tx.clone();
                let token = SecretString::from(token.expose_secret().to_string());
                let for_channel = app.channel.name.clone();
                thread::spawn(move || load_older_job(http.as_ref(), id, &before, token.expose_secret(), &tx, for_channel));
            }
            (None, _, _) => app.status = String::from("starsza historia wymaga logowania tokenem"),
            _ => {}
        },
        Action::LoadHot { page } => match app.channel.id {
            Some(id) => {
                let http = Arc::clone(&ctx.http);
                let tx = ctx.tx.clone();
                let token = ctx.token.as_ref().map(|t| SecretString::from(t.expose_secret().to_string()));
                let for_channel = app.channel.name.clone();
                thread::spawn(move || {
                    load_hot_job(
                        http.as_ref(),
                        id,
                        HOT_RANGE_HOURS,
                        page,
                        token.as_ref().map(ExposeSecret::expose_secret),
                        &tx,
                        for_channel,
                    );
                });
            }
            None => {
                let for_channel = app.channel.name.clone();
                app.apply_hot_page(
                    &for_channel,
                    page,
                    Err(String::from("brak id kanału — poczekaj na połączenie i naciśnij g")),
                );
            }
        },
        Action::FetchFull { key, url } => {
            let full_key = format!("full:{key}");
            submit_full(ctx, full_key, url, app.opts.font);
        }
        Action::ClearScreen => {
            let _ = terminal.clear();
        }
        Action::Redraw => {
            let _ = terminal.clear();
            *preview = None;
            // Ręczne odświeżenie daje obrazkom z błędem drugą szansę.
            images.clear_failed();
        }
    }
    if matches!(app.mode, Mode::Normal) {
        *preview = None;
    }
    false
}

fn submit_full(ctx: &mut Ctx, full_key: String, url: String, font: media::FontSize) {
    if ctx.inflight.insert(full_key.clone()) {
        let max_cols = ctx.term_size.0.saturating_sub(2).max(4);
        let max_rows = ctx.term_size.1.saturating_sub(3).max(2);
        submit_image(
            ctx,
            Priority::Visible,
            url,
            JobKind::Full { key: full_key, font, max_cols, max_rows },
        );
    }
}

fn handle_net(net: NetEvent, app: &mut App, ctx: &mut Ctx, now: Instant) {
    match net {
        NetEvent::Connecting => app.connection = String::from("łączenie…"),
        NetEvent::Ready { nick } => {
            app.channel.my_nick = nick;
            app.connection = String::from("połączono");
            if ctx.ready_once {
                spawn_history_refresh(
                    Arc::clone(&ctx.http),
                    Arc::clone(&ctx.cache),
                    app.channel.name.clone(),
                    ctx.tx.clone(),
                );
            }
            ctx.ready_once = true;
        }
        NetEvent::Server(ev) => {
            if let (ServerEvent::Message(line), Some(pip)) = (&ev, ctx.pip.as_mut())
                && !app.channel.is_blocked(&line.nick)
                && sound::is_pip_event(line, &app.channel.my_nick, chrono::Utc::now())
            {
                pip.ring(now);
            }
            app.apply(&ev, now);
        }
        // Tylko jawne odrzucenie przez serwer kasuje token; timeout (`AuthTimeout`) go zachowuje.
        NetEvent::AuthFailed => {
            let msg = if ctx.token.is_some() {
                // Token odrzucony: usuwamy go, żeby następny start spróbował zalogować się ponownie.
                let _ = std::fs::remove_file(auth::token_path());
                String::from("token odrzucony — usunięty, uruchom poorterm ponownie")
            } else {
                String::from("logowanie odrzucone — sprawdź login i hasło")
            };
            ctx.quit_error = Some(msg);
        }
        NetEvent::AuthTimeout => {
            ctx.quit_error = Some(String::from(
                "serwer nie odpowiedział po logowaniu (timeout) — token zachowany, spróbuj uruchomić poorterm ponownie",
            ));
        }
        NetEvent::JoinFailed(msg) => ctx.quit_error = Some(msg),
        NetEvent::CapsNegotiated(caps) => app.channel.set_caps(&caps),
        NetEvent::Warning(msg) => app.status = msg,
        NetEvent::Disconnected { reason, retry_in } => {
            app.channel.users.clear();
            // Po ponownym połączeniu capy trzeba uzgodnić od nowa.
            app.channel.set_caps(&Caps::default());
            app.connection = format!("rozłączono ({reason}), ponawiam za {}s", retry_in.as_secs());
        }
    }
}

/// Czy zdarzenie dotyczy kanału widocznego (a nie odłożonego w buforze).
fn is_active(app: &App, name: &str) -> bool {
    app.channel.name.eq_ignore_ascii_case(name)
}

/// Bufor kanału: widoczny albo odłożony po zmianie kanału.
fn channel_mut<'a>(app: &'a mut App, name: &str) -> Option<&'a mut Channel> {
    if app.channel.name.eq_ignore_ascii_case(name) {
        Some(&mut app.channel)
    } else {
        app.parked.get_mut(&name.to_lowercase())
    }
}

fn handle_data(data: DataEvent, app: &mut App, ctx: &mut Ctx) -> bool {
    match data {
        DataEvent::Channel { for_channel, result } => {
            let active = is_active(app, &for_channel);
            match result {
                Ok(info) => {
                    if let Some(ch) = channel_mut(app, &for_channel) {
                        ch.id = Some(info.id);
                    }
                }
                Err(e) if active => app.status = format!("kanał: {e}"),
                Err(_) => {}
            }
            false
        }
        DataEvent::History { for_channel, result } => {
            let active = is_active(app, &for_channel);
            match result {
                Ok(items) => {
                    let messages: Vec<Message> = items.iter().map(Message::from_history).collect();
                    if let Some(ch) = channel_mut(app, &for_channel) {
                        ch.note_history(&items);
                        let messages = ch.without_blocked(messages);
                        ch.timeline.merge_history(messages);
                        ch.apply_history_votes(&items);
                    }
                }
                Err(e) if active => app.status = format!("historia: {e}"),
                Err(_) => {}
            }
            false
        }
        DataEvent::Older { for_channel, result } => {
            let active = is_active(app, &for_channel);
            if active {
                app.older_loading = false;
            }
            match result {
                Ok(items) => {
                    let messages: Vec<Message> = items.iter().map(Message::from_history).collect();
                    let outcome = channel_mut(app, &for_channel).map(|ch| {
                        ch.note_history(&items);
                        let messages = ch.without_blocked(messages);
                        let visible = messages.len();
                        let n = ch.timeline.prepend_older(messages);
                        ch.apply_history_votes(&items);
                        (visible, n)
                    });
                    if active {
                        match outcome {
                            _ if items.is_empty() => app.status = String::from("to już początek historii"),
                            Some((0, _)) => {
                                app.status = String::from("starsza strona zawierała tylko wiadomości ignorowanych — przewiń wyżej, by doczytać dalej");
                            }
                            Some((_, 0)) => app.status = String::from("to już początek historii (lub limit bufora)"),
                            _ => {}
                        }
                    }
                }
                Err(e) if active => app.status = format!("starsza historia: {e}"),
                Err(_) => {}
            }
            false
        }
        DataEvent::Hot { for_channel, page, result } => app.apply_hot_page(&for_channel, page, result),
        DataEvent::Emotes { for_channel, global, channel } => {
            if !is_active(app, &for_channel) {
                if let Some(ch) = channel_mut(app, &for_channel) {
                    ch.emotes.set_global(global);
                    ch.emotes.set_channel(channel);
                }
                return false;
            }
            app.channel.emotes.set_global(global);
            app.channel.emotes.set_channel(channel);
            if !app.opts.emotes_as_images {
                return false;
            }
            let font = app.opts.font;
            let jobs: Vec<(String, String, String)> = app
                .channel
                .emotes
                .all()
                .iter()
                .map(|e| (format!("emote:{}", e.file), e.file.clone(), api::emote_url_for_height(&e.file, font.1)))
                .collect();
            for (key, file, url) in jobs {
                if ctx.inflight.insert(key) {
                    submit_image(ctx, Priority::Background, url, JobKind::Emote { file, font });
                }
            }
            false
        }
    }
}

fn handle_image(
    ready: ImageReady,
    app: &mut App,
    images: &mut ImageStore,
    preview: &mut Option<AnimatedProtocol>,
    ctx: &mut Ctx,
) {
    match ready {
        ImageReady::Dropped { key } => {
            release_dropped(&mut ctx.inflight, &key);
        }
        ImageReady::Emote { file, proto } => {
            let key = format!("emote:{file}");
            ctx.inflight.remove(&key);
            match proto {
                Ok(p) => images.put_emote(&file, p),
                Err(e) => mark_failed(images, &key, &e),
            }
        }
        ImageReady::Thumb { key, result } => {
            ctx.inflight.remove(&key);
            match result {
                Ok((proto, budget)) => images.put_thumb(&key, proto, budget),
                Err(e) => mark_failed(images, &key, &e),
            }
        }
        ImageReady::Full { key, result } => {
            ctx.inflight.remove(&key);
            match result {
                Ok(proto) => {
                    if let Mode::Preview { key: active, .. } = &app.mode
                        && format!("full:{active}") == key
                    {
                        *preview = Some(proto);
                    }
                }
                Err(e) => {
                    if let Some(active) = key.strip_prefix("full:") {
                        app.set_preview_error(active, &e.message);
                    }
                }
            }
        }
    }
}

/// Zwalnia klucz zadania odrzuconego przez pulę; bez tego obrazek nigdy nie byłby zgłoszony ponownie.
fn release_dropped(inflight: &mut HashSet<String>, key: &str) -> bool {
    inflight.remove(key)
}

/// Zgłasza zadanie do puli; jeśli pula je odrzuci (przepełniona kolejka tła), wysyła `Dropped`.
fn submit_tracked(
    pool: &Pool,
    prio: Priority,
    tx: &mpsc::Sender<AppEvent>,
    key: String,
    job: Box<dyn FnOnce() + Send>,
) {
    let tx = tx.clone();
    pool.submit_with_drop(
        prio,
        job,
        Box::new(move || {
            let _ = tx.send(AppEvent::Image(ImageReady::Dropped { key }));
        }),
    );
}

/// Zapisuje błąd obrazka: przejściowy wygasa (30 s, potem 2 min), trwały zostaje do `clear_failed`.
fn mark_failed(images: &mut ImageStore, key: &str, error: &ImageError) {
    if error.transient {
        images.failed_transient(key);
    } else {
        images.failed(key);
    }
}

/// Zgłasza do puli pobranie i zakodowanie obrazków widocznych na ekranie, których brakuje.
fn request_visible_images(app: &mut App, images: &ImageStore, ctx: &mut Ctx) {
    let height = app.view_height;
    let font = app.opts.font;
    let width = app.opts.width;
    let (rows, scroll) = app.active_rows_and_scroll();
    let range = visible_range(&scroll, rows, height);
    for (key, url) in missing_images(rows, range, images, font.1) {
        if !ctx.inflight.insert(key.clone()) {
            continue;
        }
        if let Some(file) = key.strip_prefix("emote:") {
            submit_image(
                ctx,
                Priority::Visible,
                url,
                JobKind::Emote { file: file.to_string(), font },
            );
        } else if key.starts_with("thumb:") {
            submit_image(ctx, Priority::Visible, url, JobKind::Thumb { key, font, width });
        }
    }
}

/// Sieć i `Status` 408/429/5xx są przejściowe; reszta (zły host, treść, rozmiar, 4xx) jest trwała.
fn classify_fetch_error(e: &NetError) -> ImageError {
    let transient = match e {
        NetError::Transport(_) => true,
        NetError::Status(code) => matches!(code, 408 | 429 | 500..=599),
        NetError::TooLarge | NetError::NotAllowed | NetError::BadContent(_) => false,
    };
    ImageError { transient, message: e.to_string() }
}

/// Wykonuje zadanie, a panikę (dekoder na złośliwym pliku) zamienia w trwały `ImageError`.
fn guard_job<T>(job: impl FnOnce() -> Result<T, ImageError>) -> Result<T, ImageError> {
    std::panic::catch_unwind(AssertUnwindSafe(job)).unwrap_or_else(|payload| {
        let detail = crate::text::panic_message(payload.as_ref());
        Err(ImageError::permanent(format!("panika dekodera: {detail}")))
    })
}

/// Pobiera (`fetch`) i koduje obrazek; ZAWSZE zwraca zdarzenie (także po panice zadania),
/// inaczej klucz zostałby w `inflight` na zawsze.
fn run_image_job(
    kind: JobKind,
    picker: &Picker,
    fetch: impl FnOnce() -> Result<Vec<u8>, NetError>,
) -> ImageReady {
    match kind {
        JobKind::Emote { file, font } => {
            let proto = guard_job(|| {
                let bytes = fetch().map_err(|e| classify_fetch_error(&e))?;
                media::encode_animated(picker, &bytes, EncodeTarget::Emote { font })
                    .map(|(p, _)| p)
                    .map_err(ImageError::permanent)
            });
            ImageReady::Emote { file, proto }
        }
        JobKind::Thumb { key, font, width } => {
            let max_cols = ((u32::from(width) * 40) / 100).max(8) as u16;
            let result = guard_job(|| {
                let bytes = fetch().map_err(|e| classify_fetch_error(&e))?;
                media::encode_animated(picker, &bytes, EncodeTarget::Thumb {
                    font,
                    max_rows: MAX_THUMB_ROWS,
                    max_cols,
                    density: image_density(),
                })
                    .map_err(ImageError::permanent)
            });
            ImageReady::Thumb { key, result }
        }
        JobKind::Full { key, font, max_cols, max_rows } => {
            let result = guard_job(|| {
                let bytes = fetch().map_err(|e| classify_fetch_error(&e))?;
                media::encode_animated(picker, &bytes, EncodeTarget::Full { font, max_rows, max_cols, density: image_density() })
                    .map(|(p, _)| p)
                    .map_err(ImageError::permanent)
            });
            ImageReady::Full { key, result }
        }
    }
}

/// Pobieranie, dekodowanie, skalowanie i kodowanie do protokołu terminala odbywa się w puli wątków.
fn submit_image(ctx: &mut Ctx, prio: Priority, url: String, kind: JobKind) {
    let http = Arc::clone(&ctx.http);
    let cache = Arc::clone(&ctx.cache);
    let picker = Arc::clone(&ctx.picker);
    let tx = ctx.tx.clone();
    let key = kind.inflight_key();
    submit_tracked(
        &ctx.pool,
        prio,
        &ctx.tx,
        key,
        Box::new(move || {
            let ev = run_image_job(kind, &picker, || fetch_image(http.as_ref(), cache.as_ref(), &url));
            let _ = tx.send(AppEvent::Image(ev));
        }),
    );
}

/// Czy zdarzenie wejścia warto przekazać pętli UI. Ruch myszy (`Moved`; crossterm raportuje go przy
/// `mouse = true`) odrzucamy u źródła, żeby nie budził pętli ani `request_visible_images`.
fn forward_input_event(ev: &Event) -> bool {
    !matches!(ev, Event::Mouse(m) if m.kind == MouseEventKind::Moved)
}

fn spawn_input_thread(tx: mpsc::Sender<AppEvent>) {
    thread::spawn(move || {
        let panicked = crate::text::catch_panic(|| {
            while let Ok(ev) = crossterm::event::read() {
                if !forward_input_event(&ev) {
                    continue;
                }
                if tx.send(AppEvent::Input(ev)).is_err() {
                    break;
                }
            }
        });
        if let Err(detail) = panicked {
            let _ = tx.send(AppEvent::Net(NetEvent::Warning(format!("wątek wejścia zatrzymany: {detail}"))));
        }
    });
}

/// Pobiera starszą historię; ZAWSZE wysyła `Older` (także po panice), żeby `older_loading` nie został `true`.
fn load_older_job(
    http: &dyn Http,
    id: u64,
    before: &str,
    token: &str,
    tx: &mpsc::Sender<AppEvent>,
    for_channel: String,
) {
    let result = crate::text::catch_panic(|| {
        api::older_messages(http, id, before, token).map_err(|e| e.to_string())
    })
    .unwrap_or_else(|detail| Err(format!("panika wątku historii: {detail}")));
    let _ = tx.send(AppEvent::Data(DataEvent::Older { for_channel, result }));
}

/// Pobiera stronę parzących wiadomości; ZAWSZE wysyła `Hot` (także po panice),
/// żeby wskaźnik ładowania nie został włączony na stałe.
fn load_hot_job(
    http: &dyn Http,
    id: u64,
    range_hours: u32,
    page: u32,
    token: Option<&str>,
    tx: &mpsc::Sender<AppEvent>,
    for_channel: String,
) {
    let result = crate::text::catch_panic(|| {
        api::hot_messages(http, id, range_hours, page, token).map_err(|e| match e {
            NetError::Status(401 | 403) if token.is_none() => {
                String::from("parzące wiadomości wymagają logowania tokenem")
            }
            other => other.to_string(),
        })
    })
    .unwrap_or_else(|detail| Err(format!("panika wątku parzących: {detail}")));
    let _ = tx.send(AppEvent::Data(DataEvent::Hot { for_channel, page, result }));
}

/// Pobiera kanał, historię i listy emotek w jednym wątku (REST, bez logowania).
fn spawn_history_refresh(
    http: Arc<dyn Http>,
    cache: Arc<DiskCache>,
    channel: String,
    tx: mpsc::Sender<AppEvent>,
) {
    thread::spawn(move || guarded_history_refresh(http.as_ref(), cache.as_ref(), &channel, &tx));
}

/// Jak `history_refresh`, ale panika kończy się zdarzeniem z błędem (UI pokaże go w statusie).
fn guarded_history_refresh(http: &dyn Http, cache: &DiskCache, channel: &str, tx: &mpsc::Sender<AppEvent>) {
    if let Err(detail) = crate::text::catch_panic(|| history_refresh(http, cache, channel, tx)) {
        let _ = tx.send(AppEvent::Data(DataEvent::History {
            for_channel: channel.to_string(),
            result: Err(format!("panika wątku historii: {detail}")),
        }));
    }
}

fn history_refresh(http: &dyn Http, cache: &DiskCache, channel: &str, tx: &mpsc::Sender<AppEvent>) {
    let info = match api::channel_info(http, channel) {
        Ok(info) => info,
        Err(e) => {
            let _ = tx.send(AppEvent::Data(DataEvent::Channel { for_channel: channel.to_string(), result: Err(e.to_string()) }));
            return;
        }
    };
    let id = info.id;
    let _ = tx.send(AppEvent::Data(DataEvent::Channel { for_channel: channel.to_string(), result: Ok(info) }));
    let history = api::latest_messages(http, id).map_err(|e| e.to_string());
    let _ = tx.send(AppEvent::Data(DataEvent::History { for_channel: channel.to_string(), result: history }));
    let global = api::global_emotes(http, cache).unwrap_or_default();
    let channel_list = api::channel_emotes(http, cache, id).unwrap_or_default();
    let _ = tx.send(AppEvent::Data(DataEvent::Emotes {
        for_channel: channel.to_string(),
        global,
        channel: channel_list,
    }));
}

/// Wynik logowania: sposób autoryzacji i ewentualne ostrzeżenie dla statusu (np. nieudany zapis tokenu).
type LoginResult = Result<(Auth, Option<String>), String>;

/// Ustala sposób logowania (token z pliku, REST z env albo pytanie o hasło + REST z zapisem tokenu).
fn resolve_auth(config: &Config, http: &dyn Http) -> LoginResult {
    let token = match auth::load_token() {
        Ok(secret) => Some(secret),
        Err(SecretError::Missing) => None,
        Err(SecretError::BadPermissions(mode)) => {
            return Err(format!(
                "plik tokenu ({}) ma zbyt szerokie uprawnienia ({mode:03o}) — ustaw: chmod 600 {}",
                auth::token_path().display(),
                auth::token_path().display()
            ));
        }
        Err(SecretError::Io(e)) => return Err(format!("nie można odczytać tokenu: {e}")),
    };
    let env_user = std::env::var("POORTERM_USER").ok().filter(|s| !s.is_empty());
    let env_pass = std::env::var("POORTERM_PASSWORD").ok().filter(|s| !s.is_empty());
    let plan = plan_auth(token.is_some(), env_user.clone(), env_pass.clone());
    match plan {
        AuthPlan::UseToken => Ok((Auth::Token(token.expect("plan UseToken wymaga tokenu")), None)),
        AuthPlan::RestLogin => {
            let user = env_user.unwrap_or_default();
            let pass = env_pass.unwrap_or_default();
            rest_login_flow(http, &user, &pass)
        }
        AuthPlan::AskPassword => {
            let user = match config.user.clone().or(env_user) {
                Some(u) => u,
                None => prompt_line("Login na Poorchat: ")?,
            };
            let pass = rpassword::prompt_password("Hasło: ").map_err(|e| e.to_string())?;
            rest_login_flow(http, &user, &pass)
        }
    }
}

/// Ile razy ponawiamy logowanie po 429 (poza pierwszą próbą).
const LOGIN_RATE_LIMIT_RETRIES: u32 = 3;

/// Opóźnienie przed ponowieniem po 429: `Retry-After` albo 2, 3, 4 s; zawsze w zakresie 2–10 s.
fn rate_limit_delay(retry_after: Option<u64>, attempt: u32) -> Duration {
    Duration::from_secs(retry_after.unwrap_or(2 + u64::from(attempt)).clamp(2, 10))
}

/// Ponawia `attempt` TYLKO przy `RateLimited` (429), maksymalnie `LOGIN_RATE_LIMIT_RETRIES` razy.
/// Inne wyniki i błędy (w tym odrzucenie 4xx) wracają od razu. Po wyczerpaniu zwraca ostatnie `RateLimited`.
fn retry_rate_limited(
    mut attempt: impl FnMut() -> Result<LoginOutcome, NetError>,
    sleep: &dyn Fn(Duration),
) -> Result<LoginOutcome, NetError> {
    let mut retries = 0;
    loop {
        match attempt()? {
            LoginOutcome::RateLimited { retry_after } if retries < LOGIN_RATE_LIMIT_RETRIES => {
                let delay = rate_limit_delay(retry_after, retries);
                eprintln!("Zbyt wiele prób logowania (429) — ponawiam za {} s.", delay.as_secs());
                sleep(delay);
                retries += 1;
            }
            other => return Ok(other),
        }
    }
}

/// Zapisuje token; przy błędzie zwraca komunikat (bez wartości sekretu).
fn store_token(token: &SecretString) -> Option<String> {
    auth::save_secret(&auth::token_path(), token.expose_secret())
        .err()
        .map(|e| format!("Nie udało się zapisać tokenu: {e}"))
}

const RATE_LIMITED_MSG: &str = "zbyt wiele prób logowania (HTTP 429) — spróbuj ponownie za chwilę";

/// `POST /api/auth/login`; przy 402 pyta o kod z e-maila. Po sukcesie zapisuje token.
/// 429 jest ponawiane z opóźnieniem; odrzucone dane (4xx) przerywają logowanie od razu;
/// fallback do `LOGIN` tylko przy awarii sieci/5xx.
fn rest_login_flow(http: &dyn Http, user: &str, pass: &str) -> LoginResult {
    rest_login_flow_with(http, user, pass, &thread::sleep)
}

fn rest_login_flow_with(http: &dyn Http, user: &str, pass: &str, sleep: &dyn Fn(Duration)) -> LoginResult {
    match retry_rate_limited(|| auth::rest_login(http, user, pass), sleep) {
        Ok(LoginOutcome::Token(t)) => {
            let warning = store_token(&t);
            Ok((Auth::Token(t), warning))
        }
        Ok(LoginOutcome::NeedsEmailCode { email }) => {
            let code = prompt_line(&format!("Kod z e-maila wysłany na {email}: "))?;
            match retry_rate_limited(|| auth::verify_email(http, &email, &code), sleep) {
                Ok(LoginOutcome::Token(t)) => {
                    let warning = store_token(&t);
                    Ok((Auth::Token(t), warning))
                }
                Ok(LoginOutcome::RateLimited { .. }) => Err(String::from(RATE_LIMITED_MSG)),
                Ok(LoginOutcome::Rejected) | Ok(LoginOutcome::NeedsEmailCode { .. }) => {
                    Err(String::from("nieprawidłowy kod weryfikacyjny z e-maila"))
                }
                Err(_) => {
                    eprintln!("Weryfikacja REST niedostępna — próbuję zwykłego LOGIN na IRC.");
                    Ok((password_auth(user, pass), None))
                }
            }
        }
        Ok(LoginOutcome::RateLimited { .. }) => Err(String::from(RATE_LIMITED_MSG)),
        Ok(LoginOutcome::Rejected) => Err(String::from("logowanie odrzucone — sprawdź login i hasło")),
        Err(_) => {
            eprintln!("Logowanie REST niedostępne — próbuję zwykłego LOGIN na IRC.");
            Ok((password_auth(user, pass), None))
        }
    }
}

fn password_auth(user: &str, pass: &str) -> Auth {
    Auth::Password { user: user.to_string(), password: SecretString::from(pass.to_string()) }
}

fn prompt_line(prompt: &str) -> Result<String, String> {
    eprint!("{prompt}");
    io::stderr().flush().ok();
    let mut line = String::new();
    io::stdin().read_line(&mut line).map_err(|e| e.to_string())?;
    Ok(line.trim().to_string())
}

/// Czy działamy w iTerm2 (`TERM_PROGRAM` lub `LC_TERMINAL`).
/// iTerm2 odpowiada na sondę Kitty, ale ma błędy w Kitty Unicode Placeholders (`U=1`),
/// więc w trybie `auto` wybieramy jego natywny protokół `Iterm2` (OSC 1337).
fn is_iterm2() -> bool {
    std::env::var("TERM_PROGRAM").is_ok_and(|v| v.contains("iTerm"))
        || std::env::var("LC_TERMINAL").is_ok_and(|v| v.contains("iTerm"))
}

/// Czy działamy w terminalu aplikacji Orca (xterm.js z dodatkiem obrazków, research 17).
/// `TERM_PROGRAM` dziedziczą też okna otwarte z Orki (np. Windows Terminal), więc `WT_SESSION`
/// wyklucza Windows Terminal.
fn is_orca() -> bool {
    std::env::var("TERM_PROGRAM").is_ok_and(|v| v == "Orca") && std::env::var_os("WT_SESSION").is_none()
}

/// Gęstość bitmap miniatur i podglądu (`EncodeTarget::{Thumb,Full}::density`): 1, w Orce z Kittym
/// `ORCA_OVERSAMPLE`. Ustawiana raz w `build_picker`.
static IMAGE_DENSITY: std::sync::OnceLock<u16> = std::sync::OnceLock::new();

fn image_density() -> u16 {
    IMAGE_DENSITY.get().copied().unwrap_or(1)
}

/// Nadpróbkowanie obrazków Kitty w Orce: Orca podaje komórkę w pikselach CSS (bez skalowania
/// ekranu), a obrazek Kitty wpasowuje w komórki, więc gęstsza bitmapa daje ostre emotki
/// przy skalowaniu ekranu do 200% (ADR-0018).
const ORCA_OVERSAMPLE: u16 = 2;

/// Komórka dla Kitty w Orce (ADR-0018): `Some`, gdy w Orce rysujemy Kittym — w trybie `auto`
/// albo przy `--protocol=kitty`. Jawny Sixel, iTerm2 i półbloki zostają bez zmian (`None`).
/// `answered`: terminal faktycznie podał rozmiar komórki (bez odpowiedzi zostają półbloki).
fn orca_kitty_cell(
    orca: bool,
    answered: bool,
    mode: ImageProtocol,
    current: ProtocolType,
    cell: (u16, u16),
) -> Option<(u16, u16)> {
    let kitty = mode == ImageProtocol::Auto || current == ProtocolType::Kitty;
    (orca && answered && kitty).then(|| (cell.0.saturating_mul(ORCA_OVERSAMPLE), cell.1.saturating_mul(ORCA_OVERSAMPLE)))
}

/// Parsuje odpowiedź iTerm2 `\x1b]1337;ReportCellSize=<h>;<w>[;<scale>]\x1b\\` (lub `\x07`)
/// i przelicza punkty logiczne na fizyczne piksele (`width*scale`, `height*scale`),
/// ponieważ `OSC 1337 width=Npx;height=Mpx` w iTerm2 używa pikseli fizycznych (Retina = 2×).
#[cfg_attr(not(unix), allow(dead_code))]
fn parse_iterm2_cell_size(reply: &str) -> Option<(u16, u16)> {
    let rest = reply.split("ReportCellSize=").nth(1)?;
    let body = rest.split(['\x07', '\x1b']).next()?;
    let mut parts = body.split(';');
    let height: f64 = parts.next()?.trim().parse().ok()?;
    let width: f64 = parts.next()?.trim().parse().ok()?;
    let scale: f64 = parts.next().and_then(|s| s.trim().parse().ok()).unwrap_or(1.0);
    if !(width > 0.0 && height > 0.0 && scale > 0.0 && scale <= 8.0) {
        return None;
    }
    let w_px = (width * scale).round().clamp(1.0, 256.0) as u16;
    let h_px = (height * scale).round().clamp(1.0, 256.0) as u16;
    Some((w_px, h_px))
}

/// Łączny limit czasu na odpowiedź iTerm2 (`ReportCellSize` + DA1).
#[cfg_attr(not(unix), allow(dead_code))]
const ITERM2_QUERY_TIMEOUT: Duration = Duration::from_millis(300);

/// Zbiera odpowiedź terminala bajt po bajcie aż do końca DA1 (`ESC [ ? ... c`), limitu 256 B
/// albo ciszy (`next` zwraca `None` po przekroczeniu czasu lub EOF).
#[cfg_attr(not(unix), allow(dead_code))]
fn collect_da1_reply(mut next: impl FnMut() -> Option<u8>) -> Vec<u8> {
    let mut buf = Vec::with_capacity(128);
    let mut in_da1 = false;
    while buf.len() < 256 {
        let Some(byte) = next() else { break };
        buf.push(byte);
        if buf.ends_with(b"\x1b[?") {
            in_da1 = true;
        } else if in_da1 && byte == b'c' {
            break;
        }
    }
    buf
}

/// Jeden bajt ze stdin (fd 0) przed `deadline`; `None` po czasie, błędzie lub EOF.
/// `poll` + `read` na fd omijają bufor `std::io::Stdin`, więc po timeoucie nic nie zostaje „zjedzone”.
#[cfg(unix)]
fn read_stdin_byte_until(deadline: Instant) -> Option<u8> {
    let remaining = deadline.checked_duration_since(Instant::now())?;
    let mut fd = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
    let millis = remaining.as_millis().min(i32::MAX as u128) as libc::c_int;
    // SAFETY: `fd` to poprawna struktura na stosie, a liczba deskryptorów to 1.
    let ready = unsafe { libc::poll(&mut fd, 1, millis) };
    if ready <= 0 || fd.revents & libc::POLLIN == 0 {
        return None;
    }
    let mut byte = 0u8;
    // SAFETY: czytamy najwyżej 1 bajt do zmiennej na stosie.
    let n = unsafe { libc::read(0, (&mut byte as *mut u8).cast::<libc::c_void>(), 1) };
    (n == 1).then_some(byte)
}

/// Pyta iTerm2 o rzeczywisty rozmiar komórki w pikselach fizycznych (`ReportCellSize` + `DA1` jako znacznik końca).
/// Wywoływane tylko po udanej sondzie `stdio` i poza `tmux`; odpowiedź czekamy najwyżej
/// `ITERM2_QUERY_TIMEOUT`, po czym zwracamy `None` (nigdy nie zawisamy na nieodpowiadającym terminalu).
#[cfg(unix)]
fn query_iterm2_cell_size() -> Option<(u16, u16)> {
    use std::io::IsTerminal;
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return None;
    }
    crossterm::terminal::enable_raw_mode().ok()?;
    let result = (|| {
        let mut out = io::stdout();
        out.write_all(b"\x1b]1337;ReportCellSize\x07\x1b[c").ok()?;
        out.flush().ok()?;
        let deadline = Instant::now() + ITERM2_QUERY_TIMEOUT;
        let buf = collect_da1_reply(|| read_stdin_byte_until(deadline));
        parse_iterm2_cell_size(&String::from_utf8_lossy(&buf))
    })();
    let _ = crossterm::terminal::disable_raw_mode();
    result
}

/// iTerm2 działa tylko na macOS, więc poza unixem nie pytamy.
#[cfg(not(unix))]
fn query_iterm2_cell_size() -> Option<(u16, u16)> {
    None
}

/// Czy działamy w Konsole (KDE). Zmienna `KONSOLE_VERSION` jest ustawiana przez samą Konsole.
fn is_konsole() -> bool {
    std::env::var("KONSOLE_VERSION").is_ok_and(|v| !v.is_empty())
}

/// Parsuje odpowiedzi na `CSI 16 t` (`ESC [ 6 ; <h> ; <w> t`, rozmiar komórki w pikselach)
/// i DA1 (`ESC [ ? <attr> ; ... c`). Zwraca `(sixel, rozmiar komórki)`; atrybut DA1 `4` oznacza Sixel.
#[cfg_attr(not(unix), allow(dead_code))]
fn parse_konsole_reply(reply: &str) -> (bool, Option<(u16, u16)>) {
    let sixel = reply
        .split("\x1b[?")
        .nth(1)
        .and_then(|rest| rest.split('c').next())
        .is_some_and(|attrs| attrs.split(';').any(|a| a.trim() == "4"));
    let cell = reply.split("\x1b[6;").nth(1).and_then(|rest| rest.split('t').next()).and_then(|body| {
        let mut parts = body.split(';');
        let h: u16 = parts.next()?.trim().parse().ok()?;
        let w: u16 = parts.next()?.trim().parse().ok()?;
        (w > 0 && h > 0).then_some((w, h))
    });
    (sixel, cell)
}

/// Rozmiar komórki z `TIOCGWINSZ` (piksele okna podzielone przez liczbę kolumn i wierszy),
/// używany, gdy terminal nie odpowie na `CSI 16 t`.
#[cfg(unix)]
fn window_cell_size() -> Option<(u16, u16)> {
    let ws = crossterm::terminal::window_size().ok()?;
    if ws.columns == 0 || ws.rows == 0 || ws.width == 0 || ws.height == 0 {
        return None;
    }
    Some((ws.width / ws.columns, ws.height / ws.rows))
}

/// Łączny limit czasu na odpowiedź Konsole (`CSI 16 t` + DA1).
#[cfg_attr(not(unix), allow(dead_code))]
const KONSOLE_QUERY_TIMEOUT: Duration = Duration::from_millis(500);

/// Sonda Sixela w Konsole. Biblioteka `ratatui-image` wyłącza Sixel dla `KONSOLE_VERSION`
/// (ich własna czarna lista), więc pytamy terminal sami: `CSI 16 t` i DA1.
/// Sixel włączamy tylko, gdy DA1 go zgłasza; w innym razie `None` (półbloki).
#[cfg(unix)]
fn query_konsole_sixel() -> Option<Picker> {
    use std::io::IsTerminal;
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return None;
    }
    crossterm::terminal::enable_raw_mode().ok()?;
    let result = (|| {
        let mut out = io::stdout();
        out.write_all(b"\x1b[16t\x1b[c").ok()?;
        out.flush().ok()?;
        let deadline = Instant::now() + KONSOLE_QUERY_TIMEOUT;
        let buf = collect_da1_reply(|| read_stdin_byte_until(deadline));
        Some(parse_konsole_reply(&String::from_utf8_lossy(&buf)))
    })();
    let _ = crossterm::terminal::disable_raw_mode();
    let (sixel, cell) = result?;
    if !sixel {
        return None;
    }
    let (w, h) = cell.or_else(window_cell_size)?;
    #[allow(deprecated)]
    let mut picker = Picker::from_fontsize(FontSize::new(w, h));
    picker.set_protocol_type(ProtocolType::Sixel);
    Some(picker)
}

/// Konsole bez sondy nie wspiera Sixela w bibliotece (czarna lista), więc poza unixem nie pytamy.
#[cfg(not(unix))]
fn query_konsole_sixel() -> Option<Picker> {
    None
}

/// Zapytanie terminala o protokół i rozmiar komórki; bezpieczny zapas to półbloki (ADR-0003).
fn build_picker(mode: ImageProtocol) -> Picker {
    // Auto w Konsole: własna sonda Sixela (ADR-0014). Bez odpowiedzi lub bez Sixela — półbloki.
    if mode == ImageProtocol::Auto && is_konsole() {
        return query_konsole_sixel().unwrap_or_else(Picker::halfblocks);
    }
    let iterm2 = is_iterm2();
    let prefer_iterm2 = mode == ImageProtocol::Auto && iterm2;
    let mut options = QueryStdioOptions::default();
    if prefer_iterm2 {
        options.blacklist_protocols = vec![ProtocolType::Kitty, ProtocolType::Sixel];
    }
    let (mut picker, stdio_ok) = match Picker::from_query_stdio_with_options(options) {
        Ok(p) => (p, true),
        Err(_) => {
            if mode == ImageProtocol::Auto || mode == ImageProtocol::Halfblocks {
                return Picker::halfblocks();
            }
            #[allow(deprecated)]
            (Picker::from_fontsize(FontSize::new(10, 20)), false)
        }
    };
    match mode {
        ImageProtocol::Auto => {}
        ImageProtocol::Kitty => picker.set_protocol_type(ProtocolType::Kitty),
        ImageProtocol::Iterm2 => picker.set_protocol_type(ProtocolType::Iterm2),
        ImageProtocol::Sixel => picker.set_protocol_type(ProtocolType::Sixel),
        ImageProtocol::Halfblocks => picker.set_protocol_type(ProtocolType::Halfblocks),
    }
    // Orca: Sixel rysuje piksele obrazka jako piksele ekranu (przy 150% emotki wychodzą o połowę
    // za małe), a Kitty skaluje do komórek. Kitty nie zawsze przechodzi sondę przez ConPTY,
    // więc w trybie `auto` wybieramy go sami i wysyłamy w podwójnej gęstości.
    let cell = picker.font_size();
    let answered = picker.capabilities().iter().any(|c| matches!(c, Capability::CellSize(Some(_))));
    if stdio_ok
        && let Some((w, h)) = orca_kitty_cell(is_orca(), answered, mode, picker.protocol_type(), (cell.width, cell.height))
    {
        // `from_fontsize` nie przenosi `capabilities` (np. kompresji Kitty) — w Orce na Windowsie
        // sonda ich nie zgłasza, więc nic nie tracimy.
        #[allow(deprecated)]
        let mut scaled = Picker::from_fontsize(FontSize::new(w, h));
        scaled.set_protocol_type(ProtocolType::Kitty);
        let _ = IMAGE_DENSITY.set(ORCA_OVERSAMPLE);
        return scaled;
    }
    if stdio_ok
        && picker.protocol_type() == ProtocolType::Iterm2
        && iterm2
        && !picker.tmux_detected()
        && let Some((w, h)) = query_iterm2_cell_size()
    {
        #[allow(deprecated)]
        let mut scaled = Picker::from_fontsize(FontSize::new(w, h));
        scaled.set_protocol_type(ProtocolType::Iterm2);
        return scaled;
    }
    picker
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Http, który zawsze panikuje (symulacja błędu w kodzie wątku pomocniczego).
    struct PanickingHttp;
    impl Http for PanickingHttp {
        fn get(&self, _: &str, _: &[(&str, &str)]) -> Result<crate::net::HttpResponse, NetError> {
            panic!("awaria\x1b[31m testowa");
        }
        fn post_json(
            &self,
            _: &str,
            _: &serde_json::Value,
            _: &[(&str, &str)],
        ) -> Result<crate::net::HttpResponse, NetError> {
            panic!("awaria");
        }
    }

    #[test]
    fn orca_uses_oversampled_kitty() {
        // Komórka z sondy w Orce przy skalowaniu 150% (research 17).
        let cell = (7, 16);
        let auto = ImageProtocol::Auto;
        assert_eq!(orca_kitty_cell(true, true, auto, ProtocolType::Sixel, cell), Some((14, 32)));
        assert_eq!(orca_kitty_cell(true, true, ImageProtocol::Kitty, ProtocolType::Kitty, cell), Some((14, 32)));
        assert_eq!(orca_kitty_cell(true, true, ImageProtocol::Sixel, ProtocolType::Sixel, cell), None, "jawny Sixel");
        assert_eq!(orca_kitty_cell(true, true, ImageProtocol::Halfblocks, ProtocolType::Halfblocks, cell), None);
        assert_eq!(orca_kitty_cell(false, true, auto, ProtocolType::Sixel, cell), None, "poza Orcą bez zmian");
        assert_eq!(
            orca_kitty_cell(true, false, auto, ProtocolType::Halfblocks, (10, 20)),
            None,
            "bez odpowiedzi sondy zostają półbloki"
        );
        assert_eq!(orca_kitty_cell(true, true, auto, ProtocolType::Sixel, (u16::MAX, 1)), Some((u16::MAX, 2)));
    }

    #[test]
    fn konsole_reply_reports_sixel_and_cell_size() {
        let reply = "\x1b[6;20;10t\x1b[?64;1;2;4;6;22c";
        assert_eq!(parse_konsole_reply(reply), (true, Some((10, 20))));
    }

    #[test]
    fn konsole_reply_without_sixel_attribute_is_not_sixel() {
        let reply = "\x1b[6;20;10t\x1b[?64;1;2;6;22c";
        assert_eq!(parse_konsole_reply(reply), (false, Some((10, 20))));
    }

    #[test]
    fn konsole_reply_without_cell_size_keeps_sixel_flag() {
        assert_eq!(parse_konsole_reply("\x1b[?62;4c"), (true, None));
    }

    #[test]
    fn konsole_reply_rejects_zero_or_garbage() {
        assert_eq!(parse_konsole_reply(""), (false, None));
        assert_eq!(parse_konsole_reply("\x1b[6;0;10t\x1b[?62;4c"), (true, None));
        assert_eq!(parse_konsole_reply("\x1b[6;abc;10t"), (false, None));
    }

    #[test]
    fn history_thread_panic_reports_event() {
        let (tx, rx) = mpsc::channel::<AppEvent>();
        let cache = DiskCache::new(std::env::temp_dir().join("poorterm-test-nonexistent-cache"));
        guarded_history_refresh(&PanickingHttp, &cache, "kanal", &tx);
        match rx.try_recv().unwrap() {
            AppEvent::Data(DataEvent::History { result: Err(msg), .. }) => {
                assert!(msg.contains("panika"), "{msg}");
                assert!(!msg.chars().any(char::is_control), "{msg:?}");
            }
            _ => panic!("oczekiwano History(Err)"),
        }
    }

    #[test]
    fn older_thread_panic_still_sends_older_event() {
        let (tx, rx) = mpsc::channel::<AppEvent>();
        load_older_job(&PanickingHttp, 1, "5", "tok", &tx, String::from("#pancernik"));
        assert!(matches!(rx.try_recv().unwrap(), AppEvent::Data(DataEvent::Older { result: Err(_), .. })));
    }

    #[test]
    fn dropped_background_job_releases_inflight_key() {
        let pool = Pool::with_limit(1, 1).unwrap();
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let (started_tx, started_rx) = mpsc::channel::<()>();
        // Zajmujemy jedyny wątek, żeby zadania tła zostały w kolejce.
        pool.submit(Priority::Visible, Box::new(move || {
            let _ = started_tx.send(());
            let _ = gate_rx.recv();
        }));
        started_rx.recv().unwrap();
        let (tx, rx) = mpsc::channel::<AppEvent>();
        let mut inflight: HashSet<String> = HashSet::new();
        for key in ["emote:a.webp", "emote:b.webp"] {
            assert!(inflight.insert(key.to_string()));
            submit_tracked(&pool, Priority::Background, &tx, key.to_string(), Box::new(|| {}));
        }
        // Limit 1: starsze zadanie wypadło i pula zgłosiła `Dropped` z jego kluczem.
        match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            AppEvent::Image(ImageReady::Dropped { key }) => {
                assert_eq!(key, "emote:a.webp");
                assert!(release_dropped(&mut inflight, &key));
            }
            _ => panic!("oczekiwano Dropped"),
        }
        assert!(!inflight.contains("emote:a.webp"));
        assert!(inflight.contains("emote:b.webp"), "zadanie w kolejce zostaje w inflight");
        // Zwolniony klucz można zgłosić ponownie (np. z `Visible`).
        assert!(inflight.insert("emote:a.webp".to_string()));
        drop(gate_tx);
    }

    #[test]
    fn startup_order_without_network() {
        assert_eq!(plan_auth(true, None, None), AuthPlan::UseToken);
        assert_eq!(plan_auth(false, Some("u".into()), Some("p".into())), AuthPlan::RestLogin);
        assert_eq!(plan_auth(false, None, Some("p".into())), AuthPlan::AskPassword);
        assert_eq!(plan_auth(false, Some("u".into()), None), AuthPlan::AskPassword);
    }

    #[test]
    fn rest_rejected_does_not_fallback_to_irc_login() {
        let rejected = crate::net::test_support::FakeHttp::new(422, "application/json", b"{}");
        assert!(rest_login_flow(&rejected, "u", "zle").is_err());

        let outage = crate::net::test_support::FakeHttp::new(503, "text/plain", b"err");
        assert!(matches!(rest_login_flow(&outage, "u", "ok"), Ok((Auth::Password { .. }, None))));
    }

    #[test]
    fn rate_limit_is_retried_then_refused_without_irc_fallback() {
        use std::cell::Cell;
        let limited = crate::net::test_support::FakeHttp::new(429, "application/json", b"{}");
        let sleeps = Cell::new(0u32);
        let result = rest_login_flow_with(&limited, "u", "p", &|_| sleeps.set(sleeps.get() + 1));
        assert!(result.is_err());
        assert_eq!(sleeps.get(), LOGIN_RATE_LIMIT_RETRIES);
    }

    #[test]
    fn rate_limit_retry_stops_on_first_non_429() {
        let mut calls = 0;
        let outcome = retry_rate_limited(
            || {
                calls += 1;
                Ok(if calls < 3 { LoginOutcome::RateLimited { retry_after: Some(1) } } else { LoginOutcome::Rejected })
            },
            &|_| {},
        );
        assert!(matches!(outcome, Ok(LoginOutcome::Rejected)));
        assert_eq!(calls, 3);

        // Odrzucenie 4xx nie jest ponawiane.
        let mut calls = 0;
        let _ = retry_rate_limited(
            || {
                calls += 1;
                Ok(LoginOutcome::Rejected)
            },
            &|_| {},
        );
        assert_eq!(calls, 1);
    }

    #[test]
    fn rate_limit_delay_is_clamped() {
        assert_eq!(rate_limit_delay(None, 0), Duration::from_secs(2));
        assert_eq!(rate_limit_delay(None, 2), Duration::from_secs(4));
        assert_eq!(rate_limit_delay(Some(0), 0), Duration::from_secs(2));
        assert_eq!(rate_limit_delay(Some(3600), 0), Duration::from_secs(10));
    }

    #[test]
    fn only_main_thread_restores_terminal() {
        let main = thread::current().id();
        assert!(should_restore_terminal(main, main));
        let other = thread::spawn(|| thread::current().id()).join().unwrap();
        assert!(!should_restore_terminal(other, main));
    }

    #[test]
    fn classifies_fetch_errors() {
        assert!(classify_fetch_error(&NetError::Transport("x".into())).transient);
        assert!(classify_fetch_error(&NetError::Status(503)).transient);
        assert!(classify_fetch_error(&NetError::Status(429)).transient);
        assert!(!classify_fetch_error(&NetError::Status(404)).transient);
        assert!(!classify_fetch_error(&NetError::TooLarge).transient);
        assert!(!classify_fetch_error(&NetError::NotAllowed).transient);
        assert!(!classify_fetch_error(&NetError::BadContent("text/html".into())).transient);
    }

    #[test]
    fn job_panic_yields_permanent_error_event() {
        let picker = Picker::halfblocks();
        let kind = JobKind::Thumb { key: "thumb:k".into(), font: (8, 16), width: 80 };
        match run_image_job(kind, &picker, || panic!("zlosliwy plik")) {
            ImageReady::Thumb { key, result: Err(e) } => {
                assert_eq!(key, "thumb:k");
                assert!(!e.transient);
                assert!(e.message.contains("panika dekodera"), "{e}");
            }
            _ => panic!("oczekiwano błędu miniatury"),
        }
    }

    #[test]
    fn job_errors_are_typed() {
        let picker = Picker::halfblocks();
        let net = run_image_job(
            JobKind::Full { key: "full:k".into(), font: (8, 16), max_cols: 20, max_rows: 10 },
            &picker,
            || Err(NetError::Transport("timeout".into())),
        );
        assert!(matches!(net, ImageReady::Full { result: Err(ref e), .. } if e.transient));
        let decode = run_image_job(
            JobKind::Emote { file: "a".into(), font: (8, 16) },
            &picker,
            || Ok(b"to nie jest obrazek".to_vec()),
        );
        assert!(matches!(decode, ImageReady::Emote { proto: Err(ref e), .. } if !e.transient));
    }

    #[test]
    fn mark_failed_respects_transience() {
        let mut images = ImageStore::new(1024);
        mark_failed(&mut images, "a", &ImageError::transient("x"));
        mark_failed(&mut images, "b", &ImageError::permanent("x"));
        assert!(images.is_failed("a"));
        assert!(images.is_failed("b"));
        images.clear_failed();
        assert!(!images.is_failed("a") && !images.is_failed("b"));
    }

    #[test]
    fn groups_consecutive_send_lines_in_order() {
        let steps = group_actions(vec![
            Action::SendLine("a".into()),
            Action::SendLine("b".into()),
            Action::Redraw,
            Action::SendLine("c".into()),
        ]);
        assert_eq!(
            steps,
            vec![
                Step::Send(vec!["a".into(), "b".into()]),
                Step::Other(Action::Redraw),
                Step::Send(vec!["c".into()]),
            ]
        );
        assert!(group_actions(Vec::new()).is_empty());
    }

    #[test]
    fn send_errors_have_polish_status() {
        assert!(send_error_status(&SendError::Closed).contains("brak połączenia"));
        let invalid = SendError::Invalid { index: 1, reason: "pusta linia" };
        let text = send_error_status(&invalid);
        assert!(text.contains("linia 2") && text.contains("pusta linia"), "{text}");
    }

    #[test]
    fn mouse_move_is_not_forwarded() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent};
        let mouse = |kind| Event::Mouse(MouseEvent { kind, column: 1, row: 1, modifiers: KeyModifiers::NONE });
        assert!(!forward_input_event(&mouse(MouseEventKind::Moved)));
        assert!(forward_input_event(&mouse(MouseEventKind::ScrollUp)));
        assert!(forward_input_event(&Event::Key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE))));
        assert!(forward_input_event(&Event::Paste("x".into())));
    }

    #[test]
    fn iterm2_reply_collection_stops_on_da1_silence_and_limit() {
        let reply = b"\x1b]1337;ReportCellSize=16.0;8.0;1.0\x07\x1b[?62;4cNADMIAR";
        let mut it = reply.iter().copied();
        let buf = collect_da1_reply(|| it.next());
        assert!(buf.ends_with(b"4c"), "{buf:?}");
        assert_eq!(parse_iterm2_cell_size(&String::from_utf8_lossy(&buf)), Some((8, 16)));
        // Cisza (timeout) kończy zbieranie bez zawieszenia.
        assert!(collect_da1_reply(|| None).is_empty());
        // Limit 256 B przy niekończącym się strumieniu.
        assert_eq!(collect_da1_reply(|| Some(b'x')).len(), 256);
    }

    #[test]
    fn parses_iterm2_cell_size_with_retina_scale() {
        assert_eq!(
            parse_iterm2_cell_size("\x1b]1337;ReportCellSize=17.50;8.00;2.0\x1b\\\x1b[?62;4c"),
            Some((16, 35))
        );
        assert_eq!(
            parse_iterm2_cell_size("\x1b]1337;ReportCellSize=16.00;8.00;1.0\x07"),
            Some((8, 16))
        );
        assert_eq!(
            parse_iterm2_cell_size("\x1b]1337;ReportCellSize=16.00;8.00\x07"),
            Some((8, 16))
        );
        assert_eq!(parse_iterm2_cell_size("\x1b[?62;4c"), None);
    }

    #[test]
    fn load_hot_job_always_emits_event_on_auth_error_and_panic() {
        struct AuthErrorHttp;
        impl Http for AuthErrorHttp {
            fn get(&self, _: &str, _: &[(&str, &str)]) -> Result<crate::net::HttpResponse, NetError> {
                Ok(crate::net::HttpResponse { status: 401, headers: vec![], body: Vec::new() })
            }
            fn post_json(&self, _: &str, _: &serde_json::Value, _: &[(&str, &str)]) -> Result<crate::net::HttpResponse, NetError> {
                unreachable!()
            }
        }
        struct PanicHttp;
        impl Http for PanicHttp {
            fn get(&self, _: &str, _: &[(&str, &str)]) -> Result<crate::net::HttpResponse, NetError> {
                panic!("awaria");
            }
            fn post_json(&self, _: &str, _: &serde_json::Value, _: &[(&str, &str)]) -> Result<crate::net::HttpResponse, NetError> {
                unreachable!()
            }
        }

        let (tx, rx) = mpsc::channel();
        load_hot_job(&AuthErrorHttp, 24, 24, 1, None, &tx, "#pancernik".into());
        match rx.recv().unwrap() {
            AppEvent::Data(DataEvent::Hot { for_channel, page, result: Err(msg) }) => {
                assert_eq!(for_channel, "#pancernik");
                assert_eq!(page, 1);
                assert!(msg.contains("logowania tokenem"), "{msg}");
            }
            _ => panic!("oczekiwano błędu Hot"),
        }

        load_hot_job(&PanicHttp, 24, 24, 2, Some("tok"), &tx, "#pancernik".into());
        match rx.recv().unwrap() {
            AppEvent::Data(DataEvent::Hot { page: 2, result: Err(msg), .. }) => {
                assert!(msg.contains("panika wątku parzących"), "{msg}");
            }
            _ => panic!("oczekiwano błędu po panice"),
        }
    }
}
