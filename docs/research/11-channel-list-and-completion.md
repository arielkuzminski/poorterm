# 11 — Lista kanałów i podpowiedzi nicków

**Status:** zakończony (2026-12-12), z pytaniem otwartym o źródło listy

## Cel
Okno wyboru kanału (skrót + komenda `/join`) z listą dostępnych kanałów oraz wybór z wielu podpowiedzi nicków przy Tab.

## Fakty potwierdzone (2026-12-12)
- **Klient WWW nie ma endpointu z pełną listą kanałów.** W bundlu `https://poorchat.net/js/app.8c98a135.js`
  lista kanałów w UI to `state.channels` — kanały, do których zalogowany użytkownik już dołączył
  (sidebar, „# pancernik ▾”). Filtrowana jest po `type == "channel"` / `"user"`.
- Dane kanału (po id) pobiera się przez `GET /api/channels/<id>` oraz `/badges`, `/emoticons`, `/messages/pinned`, `/unread_count`.
- Wyszukiwanie kanału po nazwie: `GET /api/channels?name=<bez #>` (działa, używa tego `channel_info`).
- Wyszukiwanie użytkownika po nicku: `GET /api/users?name=<nick>` (klient WWW używa go przy otwieraniu rozmowy prywatnej).
- Próby read-only bez logowania: `GET /api/channels` oraz `?name=`, `?limit=`, `?search=`, `?all=1` zwróciły `[]`.
  `/api/channels/list` i `/api/v2/channels` nie istnieją (404 / strona HTML).
- Przeszukany bundle pod kątem `SET_CHANNELS`, `channelList`, `allChannels`, `/channels"`, `LIST`, `JOIN_CHANNEL` — brak.
- Obecny Tab (`src/ui/input.rs`, `Completer::complete`): dopasowuje prefiks do listy nicków (`nicks_by_activity`),
  przy kolejnych naciśnięciach **krąży** po dopasowaniach, bez widocznej listy. Nie da się zobaczyć kandydatów naraz.
- `Ctrl+J` w terminalu to bajt `0x0A` (LF), który część terminali i `crossterm` może przekazać jako `Enter` —
  kandydat na skrót okna kanałów nie jest bezpieczny bez sprawdzenia.

## Pytania otwarte
1. **Czy serwer obsługuje standardową komendę IRC `LIST`** (wszystkie kanały, z liczbą użytkowników i tematem)?
   To jedyne źródło „wszystkich kanałów”, jakie widzę. Wymaga połączenia IRC na koncie użytkownika (tylko odczyt, bez `JOIN`).
2. Czy `LIST` zwraca także kanały prywatne/ukryte i rozmowy `user` (te ostatnie nie są kanałami).
3. Czy podpowiedzi nicków mają obejmować **tylko obecnych na kanale** (`NAMES`, jak dziś), czy też szukać globalnie przez `/api/users?name=`?
4. Co dzieje się z historią i buforem po przejściu na inny kanał: jeden bufor (reset) czy osobny bufor per kanał?
5. Który skrót otwiera okno kanałów? Kandydaci: `Ctrl+K` (zwykle wolny), `Ctrl+J` (ryzyko z `Enter`).

## Metoda badania
- Statyczna analiza bundla (`curl` + skrypt Pythona, bez `ugrep`, bo wzorce z `(...)` przekraczają limit).
- Probing `GET` bez logowania (read-only).
- Połączenie IRC z kontem użytkownika i wysłanie `LIST` (tylko odczyt, po zgodzie użytkownika) — wykonane, wynik w sekcji Wyniki.

## Kryterium zakończenia
- Potwierdzone źródło listy wszystkich kanałów (endpoint REST albo IRC `LIST`) z przykładową odpowiedzią.
- Odpowiedzi na pytania 3–5 wpisane tutaj i uwzględnione w [ADR-0011](../adr/0011-channel-picker-and-completion-ui.md).

## Wyniki (2026-12-12)
- **IRC `LIST` nie istnieje na tym serwerze.** Test na koncie użytkownika (tylko odczyt, bez `JOIN`/`PRIVMSG`):
  serwer `dalmatian.poorchat.net`, `PoorIRCd 1.0.0`, odpowiedź `421 LIST Unknown command`. Brak `322`/`323`.
  Log bez tokena (`AUTHORIZATION ***`).
- **REST:** `GET /api/channels/<id>` zwraca pojedynczy kanał (np. `24` → `pancernik`, `20` → `biedaczattv`). Lista zbiorcza nie istnieje;
  `GET /api/channels?name=<nazwa>` to wyszukiwanie dokładne.
- **Strona `https://poorchat.net/channels/`** zwraca 403 bez przeglądarki (nie ma indeksu kanałów do odczytu z terminala).
- Wniosek: serwer **nie udostępnia listy wszystkich kanałów**. Źródła w praktyce to: lista ustawiona przez użytkownika
  (np. `channels = [...]` w `config.toml`), kanały zapamiętane z poprzednich sesji, bieżący kanał oraz ręczne `/join` po nazwie
  (walidowane przez `GET /api/channels?name=`).
- Pytanie otwarte 1 jest zamknięte negatywnie: `LIST` nie działa. Pytania 2 i 3 tracą sens bez źródła listy.


## Wpływ na ADR
[ADR-0011](../adr/0011-channel-picker-and-completion-ui.md) (Proposed).
