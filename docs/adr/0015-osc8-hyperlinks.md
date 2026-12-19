# ADR-0015: Klikalne wielowierszowe linki przez OSC 8

- **Status:** Accepted (2026-12-19)
- **Data:** 2026-12-17
- **Powiązany research:** [14 — klikalne wielowierszowe linki (OSC 8)](../research/14-osc8-hyperlinks.md)

## Kontekst
Gdy długi link w czacie zawija się na kilka wierszy (z wcięciem `INDENT = 6`), `ratatui` rysuje każdy wiersz osobno. Emulator terminala (np. KDE Konsole na Fedorze) widzi wtedy kilka oddzielnych linii zamiast jednego zawiniętego wiersza i przy `Ctrl+Click` ucina adres na końcu pierwszej linii. Z klawiatury (`↑` → `o` / `1`–`9`) link otwiera się w całości, ale kliknięcie myszą w terminalu otwiera ucięty adres.

## Rozważane opcje
1. **Nakładka hiperłączy OSC 8 po `terminal.draw` wewnątrz DEC Mode 2026.**
   - `layout` emituje `RowSpan::Link { x, text, style, url, id }`, gdzie wszystkie zawinięte segmenty jednego linku dzielą wspólne `id` i pełny `url`.
   - `ChatView::render` zwraca listę widocznych `Osc8Link`, `ui::draw` odrzuca segmenty przykryte popupami (`Mode::Channels`, lista `Tab`), a `event_loop` w `src/run.rs` nadpisuje je sekwencjami `ESC ] 8 ; id=… ; URL ESC \ … ESC ] 8 ; ; ESC \` przed `EndSynchronizedUpdate` i przywraca kursor.
   - Plusy: brak migotania (DEC 2026), pełny URL w jednym kliknięciu nawet przy zawinięciu z wcięciem, brak zmian w logice diffowania bufora `ratatui`, bez wpływu na tryb bez myszy (`mouse = false` nadal pozwala normalnie zaznaczać tekst).
   - Minusy: dodatkowy krok zapisu na `stdout` po `terminal.draw`; w Konsole użytkownik musi mieć włączoną opcję profilu `AllowEscapedLinks=true`.
2. **Przechwytywanie kliknięć myszą w `poorterm` (`MouseEventKind::Down`).**
   - Plusy: działa bez wsparcia OSC 8 w terminalu.
   - Minusy: wymagałoby domyślnego `EnableMouseCapture`, co blokuje normalne zaznaczanie tekstu w terminalu (świadomie wyłączone domyślnie w `config.rs`).
3. **Brak zmian — używać wyłącznie skrótów `o` / `1`–`9`.**
   - Minusy: naturalne `Ctrl+Click` / `Cmd+Click` na linku nadal otwiera ucięty URL.

## Kryteria decyzji
- Kliknięcie dowolnego fragmentu zawiniętego linku w Konsole (i innych terminalach wspierających OSC 8) otwiera pełny adres.
- Brak możliwości wstrzyknięcia sekwencji sterujących ESC/BEL/C1 do parametrów OSC 8 z treści czatu.
- Ukryty spoiler z linkiem nigdy nie trafia do OSC 8 przed odsłonięciem (`s`).
- Brak regresji zaznaczania tekstu przy `mouse = false` i brak przebić pod otwartymi popupami.

## Decyzja
Wybrano **opcję 1** — nakładka OSC 8 z grupowaniem po `id`:

- **Układ (`src/ui/layout.rs`):** dodane `Piece::Link` i `RowSpan::Link { x, text, style, url, id }`, gdzie `id = format!("pt-{msg_index}-{link_idx}")` łączy wszystkie zawinięte części jednego linku w jedną całość. Ukryte spoilery (`style.spoiler && !m.spoiler_revealed`) zostają zwykłym `RowSpan::Text` z maską `█`, bez emitowania `RowSpan::Link`.
- **Bezpieczeństwo URI (`src/ui/chat_view.rs`):** `encode_osc8_url` wymaga przejścia przez `opener::validate_url` (`http(s)://`, odrzuca spacje oraz znaki sterujące C0/DEL/C1), koduje procentowo bajty `>= 0x7F` i odrzuca adresy dłuższe niż `MAX_OSC8_URL_BYTES` (`2048` B). `write_osc8_links` waliduje `id` (tylko `[A-Za-z0-9_-]`, ≤ 64 B), odrzuca znaki sterujące w `text`, zachowuje podstawowy styl SGR linku i po wypisaniu wszystkich segmentów przywraca kursor na pozycję z `DrawOutput::cursor`.
- **Widok i popupy (`src/ui/mod.rs`, `src/run.rs`):** `ui::draw` zwraca `DrawOutput { links, cursor }`, działa zarówno w głównym czacie, jak i w `Mode::Hot`, oraz usuwa linki kolidujące z prostokątami popupów (`render_completion_popup`, `render_channel_picker`). Wypisanie OSC 8 w `src/run.rs` odbywa się po `terminal.draw(...)` wewnątrz istniejącego `BeginSynchronizedUpdate` / `EndSynchronizedUpdate`.

## Konsekwencje
- Ułatwia: klikanie długich linków zawiniętych na kilka wierszy w Konsole, Kitty, Ghostty, WezTerm, iTerm2, foot i Windows Terminal — zarówno na czacie, jak i w widoku parzących 24h.
- Utrudnia: wymaga jednorazowego włączenia `AllowEscapedLinks` w profilu KDE Konsole, jeśli domyślny profil ma tę opcję wyłączoną. W terminalach bez wsparcia OSC 8 (w tym `Terminal.app` na macOS) nieznana sekwencja `OSC 8 ... ST` jest ignorowana zgodnie z ECMA-48 — zostaje zwykły podkreślony tekst i skróty `o` / `1`–`9`.
- Weryfikacja: pokryte testami jednostkowymi (`layout`, `chat_view`, `ui::mod`); wymaga sprawdzenia na żywo w KDE Konsole na Fedorze (oraz w `Terminal.app`).
