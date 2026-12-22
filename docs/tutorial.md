# poorterm — tutorial

> **Uwaga o zakresie weryfikacji:** tekst powstał z analizy kodu (`src/`) i dokumentów w `docs/`. Na żywo sprawdzono (macOS, 2026-12-11; deklaracja autora PR) tylko **iTerm2** i **Terminal.app**: wyświetlanie emotek i miniatur, animacje i fallback półbloków; poprawki po code review nie były ponownie sprawdzane na żywo. Kod `cfg(unix)` zbudowano i przetestowano na Linuksie (WSL Ubuntu-24.04), ale nie w żywym terminalu. Wszystko inne — w tym Ghostty, Kitty, WezTerm, foot, tmux, Windows Terminal/WSL2 w obecnej wersji, ankiety i opisy skrótów — pochodzi z analizy kodu i nie było przechodzone na prawdziwym czacie. Przed rozesłaniem trzeba przejść tutorial na `#pancernik3`. Stan opisu: 2026-12-15 (po dodaniu okna kanałów, `/join`, dźwięku i widoku parzących 24h).

poorterm to lekki klient terminalowy dla Poorchata (macOS, Linux, WSL2/Windows). Czytasz i piszesz na kanale bez przeglądarki: emotki i miniatury obrazków widać w terminalu, odpowiedzi mają cytat, a wzmianki i własne wiadomości są wyraźnie wyróżnione.

## 1. Co działa obecnie

Działa:

- czytanie i pisanie na kanale (domyślnie `#pancernik`; zmiana kanału w trakcie sesji — sekcja 5), także długich wiadomości (`BATCH multiline`, o ile serwer ten cap uzgodnił — zob. sekcja 4),
- logowanie tokenem REST (zapisywanym z prawami `600` przez plik tymczasowy, także po interaktywnym wpisaniu hasła; zbyt wiele prób logowania, HTTP 429, klient ponawia do 3 razy),
- emotki (w tym animowane GIF, APNG i WebP) w linii tekstu (Kitty, iTerm2, Sixel; w trybie półbloków czytelne nazwy tekstowe; na Retina/HiDPI wariant `/2x`),
- miniatury obrazków i animacji (GIF, APNG, animowany WebP, PNG, JPEG, BMP, ICO, TIFF) oraz pełnoekranowy podgląd skalowany przy zmianie rozmiaru okna,
- odpowiedzi z cytatem (wysyłanie i wyświetlanie) oraz karty osadzeń z cytowanymi wiadomościami,
- odznaki (w tym rangi z historii REST), kolory nicków (z automatycznym rozjaśnianiem zbyt ciemnych kolorów), wysokokontrastowe linki, formatowanie IRC i odsłanianie spoilerów (`s`),
- wyróżnianie własnych wiadomości (podkreślony nick i `›`) oraz wiadomości skierowanych do Ciebie (wzmianka lub odpowiedź — delikatne podświetlenie tła),
- otwieranie linków w domyślnej przeglądarce (`open`, `xdg-open`, `rundll32.exe`) lub zewnętrznym odtwarzaczu (`config.player`, klawisz `p`),
- przewijanie klawiaturą i opcjonalnie kółkiem myszy (`mouse = true`) oraz ładowanie starszej historii (wymaga tokenu),
- przeglądanie parzących wiadomości z ostatnich 24h (`/hot`, `Ctrl+T`) z wynikiem głosów, stronicowaniem i podglądem obrazków (sekcja 9),
- przełączanie kanałów bez restartu: okno kanałów (`Ctrl+G`), komenda `/join`, zapamiętywanie kanałów między sesjami (sekcja 5),
- pipnięcie przy wzmiance, odpowiedzi do Ciebie i wiadomości prywatnej (sekcja 6; wyłączysz przez `sound = false`),
- listę podpowiedzi nicków i emotek przy `Tab` (sekcja 4),
- ocenianie wiadomości (`+` / `-` w trybie wyboru) z bilansem głosów przy nicku,
- lista ignorowanych z konta: ich wiadomości są ukryte, a `/ignore`, `/unignore` i `/ignored` zmieniają i pokazują listę (sekcja 6).

Nie działa jeszcze (zaplanowane na M5):

- ankiety (głosowanie i tworzenie), przypięte wiadomości, moderacja i kilka kanałów widocznych naraz (przełączasz się między nimi, ale widzisz jeden),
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
channels = ["#pancernik", "#pancernik3"] # kanały do okna wyboru (Ctrl+G)
picker_key = "ctrl+g"             # litera skrótu okna kanałów (a–z poza a, c, d, e, u, w)
player = ["mpv", "{url}"]         # opcjonalny odtwarzacz wideo/audio (klawisz p)
sound = true                      # pipnięcie przy wzmiance, odpowiedzi i PW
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

Hasła nie wpisuj do repo ani do czatu. Zmienne `POORTERM_USER` i `POORTERM_PASSWORD` nie są przekazywane procesom potomnym (przeglądarka, odtwarzacz). Zmienne możesz eksportować z pliku poza repo (`~/.config/poorterm/env` z prawami `600`, ładowanego ręcznie przez `. ~/.config/poorterm/env`).

Po udanym logowaniu token działa przy następnych startach. Aby wymusić ponowne logowanie, usuń `~/.local/state/poorterm/token`.

## 4. Pisanie

Pole wpisywania jest na dole i przewija się poziomo, gdy tekst jest szerszy niż okno (kursor i usuwanie działają na grafemach, więc emoji złożone z kilku znaków traktowane są jak jeden znak).

Długość wiadomości:
- Do 400 B wiadomość idzie jako zwykły `PRIVMSG`.
- Dłuższe wiadomości są wysyłane jako IRCv3 `BATCH multiline` **tylko wtedy, gdy serwer uzgodnił cap `multiline`**; obowiązują wtedy jego limity (zwykle 4096 B i 24 linie, nie więcej niż 4096 B).
- Gdy cap nie został uzgodniony (albo po ponownym połączeniu, zanim zostanie uzgodniony od nowa), tekst jest **obcinany do jednej linii (400 B)**, a w pasku stanu pojawia się „wiadomość za długa — została obcięta”. Tak samo dzieje się z tekstem przekraczającym limity serwera.

Wklejanie: terminal z bracketed paste (włączone w kliencie) wkleja tekst do pola bez wysyłania; nowe linie i tabulatory zamieniane są na spacje, znaki sterujące są usuwane, a wklejka jest obcinana do 4096 B na granicy grafemu (status „wklejka obcięta do 4096 B”). Wklejka działa tylko w trybie zwykłym (nie w trybie wyboru ani w podglądzie).

| Klawisz | Działanie |
|---|---|
| `Enter` | wysyła wiadomość (puste pole nic nie robi) |
| `←` `→` | przesuwa kursor |
| `Home` / `Ctrl+A` | początek linii |
| `End` / `Ctrl+E` | koniec linii |
| `Backspace` `Delete` | kasuje znak przed i za kursorem |
| `Ctrl+W` | kasuje słowo przed kursorem |
| `Tab` | dopełnia nick (`kasia: `) albo emotkę (`Kappa `); przy kilku dopasowaniach otwiera listę |
| `Shift+Tab` | poprzednie dopasowanie |
| `↑` `↓` / `Tab` na liście | wybór podpowiedzi; `Enter` wstawia, `Esc` zamyka listę |
| `←` w pustym polu odpowiedzi | wraca do zaznaczenia tej wiadomości |
| `←←` (dwa razy szybko) w pustym polu | wraca na najnowsze wiadomości (sekcja 7) |
| `Ctrl+G` | okno kanałów (sekcja 5) |
| `Ctrl+T` lub `/hot` | widok parzących wiadomości z ostatnich 24h (sekcja 9) |
| `/ignore nick [1h\|1d\|7d\|30d]`, `/unignore nick`, `/ignored` | lista ignorowanych (sekcja 6) |
| `Esc` | anuluje przygotowywaną odpowiedź |
| `Ctrl+C`, `/quit` lub `/exit` | wyjście z programu (`Ctrl+C` działa także w trybie wyboru i w podglądzie) |
| `//tekst` | wysyła `/tekst`; nieznana komenda `/słowo` (np. literówka) nie idzie na kanał, tylko zostaje w polu |

`AltGr` (na Windows zgłaszany jako `Ctrl+Alt`) wpisuje znaki, np. polskie litery, i nie jest traktowany jak skrót `Ctrl`; `Alt+znak` (na macOS Option jako Meta) nie wstawia znaku.

Wysyłanie ma ograniczenie tempa: minimum 300 ms między wiadomościami. Gdy piszesz zbyt szybko, zobaczysz „za szybko — poczekaj chwilę”, a tekst zostaje w polu. Wiadomość, której serwer nie potwierdził echem w ciągu 10 s, jest oznaczana jako niedostarczona.

## 5. Kanały

- **`Ctrl+G`** (skrót zmienisz w `picker_key`) otwiera okno kanałów. Wpisz filtr, `↑`/`↓` wybierają, `Enter` przechodzi, `Esc` zamyka. Okno pokazuje kanały z `channels = [...]` w `config.toml`, te zapamiętane z poprzednich sesji i bieżący.
- **`/join #kanał`** przechodzi od razu (bez `#` też działa); samo `/join` otwiera okno. Zła nazwa zostaje w polu do poprawy.
- Przejście opuszcza poprzedni kanał (`PART`), ale jego bufor zostaje w pamięci, więc powrót nie gubi wiadomości.
- Kanały otwarte w ten sposób zapisują się w `~/.local/state/poorterm/channels.txt`. Serwer nie udostępnia listy wszystkich kanałów (IRC `LIST` zwraca 421), dlatego lista jest Twoja.

## 6. Wyróżnianie wiadomości

- **Twoje wiadomości:** nick jest **podkreślony** (a w kolejnych wiadomościach z rzędu podkreślony jest znak `›`).
- **Wiadomości skierowane do Ciebie:** gdy ktoś wymieni Twój nick (bez względu na wielkość liter, z granicami słowa, np. `@Nick`, `nick:`) albo odpowie na Twoją wiadomość, cały wiersz dostaje delikatne ciepłe tło. Zaznaczenie w trybie wyboru (`DarkGray`) i spoilery zachowują czytelność.
- **Dźwięk:** przy wzmiance, odpowiedzi do Ciebie i wiadomości prywatnej klient pipa (krótki syntetyczny ton, minimum 300 ms odstępu). Własne wiadomości i zwykły ruch nie pipczą. Odtwarzacze: `afplay` (macOS), `pw-play` / `paplay` / `aplay` (Linux), `powershell.exe` z `SoundPlayer` (Windows); bez nich, czyli zwykle także w WSL2, sygnałem jest BEL terminala. Wyciszenie: `sound = false`. Na żywo potwierdzono dźwięk przy wzmiance na Windowsie (2026-12-16); wiadomości prywatnej jeszcze nie sprawdzono.
- **Ignorowani:** serwer po zalogowaniu przysyła listę ignorowanych konta — tę samą, którą widzisz w przeglądarce w *Ustawienia → Lista zablokowanych*. Wiadomości tych osób nie pojawiają się na czacie (także w historii i w parzących), cytaty ich wiadomości znikają z odpowiedzi innych, ich wzmianki nie pipają, ich głosy nie liczą się do bilansu, a `Tab` ich nie podpowiada. Blokada z datą wygaśnięcia przestaje działać sama o tej porze.
  - `/ignore nick` — ignoruj na zawsze; `/ignore nick 1h` (albo `1d`, `7d`, `30d`) — na tyle czasu, jak w menu przeglądarki. Wiadomości znikają od razu, a lista na koncie zmienia się też w przeglądarce.
  - `/unignore nick` — przestań ignorować. Nowe wiadomości będą widoczne; wiadomości ukryte wcześniej nie wracają (celowo).
  - `/ignored` (albo samo `/ignore`) — okno z listą i datą wygaśnięcia: `↑`/`↓` (`k`/`j`) wybór, `Del` lub `u` przestań ignorować zaznaczoną osobę, `Esc`, `Enter` lub `q` zamyka. Komendy działają bez względu na wielkość liter (`/Ignore` też).

## 7. Przewijanie historii

| Klawisz / akcja | Działanie |
|---|---|
| `PgUp` `PgDn` | przewija o stronę |
| `Ctrl+U` `Ctrl+D` | przewija o pół strony (wygodne na laptopach i MacBookach) |
| Kółko myszy (`mouse = true`) | przewija po 3 wiersze (domyślnie wyłączone, żeby nie blokować zaznaczania tekstu) |
| Przewinięcie w górę na samym szczycie | ładuje starsze wiadomości z REST (wymaga tokenu) |
| `←←` (dwa razy w ciągu 400 ms) | powrót na najnowsze wiadomości i do pisania (z trybu wyboru, z pustego pola i z pustej odpowiedzi; odpowiedź jest anulowana, tekst w polu zostaje) |

Gdy nie widzisz najnowszych wiadomości, po prawej stronie paska stanu świeci niebieski znacznik `↑ wyżej w historii · ←← na dół`. Nowe wiadomości przy przewiniętym widoku nie przesuwają go — znacznik zmienia się wtedy na `↓ N nowych · ←← na dół`. Znacznik znika, gdy wrócisz na dół (`←←`, `PgDn`, `Ctrl+D` albo `↓` do ostatniej wiadomości). Szybkie `←←` przy edycji tekstu w polu tylko przesuwa kursor.

## 8. Tryb wyboru wiadomości i odpowiedzi

Wejście: `↑` (przy pustym polu), `Alt+↑` (szczególnie na macOS, gdzie `Ctrl+↑` przejmuje Mission Control) albo `Ctrl+↑`. Widok automatycznie przewija się za zaznaczeniem.

| Klawisz | Działanie |
|---|---|
| `↑` / `k` oraz `↓` / `j` | przesuwa zaznaczenie (z autoprzewijaniem) |
| `r` lub `→` | odpowiedź z cytatem na zaznaczoną wiadomość |
| `+` / `-` | ocena zaznaczonej wiadomości (+1 / −1); ponowne naciśnięcie tego samego klawisza cofa głos; własnych wiadomości nie oceniasz |
| `Enter` lub `v` | obrazek: otwiera podgląd na cały ekran; bez obrazka: otwiera pierwszy link |
| `o` | otwiera pierwszy link/załącznik w przeglądarce |
| `p` | otwiera film/audio (lub pierwszy link) w odtwarzaczu z `config.player` (zapasowo przeglądarka) |
| `s` | odsłania lub ponownie ukrywa spoilery w zaznaczonej wiadomości (odsłonięty spoiler jest wyświetlany kursywą) |
| `1`–`9` | otwiera link o podanym numerze |
| `PgUp` `PgDn` | skok o stronę |
| `←` lub `Esc` | wychodzi z trybu wyboru (wraca do pisania, widok zostaje w miejscu) |
| `←←` (dwa razy szybko) | wychodzi z trybu wyboru i wraca na najnowsze wiadomości |

Ograniczenia odpowiedzi:
- Odpowiedzieć można tylko na wiadomość potwierdzoną przez serwer (`msgid`). Świeżo wysłana wiadomość może jeszcze nie mieć identyfikatora — wtedy zobaczysz „tej wiadomości nie można jeszcze przypisać do odpowiedzi”; spróbuj za chwilę.
- Cytat pokazuje jeden poziom (bezpośredni oryginał); odpowiedź na odpowiedź pokazuje tylko bezpośredni oryginał.
- Klient IRC bez obsługi znacznika odpowiedzi (np. `irssi`) cytatu nie pokaże — widzi zwykłą wiadomość.
- Zamiast cytatu możesz po prostu zacząć od nicka: wpisz kilka liter i `Tab`.

## 9. Parzące wiadomości (24h)

Otwarcie: komenda `/hot` (albo `/hot <strona>`) lub skrót `Ctrl+T` (jeśli ustawisz `picker_key = "t"`, okno kanałów ma pierwszeństwo, a `/hot` nadal działa). Widok pobiera najwyżej oceniane wiadomości kanału z ostatnich 24 godzin z REST (`GET /api/channels/<id>/messages/hot?range=24&page=<n>`), wyświetla bilans głosów (np. `+22`) obok godziny i pozwala przeglądać obrazki, animacje, spoilery oraz linki bez przerywania odbioru bieżącego czatu w tle.

| Klawisz | Działanie |
|---|---|
| `↑` / `k` oraz `↓` / `j` | wybór wiadomości (z autoprzewijaniem) |
| `→` / `n` / `]` oraz `←` / `b` / `[` | następna / poprzednia strona wyników (z strony poza zakresem `←` cofa od razu do ostatniej dostępnej strony) |
| `PgUp` `PgDn` / `Ctrl+U` `Ctrl+D` | przewijanie (kółko myszy działa przy `mouse = true`) |
| `Enter` lub `v` | duży podgląd obrazka (powrót wraca do parzących) lub pierwszy link |
| `o` (`1`–`9`) | otwórz link w przeglądarce |
| `p` | otwórz film/audio w odtwarzaczu z `config.player` |
| `s` | odsłoń / ukryj spoiler |
| `g` | odśwież bieżącą stronę |
| `Esc` lub `q` | powrót do czatu |

## 10. Podgląd obrazka

Podgląd otwiera się przez `Enter` lub `v` na wiadomości z obrazkiem (w trybie wyboru albo w widoku parzących). Zmiana rozmiaru okna automatycznie przelicza wielkość podglądu.

| Klawisz | Działanie |
|---|---|
| `Esc` lub `q` | wraca do zaznaczenia lub do widoku parzących (gdy pobranie pełnego obrazka się nie uda, w podglądzie widać komunikat o błędzie) |
| `o` | otwiera link w przeglądarce |
| `p` | otwiera link w odtwarzaczu z `config.player` |

## 11. Linki i prywatność obrazków

- **Otwieranie linków (`o`, `p`, `1–9` i kliknięcie w terminalu):** akceptuje każdy poprawny adres `http://` lub `https://` bez spacji i znaków sterujących. Długie linki zawinięte na kilka wierszy są emitowane jako hiperłącza OSC 8 ze wspólnym `id`, więc w obsługujących je terminalach (np. Konsole przy włączonym *Zezwalaj na sekwencje ucieczki dla łączy* w profilu, Kitty, Ghostty, WezTerm, iTerm2, foot, Windows Terminal) kliknięcie otwiera cały adres bez ucinania. Na macOS używa `open`, na natywnym Linuksie `xdg-open` (zapasowo `$BROWSER`), a na Windows/WSL `rundll32.exe`/`explorer.exe`. Wyjście procesu przeglądarki jest wyciszone, żeby nie psuć ekranu TUI.
- **Automatyczne pobieranie obrazków i miniatur:** ze względu na prywatność (ochrona adresu IP) klient pobiera automatycznie wyłącznie zasoby z `https://*.poorchat.net` (miniatury `signed_url`, CDN i emotki). Przekierowania są podążane tylko wtedy, gdy cel też należy do `poorchat.net` (maks. 3). Zasada jest opisana w [ADR-0009](adr/0009-cache-and-resource-limits.md) (*Accepted*); obrazki z innych hostów otwierasz ręcznie linkiem. Obrazki większe niż 4096 px w boku albo 16 Mpx, odpowiedzi powyżej 10 MiB i animacje ponad budżet są odrzucane lub ucinane; chwilowe błędy sieci są ponawiane po 30 s i po 2 min.

## 12. Pasek stanu

Na dole widać: nazwę kanału z liczbą osób na czacie w nawiasie (np. `#pancernik (142)`), Twój nick, stan połączenia (`łączenie…`, `połączono`, `rozłączono (powód), ponawiam za Ns`) oraz komunikaty statusu (znikają po wpisaniu kolejnej litery). Przy prawej krawędzi, gdy widok nie jest na najnowszych wiadomościach, świeci niebieski znacznik pozycji z licznikiem nowych wiadomości i podpowiedzią `←←` (sekcja 7). W razie cichego zerwania sieci klient sam wykrywa brak odpowiedzi na `PING` (po 90 s ciszy, odpowiedź w 30 s) i wznawia połączenie. Połączenie ma limity czasu: DNS 10 s, TLS 10 s, rejestracja 30 s.

## 13. Rozwiązywanie problemów

| Komunikat | Co zrobić |
|---|---|
| `plik tokenu (…) ma zbyt szerokie uprawnienia` | ustaw `chmod 600 ~/.local/state/poorterm/token` |
| `token odrzucony — usunięty, uruchom poorterm ponownie` | klient usunął stary token; uruchom ponownie i zaloguj się hasłem |
| `logowanie odrzucone — sprawdź login i hasło` | popraw `POORTERM_USER` / `POORTERM_PASSWORD` albo wpisane dane |
| `niepoprawna nazwa kanału: …` | nazwa musi zaczynać się od `#` i zawierać tylko litery, cyfry, `_`, `-` |
| `nieznany protokół graficzny: …` | użyj jednej z wartości: `auto`, `kitty`, `iterm2`, `sixel`, `halfblocks` |
| `starsza historia wymaga logowania tokenem` | usuń błąd REST lub zaloguj się ponownie, żeby zapisać token |
| `parzące wiadomości wymagają logowania tokenem` | endpoint `/messages/hot` odrzucił żądanie bez tokenu (401/403); zaloguj się z zapisem tokenu |
| `brak id kanału — poczekaj na połączenie i naciśnij g` | poczekaj na pobranie metadanych kanału po starcie/zmianie i naciśnij `g`, żeby odświeżyć parzące |
| `to już początek historii (lub limit bufora)` | nie ma starszych wiadomości albo bufor osiągnął limit 2000 |
| `nie udało się otworzyć linku: …` | sprawdź, czy działa `open` (macOS), `xdg-open` / `$BROWSER` (Linux) lub interop WSL |
| `za szybko — poczekaj chwilę` | odczekaj 300 ms i wyślij ponownie |
| `wiadomość za długa — została obcięta` | serwer nie uzgodnił `multiline` albo tekst przekracza jego limity; skróć wiadomość lub podziel ją |
| `wklejka obcięta do 4096 B` | wklejony tekst był dłuższy niż limit wiadomości; wklej krótszy fragment |
| `zbyt wiele prób logowania (HTTP 429) — spróbuj ponownie za chwilę` | odczekaj; klient ponowił już logowanie 3 razy |
| `serwer nie odpowiedział po logowaniu (timeout) — token zachowany, …` | serwer milczał 5 s; token nie jest kasowany, uruchom klienta ponownie |
| `nie można wejść na #kanał: … (474)` | serwer odmówił wejścia na kanał (numeryki 403, 405, 471, 473–476, np. ban lub kanał tylko na zaproszenie) |
| `rozłączono (timeout rejestracji), ponawiam za Ns` | serwer nie dokończył rejestracji w 30 s; klient próbuje ponownie |
| brak dźwięku przy wzmiance | sprawdź `sound = true`, zainstaluj `pw-play`/`paplay`/`aplay` (Linux); w WSL2 wymagany jest dźwięk BEL w terminalu |
| `Ctrl+G` nic nie robi | zmień `picker_key` w `config.toml` (inna litera a–z poza a, c, d, e, u, w); skrót może przechwytywać terminal lub system |

## Gdzie co leży

| Plik | Po co |
|---|---|
| `~/.config/poorterm/config.toml` | `channel`, `channels`, `picker_key`, `user`, `protocol`, `player`, `mouse`, `sound`, opcjonalny `irc_log` |
| `~/.config/poorterm/env` | opcjonalne zmienne `POORTERM_*` (poza repo, prawa `600`) |
| `~/.local/state/poorterm/token` | token logowania (prawa `600`, katalog `700`) |
| `~/.local/state/poorterm/channels.txt` | kanały zapamiętane z poprzednich sesji |
| `~/.cache/poorterm/` | cache obrazków, emotek i list JSON (automatycznie przycinany do 100 MiB) |

Katalogi można zmienić zmiennymi `XDG_CONFIG_HOME`, `XDG_STATE_HOME` i `XDG_CACHE_HOME`.
