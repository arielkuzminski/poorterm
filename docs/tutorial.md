# poorterm — tutorial

> **Uwaga o zakresie weryfikacji:** tekst powstał z analizy kodu (`src/`) i dokumentów w `docs/`. Na żywo sprawdzono (macOS, 2026-12-11) tylko **iTerm2** i **Terminal.app**: wyświetlanie emotek i miniatur, animacje i fallback półbloków. Wszystko inne — w tym Ghostty, Kitty, WezTerm, foot, tmux, Windows Terminal/WSL2 w obecnej wersji, ankiety i opisy skrótów — pochodzi z analizy kodu i nie było przechodzone na prawdziwym czacie. Przed rozesłaniem trzeba przejść tutorial na `#pancernik3`.

poorterm to lekki klient terminalowy dla Poorchata (macOS, Linux, WSL2/Windows). Czytasz i piszesz na kanale bez przeglądarki: emotki i miniatury obrazków widać w terminalu, odpowiedzi mają cytat, a wzmianki i własne wiadomości są wyraźnie wyróżnione.

## 1. Co działa obecnie

Działa:

- czytanie i pisanie na jednym kanale (domyślnie `#pancernik`), także długich wiadomości (`BATCH multiline`),
- logowanie tokenem REST (zapisywanym z prawami `600`, także po interaktywnym wpisaniu hasła),
- emotki (w tym animowane GIF, APNG i WebP) w linii tekstu (Kitty, iTerm2, Sixel; w trybie półbloków czytelne nazwy tekstowe; na Retina/HiDPI wariant `/2x`),
- miniatury obrazków i animacji (GIF, APNG, animowany WebP, PNG, JPEG, BMP, ICO, TIFF) oraz pełnoekranowy podgląd skalowany przy zmianie rozmiaru okna,
- odpowiedzi z cytatem (wysyłanie i wyświetlanie) oraz karty osadzeń z cytowanymi wiadomościami,
- odznaki (w tym rangi z historii REST), kolory nicków (z automatycznym rozjaśnianiem zbyt ciemnych kolorów), wysokokontrastowe linki, formatowanie IRC i odsłanianie spoilerów (`s`),
- wyróżnianie własnych wiadomości (podkreślony nick i `›`) oraz wiadomości skierowanych do Ciebie (wzmianka lub odpowiedź — delikatne podświetlenie tła),
- otwieranie linków w domyślnej przeglądarce (`open`, `xdg-open`, `rundll32.exe`) lub zewnętrznym odtwarzaczu (`config.player`, klawisz `p`),
- przewijanie klawiaturą i opcjonalnie kółkiem myszy (`mouse = true`) oraz ładowanie starszej historii (wymaga tokenu).

Nie działa jeszcze (zaplanowane na M4/M5):

- powiadomienia dźwiękowe przy wzmiance/odpowiedzi (czeka na research 10 i osobny ADR),
- ankiety (głosowanie i tworzenie), przypięte wiadomości, oceny, moderacja i wiele kanałów naraz (M5),
- wysyłanie załączników,
- odtwarzacz filmów w terminalu (filmy otwierasz w zewnętrznym odtwarzaczu lub przeglądarce).

## 2. Uruchamianie

Klient uruchamiasz poleceniem `poorterm`, opcjonalnie z kanałem i wyborem protokołu graficznego:

```bash
poorterm                             # #pancernik, automatyczny protokół graficzny
poorterm '#pancernik3'               # inny kanał (ma pierwszeństwo nad config.toml)
poorterm --protocol=kitty '#pancernik' # wymuszenie: auto | kitty | iterm2 | sixel | halfblocks
```

Pierwszy argument zaczynający się od `#` to kanał. Nazwa musi zaczynać się od `#` i zawierać tylko litery, cyfry, `_`, `-` i `#`. Gdy automatyczne wykrywanie terminala nie rozpozna protokołu graficznego, klient bezpiecznie używa półbloków Unicode i tekstowych nazw emotek.

### Plik konfiguracyjny (opcjonalny)

`~/.config/poorterm/config.toml` (albo `$XDG_CONFIG_HOME/poorterm/config.toml`):

```toml
channel = "#pancernik"            # domyślny kanał
user = "twoj_nick"                # podpowiedź loginu przy pytaniu o hasło
protocol = "auto"                 # auto | kitty | iterm2 | sixel | halfblocks
player = ["mpv", "{url}"]         # opcjonalny odtwarzacz wideo/audio (klawisz p)
mouse = false                     # true włącza kółko myszy (zaznaczanie tekstu wymaga wtedy Shift/Option)
# irc_log = "/ścieżka/do/irc.log" # opcjonalny log ruchu IRC (maskuje sekrety, prawa 600)
```

Nieznane klucze powodują błąd, więc literówka zostanie od razu wykryta.

## 3. Logowanie

Klient próbuje kolejno trzech sposobów:

1. **Zapisany token.** Plik `~/.local/state/poorterm/token` (prawa `600` w katalogu `700`). Przy zbyt szerokich uprawnieniach na Unixie klient przerwie start i poprosi o `chmod 600`.
2. **Zmienne środowiskowe** `POORTERM_USER` i `POORTERM_PASSWORD`. Klient loguje się przez REST i zapisuje token.
3. **Pytanie w terminalu.** Login (jeśli nie ma go w `config.toml`) i hasło bez echa → logowanie przez REST i zapis tokenu (odrzucenie 4xx od razu zgłasza błąd; zapasowy `LOGIN` na IRC używany jest tylko przy awarii sieci/5xx REST).

Jeśli serwer wymaga kodu z e-maila (HTTP 402), klient zapyta o kod i po weryfikacji zapisze token.

Hasła nie wpisuj do repo ani do czatu. Zmienne możesz eksportować z pliku poza repo (`~/.config/poorterm/env` z prawami `600`, ładowanego ręcznie przez `. ~/.config/poorterm/env`).

Po udanym logowaniu token działa przy następnych startach. Aby wymusić ponowne logowanie, usuń `~/.local/state/poorterm/token`.

## 4. Pisanie

Pole wpisywania jest na dole i przewija się poziomo, gdy tekst jest szerszy niż okno. Dłuższe wiadomości (> 400 B) są automatycznie wysyłane jako IRCv3 `BATCH multiline`.

| Klawisz | Działanie |
|---|---|
| `Enter` | wysyła wiadomość (puste pole nic nie robi) |
| `←` `→` | przesuwa kursor |
| `Home` / `Ctrl+A` | początek linii |
| `End` / `Ctrl+E` | koniec linii |
| `Backspace` `Delete` | kasuje znak przed i za kursorem |
| `Ctrl+W` | kasuje słowo przed kursorem |
| `Tab` | dopełnia nick (`kasia: `) albo emotkę (`Kappa `) |
| `Shift+Tab` | poprzednie dopasowanie (cykl przez wszystkie) |
| `Esc` | anuluje przygotowywaną odpowiedź |
| `Ctrl+C` lub `/quit` | wyjście z programu |

Wysyłanie ma ograniczenie tempa (300 ms). Gdy piszesz zbyt szybko, zobaczysz „za szybko — poczekaj chwilę”.

## 5. Wyróżnianie wiadomości

- **Twoje wiadomości:** nick jest **podkreślony** (a w kolejnych wiadomościach z rzędu podkreślony jest znak `›`).
- **Wiadomości skierowane do Ciebie:** gdy ktoś wymieni Twój nick (bez względu na wielkość liter, z granicami słowa, np. `@Nick`, `nick:`) albo odpowie na Twoją wiadomość, cały wiersz dostaje delikatne ciepłe tło. Zaznaczenie w trybie wyboru (`DarkGray`) i spoilery zachowują czytelność.

## 6. Przewijanie historii

| Klawisz / akcja | Działanie |
|---|---|
| `PgUp` `PgDn` | przewija o stronę |
| `Ctrl+U` `Ctrl+D` | przewija o pół strony (wygodne na laptopach i MacBookach) |
| Kółko myszy (`mouse = true`) | przewija po 3 wiersze (domyślnie wyłączone, żeby nie blokować zaznaczania tekstu) |
| Przewinięcie w górę na samym szczycie | ładuje starsze wiadomości z REST (wymaga tokenu) |

Nowe wiadomości, gdy jesteś przewinięty w górę, nie przesuwają widoku — w pasku stanu rośnie licznik `↓ N nowych`.

## 7. Tryb wyboru wiadomości i odpowiedzi

Wejście: `↑` (przy pustym polu), `Alt+↑` (szczególnie na macOS, gdzie `Ctrl+↑` przejmuje Mission Control) albo `Ctrl+↑`. Widok automatycznie przewija się za zaznaczeniem.

| Klawisz | Działanie |
|---|---|
| `↑` / `k` oraz `↓` / `j` | przesuwa zaznaczenie (z autoprzewijaniem) |
| `r` | odpowiedź z cytatem na zaznaczoną wiadomość |
| `Enter` lub `v` | obrazek: otwiera podgląd na cały ekran; bez obrazka: otwiera pierwszy link |
| `o` | otwiera pierwszy link/załącznik w przeglądarce |
| `p` | otwiera film/audio (lub pierwszy link) w odtwarzaczu z `config.player` (zapasowo przeglądarka) |
| `s` | odsłania lub ponownie ukrywa spoilery w zaznaczonej wiadomości |
| `1`–`9` | otwiera link o podanym numerze |
| `Esc` | wychodzi z trybu wyboru |

Ograniczenia odpowiedzi:
- Odpowiedzieć można tylko na wiadomość potwierdzoną przez serwer (`msgid`). Świeżo wysłana wiadomość może jeszcze nie mieć identyfikatora — wtedy zobaczysz „tej wiadomości nie można jeszcze przypisać do odpowiedzi”; spróbuj za chwilę.
- Cytat pokazuje jeden poziom (bezpośredni oryginał); odpowiedź na odpowiedź pokazuje tylko bezpośredni oryginał.
- Klient IRC bez obsługi znacznika odpowiedzi (np. `irssi`) cytatu nie pokaże — widzi zwykłą wiadomość.
- Zamiast cytatu możesz po prostu zacząć od nicka: wpisz kilka liter i `Tab`.

## 8. Podgląd obrazka

Podgląd otwiera się przez `Enter` lub `v` na wiadomości z obrazkiem. Zmiana rozmiaru okna automatycznie przelicza wielkość podglądu.

| Klawisz | Działanie |
|---|---|
| `Esc` lub `q` | wraca do zaznaczenia |
| `o` | otwiera link w przeglądarce |
| `p` | otwiera link w odtwarzaczu z `config.player` |

## 9. Linki i prywatność obrazków

- **Otwieranie linków (`o`, `p`, `1–9`):** akceptuje każdy poprawny adres `http://` lub `https://` bez spacji i znaków sterujących. Na macOS używa `open`, na natywnym Linuksie `xdg-open` (zapasowo `$BROWSER`), a na Windows/WSL `rundll32.exe`/`explorer.exe`. Wyjście procesu przeglądarki jest wyciszone, żeby nie psuć ekranu TUI.
- **Automatyczne pobieranie obrazków i miniatur:** ze względu na prywatność (ochrona adresu IP) klient pobiera automatycznie wyłącznie zasoby z `https://*.poorchat.net` (miniatury `signed_url`, CDN i emotki). Zasada czeka na akceptację w [ADR-0009](adr/0009-cache-and-resource-limits.md); obrazki z innych hostów otwierasz ręcznie linkiem.

## 10. Pasek stanu

Na dole widać: nazwę kanału z liczbą osób na czacie w nawiasie (np. `#pancernik (142)`), Twój nick, stan połączenia (`łączenie…`, `połączono`, `rozłączono (powód), ponawiam za Ns`), licznik `↓ N nowych` oraz komunikaty statusu (znikają po wpisaniu kolejnej litery). W razie cichego zerwania sieci klient sam wykrywa brak odpowiedzi na `PING` i wznawia połączenie.

## 11. Rozwiązywanie problemów

| Komunikat | Co zrobić |
|---|---|
| `plik tokenu (…) ma zbyt szerokie uprawnienia` | ustaw `chmod 600 ~/.local/state/poorterm/token` |
| `token odrzucony — usunięty, uruchom poorterm ponownie` | klient usunął stary token; uruchom ponownie i zaloguj się hasłem |
| `logowanie odrzucone — sprawdź login i hasło` | popraw `POORTERM_USER` / `POORTERM_PASSWORD` albo wpisane dane |
| `niepoprawna nazwa kanału: …` | nazwa musi zaczynać się od `#` i zawierać tylko litery, cyfry, `_`, `-` |
| `nieznany protokół graficzny: …` | użyj jednej z wartości: `auto`, `kitty`, `iterm2`, `sixel`, `halfblocks` |
| `starsza historia wymaga logowania tokenem` | usuń błąd REST lub zaloguj się ponownie, żeby zapisać token |
| `to już początek historii (lub limit bufora)` | nie ma starszych wiadomości albo bufor osiągnął limit 2000 |
| `nie udało się otworzyć linku: …` | sprawdź, czy działa `open` (macOS), `xdg-open` / `$BROWSER` (Linux) lub interop WSL |
| `za szybko — poczekaj chwilę` | odczekaj 300 ms i wyślij ponownie |

## Gdzie co leży

| Plik | Po co |
|---|---|
| `~/.config/poorterm/config.toml` | kanał, login, `protocol`, `player`, `mouse`, opcjonalny `irc_log` |
| `~/.config/poorterm/env` | opcjonalne zmienne `POORTERM_*` (poza repo, prawa `600`) |
| `~/.local/state/poorterm/token` | token logowania (prawa `600`, katalog `700`) |
| `~/.cache/poorterm/` | cache obrazków, emotek i list JSON (automatycznie przycinany do 100 MiB) |

Katalogi można zmienić zmiennymi `XDG_CONFIG_HOME`, `XDG_STATE_HOME` i `XDG_CACHE_HOME`.
