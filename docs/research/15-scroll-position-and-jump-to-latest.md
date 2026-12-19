# Research 15: Wskaźnik pozycji w czacie i szybki powrót na najnowsze (`←←`)

- **Status:** zakończony
- **Etap:** M1 (wygoda przewijania i trybu wyboru)
- **Powiązany ADR:** [ADR-0016](../adr/0016-scroll-indicator-and-jump-to-latest.md)

## Cel
Ustalić, dlaczego użytkownik „gubi się” w historii czatu (nie wie, że nie patrzy na najnowsze wiadomości), oraz jak dać mu szybki powrót na dół i do pisania jednym gestem z klawiatury.

## Fakty potwierdzone
- **Model przewijania (`src/ui/chat_view.rs`):** `Scroll::Bottom` przykleja widok do końca, `Scroll::Anchored { msg_id, row_offset }` trzyma widok na wiadomości. Nowe wiadomości nie przesuwają widoku zakotwiczonego (zgodnie ze specyfikacją v1).
- **Tryb wyboru (`src/ui/app.rs`, `select_key`):** `↑`/`k` przesuwa zaznaczenie i przez `ensure_selected_visible` kotwiczy widok na zaznaczonej wiadomości. `←` i `Esc` przełączają na `Mode::Normal` (pisanie), ale **nie** przewijają widoku z powrotem — po wyjściu z trybu wyboru widok zostaje tam, gdzie było zaznaczenie.
- **Odpowiedź (`normal_key`):** `→`/`r` w trybie wyboru ustawia `reply_to` i przechodzi do pisania; `←` w pustym polu odpowiedzi wraca do zaznaczenia (`back_to_select`). Typowa ścieżka: wybór → `→` odpowiedź → `←` wybór → `←` pisanie.
- **Jedyny dotychczasowy sygnał:** licznik `↓ N nowych` w pasku stanu (`App::status_line`) rośnie tylko, gdy przychodzi wiadomość przy widoku przewiniętym. Samo przewinięcie w górę (albo wyjście z trybu wyboru na starej wiadomości) nie daje żadnego znaku, że widok nie jest na dole. Licznik jest też w szarym pasku razem z resztą tekstu, łatwo go przeoczyć.
- **„Na dole” wizualnie:** `Scroll::Anchored` może pokazywać ostatni wiersz (np. krótka historia). Wiarygodny warunek to `visible_range(scroll, rows, height).end >= rows.len()` — ostatni wiersz układu jest widoczny.
- **Klawisze w terminalu:** `crossterm` zgłasza zwykłe `←` jako `KeyEventKind::Press` (bez rozszerzeń klawiatury nie ma osobnych zdarzeń `Repeat`). Podwójne naciśnięcie trzeba więc rozpoznać po czasie między dwoma zdarzeniami `Press` (`Instant` jest już przekazywany do `App::on_key`).
- **Konflikt z edycją tekstu:** w niepustym polu `←` przesuwa kursor; szybkie `←←` jest tam naturalnym gestem edycji i nie może resetować widoku. Bezpieczne „uzbrojenie” gestu daje tylko `←`, które kursora nie przesuwa: wyjście z trybu wyboru albo `←` przy pustym polu (w tym powrót z odpowiedzi do zaznaczenia).
- **Widok parzących (`Mode::Hot`):** `←` zmienia tam stronę wyników, ma własne przewijanie i pełnoekranowy pasek — gest i wskaźnik dotyczą tylko czatu kanału.

## Pytania otwarte
- Czy próg 400 ms jest wygodny na żywo (powtarzanie klawisza w terminalu startuje zwykle po 250–600 ms, więc przytrzymanie `←` w trybie wyboru też zadziała jak `←←` — to akceptowalne, bo kończy się w tym samym miejscu: na dole i w trybie pisania).

## Metoda badania
Analiza kodu `src/ui/app.rs` (`on_key`, `normal_key`, `select_key`, `back_to_select`, `status_line`), `src/ui/chat_view.rs` (`Scroll`, `visible_range`, `scroll_by`, `scroll_to_msg`), `src/ui/mod.rs` (`draw`, pasek stanu) i `src/run.rs` (obsługa zdarzeń klawiatury), oraz zgłoszenie użytkownika z 2026-12-19.

## Kryterium zakończenia
Znana przyczyna „gubienia się” i warunek „na dole”, oraz sposób rozpoznania `←←` bez kolizji z edycją tekstu i trybem parzących. **Spełnione.**

## Wpływ na ADR
Podstawa dla [ADR-0016: Wskaźnik pozycji w czacie i powrót na najnowsze przez `←←`](../adr/0016-scroll-indicator-and-jump-to-latest.md).
