# Research 17: Małe emotki w terminalu Orca (Windows)

- **Status:** zakończony
- **Etap:** M2 (grafika w terminalu)
- **Powiązany ADR:** [ADR-0018](../adr/0018-orca-oversampled-kitty.md)

## Cel
Ustalić, dlaczego w terminalu aplikacji Orca (Windows, `pwsh`) emotki są o połowę za niskie, a w Windows Terminal ten sam plik `poorterm.exe` rysuje je poprawnie (zgłoszenie użytkownika z 2026-12-21). Użytkownik początkowo wiązał różnicę z PowerShellem i `cmd`.

## Fakty potwierdzone

### To terminal, nie powłoka
Drzewo procesów (2026-12-21): „PowerShellowy” poorterm z małymi emotkami działał w `pwsh` ← `orca-terminal-host.exe` ← `Orca.exe`; poprawne emotki były w Windows Terminal (z `powershell.exe` albo bez powłoki). Wszystkie kopie miały ten sam kod obrazków (`main` z 2026-12-19). Windows Terminal na `CSI 16 t` zawsze podaje wirtualną komórkę 10×20 i sam skaluje Sixel do czcionki (research 08), więc wynik nie zależy tam od powłoki.

### Orca
- Terminal to xterm.js z dodatkiem obrazków (`addon-image`: Sixel, iTerm2 IIP i Kitty z wirtualnym umieszczaniem `U=1`). Orca ustawia w PTY `TERM_PROGRAM=Orca`, `TERM=xterm-256color`. Zmienną dziedziczą też programy uruchomione z Orki, np. okno Windows Terminal, więc samo `TERM_PROGRAM` nie wystarcza do rozpoznania Orki: WT ustawia dodatkowo `WT_SESSION`.
- Na `CSI 14 t`/`16 t` odpowiada sama, z rozmiaru elementu DOM podzielonego przez liczbę kolumn i wierszy — w **pikselach CSS**, czyli bez skalowania ekranu Windows.
- Kitty z `U=1` jest wpasowywany w zadaną siatkę `c×r` komórek z zachowaniem proporcji (`drawCellImage`), więc ostateczny rozmiar nie zależy od rozmiaru bitmapy.

### Sonda (ten sam `Picker::from_query_stdio` co poorterm, `ratatui-image` 12.0.0)

| | Windows Terminal | Orca |
|---|---|---|
| `TERM_PROGRAM` / `WT_SESSION` | `Orca` (odziedziczone, okno WT otwarte z Orki) / tak | `Orca` / brak |
| wybrany protokół | Sixel | Sixel |
| komórka | 10×20 (wirtualna) | **7×16** (piksele CSS) |
| wykryte możliwości | Sixel, RectangularOps, CellSize | Sixel, CellSize — **bez Kitty** |

Odpowiedź na sondę Kitty nie dociera przez ConPTY, więc w trybie `auto` poorterm wybiera Sixel.

### Przyczyna
- poorterm skaluje emotkę do zgłoszonej komórki (`emote_canvas`: 2 kolumny × wysokość komórki − 2 px), czyli w Orce do 14×14 px.
- Przy skalowaniu ekranu 150% wiersz Orki ma 16 px CSS = 24 px ekranu (zgodne ze zrzutem). **Sixel** trafia na ekran piksel w piksel — 14 px w wierszu 24 px wygląda na połowę wysokości.
- **Kitty** (`--protocol=kitty`) wpasowuje te same 14×14 px w komórki o wysokości 24 px ekranu: pełny rozmiar, ale rozmyty (powiększenie ok. 1,7×). Oba objawy zgłoszone przez użytkownika mają więc wspólną przyczynę: bitmapa liczona w pikselach CSS jest za mała dla ekranu.

### Test na żywo (2026-12-21, Orca, `#pancernik`)
Build eksperymentalny: w Orce tryb `auto` wybiera Kitty, a rozmiar komórki do kodowania jest mnożony przez 2 (14×32). Wynik według użytkownika: **emotki ostre i pełnej wysokości**.

## Pytania otwarte
- Długie animacje i miniatury w Orce: bitmapy mają 4× więcej pikseli, więc limity pamięci animacji (`MAX_EMOTE_ANIM_BYTES`, `MAX_THUMB_ANIM_BYTES`) wcześniej przełączą je na pierwszą klatkę. Na żywo nie zgłoszono problemu, ale nie było to sprawdzane osobno.
- Skalowanie ekranu powyżej 200% da lekkie rozmycie (bitmapa 2× gęstsza niż piksele CSS). Orca nie podaje współczynnika skali (`enableSizeReports` wyłączone, więc brak `OSC 1337;ReportCellSize`).
- Orca na macOS i Linuksie — nie sprawdzano (tam nie ma ConPTY, Kitty może przechodzić sondę).

## Metoda badania
1. Drzewo procesów `Win32_Process` uruchomionych kopii poorterm (tylko odczyt).
2. Odczyt kodu Orki z `resources/app.asar.unpacked/out/renderer/assets` (`TerminalPane`, `addon-image`): odpowiedzi na `CSI t`, jednostki `cellSize`, umieszczanie Kitty.
3. Sonda `poorterm-probe` (poza repo) w obu terminalach oraz porównanie `--protocol=sixel` i `--protocol=kitty` w Orce przez użytkownika.
4. Build eksperymentalny z nadpróbkowanym Kitty w Orce, sprawdzony przez użytkownika.

## Kryterium zakończenia
Znana przyczyna obu objawów (Sixel za mały, Kitty rozmyty) i poprawka potwierdzona na żywo w Orce. **Spełnione.**

## Wpływ na ADR
Podstawa dla [ADR-0018: Kitty z nadpróbkowaniem w terminalu Orca](../adr/0018-orca-oversampled-kitty.md).
