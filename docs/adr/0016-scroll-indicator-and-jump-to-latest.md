# ADR-0016: Wskaźnik pozycji w czacie i powrót na najnowsze przez `←←`

- **Status:** Accepted (2026-12-19)
- **Data:** 2026-12-19
- **Powiązany research:** [15 — wskaźnik pozycji i szybki powrót na najnowsze](../research/15-scroll-position-and-jump-to-latest.md)

## Kontekst
Użytkownik chodzi po wiadomościach (tryb wyboru, odpowiedzi, `PgUp`) i po powrocie do pisania nie wie, że widok nie jest na najnowszych wiadomościach: `←`/`Esc` wychodzą z trybu wyboru bez przewinięcia, a jedyny sygnał (`↓ N nowych` w szarym pasku stanu) pojawia się dopiero przy nowej wiadomości. Zgłoszenie użytkownika (2026-12-19) prosi o lekki wizualny wskaźnik pozycji oraz o gest „reset”: szybkie dwukrotne `←` przenosi na najświeższe wiadomości i do trybu pisania.

## Rozważane opcje
1. **Znacznik w pasku stanu (prawa strona) + `←←` w czacie.**
   - Gdy ostatni wiersz czatu nie jest widoczny, pasek stanu kończy się wyraźnym znacznikiem w innym kolorze: `↑ wyżej w historii · ←← na dół` albo `↓ N nowych · ←← na dół`. Licznik `↓ N nowych` przenosi się z tekstu paska do znacznika.
   - Plusy: nie zasłania treści czatu ani obrazków, jest tuż nad polem pisania (tam, gdzie patrzy piszący), sam podpowiada gest; brak kolizji z nakładką OSC 8 (ADR-0015).
   - Minusy: przy bardzo wąskim oknie znacznik może przykryć koniec tekstu statusu.
2. **Znacznik w prawym dolnym rogu obszaru czatu.**
   - Plusy: bardziej „w polu widzenia” treści.
   - Minusy: zasłania fragment ostatniego wiersza (w tym zaznaczoną wiadomość, linki OSC 8 i komórki obrazków Sixel/Kitty).
3. **Wskaźnik „jesteś na dole” zamiast „nie jesteś na dole”.**
   - Minusy: stały element widoczny niemal cały czas (szum); informacja potrzebna jest tylko w stanie wyjątkowym.

## Kryteria decyzji
- Użytkownik od razu widzi, że nie jest na najnowszych wiadomościach, a znacznik znika po powrocie na dół.
- `←←` (dwa naciśnięcia w odstępie ≤ 400 ms) z trybu wyboru, z pustego pola i z pustej odpowiedzi kończy w trybie pisania na najnowszych wiadomościach, bez odpowiedzi.
- Szybkie `←←` przy edycji niepustego tekstu nadal tylko przesuwa kursor; tekst w polu nigdy nie jest kasowany.
- Brak zmian w widoku parzących (`←` = poprzednia strona) i w podglądzie.

## Decyzja
**Opcja 1.**

- **Wskaźnik (`src/ui/mod.rs`):** `ui::draw` liczy `at_latest = visible_range(scroll, rows, chat.height).end >= rows.len()`. Gdy `false`, po prawej stronie paska stanu rysowany jest znacznik `latest_chip` (jasny tekst na stonowanym niebieskim tle). `App::status_line` nie zawiera już `↓ N nowych` — licznik jest w znaczniku.
- **Gest (`src/ui/app.rs`):** pole `App::last_left` i stała `DOUBLE_LEFT_WINDOW = 400 ms`. W `on_key`, w trybach `Normal` i `Select`, zwykłe `←` (bez Ctrl/Alt/Shift) uzbraja gest tylko wtedy, gdy nie przesuwa kursora: w trybie wyboru albo przy pustym polu. Kolejne `←` w oknie 400 ms woła `App::jump_to_latest` (tryb `Normal`, `reply_to = None`, zamknięta lista podpowiedzi, `Scroll::Bottom`, wyzerowany licznik nowych; tekst w polu zostaje). Każdy inny klawisz rozbraja gest.

## Konsekwencje
- Ułatwia: szybki powrót do rozmowy po przeglądaniu historii i odpowiedziach; pozycja widoku jest zawsze widoczna.
- Utrudnia: przytrzymanie `←` w trybie wyboru zadziała jak `←←` (powtarzanie klawisza) — kończy się w tym samym miejscu co zwykłe wyjście, plus przewinięcie na dół.
- Trzeba: zaktualizować tutorial (sekcje 4, 7, 8, 12) i tabelę klawiszy w `README.md`; sprawdzić próg 400 ms na żywo.
