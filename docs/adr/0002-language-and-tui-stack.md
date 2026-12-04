# ADR-0002: Język i biblioteka TUI

- **Status:** Proposed
- **Data:** 2026-12-04
- **Powiązany research:** [08 — grafika w terminalu](../research/08-terminal-graphics.md), [01 — protokół](../research/01-protocol-and-tags.md)

## Kontekst
Klient musi rysować tekst i obrazki (Sixel) w jednym interfejsie, obsługiwać znaczniki IRCv3
i rozszerzenia Poorchata oraz zmieścić się w ~50 MB RAM. Najtrudniejsza część to poprawne
przerysowywanie obrazków przy przewijaniu.

## Rozważane opcje
1. **Rust + `ratatui` + `ratatui-image`.** `ratatui-image` obsługuje Sixel, Kitty, iTerm2
   i fallback półblokami. Plusy: niski RAM, gotowa obsługa grafiki. Minusy: klient IRC od zera,
   dłuższy start.
2. **Rozwidlenie `senpai` (Go).** Gotowy klient z IRCv3 i `message-tags`. Plusy: działający czat
   od pierwszego dnia. Minusy: cudza architektura, grafika do dopisania od zera w `tcell`,
   utrzymanie rozwidlenia.
3. **Go + `bubbletea`.** Plusy: popularny ekosystem. Minusy: model rysowania oparty na łańcuchach
   znaków słabo współpracuje z Sixel.

## Kryteria decyzji
- Prototyp: obrazek Sixel w przewijanej liście wiadomości w WT 1.25 bez artefaktów.
- RAM prototypu z 50 miniaturami < 50 MB.
- Ilość kodu do napisania do etapu M1.

## Decyzja
_Do rozstrzygnięcia po researchu 08._

## Konsekwencje
_Do uzupełnienia._
