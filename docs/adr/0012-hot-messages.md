# ADR-0012: Przeglądanie parzących wiadomości (24h)

- **Status:** Accepted (2026-12-16)
- **Data:** 2026-12-15
- **Powiązany research:** [12 — parzące wiadomości](../research/12-hot-messages.md)

## Kontekst
Użytkownicy Poorchata często przeglądają zakładkę „Parzące” — najwyżej oceniane wiadomości z ostatnich 24 godzin (endpoint `GET /api/channels/<id>/messages/hot?range=24&page=<n>`). Wiadomości te zawierają emotki, miniatury obrazków, animacje, cytaty odpowiedzi, spoilery oraz załączniki wideo/audio — dokładnie te same elementy co główny czat, ale ułożone według rankingu głosów zamiast chronologii i stronicowane po 25 sztuk.

Chcemy udostępnić ten widok w `poorterm` bez rozbudowywania kodu renderowania i bez naruszania głównej osi czasu bieżącego kanału.

## Rozważane opcje
1. **Osobny pełnoekranowy tryb `Mode::Hot` współdzielący `ChatView` i `LayoutCache`** — pasek nagłówka (`Parzące 24h · #kanał · strona X/Y (N)`), lista wiadomości renderowana przez istniejący `ChatView` (z osobną `Timeline` i `LayoutCache` w `App::hot`) oraz dolny pasek skrótów. Otwierany komendą `/hot [strona]` lub skrótem `Ctrl+T`.
   - Plusy: pełna obsługa emotek, miniatur, animacji, spoilerów, linków, odtwarzacza i pełnoekranowego podglądu (`Mode::Preview` wraca do `Mode::Hot`); zero zmian w głównej osi czasu (nowe wiadomości z IRC dalej spływają w tle).
   - Minusy: dodatkowy stan `HotView` w `App` i wyczyszczenie ekranu (`terminal.clear()`) przy zmianie trybu/strony, żeby grafiki terminalowe (Kitty/iTerm2/Sixel) nie zostawiały artefaktów.
2. **Wklejenie wyników do głównej osi czasu jako wiadomości systemowe** — prostsze w UI.
   - Plusy: brak nowego trybu.
   - Minusy: zaśmieca historię czatu, psuje sortowanie po czasie, brak wygodnego stronicowania i powrotu na konkretne miejsce na czacie.

## Kryteria decyzji
- Pełna czytelność mediów (emotki, miniatury, animacje, podgląd, linki, spoilery) bez duplikowania logiki `ChatView`.
- Brak ingerencji w główną oś czasu kanału (wiadomości IRC nie giną w trakcie przeglądania parzących).
- Brak kolizji z istniejącymi skrótami i konfiguracją `picker_key`.
- Bezpieczeństwo wątków: zapytanie HTTP w tle, ignorowanie spóźnionych odpowiedzi po zmianie kanału/strony, panika nie blokuje stanu ładowania.

## Decyzja
Zaakceptowana 2026-12-16 po wdrożeniu (PR #2); funkcja działa zgodnie z opisem poniżej.

Propozycja: **opcja 1** — osobny pełnoekranowy tryb `Mode::Hot`:

- **API (`src/api.rs`):** `hot_messages(http, channel_id, range_hours, page, token)` wywołuje `GET /api/channels/<id>/messages/hot?range=24&page=<n>` z opcjonalnym nagłówkiem `Authorization`. Zwraca `HotPage { page, last_page, total, items }`. `HistoryItem` i `Message` dostają opcjonalne pole `score: Option<i32>` (suma `votes[*].vote`, wyłącznie dla `/messages/hot`; zwykła historia ma `None`).
- **Układ (`src/ui/layout.rs`):** przy `score: Some(n)` w wierszu nagłówka wiadomości przed rangą/nickiem wyświetlany jest bilans głosów (`+22` na pomarańczowo, ujemny na czerwono, `0` na szaro). Wiadomości z `score.is_some()` nie są zlewane w kontynuację (`›`), nawet gdy pochodzą od tego samego autora.
- **Otwieranie i skróty (`src/ui/app.rs`):**
  - komenda `/hot` (albo `/hot <strona>`) oraz skrót **`Ctrl+T`** w trybie pisania; jeśli użytkownik ustawił `picker_key = "t"` w `config.toml`, okno kanałów zachowuje pierwszeństwo, a `/hot` nadal działa;
  - wewnątrz widoku: `↑`/`↓` (`k`/`j`) wybór wiadomości, `PgUp`/`PgDn` i `Ctrl+U`/`Ctrl+D` (oraz kółko myszy) przewijanie, `→`/`n`/`]` następna strona, `←`/`b`/`[` poprzednia strona (z powrotem do `last_page`, gdy bieżąca strona jest poza zakresem), `g` odświeżenie, `Enter`/`v` podgląd obrazka (zamknięcie wraca do `Mode::Hot`) lub pierwszy link, `o` / `1`–`9` link w przeglądarce, `p` zewnętrzny odtwarzacz, `s` odsłonięcie spoilera, `Esc`/`q` powrót do czatu (czyści stan `App::hot`).
- **Izolacja i grafika (`src/run.rs`):** zapytanie działa w osobnym wątku (`load_hot_job` z `catch_panic`), spóźnione odpowiedzi dla innego kanału lub strony są ignorowane, zmiana kanału i wyjście z widoku czyszczą `App::hot`. `visible_anim_delay` i `request_visible_images` korzystają z `App::active_rows_and_scroll()`, dzięki czemu obrazki i animacje w widoku parzących ładują się i animują tak samo jak na głównym czacie. Zmiana strony i wejście/wyjście z widoku (`Action::ClearScreen`) wywołują `terminal.clear()`.

## Konsekwencje
- Ułatwia: szybkie nadrobienie najpopularniejszych wiadomości z ostatnich 24h bezpośrednio w terminalu, z zachowaniem pełnej obsługi obrazków, animacji i linków.
- Utrudnia: utrzymanie dwóch widoków opartych na `ChatView` (wspólny helper `active_rows_and_scroll` ogranicza rozjazd); brak jeszcze oddawania głosów i wyboru innego zakresu niż 24h (można dodać później bez zmiany architektury).
- Weryfikacja: pokryte testami jednostkowymi (`api`, `layout`, `app`, `run`); wymaga sprawdzenia na żywym czacie (m.in. zachowania endpointu bez tokenu).
