# 10 — Wzmianki, odpowiedzi do mnie i dźwięk powiadomienia

**Status:** szkielet (nie zakończony: zachowanie klienta WWW nie zostało jeszcze potwierdzone)

## Cel
Ustalić, kiedy klient WWW odtwarza dźwięk powiadomienia (wzmianka mojego nicka, odpowiedź na moją wiadomość) i jak to wykrywa,
żeby poorterm mógł zrobić to samo (dzwonek terminala albo plik dźwiękowy).

## Fakty potwierdzone (z repo)
- Mój nick znany jest po połączeniu: `NetEvent::Ready` ustawia `app.channel.my_nick` (`src/run.rs`). Od 2026-12-11 jest używany do wizualnego wyróżniania własnych wiadomości (podkreślony nick) i wiadomości skierowanych do użytkownika (`is_addressed_to`, `mentions_nick` w `src/ui/layout.rs`, tło `MENTION_BG` w `src/ui/chat_view.rs`), ale bez sygnału dźwiękowego.
- Odpowiedź ma znacznik `reply=<msgid oryginału>` i `replymessage` z polami `id`, `user_id`, `user_name` (research 02). Odpowiedź na moją wiadomość można więc wykryć po `user_id` albo `user_name` autora oryginału.
- Wiadomości mają znacznik `poorchat.net/user-id` (research 01), więc mój `user_id` można odczytać z własnego echa.
- Lista CAP z research 07 nie zawiera niczego o powiadomieniach. `SETTINGS` (research 07) wymienia `hide_blocked_lines, blocked_words, show_emoticons, color_user_names`. Nie wiadomo, czy jest tam ustawienie dźwięku.
- Dźwięk w WWW to zjawisko z przeglądarki, nie z protokołu IRC.

## Pytania otwarte
1. Przy jakich zdarzeniach WWW odtwarza dźwięk: wzmianka mojego nicka, odpowiedź na moją wiadomość, obie, czy każda wiadomość?
2. Jak wykrywa wzmiankę: sama obecność nicka w tekście, bez uwzględniania wielkości liter? Czy z granicami słowa? Czy nick z `@` na początku?
3. Czy wiadomość, którą sam wysłałem z nickiem w treści, też pipczy?
4. Jaki dźwięk: plik dołączony do klienta WWW, czy dźwięk systemowy przeglądarki?
5. Czy dźwięk zależy od tego, czy karta jest aktywna (fokus)?
6. Czy wyciszenie dźwięku jest w `SETTINGS` na koncie, czy lokalnie w przeglądarce? (Jeśli lokalnie, poorterm nie ma czego odczytać z serwera.)

## Metoda badania
- **Źródło WWW (bez wysyłania):** w DevTools na karcie czatu (na zgodę użytkownika) przeszukać źródła pod kątem słów `mention`, `highlight`, `Audio`, `notification`
  i sprawdzić, które żądania sieciowe pobierają plik dźwiękowy. Żadnego wysyłania wiadomości na kanał.
- **Test zdarzenia:** wzmiankę i odpowiedź wysyła **sam użytkownik** albo kontrolowany test na `#pancernik3` za wyraźną zgodą
  (reguła z `CLAUDE.md`: research na koncie tylko do odczytu). Podsłuch: `scripts/irc_capture.py` (tylko odczyt).
- Zapis wyników: zrzut lub nagranie, która ramka i który dźwięk, z godziną.

## Kryterium zakończenia
Odpowiedzi na pytania 1–6 potwierdzone w WWW (z przykładem ramki albo fragmentem kodu), plus decyzja, czy poorterm używa BEL (`\x07`) czy pliku dźwiękowego.
Wtedy można napisać ADR i dopiero potem kod.

## Wyniki
— (brak, bo nie wykonano metody badania)

## Wpływ na ADR
Planowany ADR-0010 „Powiadomienia dźwiękowe” (numery 0007–0009 zajęte: macOS/Linux, animacje, cache i limity). Musi wskazać sposób sygnału (BEL albo plik) i zachowanie przy fokusie.
Bez zaakceptowanego ADR-u nie ma kodu (`CLAUDE.md`).
