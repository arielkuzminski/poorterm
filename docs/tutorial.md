# poorterm — tutorial

> **Uwaga:** tekst powstał z analizy kodu (`src/`) i dokumentów w `docs/`. Klienta nie uruchamiano na żywo.
> Przed rozesłaniem trzeba przejść go na prawdziwym czacie `#pancernik3`.

poorterm to klient terminalowy dla Poorchata. Czytasz i piszesz na kanale bez przeglądarki. Emotki i miniatury obrazków widać w linii tekstu, odpowiedzi mają cytat.

## 1. Co działa w wersji v1

Działa:

- czytanie i pisanie na jednym kanale (domyślnie `#pancernik`),
- automatyczne logowanie tokenem (po pierwszym logowaniu),
- emotki jako obrazki w tekście (z nazwą tekstem, gdy obrazka jeszcze nie ma),
- miniatury obrazków z czatu i podgląd na cały ekran,
- odpowiedzi z cytatem (wysyłanie i wyświetlanie),
- odznaki i kolory nicków,
- otwieranie linków w przeglądarce lub odtwarzaczu,
- przewijanie i ładowanie starszej historii (wymaga tokenu).

Nie działa w v1 (zaplanowane na później):

- ankiety (głosowanie i tworzenie), przypięte wiadomości, moderacja (M5),
- wysyłanie załączników,
- animowane emotki,
- odtwarzacz filmów w terminalu,
- wiele kanałów naraz.

## 2. Uruchamianie

Klient uruchamiasz poleceniem `poorterm`, opcjonalnie z kanałem:

```bash
poorterm               # #pancernik (domyślnie)
poorterm #pancernik3   # inny kanał, ma pierwszeństwo nad config.toml
```

Pierwszy argument zaczynający się od `#` to kanał. Nazwa musi zaczynać się od `#` i zawierać tylko litery, cyfry, `_`, `-` i `#`.

### Plik konfiguracyjny (opcjonalny)

`~/.config/poorterm/config.toml` (albo `$XDG_CONFIG_HOME/poorterm/config.toml`):

```toml
channel = "#pancernik"   # domyślny kanał
user = "twoj_nick"       # podpowiedź loginu przy pytaniu o hasło
irc_log = "/ścieżka/do/log.txt"   # opcjonalnie: zapis ruchu IRC do pliku
```

Nieznane klucze powodują błąd, więc literówka zostanie od razu wykryta.

## 3. Logowanie

Klient próbuje kolejno trzech sposobów:

1. **Zapisany token.** Plik `~/.local/state/poorterm/token`. Przy poprawnym tokenie nic nie pytamy.
2. **Zmienne środowiskowe** `POORTERM_USER` i `POORTERM_PASSWORD`. Klient loguje się przez REST i zapisuje token.
3. **Pytanie w terminalu.** Login (jeśli nie ma go w `config.toml`) i hasło bez echa.

Jeśli serwer wymaga kodu z e-maila, klient zapyta o kod i po nim zapisze token.

Hasła nie wpisuj do repo ani do czatu. Zmienne eksportuj z pliku poza repo:

```bash
export POORTERM_USER='twoj_nick'
export POORTERM_PASSWORD='twoje_haslo'
```

Plik `~/.config/poorterm/env` z prawami `600` ładujesz ręcznie (`. ~/.config/poorterm/env`). Klient sam go nie czyta.

Po udanym logowaniu token działa przy następnych startach. Aby wymusić ponowne logowanie, usuń `~/.local/state/poorterm/token`.

## 4. Pisanie

Pole wpisywania jest na dole. Pisz zwykłym tekstem i naciśnij `Enter`, aby wysłać.

| Klawisz | Działanie |
|---|---|
| `Enter` | wysyła wiadomość (puste pole nic nie robi) |
| `←` `→` | przesuwa kursor |
| `Home` `End` | początek i koniec linii |
| `Backspace` `Delete` | kasuje znak przed i za kursorem |
| `Ctrl+W` | kasuje słowo przed kursorem |
| `Tab` | dopełnia nick (`kasia: `) albo emotkę (`Kappa `) |
| `Shift+Tab` | poprzednie dopasowanie (cykl przez wszystkie) |
| `Esc` | anuluje odpowiedź, którą przygotowujesz |
| `Ctrl+C` | wyjście z programu |
| `/quit` (wpisane i `Enter`) | wyjście z programu |

Wysyłanie ma ograniczenie tempa. Gdy piszesz zbyt szybko, zobaczysz „za szybko — poczekaj chwilę”.

## 5. Przewijanie historii

| Klawisz | Działanie |
|---|---|
| `PgUp` `PgDn` | przewija o stronę |
| `PgUp` przy samej górze | ładuje starsze wiadomości (wymaga tokenu) |

Nowa wiadomość, gdy przewijasz w górę, nie przesuwa widoku. Wróć na dół, przewijając w dół.

## 6. Odpowiedź na wiadomość

1. Wejdź w tryb wyboru: `↑` przy pustym polu albo `Ctrl+↑` w dowolnym momencie. Zaznaczona zostaje ostatnia wiadomość.
2. `↑` i `↓` przesuwają zaznaczenie między wiadomościami.
3. Naciśnij `r`. Odpowiedź zostaje przypisana do zaznaczonej wiadomości.
4. Napisz treść i naciśnij `Enter`.
5. Żeby anulować odpowiedź przed wysłaniem, naciśnij `Esc` w zwykłym trybie.

Ograniczenia:

- Odpowiedzieć można tylko na wiadomość z identyfikatorem serwera. Świeżo wysłana wiadomość może jeszcze nie mieć identyfikatora. Wtedy zobaczysz „tej wiadomości nie można jeszcze przypisać do odpowiedzi”. Spróbuj za chwilę.
- Cytat pokazuje jeden poziom. Odpowiedź na odpowiedź pokazuje tylko bezpośredni oryginał.
- W irssi cytat nie jest widoczny. Irssi ignoruje znacznik odpowiedzi.

Zamiast cytatu możesz po prostu zacząć od nicka: wpisz kilka liter i `Tab`.

## 7. Tryb wyboru wiadomości

Wejście: `↑` (przy pustym polu) albo `Ctrl+↑`. Zaznaczona wiadomość ma wyróżnienie.

| Klawisz | Działanie |
|---|---|
| `↑` `↓` | przesuwa zaznaczenie |
| `r` | odpowiedź na zaznaczoną wiadomość (wraca do pisania) |
| `Enter` lub `v` | obrazek: otwiera podgląd na cały ekran; bez obrazka: otwiera pierwszy link |
| `o` | otwiera pierwszy link w wiadomości |
| `1`–`9` | otwiera link o podanym numerze |
| `Esc` | wychodzi z trybu wyboru |

Jeśli w wiadomości nie ma ani obrazka, ani linku, `Enter` tylko wraca do pisania.

## 8. Podgląd obrazka

Podgląd otwiera się przez `Enter` lub `v` na wiadomości z obrazkiem.

| Klawisz | Działanie |
|---|---|
| `Esc` lub `q` | wraca do zaznaczenia |
| `o` | otwiera oryginalny link w przeglądarce |

Podglądu nie da się otworzyć, jeśli obrazka nie udało się pobrać. Wtedy w pasku stanu pojawia się komunikat „podgląd: …”.

## 9. Linki

Link otwiera się w przeglądarce (lub odtwarzaczu, jeśli system tak to ustawi). Klient otwiera tylko adresy z listy dozwolonych, np. YouTube i `poorchat.net`. Pozostałe są odrzucane z komunikatem.

## 10. Pasek stanu

Na dole widać stan połączenia:

- `łączenie…`, `połączono`,
- `rozłączono (powód), ponawiam za Ns` — klient próbuje ponownie sam.

Komunikaty o błędach (np. „kanał: …”, „historia: …”) pokazują się w pasku stanu. Znikają, gdy zaczniesz pisać nową literę.

## 11. Rozwiązywanie problemów

| Komunikat | Co zrobić |
|---|---|
| `token odrzucony — usunięty, uruchom poorterm ponownie` | klient usunął stary token. Uruchom ponownie i zaloguj się hasłem |
| `logowanie odrzucone — sprawdź login i hasło` | popraw `POORTERM_USER` / `POORTERM_PASSWORD` albo dane w konfiguracji |
| `niepoprawna nazwa kanału: …` | nazwa musi zaczynać się od `#` i zawierać tylko dozwolone znaki |
| `starsza historia wymaga logowania tokenem` | zaloguj się, żeby przewijać dalej w górę |
| `to już początek historii` | nie ma starszych wiadomości |
| `nie udało się otworzyć linku: …` | system nie ma domyślnej przeglądarki albo odtwarzacza |
| `za szybko — poczekaj chwilę` | odczekaj chwilę i wyślij ponownie |

## Gdzie co leży

| Plik | Po co |
|---|---|
| `~/.config/poorterm/config.toml` | kanał, login, opcjonalny log IRC |
| `~/.config/poorterm/env` | hasło do `POORTERM_PASSWORD` (poza repo, prawa `600`) |
| `~/.local/state/poorterm/token` | token logowania |
| `~/.cache/poorterm/` | cache obrazków i emotek |

Katalogi można zmienić zmiennymi `XDG_CONFIG_HOME`, `XDG_STATE_HOME` i `XDG_CACHE_HOME`.
