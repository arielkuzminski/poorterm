# 09 — Logowanie i sesja

**Status:** w toku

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
- **Historia:** istnieje `GET /api/channels/<id>/messages?uuid=<msgid>&direction=…` (wymaga zalogowania) — możliwe uzupełnianie wiadomości po ponownym połączeniu, mimo braku CAP `chathistory`. Do sprawdzenia, bo zmienia ograniczenie z `vision.md`.
- Echo `LOGIN` z hasłem przez `echo-message` — patrz research 01.

## Wpływ na ADR
ADR-0005.
