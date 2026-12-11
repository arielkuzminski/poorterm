# 08 — Grafika w terminalu

**Status:** zakończony

## Cel
Sprawdzić w praktyce, jak rysować emotki i miniatury w Windows Terminal z WSL i co to kosztuje.

## Fakty potwierdzone (2026-12-04)
- Windows Terminal 1.25.3131.0, sesja z `WT_SESSION`, `TERM=xterm-256color`.
- Sixel jest obsługiwany od Windows Terminal 1.22.
- Brak protokołów Kitty i iTerm2.

## Pytania otwarte
1. Czy WT odpowiada na `DA1` z atrybutem `4` (Sixel)? Jak wykryć wsparcie automatycznie?
2. Rozmiar komórki w pikselach (`CSI 16 t`), czyli ile pikseli ma emotka w 1 i 2 wierszach.
3. Jak WT zachowuje się przy przewijaniu z obrazkami Sixel: czy obrazki się przesuwają, znikają, zostawiają ślady?
4. Czy można rysować Sixel w środku wiersza tekstu (emotka między słowami)?
5. Wydajność: ile emotek na ekranie przed widocznym spowolnieniem?
6. Jak `ratatui-image` i `tcell` (senpai) radzą sobie z tym w praktyce?
7. Czy przez `tmux`/`screen` Sixel przechodzi (na przyszłość)?

## Metoda badania
- Mały skrypt testowy (`img2sixel` z pakietu `libsixel-bin`) rysujący obrazek w różnych miejscach.
- Prototypy w `ratatui-image` i w Go: lista 100 wierszy z emotkami, przewijanie, pomiar RAM i CPU.

## Kryterium zakończenia
Odpowiedzi na pytania 1–6 z zrzutami ekranu i pomiarami, rekomendacja dla ADR-0002 i ADR-0003.

## Wyniki
### Sonda v1 (`scripts/term_probe.sh`, WT 1.25, 2026-12-05)
- **Pytanie 1:** DA1 = `ESC[?61;4;6;7;14;21;22;23;24;28;32;42;52c` — atrybut `4` jest, więc Sixel da się wykryć automatycznie.
- **Pytanie 2:** `CSI 16 t` → komórka **10×20 px** (szer.×wys.); okno 1200×600 px = 120×30 znaków.
  Emotka na 1 wiersz = 20×20 px = 2 kolumny; na 2 wiersze = 40×40 px = 4 kolumny.
- **Pytanie 4 (ważne):** po narysowaniu obrazka WT **nie przesuwa kursora** — zostaje on w kolumnie początku
  obrazka, w jego ostatnim wierszu. **Tekst wypisany w komórkach obrazka zamazuje go.**
  Renderer musi po każdej emotce przesunąć kursor (`CSI n C`) o jej szerokość w kolumnach i rezerwować te komórki w buforze ekranu.
- **Pytanie 5:** 200 małych obrazków wysłanych w 24 ms — przepustowość nie jest problemem.

### Sonda v2 (2026-12-05, okno 156×41)
- **Emotki w linii tekstu działają** po przesunięciu kursora o szerokość obrazka (`CSI n C`): pojedyncze, dwie obok siebie
  i emotka 2-wierszowa; następna linia nie nachodzi na obrazek.
- **Czyszczenie:** nadpisanie komórek obrazka spacjami usuwa go — TUI może czyścić obrazki zwykłym tekstem.
- **Pytanie 3 (przewijanie):** obrazki przesuwają się razem z tekstem przy przewijaniu historii okna, bez śladów.
- **Pytanie 5:** 200 emotek 20×20 rysuje się płynnie; 362 ms to narzut `bash` (podproces na emotkę), nie terminala.
- Emotka 1-wierszowa ma dokładnie wysokość komórki, więc emotki w sąsiednich liniach stykają się w pionie —
  do rozważenia 1–2 px marginesu (np. obrazek 18 px w komórce 20 px).

### Prawdziwe emotki przez `img2sixel` 1.10.3 (2026-12-05, `cache/screens/emote-demo.png`)
- 20 px (1 wiersz): emotki rozpoznawalne, ale małe; 40 px (2 wiersze): wyraźnie czytelniejsze — wybór wysokości to decyzja UX dla M3.
- Kilka emotek 2-wierszowych z rzędu układa się „schodkami”: po obrazku na R wierszy kursor jest w jego ostatnim wierszu,
  więc przed następną emotką trzeba cofnąć go o R−1 wierszy (`CSI n A`) albo trzymać tekst w dolnym wierszu.
- Przezroczystość PNG jest spłaszczana do czarnego tła; na ciemnym motywie prawie niewidoczne.

### Prototyp `prototypes/sixel-scroll` (Rust, 2026-12-05) — pytanie 6
- Stos: `ratatui` 0.30.2, `ratatui-image` 12.0.0 (bez `chafa`, koder `icy_sixel` 0.5.1), `crossterm` 0.29, `image` 0.25.
- `Picker::from_query_stdio()` sam wykrywa w WT Sixel i komórkę 10×20 w 1–2 ms.
- Emotka w linii: własny widget (`ChatView`, ok. 40 linii) na gotowym `Image` w prostokącie 2×1; obrazek 18×18 px wyśrodkowany
  w 20×18 (2 px marginesu). Backend sam przesuwa kursor za obrazek — ręczne `CSI n C` niepotrzebne.
- **Przewijanie listy w TUI bez artefaktów:** zrzuty przed przewinięciem i po powrocie są identyczne piksel w piksel
  w obszarze wiadomości (sprawdzone niezależnie porównaniem pikseli; różnią się tylko pasek tytułu i stanu).
  To samo przy szybkim przewijaniu (klatka co 5 ms) i w trybie pełnego przerysowania.
- **RAM:** szczyt (VmHWM) 6,3–6,6 MB z 50 emotkami i 100 wiadomościami; 8,5 MB z 224 emotkami i 1000 wiadomości. Kryterium < 50 MB spełnione.
- **Czas klatki:** średnio 2,6–6,7 ms, maks. ~13 ms. Ruch ok. 110 KB na klatkę przewijania (każda emotka wysyłana ponownie) —
  ewentualna optymalizacja: obszary przewijania terminala (SU/SD).
- Animowane emotki z pustą pierwszą klatką (np. `WitamCza`) wyglądają jak puste miejsce — klient musi wybierać reprezentatywną klatkę albo animować (M4).
- Niezbadane: zmiana rozmiaru okna, `tmux` (pytanie 7, na przyszłość), fallback półblokami w praktyce.

## Rekomendacja
ADR-0002: Rust + `ratatui` + `ratatui-image`. ADR-0003: Sixel z automatycznym wykryciem, fallback półblokami.

## Wpływ na ADR
ADR-0002 i ADR-0003.

## Wsparcie macOS i Linuksa — szczegóły implementacji (ADR-0007)
Szczegóły wyniesione z [ADR-0007](../adr/0007-cross-platform-macos-linux.md); stan kodu z 2026-12-11. Zweryfikowane na żywo tylko w iTerm2 i Terminal.app.
- **`src/opener.rs`:** `open` (macOS), `xdg-open` z zapasem `$BROWSER` (Linux), `rundll32.exe` / `explorer.exe` (Windows i WSL, wykrywany przez `WSL_INTEROP` / `WSL_DISTRO_NAME` / `/proc/sys/kernel/osrelease`); zawsze `Stdio::null()` (przeglądarki i `xdg-open` potrafią wypisywać ostrzeżenia GTK/Mesa, które psują ekran TUI) i `child.wait()` w wątku (bez zombie).
- **Wykrywanie protokołu (`build_picker`):** `Picker::from_query_stdio_with_options` (Kitty, iTerm2, Sixel, półbloki). Dla `iTerm.app` sonda Kitty/Sixel jest pomijana i wybierany jest natywny protokół `Iterm2`. Poza `tmux`, po udanej sondzie TTY, skala Retina jest pobierana przez `OSC 1337;ReportCellSize`, bo `CSI 16 t` zwraca punkty logiczne, a `OSC 1337 width=Npx` wymaga pikseli fizycznych. Bezpieczny fallback: `Picker::halfblocks()` z emotkami jako tekst.
- **HiDPI:** `emote_canvas()` / `emote_url_for_height()` liczą wysokość płótna z `font.1 - 2` bez górnego limitu 18 px; dla komórek > 28 px pobierany jest wariant `/2x` (56 px).
- **Mysz:** `EnableMouseCapture` blokuje zwykłe zaznaczanie tekstu (wymaga `Shift`/`Option`), a `ratatui::restore()` nie wysyła `DisableMouseCapture`, więc czyszczenie jest w panic hooku.
- **macOS:** `Ctrl+↑` przejmuje Mission Control (stąd `Alt+↑`); MacBooki nie mają `PageUp`/`PageDown`/`Home`/`End` (stąd `Ctrl+U`/`Ctrl+D`, `Ctrl+A`/`Ctrl+E`).
- **Niezbadane:** Ghostty, Kitty, WezTerm, foot oraz `tmux` z `allow-passthrough on`.
