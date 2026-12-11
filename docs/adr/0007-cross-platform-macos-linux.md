# ADR-0007: Wsparcie dla macOS i natywnego Linuksa

- **Status:** Proposed
- **Data:** 2026-12-11
- **Powiązany research:** [08 — grafika w terminalu](../research/08-terminal-graphics.md), [03 — emotki](../research/03-emotes.md), [ADR-0003](0003-terminal-image-protocol.md), [ADR-0004](0004-video-and-stream-handling.md)

## Kontekst
Pierwotnym środowiskiem docelowym poorterm był wyłącznie WSL2 + Windows Terminal 1.25 (Sixel), co zapisały [ADR-0003](0003-terminal-image-protocol.md) i [ADR-0004](0004-video-and-stream-handling.md) („zwykły Linux poza zakresem, ale moduł `opener` powinien to umożliwiać”).

W praktyce cały stos zależności w `Cargo.toml` (`ratatui`, `ratatui-image`, `crossterm`, `image`, `rustls`, `ureq`, `rpassword`) kompiluje się natywnie na macOS i Linuksie bez zewnętrznych bibliotek C, a katalogi XDG (`src/paths.rs`) i prawa `700`/`600` (`src/auth.rs`) działają tam od razu. Jedynymi barierami uruchomienia i wygodnego używania okazały się cztery założenia specyficzne dla WSL/Windows Terminal:

1. **Otwieranie linków (`src/opener.rs`):** na sztywno wywoływane `rundll32.exe` / `explorer.exe` nie istnieją na macOS ani natywnym Linuksie; ponadto na Linuksie `xdg-open` i przeglądarki potrafią wypisywać ostrzeżenia GTK/Mesa na `stderr` (psując ekran TUI), a nieodebrany `Child` zostawia procesy zombie.
2. **Protokoły graficzne i HiDPI (`src/run.rs`, `src/media.rs`, `src/api.rs`):**
   - Na macOS i Linuksie popularne terminale (Ghostty, Kitty, WezTerm, iTerm2) używają protokołów **Kitty** lub **iTerm2** zamiast Sixel, a domyślny `Terminal.app` i część terminali VTE/Alacritty nie mają żadnego protokołu obrazkowego — zapasowy fallback `build_picker()` wymuszający Sixel zalewał je surowymi sekwencjami.
   - Na ekranach Retina / HiDPI komórki mają często `16×32` lub `20×40` px; twardy limit `18 px` w `emote_canvas` spłaszczał emotki do mniej niż połowy wiersza, a skala `/1x` (28 px) była zbyt mała.
3. **Skróty klawiszowe i mysz (`src/ui/app.rs`, `src/run.rs`):**
   - Na macOS `Ctrl+↑` jest domyślnie przejmowane przez Mission Control, a MacBooki nie mają fizycznych klawiszy `PageUp`/`PageDown`/`Home`/`End`.
   - Włączenie `EnableMouseCapture` daje przewijanie kółkiem/gładzikiem, ale blokuje zwykłe zaznaczanie tekstu w terminalu (wymaga `Shift`/`Option`) i musi być czyszczone także przy panice (`ratatui::restore()` nie wysyła `DisableMouseCapture`).

## Rozważane opcje
1. **Pozostać wyłącznie przy WSL2 + Windows Terminal.**
   - Plusy: zero zmian w `opener`, `build_picker` i skrótach; brak potrzeby weryfikacji Kitty/iTerm2.
   - Minusy: użytkownicy macOS i natywnego Linuksa nie mogą otwierać linków, dostają krzaki w `Terminal.app`/GNOME Terminal i mikroskopijne emotki na Retinie, mimo że binarka i tak się kompiluje.
2. **Wieloplatformowe wsparcie w jednym kodzie bez dodatkowych zależności (`cfg` + automatyczne wykrywanie `ratatui-image` + opcje w `config.toml`).**
   - `opener.rs`: `open` (macOS), `xdg-open` z zapasem `$BROWSER` (natywny Linux), `rundll32.exe` / `explorer.exe` (Windows i WSL wykrywany przez `WSL_INTEROP`/`WSL_DISTRO_NAME`/`/proc/sys/kernel/osrelease`), zawsze z `Stdio::null()` i odbieraniem `child.wait()` w wątku.
   - `build_picker()`: automatyczne wykrywanie `Picker::from_query_stdio_with_options()` (obsługuje Kitty, iTerm2, Sixel, półbloki; dla `iTerm.app` pomija sondę Kitty/Sixel, wybiera natywny protokół `Iterm2`, a poza `tmux` po udanej sondzie TTY pyta o skalę Retina przez `OSC 1337;ReportCellSize`, bo `CSI 16 t` zwraca punkty logiczne, a `OSC 1337 width=Npx` wymaga pikseli fizycznych), bezpieczny fallback `Picker::halfblocks()` z emotkami jako tekst (zgodnie z projektem v1) oraz jawne nadpisanie `--protocol` / `config.protocol`.
   - `emote_canvas()` / `emote_url_for_height()`: wysokość płótna z `font.1 - 2` bez górnego limitu `18 px`, skala `/2x` (56 px, potwierdzona w research 03) dla komórek `> 28 px`.
   - Klawiatura i mysz: dodatkowe skróty niekonfliktujące z istniejącymi (`Alt+↑`, `Ctrl+U`/`Ctrl+D`, `Ctrl+A`/`Ctrl+E`, `j`/`k` w `Select`); obsługa myszy **wyłączona domyślnie** (`mouse = false` w `config.toml`), żeby nie psuć natywnego zaznaczania tekstu, z bezpiecznym `DisableMouseCapture` w panic hooku po włączeniu `mouse = true`.
   - Plusy: zero nowych crate'ów, brak regresji dla WSL2 + Windows Terminal, przewidywalny fallback na każdym terminalu.
   - Minusy: wymaga testów ręcznych zachowania protokołów Kitty i iTerm2 przy przewijaniu i w `tmux` na żywych terminalach macOS/Linux.
3. **Użyć zewnętrznej biblioteki (`open` crate) i pełnego przełącznika środowisk z konfiguracją per OS.**
   - Plusy: gotowa logika otwierania linków.
   - Minusy: zbędna zależność do czegoś, co zajmuje ~40 linii w `std::process::Command` z własną kontrolą `Stdio::null()` i `config.player`.

## Kryteria decyzji
- Brak regresji na WSL2 + Windows Terminal 1.25 (Sixel, `rundll32.exe`, istniejące skróty).
- Brak dodatkowych zależności systemowych i nowych crate'ów w `Cargo.toml`.
- Bezpieczny fallback bez śmieci na ekranie w terminalach bez grafiki (`Terminal.app`, GNOME Terminal, `tmux` bez passthrough).
- Zachowanie zwykłego zaznaczania tekstu w terminalu w konfiguracji domyślnej.

## Decyzja
*(Proponowana — czeka na akceptację opiekuna projektu)*: **opcja 2** — wieloplatformowy `opener` w `std`, bezpieczny fallback `Picker::halfblocks()` z `--protocol`, skalowanie emotek dla HiDPI (`/2x`), dodatkowe skróty pod macOS/laptopy oraz opcjonalna mysz (`mouse = false` domyślnie) z czyszczeniem w panic hooku.

## Konsekwencje
- Rozszerza [ADR-0003](0003-terminal-image-protocol.md) (poza Sixelem akceptowane są Kitty i iTerm2 wykrywane przez `ratatui-image`, z jawnym `--protocol`) oraz [ADR-0004](0004-video-and-stream-handling.md) (dodany `open` na macOS i `xdg-open`/`$BROWSER` na Linuksie).
- Wymaga zaktualizowania zakresu środowisk w `CLAUDE.md`, `docs/vision.md`, `README.md` i `docs/tutorial.md`.
- Zweryfikowane na żywo na macOS (2026-12-11): **iTerm2** (natywny `OSC 1337` + skala Retina z `ReportCellSize`: ostre emotki 2×1 i miniatury) oraz **Terminal.app** (bezpieczny fallback półbloków + tekstowe nazwy emotek).
- Do wykonania przed uznaniem pełnego wsparcia wszystkich terminali za zweryfikowane na żywo: testy ręczne w Ghostty, Kitty, WezTerm, `foot` i `tmux` (z `allow-passthrough on`), a w przyszłości CI na `macos-latest` i `ubuntu-latest`.
