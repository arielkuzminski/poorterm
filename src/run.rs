//! Spięcie całości: autoryzacja na starcie, wątki (IRC, REST, obrazki, wejście) i pętla UI.

use std::{
    collections::HashSet,
    io::{self, Write},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

use crossterm::{
    event::{DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind, MouseEventKind},
    execute,
};
use ratatui_image::{
    FontSize,
    picker::{Picker, ProtocolType},
    protocol::Protocol,
};
use secrecy::{ExposeSecret, SecretString};

use crate::{
    api,
    auth::{self, LoginOutcome, SecretError},
    config::{self, Config, ImageProtocol},
    event::{AppEvent, DataEvent, ImageReady, NetEvent},
    irc::{
        conn::{self, IrcHandle},
        session::Auth,
    },
    media::{self, ImageStore},
    model::{Channel, Message},
    net::{
        Http, UreqHttp,
        cache::{DEFAULT_CACHE_LIMIT, DiskCache},
        fetch_image,
        pool::{Pool, Priority},
    },
    opener, paths,
    ui::{
        self,
        app::{Action, App, Mode},
        chat_view::{missing_images, visible_range},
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
const THUMB_BUDGET: usize = 8 * 1024 * 1024;
const MAX_THUMB_ROWS: u16 = 6;

/// Rodzaj zadania dekodowania i kodowania w wątku `Pool`.
enum JobKind {
    Emote { file: String, font: media::FontSize },
    Thumb { key: String, font: media::FontSize, width: u16 },
    Full { key: String, font: media::FontSize, max_cols: u16, max_rows: u16 },
}

/// Uruchamia całego klienta. `args`: argumenty wiersza poleceń (bez nazwy programu).
pub fn run(args: Vec<String>) -> Result<(), String> {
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

    let auth = resolve_auth(&config, http.as_ref())?;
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
    let mut images = ImageStore::new(THUMB_BUDGET);
    let mut preview: Option<Protocol> = None;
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
    };

    let mut terminal = ratatui::init();
    if let Ok(size) = terminal.size() {
        ctx.term_size = (size.width, size.height);
    }
    let _ = execute!(io::stdout(), EnableMouseCapture);
    let result = event_loop(&mut terminal, &mut app, &mut images, &mut preview, &mut ctx, &rx, &irc);
    let _ = execute!(io::stdout(), DisableMouseCapture);
    ratatui::restore();
    result?;
    match ctx.quit_error.take() {
        Some(msg) => Err(msg),
        None => Ok(()),
    }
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
}

fn event_loop(
    terminal: &mut ratatui::DefaultTerminal,
    app: &mut App,
    images: &mut ImageStore,
    preview: &mut Option<Protocol>,
    ctx: &mut Ctx,
    rx: &mpsc::Receiver<AppEvent>,
    irc: &IrcHandle,
) -> Result<(), String> {
    let mut dirty = true;
    loop {
        if dirty {
            terminal
                .draw(|f| ui::draw(f, app, images, preview.as_ref()))
                .map_err(|e| e.to_string())?;
            dirty = false;
        }
        let first = rx.recv_timeout(Duration::from_millis(100));
        let mut quit = false;
        let mut events: Vec<AppEvent> = Vec::new();
        match first {
            Ok(ev) => events.push(ev),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        while let Ok(ev) = rx.try_recv() {
            events.push(ev);
        }
        let had_events = !events.is_empty();
        let now = Instant::now();
        for ev in events {
            dirty = true;
            match ev {
                AppEvent::Input(Event::Key(k)) if k.kind != KeyEventKind::Release => {
                    let actions = app.on_key(k, now, app.view_height);
                    for action in actions {
                        if handle_action(action, app, terminal, preview, ctx, irc) {
                            quit = true;
                        }
                    }
                }
                AppEvent::Input(Event::Mouse(m)) => {
                    let delta = match m.kind {
                        MouseEventKind::ScrollUp => Some(-3),
                        MouseEventKind::ScrollDown => Some(3),
                        _ => None,
                    };
                    if let Some(d) = delta {
                        for action in app.on_scroll(d) {
                            if handle_action(action, app, terminal, preview, ctx, irc) {
                                quit = true;
                            }
                        }
                    } else {
                        dirty = false;
                    }
                }
                AppEvent::Input(Event::Resize(w, h)) => {
                    ctx.term_size = (w, h);
                    let _ = terminal.clear();
                    if let Mode::Preview { key, image_url, .. } = app.mode.clone() {
                        *preview = None;
                        let full_key = format!("full:{key}");
                        ctx.inflight.remove(&full_key);
                        submit_full(ctx, full_key, image_url, app.opts.font);
                    }
                }
                AppEvent::Input(_) => dirty = false,
                AppEvent::Net(net) => handle_net(net, app, ctx, now),
                AppEvent::Data(data) => handle_data(data, app, ctx),
                AppEvent::Image(ready) => handle_image(ready, app, images, preview, ctx),
            }
            if quit || ctx.quit_error.is_some() {
                break;
            }
        }
        if quit || ctx.quit_error.is_some() {
            break;
        }
        app.on_tick(Instant::now());
        if had_events {
            request_visible_images(app, images, ctx);
        }
    }
    Ok(())
}

/// Zwraca `true`, gdy trzeba zakończyć program.
fn handle_action(
    action: Action,
    app: &mut App,
    terminal: &mut ratatui::DefaultTerminal,
    preview: &mut Option<Protocol>,
    ctx: &mut Ctx,
    irc: &IrcHandle,
) -> bool {
    match action {
        Action::SendLine(line) => irc.send(line),
        Action::Quit => return true,
        Action::OpenUrl(url) => {
            if let Err(e) = opener::open(&url) {
                app.status = format!("nie udało się otworzyć linku: {e}");
            }
        }
        Action::OpenPlayer(url) => {
            if let Err(e) = opener::open_with_player(ctx.player.as_deref(), &url) {
                app.status = format!("nie udało się uruchomić odtwarzacza: {e}");
            }
        }
        Action::LoadOlder => match (&ctx.token, app.channel.timeline.oldest_id(), app.channel.id) {
            (Some(token), Some(before), Some(id)) => {
                app.older_loading = true;
                let http = Arc::clone(&ctx.http);
                let tx = ctx.tx.clone();
                let token = SecretString::from(token.expose_secret().to_string());
                let before = before.to_string();
                thread::spawn(move || {
                    let result = api::older_messages(http.as_ref(), id, &before, token.expose_secret())
                        .map_err(|e| e.to_string());
                    let _ = tx.send(AppEvent::Data(DataEvent::Older(result)));
                });
            }
            (None, _, _) => app.status = String::from("starsza historia wymaga logowania tokenem"),
            _ => {}
        },
        Action::FetchFull { key, url } => {
            let full_key = format!("full:{key}");
            submit_full(ctx, full_key, url, app.opts.font);
        }
        Action::Redraw => {
            let _ = terminal.clear();
            *preview = None;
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
        NetEvent::Server(ev) => app.apply(&ev, now),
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
        NetEvent::Disconnected { reason, retry_in } => {
            app.connection = format!("rozłączono ({reason}), ponawiam za {}s", retry_in.as_secs());
        }
    }
}

fn handle_data(data: DataEvent, app: &mut App, ctx: &mut Ctx) {
    match data {
        DataEvent::Channel(Ok(info)) => app.channel.id = Some(info.id),
        DataEvent::Channel(Err(e)) => app.status = format!("kanał: {e}"),
        DataEvent::History(Ok(items)) => {
            let messages: Vec<Message> = items.iter().map(Message::from_history).collect();
            app.channel.timeline.merge_history(messages);
        }
        DataEvent::History(Err(e)) => app.status = format!("historia: {e}"),
        DataEvent::Older(Ok(items)) => {
            app.older_loading = false;
            let messages: Vec<Message> = items.iter().map(Message::from_history).collect();
            let added = app.channel.timeline.prepend_older(messages);
            if added == 0 {
                app.status = String::from("to już początek historii (lub limit bufora)");
            }
        }
        DataEvent::Older(Err(e)) => {
            app.older_loading = false;
            app.status = format!("starsza historia: {e}");
        }
        DataEvent::Emotes { global, channel } => {
            app.channel.emotes.set_global(global);
            app.channel.emotes.set_channel(channel);
            if !app.opts.emotes_as_images {
                return;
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
        }
    }
}

fn handle_image(
    ready: ImageReady,
    app: &mut App,
    images: &mut ImageStore,
    preview: &mut Option<Protocol>,
    ctx: &mut Ctx,
) {
    match ready {
        ImageReady::Emote { file, proto } => {
            ctx.inflight.remove(&format!("emote:{file}"));
            if let Ok(p) = proto {
                images.put_emote(&file, p);
            }
        }
        ImageReady::Thumb { key, result } => {
            ctx.inflight.remove(&key);
            match result {
                Ok((proto, budget)) => images.put_thumb(&key, proto, budget),
                Err(_) => images.failed(&key),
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
                Err(e) => app.status = format!("podgląd: {e}"),
            }
        }
    }
}

/// Zgłasza do puli pobranie i zakodowanie obrazków widocznych na ekranie, których brakuje.
fn request_visible_images(app: &mut App, images: &ImageStore, ctx: &mut Ctx) {
    let height = app.view_height;
    let scroll = app.scroll.clone();
    let font = app.opts.font;
    let width = app.opts.width;
    let rows = app.layout.rows(&app.channel.timeline, &app.channel.emotes, &app.opts, &app.channel.my_nick);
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

/// Pobieranie, dekodowanie, skalowanie i kodowanie do protokołu terminala odbywa się w puli wątków.
fn submit_image(ctx: &mut Ctx, prio: Priority, url: String, kind: JobKind) {
    let http = Arc::clone(&ctx.http);
    let cache = Arc::clone(&ctx.cache);
    let picker = Arc::clone(&ctx.picker);
    let tx = ctx.tx.clone();
    ctx.pool.submit(
        prio,
        Box::new(move || {
            let fetched = fetch_image(http.as_ref(), cache.as_ref(), &url).map_err(|e| e.to_string());
            let ev = match kind {
                JobKind::Emote { file, font } => {
                    let proto = fetched
                        .and_then(|b| media::decode_representative(&b).map_err(|e| e.to_string()))
                        .and_then(|img| {
                            let canvas = media::emote_canvas(&img, font);
                            media::encode(&picker, canvas, 2, 1)
                        });
                    ImageReady::Emote { file, proto }
                }
                JobKind::Thumb { key, font, width } => {
                    let result = fetched
                        .and_then(|b| media::decode_representative(&b).map_err(|e| e.to_string()))
                        .and_then(|img| {
                            let max_cols = ((u32::from(width) * 40) / 100).max(8) as u16;
                            let (cols, rows) =
                                media::thumb_cells(img.width(), img.height(), font, MAX_THUMB_ROWS, max_cols);
                            let budget = img.width() as usize * img.height() as usize * 4;
                            media::encode(&picker, img, cols, rows).map(|p| (p, budget))
                        });
                    ImageReady::Thumb { key, result }
                }
                JobKind::Full { key, font, max_cols, max_rows } => {
                    let result = fetched
                        .and_then(|b| media::decode_representative(&b).map_err(|e| e.to_string()))
                        .and_then(|img| {
                            let (cols, rows) =
                                media::thumb_cells(img.width(), img.height(), font, max_rows, max_cols);
                            media::encode(&picker, img, cols, rows)
                        });
                    ImageReady::Full { key, result }
                }
            };
            let _ = tx.send(AppEvent::Image(ev));
        }),
    );
}

fn spawn_input_thread(tx: mpsc::Sender<AppEvent>) {
    thread::spawn(move || {
        while let Ok(ev) = crossterm::event::read() {
            if tx.send(AppEvent::Input(ev)).is_err() {
                break;
            }
        }
    });
}

/// Pobiera kanał, historię i listy emotek w jednym wątku (REST, bez logowania).
fn spawn_history_refresh(
    http: Arc<dyn Http>,
    cache: Arc<DiskCache>,
    channel: String,
    tx: mpsc::Sender<AppEvent>,
) {
    thread::spawn(move || {
        let info = match api::channel_info(http.as_ref(), &channel) {
            Ok(info) => info,
            Err(e) => {
                let _ = tx.send(AppEvent::Data(DataEvent::Channel(Err(e.to_string()))));
                return;
            }
        };
        let id = info.id;
        let _ = tx.send(AppEvent::Data(DataEvent::Channel(Ok(info))));
        let history = api::latest_messages(http.as_ref(), id).map_err(|e| e.to_string());
        let _ = tx.send(AppEvent::Data(DataEvent::History(history)));
        let global = api::global_emotes(http.as_ref(), cache.as_ref()).unwrap_or_default();
        let channel_list = api::channel_emotes(http.as_ref(), cache.as_ref(), id).unwrap_or_default();
        let _ = tx.send(AppEvent::Data(DataEvent::Emotes { global, channel: channel_list }));
    });
}

/// Ustala sposób logowania (token z pliku, REST z env albo pytanie o hasło + REST z zapisem tokenu).
fn resolve_auth(config: &Config, http: &dyn Http) -> Result<Auth, String> {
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
        AuthPlan::UseToken => Ok(Auth::Token(token.expect("plan UseToken wymaga tokenu"))),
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

/// `POST /api/auth/login`; przy 402 pyta o kod z e-maila. Po sukcesie zapisuje token.
fn rest_login_flow(http: &dyn Http, user: &str, pass: &str) -> Result<Auth, String> {
    match auth::rest_login(http, user, pass) {
        Ok(LoginOutcome::Token(t)) => {
            let _ = auth::save_secret(&auth::token_path(), t.expose_secret());
            Ok(Auth::Token(t))
        }
        Ok(LoginOutcome::NeedsEmailCode { email }) => {
            let code = prompt_line(&format!("Kod z e-maila wysłany na {email}: "))?;
            match auth::verify_email(http, &email, &code) {
                Ok(LoginOutcome::Token(t)) => {
                    let _ = auth::save_secret(&auth::token_path(), t.expose_secret());
                    Ok(Auth::Token(t))
                }
                _ => Ok(password_auth(user, pass)),
            }
        }
        Ok(LoginOutcome::Rejected) | Err(_) => {
            eprintln!("Logowanie REST nieudane — próbuję zwykłego LOGIN na IRC.");
            Ok(password_auth(user, pass))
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

/// Zapytanie terminala o protokół i rozmiar komórki; bezpieczny zapas to półbloki (ADR-0003).
fn build_picker(mode: ImageProtocol) -> Picker {
    let mut picker = match Picker::from_query_stdio() {
        Ok(p) => p,
        Err(_) => {
            if mode == ImageProtocol::Auto || mode == ImageProtocol::Halfblocks {
                return Picker::halfblocks();
            }
            #[allow(deprecated)]
            Picker::from_fontsize(FontSize::new(10, 20))
        }
    };
    match mode {
        ImageProtocol::Auto => {}
        ImageProtocol::Kitty => picker.set_protocol_type(ProtocolType::Kitty),
        ImageProtocol::Iterm2 => picker.set_protocol_type(ProtocolType::Iterm2),
        ImageProtocol::Sixel => picker.set_protocol_type(ProtocolType::Sixel),
        ImageProtocol::Halfblocks => picker.set_protocol_type(ProtocolType::Halfblocks),
    }
    picker
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_order_without_network() {
        assert_eq!(plan_auth(true, None, None), AuthPlan::UseToken);
        assert_eq!(plan_auth(false, Some("u".into()), Some("p".into())), AuthPlan::RestLogin);
        assert_eq!(plan_auth(false, None, Some("p".into())), AuthPlan::AskPassword);
        assert_eq!(plan_auth(false, Some("u".into()), None), AuthPlan::AskPassword);
    }
}
