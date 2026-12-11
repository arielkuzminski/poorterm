# ADR-0007: Wsparcie dla macOS i natywnego Linuksa

- **Status:** Accepted (2026-12-11)
- **Data:** 2026-12-11
- **Aktualizacja:** 2026-12-11 (decyzja zaakceptowana przez właściciela repo)
- **Powiązany research:** [08 — grafika w terminalu](../research/08-terminal-graphics.md), [03 — emotki](../research/03-emotes.md), [ADR-0003](0003-terminal-image-protocol.md), [ADR-0004](0004-video-and-stream-handling.md)

## Kontekst
Pierwotnym środowiskiem docelowym poorterm był wyłącznie WSL2 + Windows Terminal 1.25 (Sixel), co zapisały [ADR-0003](0003-terminal-image-protocol.md) i [ADR-0004](0004-video-and-stream-handling.md) („zwykły Linux poza zakresem, ale moduł `opener` powinien to umożliwiać”).

Stos zależności (`ratatui`, `ratatui-image`, `crossterm`, `image`, `rustls`, `ureq`, `rpassword`) kompiluje się natywnie na macOS i Linuksie bez zewnętrznych bibliotek C, a katalogi XDG i prawa `700`/`600` działają tam od razu. Barierami były trzy grupy założeń specyficznych dla WSL/Windows Terminal.

### Otwieranie linków
Na sztywno wywoływane `rundll32.exe` / `explorer.exe` nie istnieją na macOS ani natywnym Linuksie. Ponadto `xdg-open` i przeglądarki potrafią wypisywać ostrzeżenia na `stderr` (psując ekran TUI), a nieodebrany proces potomny zostaje zombie.

### Protokoły graficzne i HiDPI
- Popularne terminale macOS/Linux (Ghostty, Kitty, WezTerm, iTerm2) używają protokołów **Kitty** lub **iTerm2** zamiast Sixel, a `Terminal.app` i część terminali VTE/Alacritty nie mają żadnego protokołu obrazkowego — wymuszany Sixel zalewał je surowymi sekwencjami.
- Na ekranach Retina / HiDPI komórki mają często `16×32` lub `20×40` px, więc stały limit wysokości emotki spłaszczał ją do mniej niż połowy wiersza.

### Skróty klawiszowe i mysz
Na macOS `Ctrl+↑` przejmuje Mission Control, a MacBooki nie mają `PageUp`/`PageDown`/`Home`/`End`. Przechwytywanie myszy daje przewijanie, ale blokuje zwykłe zaznaczanie tekstu.

## Rozważane opcje
1. **Pozostać wyłącznie przy WSL2 + Windows Terminal.**
   - Plusy: zero zmian, brak potrzeby weryfikacji Kitty/iTerm2.
   - Minusy: użytkownicy macOS i Linuksa nie otwierają linków, dostają krzaki w terminalach bez grafiki i mikroskopijne emotki na Retinie, mimo że binarka się kompiluje.
2. **Wieloplatformowe wsparcie w jednym kodzie, bez dodatkowych zależności.**
   - Otwieranie linków przez `std::process::Command` zależnie od systemu (WSL wykrywany), wyciszone `stdio`.
   - Automatyczne wykrywanie protokołu graficznego (Kitty, iTerm2, Sixel), bezpieczny fallback do półbloków i jawne nadpisanie (`--protocol`, `config.protocol`).
   - Skalowanie emotek pod HiDPI/Retina.
   - Dodatkowe skróty niekonfliktujące z istniejącymi i opcjonalna mysz, domyślnie wyłączona.
   - Plusy: zero nowych crate'ów, brak regresji dla WSL2 + Windows Terminal, przewidywalny fallback.
   - Minusy: wymaga testów ręcznych na żywych terminalach macOS/Linux.
3. **Zewnętrzna biblioteka (`open` crate) i konfiguracja per OS.**
   - Plusy: gotowa logika otwierania linków.
   - Minusy: zbędna zależność do czegoś, co zajmuje ~40 linii w `std::process::Command`.

## Kryteria decyzji
- Brak regresji na WSL2 + Windows Terminal 1.25 (Sixel, `rundll32.exe`, istniejące skróty).
- Brak dodatkowych zależności systemowych i nowych crate'ów (po poprawkach z code review dodano tylko `libc` pod `cfg(unix)`, do odczytu odpowiedzi terminala z limitem czasu, oraz `unicode-segmentation`; oba były już w `Cargo.lock`, zob. [ADR-0009](0009-cache-and-resource-limits.md)).
- Bezpieczny fallback bez śmieci na ekranie w terminalach bez grafiki.
- Zachowanie zwykłego zaznaczania tekstu w konfiguracji domyślnej.

## Decyzja
**Decyzja (zaakceptowana przez właściciela repo 2026-12-11):** opcja 2, w trzech częściach.

### Otwieranie linków
Wieloplatformowy `opener` oparty o `std`: `open` (macOS), `xdg-open` z zapasem `$BROWSER` (natywny Linux), `rundll32.exe` / `explorer.exe` (Windows i WSL). Wyjście procesu jest wyciszone, a proces odbierany.

### Protokoły graficzne i HiDPI
Protokół jest wykrywany automatycznie; poza Sixelem akceptowane są Kitty i iTerm2. Gdy terminal nie obsługuje żadnego protokołu graficznego, klient używa półbloków, a emotki wyświetla jako tekst (zgodnie z projektem v1). Wymuszenie: `--protocol` / `config.protocol`. Dla komórek HiDPI klient pobiera wariant emotek `/2x` ([research 03](../research/03-emotes.md)).

### Skróty klawiszowe i mysz
Dodatkowe skróty niekonfliktujące z istniejącymi (`Alt+↑`, `Ctrl+U`/`Ctrl+D`, `Ctrl+A`/`Ctrl+E`, `j`/`k` w trybie wyboru). Obsługa myszy jest **domyślnie wyłączona** (`mouse = false`), a po włączeniu czyszczona także przy panice.

Szczegóły implementacyjne (wykrywanie iTerm2 i skali Retina, wykrywanie WSL, HiDPI): [research 08](../research/08-terminal-graphics.md#wsparcie-macos-i-linuksa--szczegóły-implementacji-adr-0007).

## Konsekwencje
- **Rozszerza decyzje wcześniejszych ADR (ich status pozostaje Accepted):**
  - [ADR-0003](0003-terminal-image-protocol.md): wybór „Sixel z automatycznym wykryciem i fallbackiem półblokami” obejmuje teraz także Kitty i iTerm2 oraz jawne `--protocol`; Sixel pozostaje protokołem WSL2 + Windows Terminal.
  - [ADR-0004](0004-video-and-stream-handling.md): uwaga „zwykły Linux poza zakresem” przestaje obowiązywać — `opener` obsługuje `open` na macOS i `xdg-open`/`$BROWSER` na Linuksie; domyślny opener WSL bez zmian.
- Zakres środowisk w `CLAUDE.md`, `docs/vision.md`, `README.md` i `docs/tutorial.md` jest zaktualizowany.
- **Zakres weryfikacji (akceptacja nie oznacza gwarancji):**
  - zweryfikowane na żywo na macOS (2026-12-11, deklaracja autora PR): **iTerm2** (natywny protokół i skala Retina) oraz **Terminal.app** (fallback półbloków + tekstowe nazwy emotek); poprawki po code review nie były ponownie sprawdzane na żywo na macOS ani w iTerm2;
  - zbudowane i przetestowane na Linuksie (WSL Ubuntu-24.04, Rust 1.100.1): kod `cfg(unix)`, 313 testów, `clippy` bez ostrzeżeń (to nie jest test w żywym terminalu);
  - **niezweryfikowane:** Ghostty, Kitty, WezTerm, foot i tmux (wymaga `allow-passthrough on`) — wsparcie wynika wyłącznie z automatycznego wykrywania w `ratatui-image`;
  - brak CI na `macos-latest` i `ubuntu-latest`.
