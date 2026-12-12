# poorterm

Lekki klient terminalowy dla [Poorchat](https://poorchat.net), który przenosi do terminala
to, czego brakuje w zwykłym kliencie IRC: emotki, miniatury obrazków, odpowiedzi z cytatem,
odznaki i podglądy linków — przy zużyciu RAM rzędu kilkudziesięciu MB.

## Wymagania

- **Rust ≥ 1.88** (edycja 2024; `rust-version` w `Cargo.toml`)
- **macOS:** Xcode Command Line Tools (`xcode-select --install`); zalecany terminal z grafiką: **Ghostty**, **Kitty**, **WezTerm** lub **iTerm2** (`Terminal.app` używa trybu półbloków i nazw tekstowych emotek).
- **Linux:** kompilator C (`build-essential` / `gcc`) oraz `xdg-open` (pakiet `xdg-utils`) do otwierania linków; zalecane terminale: **Ghostty**, **Kitty**, **WezTerm**, **foot**, **Konsole**.
- **WSL2 / Windows:** Windows Terminal ≥ 1.22 (Sixel).

## Uruchomienie

```bash
cargo run --release -- '#pancernik'
```

Opcje wiersza poleceń:
- `#kanał` — nazwa kanału (domyślnie `#pancernik`)
- `--protocol=<auto|kitty|iterm2|sixel|halfblocks>` — wymuszenie protokołu graficznego

Przy pierwszym uruchomieniu program zapyta o login i hasło na Poorchat, pobierze token sesji przez REST i zapisze go w `~/.local/state/poorterm/token` (prawa `600`, zapis przez plik tymczasowy). Można też użyć zmiennych `POORTERM_USER` i `POORTERM_PASSWORD`; nie są one przekazywane procesom potomnym (przeglądarka, odtwarzacz).

## Konfiguracja (`~/.config/poorterm/config.toml`)

```toml
channel = "#pancernik"
channels = ["#pancernik", "#pancernik3", "#biedaczattv"] # kanały do okna wyboru; bieżący kanał też
picker_key = "ctrl+g" # skrót okna kanałów (litera a–z poza a, c, d, e, u, w)
user = "TwojNick"
protocol = "auto" # auto | kitty | iterm2 | sixel | halfblocks
player = ["mpv", "{url}"] # opcjonalny zewnętrzny odtwarzacz (klawisz p)
mouse = false # true włącza przewijanie kółkiem myszy (zaznaczanie tekstu wymaga wtedy Shift/Option)
sound = true # pipnięcie przy wzmiance, odpowiedzi do mnie i PW (ADR-0010); false wycisza
# irc_log = "/sciezka/do/irc.log" # opcjonalny log IRC (maskuje hasła i tokeny, prawa 600)
```

## Skróty klawiszowe

- **Kanały:** `Ctrl+G` (zmienisz w `picker_key`) otwiera okno kanałów (wpisz filtr, `↑`/`↓` wybór, `Enter` przejdź, `Esc` zamknij). `/join #kanał` przechodzi na kanał od razu (bez `#` też działa); samo `/join` otwiera okno. Przejście opuszcza poprzedni kanał (`PART`), a jego bufor zostaje w pamięci. Kanały otwarte w ten sposób zapamiętują się w `~/.local/state/poorterm/channels.txt` i pojawiają się w oknie przy następnym uruchomieniu.
- **Wpisywanie:** `Enter` wyślij, `←` przy pustym polu po wybraniu odpowiedzi (`→`/`r`) wraca do zaznaczenia tej wiadomości, `Tab`/`Shift+Tab` dopełnianie nicków i emotek (przy kilku dopasowaniach otwiera listę: `↑`/`↓` albo `Tab` wybiera, `Enter` wstawia, `Esc` zamyka), `Ctrl+W` usuń słowo, `Ctrl+A`/`Ctrl+E` początek/koniec linii, `/quit` lub `Ctrl+C` wyjście (Ctrl+C działa we wszystkich trybach). Wiadomość > 400 B jest wysyłana jako `BATCH multiline` tylko wtedy, gdy serwer ten cap uzgodnił; inaczej jest obcinana do jednej linii (komunikat w pasku stanu). Wklejony tekst (bracketed paste) jest obcinany do 4096 B.
- **Przewijanie:** `PageUp`/`PageDown`, `Ctrl+U`/`Ctrl+D` (oraz kółko myszy po włączeniu `mouse = true` w `config.toml`).
- **Tryb wyboru wiadomości:** `↑` (przy pustym polu), `Alt+↑` lub `Ctrl+↑`:
  - `↑`/`↓` lub `k`/`j` — wybór wiadomości (z autoprzewijaniem)
  - `r` lub `→` — odpowiedz na wiadomość
  - `Enter` / `v` — duży podgląd obrazka (albo otwarcie linku)
  - `o` — otwórz link w przeglądarce (`1–9` dla konkretnego linku)
  - `p` — otwórz film/audio w skonfigurowanym odtwarzaczu (`player`, zapasowo w przeglądarce)
  - `s` — odsłoń/ukryj spoiler
  - `←` lub `Esc` — powrót do pisania

## Wyróżnianie wiadomości

- **Własne wiadomości:** podkreślony nick (oraz podkreślony znak kontynuacji `›` przy kolejnych wiadomościach z rzędu).
- **Wiadomości skierowane do Ciebie** (wzmianka nicka na granicach słowa lub odpowiedź na Twoją wiadomość): delikatne ciepłe podświetlenie tła całego wiersza.

## Testy

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

## Mapa dokumentów

| Dokument | Po co |
|---|---|
| [Wizja](docs/vision.md) | problem, cele, nie-cele, ograniczenia |
| [Architektura](docs/architecture.md) | szkic warstw klienta |
| [Mapa drogowa](docs/roadmap.md) | etapy M0–M5 z kryteriami „gotowe” |
| [Zadania dla użytkownika](docs/user-todo.md) | co trzeba dostarczyć, żeby ruszyć dalej |
| [Tutorial](docs/tutorial.md) | obsługa klienta krok po kroku |
| [Znane problemy](docs/known-issues.md) | uwagi z testów na żywo i świadome ograniczenia |
| [ADR](docs/adr/) | zapis decyzji architektonicznych |
| [Research](docs/research/README.md) | notatki badawcze, po jednej na funkcję |
