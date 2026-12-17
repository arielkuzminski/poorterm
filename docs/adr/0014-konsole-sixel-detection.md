# ADR-0014: Wykrywanie Sixela w Konsole

- **Status:** Accepted (2026-12-17)
- **Data:** 2026-12-17
- **Powiązany research:** [13 — grafika i emotki w Konsole](../research/13-konsole-graphics.md)
- **Rozszerza:** [ADR-0003](0003-terminal-image-protocol.md), [ADR-0007](0007-cross-platform-macos-linux.md)

## Kontekst
Na Fedorze (Konsole 26.12) tryb `auto` daje półbloki: obrazki są rozpikselizowane, a emotki tekstem. Przyczyną jest czarna lista `ratatui-image`, która przy `KONSOLE_VERSION` wyłącza Sixel i Kitty, zanim wykona sondę. Test z `--protocol=sixel` pokazał, że Sixel w Konsole 26.12 działa poprawnie.

## Rozważane opcje
1. **Zostawić bibliotekę bez zmian, dokumentować `--protocol=sixel`.** Prosto, ale użytkownik musi znać obejście.
2. **Własna sonda w `build_picker` dla Konsole w trybie `auto`.** Wysyłamy `CSI 16t` i `CSI c` (DA1), jeśli DA1 zawiera atrybut `4` — Sixel z rozmiarem komórki z odpowiedzi (albo z `TIOCGWINSZ`). Inaczej półbloki. Plusy: działa domyślnie. Minusy: własny kod parsowania.
3. **Wymusić Sixel w Konsole bez sondy.** Najprościej, ale łamie zasadę bezpiecznego fallbacku (ADR-0003), gdy terminal nie obsługuje Sixela.

## Kryteria decyzji
- Emotki i obrazki bez obejścia w Konsole 26.12.
- Brak zmian dla Windows Terminal, iTerm2, Kitty i macOS.
- Bezpieczny fallback na półbloki, gdy terminal nie odpowie na DA1.

## Decyzja
**Opcja 2.** W `build_picker` dla `ImageProtocol::Auto` i ustawionego `KONSOLE_VERSION` wykonujemy własną sondę (`query_konsole_sixel`). Sixel włączamy tylko wtedy, gdy DA1 zawiera atrybut `4`. Rozmiar komórki bierzemy z `CSI 6 ; h ; w t`, a gdy go brak, z `TIOCGWINSZ`. Brak Sixela lub rozmiaru daje półbloki. Jawne `--protocol=...` działa jak dotąd.

## Konsekwencje
- Emotki w Konsole działają bez ustawiania opcji; `emotes_as_images` przyjmuje wartość `true` przez wybór protokołu.
- Dodana logika parsowania odpowiedzi DA1 i `CSI 16t` jest testowalna bez TTY (`parse_konsole_reply`).
- Ryzyko: znane błędy Sixela w Konsole (KDE 456354, 510927). Zachowanie przy przewijaniu wymaga obserwacji na żywo; w razie problemów wystarczy `--protocol=halfblocks`.
- Windows i pozostałe terminale nie są dotknięte, bo gałąź działa tylko przy `KONSOLE_VERSION`.
