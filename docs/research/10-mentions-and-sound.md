# 10 — Wzmianki, odpowiedzi do mnie i dźwięk powiadomienia

**Status:** w toku (analiza statyczna kodu klienta WWW wykonana 2026-12-12; potwierdzenie na żywo jeszcze nie)

## Cel
Ustalić, kiedy klient WWW odtwarza dźwięk powiadomienia (wzmianka mojego nicka, odpowiedź na moją wiadomość) i jak to wykrywa,
żeby poorterm mógł zrobić to samo (dzwonek terminala albo syntetyczny dźwięk).

## Fakty potwierdzone (z repo)
- Mój nick znany jest po połączeniu: `NetEvent::Ready` ustawia `app.channel.my_nick` (`src/run.rs`). Od 2026-12-11 jest używany do wizualnego wyróżniania własnych wiadomości (podkreślony nick) i wiadomości skierowanych do użytkownika (`is_addressed_to`, `mentions_nick` w `src/ui/layout.rs`, tło `MENTION_BG` w `src/ui/chat_view.rs`), ale bez sygnału dźwiękowego.
- Odpowiedź ma znacznik `reply=<msgid oryginału>` i `replymessage` z polami `id`, `user_id`, `user_name` (research 02).
- Wiadomości mają znacznik `poorchat.net/user-id` (research 01).
- `SETTINGS` (research 07) wymienia `hide_blocked_lines, blocked_words, show_emoticons, color_user_names`. Z analizy klienta WWW wynika, że wysyła on także `sounds`, `vibration` i `custom_highlight` (patrz niżej).

## Fakty potwierdzone (z kodu klienta WWW, bez wysyłania wiadomości)
Źródło: publiczny bundle `https://poorchat.net/js/app.8c98a135.js` (nazwa pliku z hashem z `/channels/pancernik`; przy nowym wdrożeniu hash się zmieni). Analiza czysto odczytowa: `curl` + wyszukiwanie w tekście. Offsety podane w bajtach pliku.

**Ścieżka przychodzącej wiadomości** (handler ok. offsetu 495 700):
- Wiadomość od innej osoby, gdy użytkownik jest zalogowany (`authenticated && from.name != nick`).
- `v` = wzmianka nicka **lub** `reply.from.name == nick` (odpowiedź na moją wiadomość).
- `_` = dopasowanie słów z ustawienia `custom_highlight` (lista po przecinkach).
- Wiadomość jest wyróżniana (`is_highlighted`), gdy `v || _ || kanał nie zaczyna się od #` (czyli każda wiadomość prywatna).
- **Dźwięk** (tylko gdy `settings.sounds` włączone):
  - jeśli (kanał `#` i `!v`) **lub** dźwięk `highlight` wyłączony → odtwarza `custom_highlight`, ale tylko gdy `_` i ten dźwięk włączony;
  - w przeciwnym razie → odtwarza `highlight`.
  - Praktycznie: wzmianka/odpowiedź/PW → dźwięk `highlight`; sama wiadomość z własnym słowem na kanale → dźwięk `custom_highlight`; zwykła wiadomość na kanale → cisza.
- **Wibracja** (`settings.vibration`): `navigator.vibrate(200)`, tylko w przeglądarkach mobilnych.
- Licznik nieprzeczytanych +1 tylko gdy to nie jest aktywny kanał.
- **Brak sprawdzenia fokusu karty.** `document.hasFocus()` jest zapisywane do store (`SET_FOCUS`, co 100 ms), ale czyta je tylko UI (paski po najechaniu). Ścieżka dźwięku go nie sprawdza.
- **Własne wiadomości nie dzwonią** (warunek `from.name != nick`).
- **Dopasowanie wzmianki** (`Ls`, ok. offsetu 197 500): `new RegExp("\\b(nick)\\b","gi")`. Granice słów są ASCII (bez flagi `u`), wielkość liter jest ignorowana, `@nick` pasuje (`@` nie jest znakiem słowa). Pomijane są dopasowania będące nazwą emotki. **Adresy URL nie są wykluczane** (inaczej niż w poorterm: `mentions_nick` ignoruje URL-e).
- **Słowa zablokowane** (`blocked_words`): gdy `hide_blocked_lines` wyłączone, wiadomość jest tylko oznaczona jako ukryta, a przepływ dalej dochodzi do dźwięku. Oznacza to, że zablokowana wiadomość może zabrzmieć (niuans do decyzji).

**Dźwięki i ustawienia:**
- Dźwięk domyślny to plik `/blop.mp3` z serwera, głośność 0.5 (nie dźwięk systemowy przeglądarki).
- Użytkownik może wgrać własny plik (limit 1 MiB) dla każdego z dwóch typów (`highlight`, `custom_highlight`). Plik trzymany jest lokalnie w IndexedDB przeglądarki (baza `poorchat-sounds`).
- Ustawienia zapisywane na koncie komendą `SETTINGS :{json}`: `sounds` (domyślnie 1), `vibration` (0), `custom_highlight` (""), `blocked_words`. Włącznik dźwięku jest więc **per konto**, po stronie serwera.
- Włączenie i nazwa pliku per typ dźwięku (klucz `sound_settings`) są **lokalne** w przeglądarce (najpewniej `localStorage`; to wnioskowane z nazwy wrappera, nie potwierdzone).

## Odpowiedzi na pytania otwarte (stan)
1. **Zdarzenia:** wzmianka nicka i odpowiedź na moją wiadomość → dźwięk `highlight`; wiadomość prywatna od kogoś → `highlight`; własne słowo z `custom_highlight` na kanale → dźwięk `custom_highlight`. Zwykła wiadomość na kanale → brak dźwięku. *(z kodu)*
2. **Wykrywanie:** bez rozróżniania wielkości liter, z granicami słowa (ASCII), `@nick` działa, URL-e nie są wykluczane. *(z kodu)*
3. **Własne wiadomości:** nie pipczą. *(z kodu)*
4. **Dźwięk:** plik `/blop.mp3` z serwera, opcjonalnie własny plik z przeglądarki. *(z kodu)*
5. **Fokus:** nie wpływa na dźwięk. *(z kodu; do potwierdzenia testem)*
6. **Wyciszenie:** włącznik `sounds` na koncie (`SETTINGS`), wybór pliku i włączenie per typ lokalnie w przeglądarce. *(z kodu)*

## Pytania nadal otwarte (wymagają obserwacji na żywo)
- Czy `SETTINGS` z `sounds` faktycznie przychodzi do klienta po połączeniu (sprawdzenie ramki przy logowaniu, read-only).
- Czy dźwięk rzeczywiście gra przy aktywnej karcie (test zdarzenia, research 10 kryterium).
- Czy pytanie o adresy URL: czy wzmianka w linku (`https://x.pl/Nick`) pipczy w WWW (to rozstrzyga, czy poorterm ma być zgodny z WWW, czy z własnym `mentions_nick`).

## Metoda badania
- **Źródło WWW (bez wysyłania):** wykonane statycznie na publicznym bundle (patrz wyżej). Pozostałe: DevTools na karcie czatu, na zgodę użytkownika.
- **Test zdarzenia:** wzmiankę i odpowiedź wysyła **sam użytkownik** albo kontrolowany test na `#pancernik3` za wyraźną zgodą
  (reguła z `CLAUDE.md`: research na koncie tylko do odczytu). Podsłuch: `scripts/irc_capture.py` (tylko odczyt).
- Zapis wyników: zrzut lub nagranie, która ramka i który dźwięk, z godziną.

## Kryterium zakończenia
Pytania 1–6 potwierdzone (dziś: z kodu, do potwierdzenia testem zdarzenia), plus decyzja, czy poorterm używa BEL (`\x07`) czy syntetycznego dźwięku.
Wtedy można napisać ADR i dopiero potem kod.

## Wyniki
- 2026-12-12: analiza statyczna bundle WWW (powyżej). Zero wiadomości wysłanych, zero zmian na koncie.
- 2026-12-12, 02:54 (czas lokalny): **odpowiedź do mnie → dźwięk w WWW potwierdzony** (obserwacja użytkownika). Zdarzenie: wiadomość od bota `Pancernik` z `reply=` na moją wiadomość (log `cache/capture-20261212-0251.log`, 01:54:16 UTC, nick `hej` w logu IRC). Nie wiadomo, czy karta była aktywna: do ustalenia przy następnym teście.
  - Uwaga: nadawcą był bot właściciela kanału (potwierdzone przez `Trolita`, administratora `#pancernik3`), a nie zwykły użytkownik. Wiadomość zawierała odpowiedź, nie wzmiankę nicka.
- 2026-12-12, po 01:57 UTC (czas lokalny, bez wpisu w logu): **wzmianka i odpowiedź od człowieka pipczą w WWW** (obserwacja użytkownika, do potwierdzenia wpisem w logu). Zgodne z kodem (`v` = wzmianka lub odpowiedź do mnie).
- 2026-12-12, późniejszy wieczór (obserwacja użytkownika, kanał `#pancernik`, bez wpisu w logu, godzina i stan karty nieznane): **wzmianka `@Wotan91` od człowieka (ekslibris) pipnęła w WWW**. Potwierdza wynik z 01:57 na innym kanale.
- 2026-12-12 (obserwacja użytkownika): **własna wzmianka (`@Wotan91` od Wotan91) nie pipczy**. Zgodne z kodem (`from.name != nick`), odpowiada na pytanie 3.
- Otwarte do zamknięcia notatki: (a) wzmianka nicka od człowieka (test z `Trolitem`, sprawdzić godzinę w logu i w WWW), (b) czy karta w tle też pipnie, (c) czy serwer wysyła `SETTINGS` z `sounds` (w logu z 01:51 UTC na razie brak tej linii).

## Wpływ na ADR
Planowany ADR-0010 „Powiadomienia dźwiękowe” (numery 0007–0009 zajęte: macOS/Linux, animacje, cache i limity). Musi wskazać:
- sposób sygnału: BEL (`\x07`) albo syntetyczny dźwięk generowany w kodzie (bez pliku audio);
- zakres zdarzeń: wzmianka i odpowiedź (jak WWW), wiadomość prywatna, własne słowa;
- zachowanie przy fokusie (WWW: brak sprawdzenia, czyli dźwięk zawsze);
- zgodność z ustawieniem `sounds` na koncie (odczyt z `SETTINGS`, jeśli potwierdzony).

Bez zaakceptowanego ADR-u nie ma kodu (`CLAUDE.md`).
