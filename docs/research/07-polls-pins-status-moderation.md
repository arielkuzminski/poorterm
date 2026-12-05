# 07 — Ankiety, przypięte, status, moderacja

**Status:** zakończony (2026-12-05, z pytaniami otwartymi niżej)

## Cel
Obsłużyć funkcje kanału widoczne dla zwykłego użytkownika: ankiety z głosowaniem, przypięte
wiadomości, status kanału, czyszczenie czatu i blokady.

## Fakty potwierdzone (2026-12-04)
- Serwer ogłasza CAP `poorchat.net/poll`, `poorchat.net/vote`, `poorchat.net/pin`,
  `poorchat.net/status`, `poorchat.net/clear`, `poorchat.net/blocks`, `poorchat.net/shadowban`,
  `poorchat.net/settings`, `poorchat.net/i18n`.
- Przy wejściu na `#pancernik` serwer zwraca `You do not have access to set channel modes`
  (zapewne klient pyta o tryby kanału).

## Pytania otwarte
1. Format ankiety: jak przychodzi, jak wygląda głos (`poll` vs `vote`)?
2. Przypięta wiadomość: czy przychodzi przy wejściu na kanał? jak się zmienia?
3. `status`: czy to stan streamu (online/offline, tytuł)?
4. `clear`: czy usuwa konkretną wiadomość (po `msgid`), wiadomości użytkownika czy cały czat?
5. `blocks`/`shadowban`: czy to lista blokowanych przez użytkownika? Czy klient ma ukrywać ich wiadomości?
6. `settings` i `i18n`: czy dotyczą ustawień konta i tłumaczeń komunikatów serwera?

## Metoda badania
- Długi podsłuch z wszystkimi tymi CAP, najlepiej w czasie streamu (ankiety i przypięte).
- Zrzuty i adresy od użytkownika ([zadania 2–3](../user-todo.md)).

## Kryterium zakończenia
Opis formatu każdego CAP z przykładem, a dla `poll` także sposób głosowania.

## Wyniki
Źródła: analiza bundla `app.8c98a135.js` klienta WWW (2026-12-05, `cache/webclient/`, poza repo) oraz podsłuch IRC z 2026-12-05.

| Funkcja | Odbiór | Wysyłanie |
|---|---|---|
| Ankieta | znacznik `poorchat.net/poll`, `POLLSTATE #k <msgid> :<json>` (`question, options[{id,label,votes,is_selected}], total_votes, closes_at, results_visibility`) | głos: `PRIVMSG #k :.pollvote <option_id> <msgid>` |
| Ocena wiadomości | `VOTEMESSAGE`, znacznik `poorchat.net/vote` | `PRIVMSG #k :.votemessage <1|0|-1> <msgid>` |
| Przypięta | `PINMESSAGE #k pin|unpin <msgid> [json]`, znacznik `poorchat.net/pin {user_id,user_name}`; przy wejściu `GET /api/channels/<id>/messages/pinned` | (moderacja) `.pinmessage <msgid>` |
| Usuwanie | `CLEARMESSAGE #k <msgid>`, `CLEAR #k <nick>` | (moderacja) `.removemessage <msgid>` |
| Blokady | `BLOCKS :[{name,expires_at}]`, `BLOCK`, `UNBLOCK` — lista trzymana na serwerze | `BLOCK <nick> [sek]`, `UNBLOCK <nick>` |
| Ustawienia | `SETTINGS :<json>` — m.in. `hide_blocked_lines, blocked_words, show_emoticons, color_user_names` | `SETTINGS :<json>` |
| i18n | `NOTICE` ze znacznikiem `poorchat.net/i18n` → `{name,values}` (`ban, mute, gift_subscription…`); NOTICE bez znacznika = ogłoszenie | — |

- `status` (pytanie 3) to **tryby nadawcy**, nie stan streamu.
- `shadowban`: klient WWW nie żąda tego CAP i nie ma go w kodzie.
- Do potwierdzenia w podsłuchu w czasie streamu: rzeczywiste ramki ankiety i przypięcia.

### Szczegóły (REA + bezpośredni odczyt bundla)
- **Ankieta:** `closes_at` bywa liczbą (sekundy, a > 1e12 — milisekundy), ciągiem cyfr albo datą ISO. **Zamknięcia nie sygnalizuje żadne pole** —
  klient liczy `closes_at <= teraz + przesunięcie zegara serwera` (przesunięcie ze znacznika `time` przy `001`).
  Wyniki ukryte (`results_visibility: voters_only`): `votes` nie jest liczbą — pokazujemy tylko opcje.
  Tworzenie (moderacja): `+poll={question, options:[{label}], results_visibility, closes_at?}`.
- **Usuwanie wiadomości — dwa tryby `CLEARMESSAGE #k <msgid>`** (sprawdzone w kodzie `CLEAR_MESSAGE`):
  ze znacznikiem `poorchat.net/clear` (`{creator_name,…}`) wiadomość zostaje jako „<usunięta przez X>”;
  bez znacznika znika z listy, a cytujące ją osadzenia tracą treść. W obu trybach odpowiedzi tracą odnośnik, a wiadomość znika z przypiętych.
  W podsłuchu były tylko ramki bez znacznika.
- **`CLEAR #k <nick>`** — wszystkie wiadomości użytkownika oznaczone jako usunięte.
- **`BAN #k :<json|null>`** = `{ttl, expiration_at?, user:{name}}` dotyczy **nas**: `ttl > 0` — wyciszenie na tyle sekund (klient sam je zdejmuje),
  `ttl: null` — ban stały, `null` — zdjęcie. Terminal: pasek stanu „wyciszony do HH:MM” i blokada pola wpisywania.
- **Tryb wolny:** `SLOW #k :<json>` nie jest czytany przez klienta (schemat nieznany). Faktycznie działa tryb kanału `+s <sek>` (5/10/30/60/120)
  i komunikaty i18n `slowon`, `slowoff`, `slowed` z `values.seconds`.
- **`PINMESSAGE #k pin <msgid> :<wiadomość w formacie historii>`** — od razu z pełną treścią, nie trzeba jej szukać w buforze.
- **Tryby kanału** (z ustawień): `M` tylko moderatorzy, `S` tylko subskrybenci, `r` r9k, `c` kolory, `e` osadzenia, `A` załączniki,
  `K` karma, `l`/`P` minimalny poziom dla linków/ankiet, `s` tryb wolny.
- **`EMOTICON #k <akcja> :<json>`** (research 03): `remove` usuwa emotkę kanału po polu `file`, każda inna akcja dodaje lub nadpisuje.

### Test na żywo na `#pancernik3` (2026-12-05, `cache/capture-20261205-2043.log`)
Użytkownik utworzył 3 ankiety i głosował w przeglądarce; podsłuch na tym samym koncie.

| Zdarzenie | Co przyszło |
|---|---|
| Utworzenie | `PRIVMSG #k :<treść, może być pusta>` ze znacznikiem `poorchat.net/poll={question, options[{id,label,votes,is_selected}], total_votes, closes_at, results_visibility}` |
| `voters_only` przed głosem | `votes: null` przy każdej opcji |
| `public` | `votes: 0`, potem liczby |
| Głos (po ok. 4 s) | `POLLSTATE #k <msgid> :<json>` z `is_selected: true` dla naszego konta i liczbami głosów (także przy `voters_only`) |
| Zamknięcie | **nic** — obserwowane 30 s po `closes_at`; klient liczy zamknięcie sam |
| Usunięcie wiadomości z ankietą | samo `CLEARMESSAGE #k <msgid>` od serwera, bez znacznika `poorchat.net/clear` |

- `closes_at` w ramkach to **sekundy uniksowe** (liczba). Formularz WWW pozwala ustawić np. 2 minuty albo kilka tygodni.
- Komenda głosowania (`.pollvote`) nie wraca na kanał — serwer ją pochłania.
- `POLLSTATE` jest per konto (`is_selected`). Nie wiemy, co przy `voters_only` dostają inni — wymaga drugiego konta.
- **Usunięcie własnej wiadomości** wygląda tak samo jak usunięcie przez moderatora (7 ramek na `#pancernik`): bez znacznika.
  Wariantu „usunięta przez X” (`poorchat.net/clear`) nie widzieliśmy ani razu.
- Przypięcia nie da się przetestować — konto nie ma uprawnień. Format znamy tylko z kodu.

### Test wysyłania na `#pancernik3` (2026-12-05, `scripts/irc_send_test.py`, log `cache/sendtest-20261205-210054.log`)
- **`.removemessage <msgid>` działa dla własnych wiadomości** zwykłego użytkownika → `CLEARMESSAGE #k <msgid>` bez znacznika, w ok. 5 ms.
  Ponowne usunięcie tej samej wiadomości jest po cichu ignorowane.
- **`.votemessage 1 <msgid>` na własnej wiadomości** — brak `VOTEMESSAGE` i brak komunikatu błędu (sprawdzone też drugim połączeniem). Serwer zapewne
  nie pozwala oceniać własnych wiadomości, a odmowę przemilcza.
- **Zmiana głosu w ankiecie** (`.pollvote 2 <msgid>` po wcześniejszym głosie na 1) — brak `POLLSTATE`, brak błędu: głosu nie da się zmienić.
- Komendy z kropką (`.pollvote`, `.votemessage`, `.removemessage`) nie wracają jako echo i nie trafiają na kanał.
- **Wniosek dla klienta:** odmowy przychodzą bez odpowiedzi, więc UI nie może czekać na potwierdzenie — po kilku sekundach bez zdarzenia cofa stan
  (np. zaznaczony głos) i pokazuje „serwer nie przyjął”.

### Pytania otwarte po M0
Nie blokują M1; wracamy do nich w podanym etapie.
- Przypięcie na żywo — konto nie ma uprawnień; format z kodu klienta (M5).
- Kiedy `CLEARMESSAGE` ma znacznik `poorchat.net/clear` („usunięta przez X”) — nie wystąpił (M5).
- Co przy ankiecie `voters_only` dostają inni użytkownicy — wymaga drugiego konta (M5).
- Schemat `SLOW` (klient go nie czyta) — tryb wolny obsłużyć przez `MODE +s` i i18n (M5).

## Wpływ na ADR
Brak.
