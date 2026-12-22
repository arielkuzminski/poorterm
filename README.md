<div align="center">

<img src="docs/assets/banner.svg" alt="poorterm — klient terminalowy dla Poorchat" width="100%">

<br>

[![Rust](https://img.shields.io/badge/Rust-%E2%89%A5%201.88-dea584?logo=rust&logoColor=white)](Cargo.toml)
[![Edycja](https://img.shields.io/badge/edycja-2024-orange)](Cargo.toml)
[![Testy](https://img.shields.io/badge/testy-392%20przechodzi-brightgreen)](#-rozwój)
[![TUI](https://img.shields.io/badge/TUI-ratatui%200.30-7ee0c3)](https://ratatui.rs)
[![Platformy](https://img.shields.io/badge/platformy-macOS%20%C2%B7%20Linux%20%C2%B7%20WSL2-blue)](#-wymagania)
[![Wydanie](https://img.shields.io/github/v/release/arielkuzminski/poorterm?include_prereleases&label=wydanie)](https://github.com/arielkuzminski/poorterm/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/arielkuzminski/poorterm/ci.yml?branch=main&label=CI)](https://github.com/arielkuzminski/poorterm/actions/workflows/ci.yml)
[![Ostatni commit](https://img.shields.io/github/last-commit/arielkuzminski/poorterm?label=ostatni%20commit)](https://github.com/arielkuzminski/poorterm/commits/main)
[![Gwiazdki](https://img.shields.io/github/stars/arielkuzminski/poorterm?style=flat&label=gwiazdki)](https://github.com/arielkuzminski/poorterm/stargazers)

**Czat [Poorchat](https://poorchat.net) bez przeglądarki — z emotkami, miniaturami i odpowiedziami z cytatem, w kilkudziesięciu MB RAM.**

[Pobierz](#-pobierz-gotowy-program) · [Szybki start](#-szybki-start-ze-źródeł) · [Funkcje](#-funkcje) · [Skróty](#-skróty-klawiszowe) · [Konfiguracja](#-konfiguracja) · [Tutorial](docs/tutorial.md) · [Dokumentacja](#-dokumentacja)

</div>

<p align="center">
  <img src="docs/assets/screenshot.svg" alt="Ilustracja interfejsu poorterm" width="760"><br>
  <sub><i>Ilustracja poglądowa (nie zrzut ekranu): układ okna, odpowiedź z cytatem, podświetlona wzmianka i okno kanałów.</i></sub>
</p>

## ✨ Funkcje

| | |
|---|---|
| 🖼️ **Grafika w terminalu** | emotki w linii tekstu i miniatury obrazków przez Kitty, iTerm2 lub Sixel; w innych terminalach półbloki Unicode i nazwy tekstowe emotek |
| 🎞️ **Animacje** | GIF, APNG i animowany WebP w emotkach, miniaturach i dużym podglądzie |
| 💬 **Odpowiedzi z cytatem** | wysyłanie i wyświetlanie; `→` odpowiada na wybraną wiadomość |
| 🔔 **Wzmianki i dźwięk** | podświetlenie wiadomości do Ciebie oraz pipnięcie przy wzmiance, odpowiedzi i PW |
| 📡 **Wiele kanałów** | okno kanałów (`Ctrl+G`), `/join`, zapamiętywanie kanałów między sesjami |
| ⌨️ **Podpowiedzi** | `Tab` dopełnia nicki i emotki, przy kilku dopasowaniach otwiera listę |
| 🏷️ **Odznaki i kolory** | rangi, kolory nicków (zbyt ciemne są rozjaśniane), formatowanie IRC, spoilery |
| 🔗 **Linki i wideo** | otwieranie w przeglądarce (`o`) lub zewnętrznym odtwarzaczu (`p`, np. `mpv`) |
| 📜 **Historia** | przewijanie i doczytywanie starszych wiadomości z REST |
| 🙈 **Ignorowani** | lista ignorowanych z konta (ta sama co w przeglądarce, z wygaśnięciem) ukrywa ich wiadomości na żywo, w historii i w parzących; `/ignore`, `/unignore`, `/ignored` |
| 🔥 **Parzące 24h** | przeglądanie najwyżej ocenianych wiadomości z ostatnich 24h (`/hot`, `Ctrl+T`) ze stronicowaniem |
| 🔒 **Bezpieczeństwo** | token z prawami `600`, maskowany log IRC, obrazki wyłącznie z `*.poorchat.net` |

## 📊 Projekt w liczbach

| | |
|---|---|
| **~17 tys.** | wierszy kodu Rust |
| **392** | testów jednostkowych |
| **18** | zapisanych decyzji architektonicznych ([ADR](docs/adr/)) |
| **17** | notatek badawczych ([research](docs/research/README.md)) |
| **3** | systemy: macOS, Linux, WSL2/Windows |
| **4** | protokoły grafiki: Kitty, iTerm2, Sixel, półbloki |

## 📋 Wymagania

- **Rust ≥ 1.88** (edycja 2024)
- **macOS:** Xcode Command Line Tools (`xcode-select --install`). Zalecane: **Ghostty**, **Kitty**, **WezTerm**, **iTerm2**. `Terminal.app` działa w trybie półbloków.
- **Linux:** kompilator C (`build-essential` / `gcc`), `xdg-open` (`xdg-utils`) do linków, do dźwięku jeden z odtwarzaczy `pw-play`, `paplay` lub `aplay`. Zalecane: **Ghostty**, **Kitty**, **WezTerm**, **foot**, **Konsole**.
- **WSL2 / Windows:** Windows Terminal ≥ 1.22 (Sixel). Natywny Windows odtwarza dźwięk przez `powershell.exe` (`SoundPlayer`); w WSL2 zwykle działa tylko sygnał BEL terminala.

| Terminal | Protokół | Sprawdzone na żywo |
|---|---|---|
| iTerm2 | iTerm2 | ✅ |
| Terminal.app | półbloki | ✅ |
| Kitty, Ghostty, WezTerm | Kitty | ⚠️ tylko z analizy kodu |
| foot, Windows Terminal | Sixel | ⚠️ tylko z analizy kodu |
| Orca (Windows) | Kitty, bitmapy 2× gęstsze ([ADR-0018](docs/adr/0018-orca-oversampled-kitty.md)) | ✅ |

Zgłoszenia z innych terminali są mile widziane (podaj nazwę terminala i `--protocol`).

## 📦 Pobierz gotowy program

Gotowe pliki (bez instalowania Rusta) są w [Releases](https://github.com/arielkuzminski/poorterm/releases/latest):

| System | Plik |
|---|---|
| Linux x86_64 | `poorterm-<wersja>-linux-x86_64.tar.gz` |
| Linux ARM64 | `poorterm-<wersja>-linux-arm64.tar.gz` |
| macOS Apple Silicon | `poorterm-<wersja>-macos-arm64.tar.gz` |
| macOS Intel | `poorterm-<wersja>-macos-x86_64.tar.gz` |
| Windows x86_64 | `poorterm-<wersja>-windows-x86_64.zip` |

```bash
tar xzf poorterm-*-linux-x86_64.tar.gz          # Linux / macOS
./poorterm-*/poorterm '#pancernik'
sha256sum -c --ignore-missing SHA256SUMS        # opcjonalnie: sprawdzenie sumy (macOS: shasum -a 256 -c)
```

- **macOS:** program nie jest podpisany ani notaryzowany, więc system może go zablokować. Jednorazowo: `xattr -d com.apple.quarantine ./poorterm-*/poorterm`.
- **Windows:** niepodpisany `.exe` może wywołać ostrzeżenie SmartScreen („Więcej informacji” → „Uruchom mimo to”). Zalecany Windows Terminal. Na natywnym Windowsie potwierdzono na żywo dźwięk przy wzmiance (2026-12-16); dla pozostałych funkcji nie ma zapisanego testu.
- Wydania powstają automatycznie w GitHub Actions po wypchnięciu tagu `v*` ([`release.yml`](.github/workflows/release.yml)).

## 🚀 Szybki start (ze źródeł)

```bash
git clone https://github.com/arielkuzminski/poorterm.git
cd poorterm
cargo run --release -- '#pancernik'
```

Albo zainstaluj polecenie `poorterm`:

```bash
cargo install --path .
poorterm '#pancernik'
```

Przy pierwszym uruchomieniu program zapyta o login i hasło na Poorchat, pobierze token sesji przez REST i zapisze go w `~/.local/state/poorterm/token` (prawa `600`). Można też użyć zmiennych `POORTERM_USER` i `POORTERM_PASSWORD`; nie są przekazywane procesom potomnym (przeglądarka, odtwarzacz).

Opcje wiersza poleceń:

| Opcja | Znaczenie |
|---|---|
| `#kanał` | nazwa kanału (domyślnie `#pancernik`); ma pierwszeństwo przed `config.toml` |
| `--protocol=<auto\|kitty\|iterm2\|sixel\|halfblocks>` | wymuszenie protokołu graficznego |

## ⚙️ Konfiguracja

Plik `~/.config/poorterm/config.toml` (albo `$XDG_CONFIG_HOME/poorterm/config.toml`). Wszystkie klucze są opcjonalne, a nieznane powodują błąd, więc literówka wychodzi od razu:

```toml
channel = "#pancernik"
channels = ["#pancernik", "#pancernik3", "#biedaczattv"] # kanały do okna wyboru
picker_key = "ctrl+g"      # skrót okna kanałów (litera a–z poza a, c, d, e, u, w)
user = "TwojNick"          # podpowiedź loginu przy pytaniu o hasło
protocol = "auto"          # auto | kitty | iterm2 | sixel | halfblocks
player = ["mpv", "{url}"]  # zewnętrzny odtwarzacz (klawisz p)
mouse = false              # true: kółko myszy (zaznaczanie tekstu wymaga wtedy Shift/Option)
sound = true               # pipnięcie przy wzmiance, odpowiedzi i PW (ADR-0010); false wycisza
# irc_log = "/sciezka/do/irc.log" # log IRC (maskuje hasła i tokeny, prawa 600)
```

Pliki programu:

| Ścieżka | Zawartość |
|---|---|
| `~/.config/poorterm/config.toml` | konfiguracja |
| `~/.local/state/poorterm/token` | token logowania |
| `~/.local/state/poorterm/channels.txt` | kanały otwarte kiedyś przez `/join` lub okno kanałów |
| `~/.cache/poorterm/` | cache obrazków i emotek (przycinany do 100 MiB) |

## ⌨️ Skróty klawiszowe

**Kanały**

- `Ctrl+G` (zmienisz w `picker_key`) otwiera okno kanałów: wpisz filtr, `↑`/`↓` wybór, `Enter` przejdź, `Esc` zamknij.
- `/join #kanał` przechodzi na kanał od razu (bez `#` też działa); samo `/join` otwiera okno. Przejście opuszcza poprzedni kanał (`PART`), a jego bufor zostaje w pamięci.

**Ignorowani**

- Lista ignorowanych przychodzi z konta (ta sama, co „Lista zablokowanych” w przeglądarce). Wiadomości tych osób są ukryte na żywo, w historii i w parzących, cytaty ich wiadomości znikają z odpowiedzi, a ich wzmianki nie pipają.
- `/ignore nick [1h|1d|7d|30d]` dodaje (bez czasu — na zawsze) · `/unignore nick` usuwa · `/ignored` (albo samo `/ignore`) otwiera okno z listą i datą wygaśnięcia: `↑`/`↓` (`k`/`j`) wybór, `Del`/`u` przestań ignorować, `Esc`/`Enter`/`q` zamknij.

**Wpisywanie**

- `Enter` wyślij · `Ctrl+W` usuń słowo · `Ctrl+A` / `Ctrl+E` początek / koniec linii · `/quit`, `/exit` lub `Ctrl+C` wyjście (`Ctrl+C` działa we wszystkich trybach).
- Komendy działają bez względu na wielkość liter. Nieznana komenda (np. literówka `/ignroe`) nie idzie na kanał, tylko zostaje w polu z komunikatem; tekst zaczynający się od `/` wyślesz jako `//tekst`.
- `Tab` / `Shift+Tab` dopełnia nicki i emotki. Przy kilku dopasowaniach otwiera listę: `↑`/`↓` lub `Tab` wybiera, `Enter` wstawia, `Esc` zamyka.
- `←` w pustym polu odpowiedzi wraca do zaznaczenia tej wiadomości.
- Wiadomość > 400 B idzie jako `BATCH multiline`, o ile serwer uzgodnił ten cap; inaczej jest obcinana do jednej linii (komunikat w pasku stanu). Wklejka jest obcinana do 4096 B.

**Przewijanie:** `PageUp` / `PageDown`, `Ctrl+U` / `Ctrl+D` oraz kółko myszy po włączeniu `mouse = true`. Gdy widok nie jest na najnowszych wiadomościach, pasek stanu pokazuje niebieski znacznik (`↑ wyżej w historii` albo `↓ N nowych`); **`←←`** (dwa razy szybko) wraca na dół i do pisania.

**Parzące 24h** (`/hot`, `/hot <strona>` albo `Ctrl+T`)

- `↑`/`↓` (`k`/`j`) wybór wiadomości · `←`/`→` (`b`/`n`, `[`/`]`) poprzednia / następna strona · `g` odśwież · `Enter`/`v` podgląd obrazka lub link · `+`/`-` oceń wiadomość · `o` (`1`–`9`) link w przeglądarce · `p` odtwarzacz · `s` spoiler · `Esc`/`q` powrót do czatu.

**Tryb wyboru wiadomości** (`↑` przy pustym polu, `Alt+↑` lub `Ctrl+↑`)

| Klawisz | Działanie |
|---|---|
| `↑` `↓` / `k` `j` | wybór wiadomości (z autoprzewijaniem), `PageUp`/`PageDown` skaczą o stronę |
| `r` lub `→` | odpowiedz na wiadomość |
| `+` / `-` | oceń wiadomość (+1 / −1); ponowne naciśnięcie cofa głos |
| `Enter` / `v` | duży podgląd obrazka (albo otwarcie linku) |
| `o` (`1`–`9`) | otwórz link w przeglądarce (konkretny link po numerze) |
| `p` | otwórz film lub audio w skonfigurowanym odtwarzaczu |
| `s` | odsłoń / ukryj spoiler |
| `←` lub `Esc` | powrót do pisania (widok zostaje w miejscu) |
| `←←` (dwa razy szybko) | powrót do pisania na najnowszych wiadomościach |

## 🎨 Wyróżnianie wiadomości

- **Własne wiadomości:** podkreślony nick (oraz podkreślony `›` przy kolejnych wiadomościach z rzędu).
- **Wiadomości do Ciebie** (wzmianka nicka na granicach słowa lub odpowiedź na Twoją wiadomość): delikatne ciepłe podświetlenie całego wiersza.
- **Dźwięk:** krótki syntetyczny „pip” generowany w kodzie (bez plików audio), odtwarzany przez `afplay` (macOS), `pw-play` / `paplay` / `aplay` (Linux) albo `SoundPlayer` z PowerShell (Windows); gdy brak odtwarzacza, sygnał BEL. Własne wiadomości i zwykły ruch na kanale nie pipczą.

## 🧪 Rozwój

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

Projekt prowadzimy według zasad z [`CLAUDE.md`](CLAUDE.md): najpierw research w `docs/research/`, potem ADR w `docs/adr/`, dopiero potem kod. Identyfikatory w kodzie są po angielsku, dokumentacja po polsku.

## 🗺️ Status

| Etap | Stan |
|---|---|
| **v1** — czat, emotki, miniatury, odpowiedzi, historia | ✅ gotowe |
| **M4** — animacje, linki i filmy w zewnętrznym odtwarzaczu | ✅ gotowe (weryfikacja w Ghostty/Kitty/WezTerm/foot/tmux czeka) |
| Wiele kanałów, wzmianki i dźwięk | ✅ wdrożone (dźwięk przy wzmiance potwierdzony na Windowsie; PW czeka na test) |
| **M5** — ankiety, przypięte wiadomości, moderacja | 🔜 w planach |

Szczegóły: [mapa drogowa](docs/roadmap.md) i [znane problemy](docs/known-issues.md).

## 📚 Dokumentacja

| Dokument | Po co |
|---|---|
| [Tutorial](docs/tutorial.md) | obsługa klienta krok po kroku |
| [Wizja](docs/vision.md) | problem, cele, nie-cele, ograniczenia |
| [Architektura](docs/architecture.md) | warstwy klienta |
| [Mapa drogowa](docs/roadmap.md) | etapy M0–M5 z kryteriami „gotowe” |
| [Znane problemy](docs/known-issues.md) | uwagi z testów na żywo i świadome ograniczenia |
| [ADR](docs/adr/) | zapis decyzji architektonicznych (18 sztuk) |
| [Research](docs/research/README.md) | notatki badawcze, po jednej na funkcję |
| [Wygląd klienta WWW](docs/ui-reference.md) | wzór interfejsu |
| [Zadania dla użytkownika](docs/user-todo.md) | co trzeba dostarczyć, żeby ruszyć dalej |

## 🤝 Udział w projekcie

Zgłoszenia błędów i pomysły (zwłaszcza raporty z terminali, których jeszcze nie sprawdziliśmy) dodawaj jako [issues](https://github.com/arielkuzminski/poorterm/issues). Nie wklejaj w nich tokenów, haseł ani nieoczyszczonych logów IRC.

---

<div align="center">
<img src="docs/assets/logo.svg" alt="poorterm PT" width="64"><br>
<sub>poorterm — mały klient, duży czat.</sub>
</div>
