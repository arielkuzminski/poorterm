# ADR-0003: Protokół wyświetlania obrazków

- **Status:** Proposed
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
_Do rozstrzygnięcia po researchu 08._

## Konsekwencje
_Do uzupełnienia._
