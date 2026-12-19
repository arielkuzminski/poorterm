# Research 14: Klikalne wielowierszowe linki (OSC 8 w Konsole)

- **Status:** zakończony
- **Etap:** M4 / M4.5 (poprawka klikania linków zawiniętych na kilka wierszy)
- **Powiązany ADR:** [ADR-0015](../adr/0015-osc8-hyperlinks.md)

## Cel
Ustalić, dlaczego długie linki zawinięte w `poorterm` na kilka wierszy są ucinane po kliknięciu w terminalu (szczególnie w **KDE Konsole** na Fedorze) oraz jak zachować pełny adres przy zachowaniu bezpieczeństwa terminala.

## Fakty potwierdzone
- **Dlaczego link się ucina przy kliknięciu (Konsole / inne terminale):**
  - `urls_in_text` (`src/text.rs`) parsuje pełny adres bez ucinania, więc otwarcie linku z klawiatury w trybie wyboru (`o` / `1`–`9`) zawsze dostaje cały URL.
  - Natomiast podczas rysowania w TUI `Wrap::put_word` (`src/ui/layout.rs`) dzieli długi URL na osobne `VisualRow` z wcięciem `INDENT = 6` kolumn w każdym kolejnym wierszu, a `ratatui` pozycjonuje kursor jawnie dla każdej linii.
  - Dla emulatora terminala (Konsole) nie jest to jeden wiersz zawinięty miękkim łamaniem (soft-wrap), tylko osobne wiersze rozdzielone spacjami wcięcia. Wbudowany detektor regex terminala dopasowuje wyłącznie fragment z pierwszej linii (np. `https://botland.com.pl/moduly-i-`, bez końcowego `-` → `https://botland.com.pl/moduly-i`).
- **Standard OSC 8 i grupowanie wielowierszowe (`id=`):**
  - Specyfikacja OSC 8 (`ESC ] 8 ; params ; URI ESC \ <tekst> ESC ] 8 ; ; ESC \`) pozwala podać jawny cel URI niezależnie od tekstu na ekranie oraz parametr `id=<wartość>`.
  - Każdy zawinięty fragment niesie pełny `URI`, więc `Ctrl+Click` w dowolny fragment otwiera cały adres niezależnie od emulatora. Wspólne `id` pozwala terminalom, które je obsługują (wg specyfikacji m.in. Kitty, Ghostty, WezTerm, iTerm2, foot, Windows Terminal), traktować wszystkie wiersze jako jedno hiperłącze (wspólne podświetlenie przy najechaniu). Czy **Konsole** grupuje fragmenty po `id`, czy podświetla każdy osobno, nie zostało sprawdzone na żywo — na otwierany adres to nie wpływa.
- **Konfiguracja Konsole:**
  - W Konsole obsługa hiperłączy z sekwencji escape zależy od ustawienia profilu `AllowEscapedLinks=true` (*Edytuj bieżący profil → Mysz → Różne → Zezwalaj na sekwencje ucieczki dla łączy*).
- **Ograniczenia `ratatui` 0.30 i bezpieczeństwo:**
  - `ratatui::buffer::Cell` nie ma osobnego pola na hiperłącze (wstrzyknięcie sekwencji escape do `symbol` zepsułoby pomiar szerokości komórek i diffowanie bufora).
  - Bezpieczne nakładanie OSC 8 musi: (1) odbywać się po `terminal.draw(...)` wewnątrz istniejącego bloku `BeginSynchronizedUpdate` / `EndSynchronizedUpdate`, (2) pomijać komórki przykryte popupami (`Mode::Channels`, lista podpowiedzi `Tab`), (3) wykluczać zamaskowane spoilery (`\x0314,14…\x03`), (4) walidować schemat (`opener::validate_url`), kodować bajty `< 0x21` i `>= 0x7F` do `%XX` (brak wstrzyknięcia `ESC`/`BEL`/C1) i ograniczać długość URI (2048 B).

## Pytania otwarte
- Potwierdzenie na żywo w Konsole na Fedorze (z włączonym `AllowEscapedLinks=true`), czy zawinięte linki w trybie czatu i `/hot` otwierają pełny adres przy `Ctrl+Click`.

## Metoda badania
Analiza kodu `src/text.rs`, `src/ui/layout.rs`, `src/ui/chat_view.rs`, `src/ui/mod.rs` i `src/run.rs` oraz specyfikacji OSC 8 / implementacji hiperłączy w KDE Konsole.

## Kryterium zakończenia
Potwierdzona przyczyna ucinania zawiniętych linków oraz bezpieczny sposób przekazania pełnego URL-a do terminala bez naruszania diffowania bufora `ratatui`. **Spełnione.**

## Wyniki
- `RowSpan::Link` i `Piece::Link` w `src/ui/layout.rs` zachowują pełny `url` i wspólne `id` per link w wiadomości podczas zawijania wierszy (ukryte spoilery zostają jako `RowSpan::Text` bez URL-a).
- `ChatView::render` zbiera widoczne segmenty `Osc8Link`, `ui::draw` odfiltrowuje te przykryte popupami, a pętla w `src/run.rs` wypisuje sekwencje OSC 8 wewnątrz DEC Mode 2026 i przywraca kursor.

## Wpływ na ADR
Podstawa dla [ADR-0015: Klikalne wielowierszowe linki przez OSC 8](../adr/0015-osc8-hyperlinks.md).
