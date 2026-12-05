# 07 — Ankiety, przypięte, status, moderacja

**Status:** w toku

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

## Wpływ na ADR
Brak.
