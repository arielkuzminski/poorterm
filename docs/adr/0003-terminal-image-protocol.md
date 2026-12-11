# ADR-0003: Protokół wyświetlania obrazków

- **Status:** Accepted (2026-12-05)
- **Rozszerzony przez:** [ADR-0007](0007-cross-platform-macos-linux.md) (Kitty i iTerm2 obok Sixela, `--protocol`, macOS/Linux) oraz [ADR-0008](0008-animations.md) (animacje zamiast statycznej klatki)
- **Data:** 2026-12-04
- **Powiązany research:** [08 — grafika w terminalu](../research/08-terminal-graphics.md)

## Kontekst
Windows Terminal 1.25 obsługuje Sixel, nie obsługuje protokołów Kitty ani iTerm2.
Emotki muszą mieścić się w wysokości wiersza tekstu, a miniatury zajmować kilka wierszy.

## Rozważane opcje
1. **Sixel z fallbackiem półblokami Unicode (`▀` + truecolor).** Wykrywanie wsparcia przez
   zapytanie `DA1`.
2. **Tylko półbloki.** Działa wszędzie, ale emotka w jednym wierszu to ~2 piksele wysokości,
   czyli nieczytelna.
3. **Tylko tekst + otwieranie obrazków na zewnątrz.** Najprostsze, ale nie rozwiązuje problemu.

## Kryteria decyzji
- Czytelność emotki w wysokości 1 i 2 wierszy.
- Brak artefaktów przy przewijaniu i zmianie rozmiaru okna.
- Koszt CPU przy 20 emotkach na ekranie.

## Decyzja
**Decyzja (zaakceptowana przez użytkownika 2026-12-05):** opcja 1 — **Sixel z automatycznym wykryciem** (`Picker::from_query_stdio`:
DA1 + rozmiar komórki) **i fallbackiem półblokami**, gdy terminal nie obsługuje Sixela.

Uzasadnienie ([research 08](../research/08-terminal-graphics.md)): WT 1.25 zgłasza Sixel w DA1 i podaje komórkę 10×20 px;
emotki 18 px w wierszu 20 px są rozpoznawalne, emotki 2-wierszowe (40 px) wyraźnie czytelniejsze;
przewijanie i nadpisywanie nie zostawiają śladów; 200 emotek na ekranie rysuje się płynnie.

## Konsekwencje
- Renderer rezerwuje komórki emotki w buforze ekranu; tekst nie może w nie wchodzić (inaczej zamazuje obrazek).
- Wysokość emotki (1 czy 2 wiersze) to decyzja UX do podjęcia w M3; emotki 2-wierszowe wymagają cofania kursora o wiersz.
- Przezroczystość PNG jest spłaszczana do tła — przy jasnym motywie trzeba ustawić kolor tła przy kodowaniu.
- Fallback półblokami jest w prototypie, ale nie był testowany w praktyce.
