# 07 — Ankiety, przypięte, status, moderacja

**Status:** szkielet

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
_Puste._

## Wpływ na ADR
Brak.
