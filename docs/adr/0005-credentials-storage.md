# ADR-0005: Przechowywanie danych logowania

- **Status:** Accepted (2026-12-05)
- **Data:** 2026-12-04
- **Aktualizacja:** 2026-12-05 (decyzja zaakceptowana przez użytkownika)
- **Powiązany research:** [09 — logowanie i sesja](../research/09-auth-and-session.md), [01 — protokół](../research/01-protocol-and-tags.md)

## Kontekst
Hasło nie może trafić do repo ani do logów. Na WSL zwykle nie działa Secret Service (brak pęku kluczy).
Klient obsługuje jednego użytkownika na jednej maszynie.

Co ustalił research 01/09:
- **Dwie drogi logowania do IRC, obie bez SASL i `PASS`:**
  - `PRIVMSG Poorchat :LOGIN <user> <hasło>` — działa (podsłuch 2026-12-05), odpowiedź `NOTICE … LOGIN` po ~50 ms.
    Wada: przy `echo-message` serwer **odsyła tę linię z hasłem**, więc każdy log ruchu musi ją maskować.
  - **Klient WWW nie używa `LOGIN`.** Hasło idzie tylko do REST: `POST https://poorchat.net/api/auth/login {name,password}` → `{token}`,
    a do IRC po `001` idzie `AUTHORIZATION <token>`. Token klient WWW trzyma w `localStorage` (`token`).
  - Status **402** = konto wymaga 6-cyfrowego kodu z e-maila (`POST /api/v2/auth/email/verify`).
- **Token jest potrzebny i tak, poza samym IRC:** starsze strony historii (`/api/channels/<id>/messages?uuid=…&direction=up`)
  bez tokenu dają 401, a wysyłanie załączników (`POST /api/v2/channels/<id>/attachments`) wymaga tokenu sesji WWW.
- Dwa i więcej jednoczesnych połączeń na jedno konto działa (przeglądarka + terminal).
- **Stan obecny:** `~/.config/poorterm/env` z prawami `600` (`POORTERM_USER`, `POORTERM_PASSWORD`) — rozwiązanie tymczasowe
  z [user-todo](../user-todo.md), używane przez `scripts/irc_capture.py`.

## Rozważane opcje
1. **Plik konfiguracyjny z prawami `600`** w `~/.config/poorterm/` z hasłem (tak jak teraz `irssi` i `env`).
   Plusy: działa od razu, zero zależności. Minusy: hasło jawnym tekstem na dysku; kopie zapasowe katalogu domowego je zabierają.
2. **Zmienna środowiskowa** `POORTERM_PASSWORD`, np. z `~/.bashrc` albo `pass`. Plusy: prosta, zgodna ze skryptami researchu.
   Minusy: w praktyce i tak pochodzi z pliku; widoczna w `/proc/<pid>/environ` procesów użytkownika.
3. **Windows Credential Manager** wywoływany z WSL przez `powershell.exe`. Plusy: szyfrowanie DPAPI.
   Minusy: brak wbudowanego polecenia odczytu (potrzebny moduł PowerShell albo P/Invoke), ~0,3 s na wywołanie,
   hasło i tak przechodzi przez potok do WSL; dużo kodu dla jednego użytkownika.
4. **Token REST zamiast hasła.** Hasło podawane tylko przy pierwszym logowaniu albo po wygaśnięciu tokenu,
   token zapisany w pliku `600`. Plusy: hasło nie leży na dysku i nie wraca w `echo-message`; ten sam token otwiera starszą
   historię i wysyłanie załączników; tak robi klient WWW. Minusy: dodatkowy krok HTTP i obsługa 402; nieznany czas życia
   tokenu i odpowiedź serwera na `AUTHORIZATION`; token w pliku daje dostęp do konta tak samo jak hasło (ale da się go unieważnić
   bez zmiany hasła — do sprawdzenia).

## Kryteria decyzji
- Hasło nigdy w jawnym tekście w repo ani w logach.
- Prostota konfiguracji dla jednego użytkownika.

## Decyzja
**Decyzja (zaakceptowana 2026-12-05):** **opcja 4 jako docelowa, opcje 1/2 jako etap przejściowy w M1.**

1. **Początek M1:** logowanie przez `LOGIN` z hasłem z `~/.config/poorterm/env` (`600`) albo ze zmiennych środowiskowych —
   to już działa i jest sprawdzone podsłuchem, więc czat tekstowy nie czeka na ustalenia o tokenie.
2. **Koniec M1 (warunek „gotowe”):** logowanie tokenem.
   - Przy starcie poorterm czyta token z `~/.local/state/poorterm/token` (prawa `600`, katalog `700`).
   - Brak tokenu albo odrzucony token → hasło: zapytanie w terminalu bez echa, a gdy nie ma terminala interaktywnego —
     `POORTERM_PASSWORD` (zgodność z obecnym plikiem `env`). Potem `POST /api/auth/login`, przy 402 zapytanie o kod z e-maila.
   - Do IRC idzie `AUTHORIZATION <token>` po `001`; `LOGIN` zostaje tylko jako ścieżka zapasowa.
   - Gdy token działa, użytkownik może usunąć hasło z `env` — od tej chwili hasło nie leży na dysku.

Uzasadnienie względem kryteriów:
- **Hasło poza repo i logami:** w docelowym wariancie hasło żyje w pamięci tylko przez czas jednego zapytania HTTPS
  i nie przechodzi przez IRC, więc znika problem echa `LOGIN` z hasłem. Pliki `env` i `token` są poza repo.
- **Prostota:** jedno pytanie o hasło przy pierwszym uruchomieniu; bez pęku kluczy, bez PowerShella. Opcja 3 daje
  szyfrowanie, ale przy jednym użytkowniku na własnym laptopie nie równoważy kosztu i opóźnienia.
- **Token i tak jest potrzebny** do starszej historii i załączników, więc koszt opcji 4 to głównie obsługa 402.

## Konsekwencje
- **M1:**
  - konfiguracja bez sekretów (`~/.config/poorterm/config.toml`: nick, kanały, ustawienia) oddzielona od sekretów (`env`, `token`);
  - przy starcie sprawdzanie praw: plik sekretów czytelny dla grupy lub innych → ostrzeżenie i odmowa użycia;
  - logger maskuje argumenty `LOGIN` (także w echu) i `AUTHORIZATION` oraz nagłówek `Authorization` w zapytaniach REST; sekrety w typie,
    którego `Debug` nie wypisuje wartości (np. `secrecy::SecretString`);
  - klient REST (i tak potrzebny do ostatnich 50 wiadomości) z obsługą `POST /api/auth/login` i 402;
  - ponowne łączenie używa zapisanego tokenu, bez ponownego pytania o hasło.
- **M2–M4:** ten sam token do starszej historii (`direction=up`) i — jeśli wejdzie w zakres — wysyłania załączników.
- **Zweryfikowane 2026-12-05** (`scripts/auth_token.py`, za zgodą użytkownika):
  - `POST /api/auth/login {name,password}` → 200 `{token}` od razu, **bez kodu 402** (konto już zweryfikowane); brak captchy.
  - Token nieprzezroczysty (456 znaków alfanumerycznych, nie JWT) — daty ważności nie da się odczytać z treści.
  - REST: nagłówek `Authorization: <token>` (bez `Bearer`); `GET /api/users/@me` → `{id,name,email,created_at}`;
    starsza historia (`direction=up`) bez tokenu 401, z tokenem 200 (100 wiadomości).
  - IRC: `AUTHORIZATION <token>` po `001` → `NICK <nazwa>`, potem od razu **`BLOCKS` i `SETTINGS`** (po `LOGIN` ich nie ma). Brak echa komendy.
  - Błędny token: **cisza** (zostaje `Guest`, może wejść na kanał jako gość) — jak błędny `LOGIN`; potrzebny limit czasu.
- **Do weryfikacji w M1** (na koncie użytkownika, za zgodą, bez wysyłania wiadomości na kanał):
  - czas życia tokenu i czy wygasa po bezczynności, po zmianie hasła albo po wylogowaniu w przeglądarce;
  - odpowiedź serwera na poprawny i błędny `AUTHORIZATION` (treść, kod, czy rozłącza);
  - czy logowanie z nowego klienta wywołuje 402 (kod z e-maila) i czy token po weryfikacji jest trwały;
  - jak wygląda błędny `LOGIN` (pytanie 1 z research 09);
  - czy `AUTHORIZATION` także wraca przez `echo-message`.
- Przy zmianie hasła (zadanie 6 w [user-todo](../user-todo.md)) trzeba skasować plik `token` i zalogować się ponownie,
  dopóki nie sprawdzimy, czy serwer sam unieważnia stare tokeny.

## Aneks (2026-12-11): zawężenie zapasowego `LOGIN` i higiena sekretów
Zmiany względem pierwotnej decyzji w PR #1. Punkty oznaczone „w trakcie” są **wdrażane w tym PR po code review** — przed zamknięciem PR trzeba potwierdzić zachowanie kodu.
- **Zapasowy `PRIVMSG Poorchat :LOGIN` jest zawężony.** Odrzucenie danych przez REST (4xx) **nie** przechodzi już na `LOGIN` przez IRC — to zamierzone: ta ścieżka i tak odrzuciłaby te same dane, a przy `echo-message` odsyłałaby hasło. Pokrywa to test `rest_rejected_does_not_fallback_to_irc_login` (`src/run.rs`). Zapas `LOGIN` zostaje tylko przy awarii sieci lub błędzie 5xx REST.
- **Token kasowany tylko przy jawnym odrzuceniu autoryzacji** (nie przy timeoucie ani błędzie sieci) — *w trakcie*.
- **`POORTERM_PASSWORD` niedziedziczona przez procesy potomne** (opener, odtwarzacz) — *w trakcie*.
- **Zapis sekretu z prawami `0600` ustawianymi przed zapisem treści** (plik tworzony od razu z trybem `0600`, bez okna z szerszymi prawami) — *w trakcie*.
