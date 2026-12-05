# 09 — Logowanie i sesja

**Status:** zakończony (2026-12-05, z pytaniami otwartymi niżej)

## Cel
Niezawodne logowanie, ponowne łączenie i bezpieczne przechowywanie danych logowania.

## Fakty potwierdzone (2026-12-04)
- Przed zalogowaniem serwer nadaje nick `Guest`. Polecenie `NICK` przy rejestracji daje `421 Unknown command`.
- Logowanie: `PRIVMSG Poorchat :LOGIN <user> <hasło>` (albo `/login` w kliencie).
  Odpowiedź: `NOTICE <Nick> LOGIN :You have been correctly logged in`, a serwer zmienia nick na
  zarejestrowany (z wielkością liter z konta, np. `Wotan91`).
- Brak SASL i `PASS`.
- Rozłączenia innych użytkowników (`Connection reset`) są częste, więc ponowne łączenie musi być odporne.
- Brak `chathistory`: po ponownym połączeniu nie ma zaległych wiadomości.

## Pytania otwarte
1. Jak wygląda błędne logowanie (treść komunikatu, czy serwer rozłącza)?
2. Czy można dołączać do kanałów przed zalogowaniem i czy to zmienia uprawnienia?
3. Czy serwer pinguje (`PING`) i jaki jest limit bezczynności?
4. Limity wysyłania (flood): ile wiadomości na sekundę?
5. Czy klient WWW używa tokenu zamiast hasła? Czy taki token dałoby się wykorzystać w IRC?
6. Jak działa wiele jednoczesnych połączeń na jedno konto (przeglądarka + terminal)?

## Metoda badania
- Testy połączeń z kontem użytkownika (tylko odczyt) i świadomie błędnym hasłem.
- Podgląd logowania w DevTools → WS.

## Kryterium zakończenia
Opisany cykl życia sesji: połączenie → logowanie → praca → rozłączenie → ponowne połączenie, wraz z limitami.

## Wyniki
Źródła: analiza bundla `app.8c98a135.js` klienta WWW (2026-12-05, `cache/webclient/`, poza repo) oraz podsłuch IRC z 2026-12-05.

- **Klient WWW nie używa `LOGIN`.** Hasło idzie tylko do REST: `POST https://poorchat.net/api/auth/login {name,password}` → `{token}`
  (status 402 = wymagany 6-cyfrowy kod z e-maila, `POST /api/v2/auth/email/verify`). Do IRC idzie `AUTHORIZATION <token>` po `001`.
  Token jest w `localStorage` pod kluczem `token`. To otwiera opcję 4 w ADR-0005.
- **`PRIVMSG Poorchat :LOGIN` nadal działa** (podsłuch 2026-12-05): odpowiedź `NOTICE <nick> LOGIN :You have been correctly logged in` po ~50 ms, potem `NICK`.
- **`NICK` przy rejestracji jest zbędny** — wystarczy `USER`.
- **PING:** serwer wysłał `PING` ~70 s po połączeniu; limit bezczynności do ustalenia.
- **Historia jest — przez REST, nie przez IRC** (kod klienta + test `curl` 2026-12-05). To zmienia ograniczenie z `vision.md`.
  - `GET https://poorchat.net/api/channels/<id>/messages` (rozmowy prywatne: `/api/users/<id>/messages`) zwraca
    **ostatnie 50 wiadomości bez logowania** (sprawdzone: 200, 50 obiektów, ok. 47 kB, kolejność od najstarszej).
  - `?uuid=<msgid>&direction=up|down` — strona 100 starszych/nowszych; **bez tokenu 401**. `direction=around` — skok do wiadomości.
  - Obiekt: `id, type (PRIVMSG|NOTICE), message, user{id,name}|null, user_id, user_color, user_status, created_at, tags{…},
    reply, parent, attachments, embeds, poll, votes[], channel_id`. `user: null` = konto usunięte.
  - Klient WWW przeładowuje ostatnie 50 po każdym ponownym połączeniu i po zdarzeniu `online` przeglądarki (`refreshLatestMessages`),
    a przy wejściu na kanał ładuje je zanim zacznie słuchać IRC. poorterm może zrobić to samo.
- Echo `LOGIN` z hasłem przez `echo-message` — patrz research 01.

### Podsłuch (2026-12-05)
- **PING co 60 s** (59 próbek w godzinę, rozrzut ±0,1 s), odpowiedź `PONG` wystarcza (pytanie 3; limit bezczynności nadal nieznany).
- **Dwa połączenia naraz na jedno konto działają** (pytanie 6): drugi podsłuch zalogował się w czasie trwania pierwszego, oba odbierały ruch.
  Równolegle była otwarta sesja w przeglądarce, więc konto miało co najmniej 3 połączenia.
- Subskrypcja kanału `#pancernik` (`channel_id: 24`) przychodzi też po wejściu na `#pancernik3` (id 36).

### Testy wysyłania i logowania (2026-12-05, `scripts/irc_send_test.py`)
- **Błędne logowanie (pytanie 1)** — sprawdzone na nieistniejącym koncie (losowy login i hasło, żeby nie ryzykować blokady Wotan91):
  serwer **nie odpowiada wcale** — brak `NOTICE`, brak rozłączenia, przez 20 s połączenie zostaje jako `Guest`. Echo `LOGIN` (z hasłem!) przychodzi jak zwykle.
  Klient musi więc mieć limit czasu na `NOTICE … LOGIN` (np. 5 s) i traktować ciszę jako błąd. Odpowiedź na złe hasło do istniejącego konta — nieznana.
- **Seria 6 wiadomości co 0,3 s (pytanie 4)** przeszła w całości, bez ostrzeżeń i opóźnień (`msgid` w odstępach ok. 0,3 s). Limit jest wyższy;
  większych serii nie testowaliśmy, żeby nie narazić konta.
- Echo z `labeled-response` niesie `label` i `msgid` — klient może dopasować wysłaną wiadomość do jej `msgid` (potrzebne do odpowiedzi i usuwania).
- `QUIT` kończy się `ERROR :Closing Link: … [Quit: <powód>]`.

### Logowanie tokenem (2026-12-05, `scripts/auth_token.py`, za zgodą użytkownika)
- `POST /api/auth/login` → 200 `{token}` bez kodu 402 i bez captchy; token nieprzezroczysty, 456 znaków. Zapis: `~/.local/state/poorterm/token` (600).
- REST: `Authorization: <token>` (bez `Bearer`). `GET /api/users/@me` → `{id,name,email,created_at}`; starsza historia z tokenem 200, bez 401.
- IRC: `AUTHORIZATION <token>` po `001` → `NICK`, potem **`BLOCKS []` i `SETTINGS {…}`** — po `LOGIN` tych linii nie ma
  (zmiany ustawień z innych sesji konta przychodzą jako `SETTINGS` w obu wariantach). Echa komendy nie ma.
- Błędny token: cisza, połączenie zostaje jako `Guest` (gość może wejść na kanał i czytać).
- Szczegóły i decyzja: ADR-0005.

### Pytania otwarte po M0
Nie blokują M1; wracamy do nich w podanym etapie.
- Limit bezczynności, czas życia tokenu i jego unieważnianie (zmiana hasła, wylogowanie) — obserwować w M1.
- Odpowiedź na złe hasło do istniejącego konta — nie testujemy (ryzyko blokady); klient i tak traktuje ciszę jako błąd.
- Górny limit wysyłania (seria 6 w 1,8 s przeszła) — klient wprowadza własny umiarkowany limit.

## Wpływ na ADR
ADR-0005.
